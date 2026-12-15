// The window has no title bar on macOS (tauri.conf.json: `titleBarStyle: Overlay`): the traffic
// lights sit over the page. `data-titlebar="overlay"` on the root element gives CSS
// `--titlebar-inset` (base.css) to keep content clear of them, and the band they sit in still
// moves the window and zooms it on a double-click, as a title bar would. Elsewhere the system's
// title bar stays and this does nothing.
import { isTauri } from '@tauri-apps/api/core';
import { getCurrentWindow } from '@tauri-apps/api/window';

/** Height of the band, matching `--titlebar-inset` in base.css. */
export const TITLEBAR_HEIGHT = 52;

const CONTROLS =
	'a, button, input, select, textarea, label, summary, [role="button"], [role="link"], [role="tab"], [role="menuitem"], [role="option"], [role="switch"], [role="checkbox"], [role="radio"], [contenteditable]';

/** Whether a press at this point and on this element should move the window. */
export function inTitleBand(y: number, target: EventTarget | null): boolean {
	if (y >= TITLEBAR_HEIGHT) return false;
	return !(target instanceof Element && target.closest(CONTROLS));
}

function mousedown(e: MouseEvent) {
	if (e.button !== 0 || !inTitleBand(e.clientY, e.target)) return;
	e.preventDefault();
	const window = getCurrentWindow();
	if (e.detail === 2) void window.toggleMaximize();
	else if (e.detail === 1) void window.startDragging();
}

export function installTitleBar(): () => void {
	if (!isTauri() || !/Mac/.test(navigator.platform || navigator.userAgent)) return () => {};
	const root = document.documentElement;
	root.dataset.titlebar = 'overlay';
	document.addEventListener('mousedown', mousedown);
	return () => {
		delete root.dataset.titlebar;
		document.removeEventListener('mousedown', mousedown);
	};
}
