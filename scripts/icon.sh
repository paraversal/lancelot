#!/usr/bin/env bash
# Build the Tauri icon set from assets/app-icon.png without padding, and generate
# macOS icon.icns from a full-bleed square so macOS Tahoe masks it cleanly
# (a transparent-cornered .icns gets wrapped in a gray squircle, which shows up
# as a too-large icon in the Dock).
#
#   PNPM="pnpm" scripts/icon.sh     (PNPM defaults to pnpm)
set -euo pipefail
cd "$(dirname "$0")/.."

pnpm="${PNPM:-pnpm}"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
(cd app && $pnpm tauri icon "$PWD/../assets/app-icon.png")
swift -module-cache-path "$tmp/swift-cache" scripts/bleed-icon.swift assets/app-icon.png "$tmp/fullbleed.png"
(cd app && $pnpm tauri icon -o "$tmp/macos" "$tmp/fullbleed.png")
cp "$tmp/macos/icon.icns" app/src-tauri/icons/icon.icns
