// Colour themes from the global theme index (`~/.config/themes`), which mood-engine switches.
// Settings stores `"system"` (follow the index's selection), `"lancelot"` (the app's own
// colours in theme.css) or a theme id. The theme's roles become Lancelot's colour tokens in a
// <style> element; switching glides from the old colours to the new ones in OKLab instead of
// cutting over. The protocol is the one in the dotfiles' `themes` skill; the Rust side reads
// the files (`crates/lancelot-service/src/themes.rs`) and says when they change.
import { isTauri } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { api } from './api/index.ts';
import type { ThemeIndex } from './api/generated/ThemeIndex';
import type { ThemeView } from './api/generated/ThemeView';
import { reduced } from './motion/mode.svelte.ts';

export const SYSTEM = 'system';
/** The app's own colours; also what applies when the index is missing. */
export const BUILT_IN = 'lancelot';

type Variant = 'dark' | 'light';

export const themes = $state<{ index: ThemeIndex; dark: boolean }>({
	index: {
		themes: [],
		current: { dark: null, light: null },
		defaults: { dark: null, light: null }
	},
	dark: false
});

/**
 * The theme for a saved choice, or null for Lancelot's own colours. In order: the saved id; the
 * global selection for the appearance (`current.json`, which `mood-engine use` writes); the
 * index's defaults; the first theme.
 */
export function resolveTheme(
	index: ThemeIndex,
	saved: string,
	appearance: Variant
): ThemeView | null {
	if (saved === BUILT_IN) return null;
	const byId = (id: string | null | undefined) => index.themes.find((t) => t.id === id);
	return (
		(saved !== SYSTEM ? byId(saved) : undefined) ??
		byId(index.current[appearance]) ??
		byId(index.defaults[appearance]) ??
		index.themes[0] ??
		null
	);
}

/**
 * Lancelot's colour tokens (`--color-<name>`) from a theme's roles. A role the theme lacks is
 * left out, so theme.css's value for the variant shows instead. The tiers are data series,
 * so they take hues straight from the palette.
 */
export function themeTokens(theme: ThemeView): Record<string, string> {
	const r = theme.roles;
	const p = theme.palette;
	const tokens: Record<string, string | undefined> = {
		paper: r['bg'],
		'paper-sunk': r['bg-inset'],
		field: r['surface'],
		ink: r['fg'],
		'ink-muted': r['fg-muted'],
		'on-ink-muted': r['fg-subtle'],
		rule: r['border'],
		// A highlighter: the warning hue, washed into the page so ink stays readable on it.
		marker: r['warning'] && r['bg'] ? mixHex(r['bg'], r['warning'], 0.4) : undefined,
		plus: r['success'],
		minus: r['error'],
		attention: r['warning'],
		'tier-1': p['base0B'],
		'tier-2': p['base0D'],
		'tier-3': p['base09'],
		'tier-4': p['base0E'],
		'tier-5': p['base0C']
	};
	return Object.fromEntries(
		Object.entries(tokens).filter((e): e is [string, string] => e[1] !== undefined)
	);
}

/** Every token a theme can set, which is also every token that fades. */
export const TOKENS = [
	'paper',
	'paper-sunk',
	'field',
	'ink',
	'ink-muted',
	'on-ink-muted',
	'rule',
	'marker',
	'plus',
	'minus',
	'attention',
	'tier-1',
	'tier-2',
	'tier-3',
	'tier-4',
	'tier-5'
];

/** Reads the index and keeps reading it whenever it changes; returns a function that stops. */
export function followThemes(): () => void {
	let stopped = false;
	const read = () =>
		api
			.themes()
			.then((index) => {
				if (!stopped) themes.index = index;
			})
			// A half-written file reads as missing, never as an error; anything else keeps the
			// colours that are showing.
			.catch(() => {});
	void read();
	const scheme = matchMedia('(prefers-color-scheme: dark)');
	const appearance = () => (themes.dark = scheme.matches);
	appearance();
	scheme.addEventListener('change', appearance);
	// The app hears about every change; a plain browser re-reads when it comes back to the front.
	let unlisten: (() => void) | undefined;
	if (isTauri()) void listen('themes', read).then((u) => (stopped ? u() : (unlisten = u)));
	else addEventListener('focus', read);
	return () => {
		stopped = true;
		scheme.removeEventListener('change', appearance);
		removeEventListener('focus', read);
		unlisten?.();
	};
}

// ── Applying, with a fade ────────────────────────────────────────────────────────────────

type Rgb = [number, number, number];

let style: HTMLStyleElement | undefined;
let probe: HTMLElement | undefined;
/** The colours on screen, mid-fade included; null until the first theme is applied. */
let shown: Record<string, Rgb> | null = null;
let frame = 0;

/** Puts the theme's tokens in place, or removes them for Lancelot's own colours. */
function setTokens(theme: ThemeView | null) {
	if (!style) {
		style = document.createElement('style');
		style.id = 'lancelot-theme';
		document.head.append(style);
	}
	const tokens = theme ? themeTokens(theme) : {};
	const lines = Object.entries(tokens).map(([k, v]) => `--color-${k}: ${v};`);
	// Screen only: a printout stays on Lancelot's paper whatever the window shows.
	style.textContent = lines.length ? `@media screen { :root:root { ${lines.join(' ')} } }` : '';
}

