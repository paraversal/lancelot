<script lang="ts">
	import '#lib/styles/tokens.css';
	import '#lib/styles/theme.css';
	import '#lib/styles/base.css';
	import '#lib/styles/forms.css';
	import { onMount, untrack } from 'svelte';
	import { api } from '#lib/api/index.ts';
	import { applyAppearance } from '#lib/appearance.ts';
	import { motion, reduced, watchReducedMotion } from '#lib/motion/mode.svelte.ts';
	import { installShortcuts } from '#lib/shortcuts.ts';
	import { installTitleBar } from '#lib/titlebar.ts';
	import { session } from '#lib/state/session.svelte.ts';
	import {
		applyTheme,
		followThemes,
		resolveTheme,
		SYSTEM,
		BUILT_IN,
		themes
	} from '#lib/theme.svelte.ts';
	import type { LayoutProps } from './$types';

	let { children }: LayoutProps = $props();

	// The app cannot get here without its backend; a plain browser can, without the dev bridge.
	let unavailable = $state<string | null>(null);

	onMount(() => {
		api
			.settings()
			.then((s) => {
				session.settings = s;
			})
			.catch((e: Error) => {
				unavailable = e.message;
			});
		const stopWatching = watchReducedMotion();
		const stopThemes = followThemes();
		const removeShortcuts = installShortcuts();
		const removeTitleBar = installTitleBar();
		return () => {
			stopWatching();
			stopThemes();
			removeShortcuts();
			removeTitleBar();
		};
	});

	// How much the app moves: macOS's "reduce motion", unless Settings overrides it. CSS reads
	// it from `data-motion` on the root element.
	$effect(() => {
		motion.setting = session.settings?.reducedMotion ?? null;
	});
	$effect(() => {
		document.documentElement.dataset.motion = reduced() ? 'reduced' : 'full';
	});
	// Light or dark: the system's, unless Settings overrides it. Also sets the window's title bar.
	// Then the colour theme: one picked in Settings, or the global one (mood-engine), which can
	// differ between light and dark. A change glides to the new colours.
	$effect(() => {
		const settings = session.settings;
		if (!settings) return;
		const appearance = settings.appearance;
		const choice = settings.theme;
		const dark = appearance === 'system' ? themes.dark : appearance === 'dark';
		const theme = resolveTheme(themes.index, choice, dark ? 'dark' : 'light');
		// A theme picked by name brings its own light or dark; "System" keeps the window's.
		const picked = theme && choice !== SYSTEM && choice !== BUILT_IN;
		untrack(() =>
			applyTheme(theme, () =>
				applyAppearance(picked ? theme.variant : appearance, theme?.variant ?? appearance)
			)
		);
	});
</script>

{#if session.settings}
	{@render children()}
{:else if unavailable}
	<p class="unavailable">{unavailable}</p>
{/if}

<style>
	.unavailable {
		margin: var(--spacing-10);
	}
</style>
