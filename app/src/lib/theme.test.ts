import { describe, expect, it } from 'vitest';
import type { ThemeIndex } from './api/generated/ThemeIndex';
import type { ThemeView } from './api/generated/ThemeView';
import {
	fromOklab,
	mixHex,
	parseColor,
	resolveTheme,
	themeTokens,
	toOklab
} from './theme.svelte.ts';

const theme = (
	id: string,
	variant: 'dark' | 'light',
	roles: Record<string, string> = {}
): ThemeView => ({
	id,
	name: id.toUpperCase(),
	variant,
	roles,
	palette: {
		base09: '#ff8800',
		base0B: '#00aa00',
		base0C: '#00aaaa',
		base0D: '#0000ff',
		base0E: '#aa00aa'
	}
});

const index: ThemeIndex = {
	themes: [theme('a-light', 'light'), theme('b-dark', 'dark'), theme('c-dark', 'dark')],
	current: { dark: 'c-dark', light: null },
	defaults: { dark: 'b-dark', light: 'a-light' }
};

describe('resolveTheme', () => {
	it('keeps a saved theme that exists', () => {
		expect(resolveTheme(index, 'b-dark', 'light')?.id).toBe('b-dark');
	});

	it('uses the app’s own colours for lancelot', () => {
		expect(resolveTheme(index, 'lancelot', 'dark')).toBeNull();
	});

	it('follows the global selection, then the defaults, for system', () => {
		expect(resolveTheme(index, 'system', 'dark')?.id).toBe('c-dark');
		expect(resolveTheme(index, 'system', 'light')?.id).toBe('a-light');
	});

	it('treats an unknown saved id like system', () => {
		expect(resolveTheme(index, 'gone', 'dark')?.id).toBe('c-dark');
	});

	it('skips unknown ids in the selections and ends at the first theme', () => {
		const odd = {
			...index,
			current: { dark: 'gone', light: null },
			defaults: { dark: null, light: null }
		};
		expect(resolveTheme(odd, 'system', 'dark')?.id).toBe('a-light');
	});

	it('falls back to the app’s own colours without an index', () => {
		const empty: ThemeIndex = {
			themes: [],
			current: { dark: null, light: null },
			defaults: { dark: null, light: null }
		};
		expect(resolveTheme(empty, 'system', 'dark')).toBeNull();
	});
});

describe('themeTokens', () => {
	it('maps roles to tokens and leaves missing ones to theme.css', () => {
		const tokens = themeTokens(
			theme('t', 'dark', { bg: '#000000', fg: '#ffffff', warning: '#ffff00' })
		);
		expect(tokens['paper']).toBe('#000000');
		expect(tokens['ink']).toBe('#ffffff');
		expect(tokens['attention']).toBe('#ffff00');
		expect(tokens['tier-2']).toBe('#0000ff');
		expect(tokens['field']).toBeUndefined();
		// The marker sits between the page and the warning hue.
		const marker = toOklab(
			parseColor(
				tokens['marker']!.replace(
					/#(..)(..)(..)/,
					(_, r, g, b) => `rgb(${parseInt(r, 16)}, ${parseInt(g, 16)}, ${parseInt(b, 16)})`
				)
			)!
		);
		expect(marker[0]).toBeGreaterThan(toOklab([0, 0, 0])[0]);
		expect(marker[0]).toBeLessThan(toOklab([255, 255, 0])[0]);
	});
});

describe('colour maths', () => {
	it('round-trips through OKLab', () => {
		const back = fromOklab(toOklab([30, 120, 200]));
		back.forEach((v, i) => expect(v).toBeCloseTo([30, 120, 200][i]!, 1));
	});

	it('mixes end points exactly', () => {
		expect(mixHex('#102030', '#f0e0d0', 0)).toBe('#102030');
		expect(mixHex('#102030', '#f0e0d0', 1)).toBe('#f0e0d0');
	});

	it('parses computed colours', () => {
		expect(parseColor('rgb(1, 2, 3)')).toEqual([1, 2, 3]);
		expect(parseColor('rgba(1, 2, 3, 0.5)')).toEqual([1, 2, 3]);
		expect(parseColor('color(srgb 1 0 0.5)')).toEqual([255, 0, 127.5]);
		expect(parseColor('transparent')).toBeNull();
	});
});
