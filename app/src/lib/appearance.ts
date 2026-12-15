// Light or dark. `theme.css` does the colours and follows the system by itself; a choice in
// Settings, or a colour theme's variant (theme.svelte.ts), overrides it through `data-theme` on
// the root element.
import { isTauri } from '@tauri-apps/api/core';
import { getCurrentWindow } from '@tauri-apps/api/window';
import type { Appearance } from './api/generated/Appearance';

/** `appearance` is the window's (its title bar); `scheme` what the page draws, if different. */
export function applyAppearance(appearance: Appearance, scheme: Appearance = appearance) {
	const root = document.documentElement;
	if (scheme === 'system') delete root.dataset.theme;
	else root.dataset.theme = scheme;
	if (isTauri()) void getCurrentWindow().setTheme(appearance === 'system' ? null : appearance);
}
