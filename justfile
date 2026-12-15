set shell := ["bash", "-euo", "pipefail", "-c"]

# Same fallback as scripts/check.sh: without a global pnpm, run the pinned one through npx.
pnpm := `command -v pnpm >/dev/null && echo pnpm || node -p "'npx --yes pnpm@' + require('./app/package.json').packageManager.split('@')[1]"`

# List the recipes
default:
    @just --list

# Install the frontend dependencies
deps:
    cd app && {{pnpm}} install --frozen-lockfile

# Run the desktop app, reloading on edits
dev: deps
    cd app && {{pnpm}} tauri dev

# Run the bridge for the browser UI (with `just ui` in a second terminal)
bridge:
    cargo run -p lancelot-bridge

# Run the UI in a browser at http://localhost:5173
ui: deps
    cd app && {{pnpm}} dev

# Run every check CI runs: run before committing
check:
    scripts/check.sh

# Format Rust and frontend code
fmt:
    cargo fmt --all
    cd app && {{pnpm}} format

# Run the Rust and frontend tests
test:
    cargo test --workspace
    cd app && {{pnpm}} test

# Regenerate the app icons from assets/app-icon.png; icon.icns is made full-bleed so the Dock doesn't show it too large
icons: deps
    PNPM="{{pnpm}}" scripts/icon.sh

# Build the macOS DMG into target/release/bundle/dmg
build: deps
    rm -f target/release/bundle/dmg/*.dmg
    # CI=true stops the DMG script from opening Finder windows to lay out the image.
    cd app && CI=true {{pnpm}} tauri build --bundles dmg

# Build the DMG and install Lancelot.app from it into /Applications
install dest="/Applications": build
    #!/usr/bin/env bash
    set -euo pipefail
    mount=$(mktemp -d)
    trap 'hdiutil detach -quiet "$mount" 2>/dev/null || true; rmdir "$mount" 2>/dev/null || true' EXIT
    hdiutil attach -quiet -nobrowse -readonly -mountpoint "$mount" target/release/bundle/dmg/*.dmg
    rm -rf "{{dest}}/Lancelot.app"
    ditto "$mount/Lancelot.app" "{{dest}}/Lancelot.app"
    echo "Installed {{dest}}/Lancelot.app"
