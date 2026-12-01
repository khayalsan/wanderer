# Wanderer

A quiet desktop file browser built with Tauri v2, React, and TypeScript. This first milestone browses folders inside the current user's home directory with ordinary user permissions. It reads names, kind, size, and modified time; it does not read file contents.

## Run

```sh
npm ci
npm run tauri dev
```

A regular browser at the Vite dev URL runs a **clearly labeled synthetic sample workspace**. It cannot browse local files. The Tauri window uses native folder listing through `list_places` and `list_folder` Rust commands. Browser and native modes never share data.

## Controls

- Click a file once to inspect its metadata. Double-click a folder, or select it and press Enter, to open it.
- Use the toolbar for Back, Forward, Parent, breadcrumbs, list/grid views, scoped find, sidebar, and details.
- Arrow keys move selection; Enter opens a selected folder; Backspace visits its parent. `⌘F` focuses find. `⌘[` and `⌘]` navigate history. `⌘↑` visits the parent. `⌘B` and `⌘I` toggle the side panes. `⌘1` and `⌘2` switch views. Control is also accepted in the web demo.
- Escape clears search or selection. The hidden-file toggle applies only to the current listing.

## Scope

The backend canonicalizes requested paths and rejects anything outside the user's canonical home directory, including symlink escapes. It never opens file contents. There are no delete, rename, move, write, indexing, sync, or telemetry features, and no filesystem plugin grant. Directory errors are shown in the canvas. The app uses the operating system's window controls.

## Verification

```sh
npm run build
python scripts/verify_demo.py
python scripts/verify_native_bridge.py
rustc --edition=2024 --test src-tauri/src/filesystem.rs -o /tmp/wanderer-filesystem-tests
/tmp/wanderer-filesystem-tests
```

The Python checks need Playwright and Chromium, plus a running Vite server at `127.0.0.1:1420`. Set `PLAYWRIGHT_CHROMIUM` if Chromium lives elsewhere. The bridge check uses synthetic Tauri responses; it does **not** prove a native desktop run. Full `cargo test` / `tauri dev` need the platform's Tauri system libraries. This Linux workspace lacked GLib/GTK/WebKit development packages, so the native window was not compiled or launched here.

The pull request's **Native PR check** installs those system libraries on an Ubuntu runner, compiles the Tauri binary, and runs `scripts/verify_native.py` under Xvfb with `tauri-driver`. That check creates a temporary synthetic folder under the runner's ephemeral home, opens it through the actual desktop window, inspects a synthetic file, captures that folder only, then removes the fixture. It does not use a browser bridge mock.