/** What every token resolves to right now, as the browser computes it. */
function readTokens(): Record<string, Rgb> {
	if (!probe) {
		probe = document.createElement('span');
		probe.hidden = true;
		document.documentElement.append(probe);
	}
	const out: Record<string, Rgb> = {};
	for (const token of TOKENS) {
		probe.style.color = `var(--color-${token})`;
		const rgb = parseColor(getComputedStyle(probe).color);
		if (rgb) out[token] = rgb;
	}
	return out;
}

function setOverrides(colours: Record<string, Rgb> | null) {
	const root = document.documentElement.style;
	for (const token of TOKENS) {
		const c = colours?.[token];
		if (c) root.setProperty(`--color-${token}`, `rgb(${c.map((v) => v.toFixed(1)).join(' ')})`);
		else root.removeProperty(`--color-${token}`);
	}
}

function msToken(name: string, fallback: number): number {
	const value = parseFloat(getComputedStyle(document.documentElement).getPropertyValue(name));
	return Number.isFinite(value) ? value : fallback;
}

/**
 * Runs `change`, which switches colours in any way (tokens, light or dark), and glides from the
 * colours that were showing to the new ones. Interrupting a fade starts the next one from
 * wherever it got to. The first call, at start-up, does not fade.
 */
export function fadeColours(change: () => void) {
	cancelAnimationFrame(frame);
	setOverrides(null);
	change();
	const from = shown;
	const to = readTokens();
	shown = to;
	if (!from || TOKENS.every((t) => same(from[t], to[t]))) return;
	// Colour is not travel, so reduced motion keeps the fade and only shortens it.
	const duration = reduced() ? msToken('--motion-quick', 160) : msToken('--motion-slow', 480);
	const a = mapValues(from, toOklab);
	const b = mapValues(to, toOklab);
	let start: number | undefined;
	const step = (now: number) => {
		start ??= now;
		const k = Math.min(1, (now - start) / duration);
		if (k >= 1) {
			setOverrides(null);
			shown = to;
			return;
		}
		const e = 1 - (1 - k) ** 3; // ease-out: most of the change lands right away
		const mid: Record<string, Rgb> = {};
		for (const t of TOKENS) {
			const x = a[t];
			const y = b[t];
			if (x && y) mid[t] = fromOklab([0, 1, 2].map((i) => x[i]! + (y[i]! - x[i]!) * e) as Rgb);
		}
		setOverrides(mid);
		shown = { ...to, ...mid };
		frame = requestAnimationFrame(step);
	};
	// Same frame as the change, so the new colours never flash before the fade begins.
	setOverrides(from);
	frame = requestAnimationFrame(step);
}

/** Puts a resolved theme on screen (null: Lancelot's own colours), fading from what was there. */
export function applyTheme(theme: ThemeView | null, setScheme: () => void) {
	fadeColours(() => {
		setTokens(theme);
		setScheme();
	});
}

// ── Colour maths ─────────────────────────────────────────────────────────────────────────

const mapValues = <A, B>(o: Record<string, A>, f: (a: A) => B): Record<string, B> =>
	Object.fromEntries(Object.entries(o).map(([k, v]) => [k, f(v)]));

const same = (x: Rgb | undefined, y: Rgb | undefined) =>
	!!x && !!y && x.every((v, i) => Math.abs(v - y[i]!) < 0.5);

/** `rgb(…)`, `rgba(…)` or `color(srgb …)` as computed styles give them, in 0–255. */
export function parseColor(css: string): Rgb | null {
	const numbers = css.match(/-?[\d.]+(e-?\d+)?/g)?.map(Number);
	if (!numbers || numbers.length < 3) return null;
	const scale = css.startsWith('color(') ? 255 : 1;
	return [numbers[0]! * scale, numbers[1]! * scale, numbers[2]! * scale];
}

function hexToRgb(hex: string): Rgb {
	const n = parseInt(hex.slice(1), 16);
	return [(n >> 16) & 255, (n >> 8) & 255, n & 255];
}

/** `a` and `b` mixed in OKLab, `t` of the way to `b`, as `#rrggbb`. */
export function mixHex(a: string, b: string, t: number): string {
	const x = toOklab(hexToRgb(a));
	const y = toOklab(hexToRgb(b));
	const rgb = fromOklab([0, 1, 2].map((i) => x[i]! + (y[i]! - x[i]!) * t) as Rgb);
	return '#' + rgb.map((v) => Math.round(v).toString(16).padStart(2, '0')).join('');
}

const toLinear = (v: number) => {
	const c = v / 255;
	return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
};
const fromLinear = (c: number) => {
	const v = c <= 0.0031308 ? c * 12.92 : 1.055 * c ** (1 / 2.4) - 0.055;
	return Math.min(255, Math.max(0, v * 255));
};

export function toOklab([r8, g8, b8]: Rgb): Rgb {
	const [r, g, b] = [toLinear(r8), toLinear(g8), toLinear(b8)];
	const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
	const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
	const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
	return [
		0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s,
		1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s,
		0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s
	];
}

export function fromOklab([L, A, B]: Rgb): Rgb {
	const l = (L + 0.3963377774 * A + 0.2158037573 * B) ** 3;
	const m = (L - 0.1055613458 * A - 0.0638541728 * B) ** 3;
	const s = (L - 0.0894841775 * A - 1.291485548 * B) ** 3;
	return [
		fromLinear(4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s),
		fromLinear(-1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s),
		fromLinear(-0.0042960775 * l - 0.7034186147 * m + 1.707614701 * s)
	];
}
