# Wanderer

A quiet desktop file browser built with Tauri v2, React, and TypeScript. Wanderer browses folders inside the current user's home directory with ordinary user permissions. It reads names and metadata, and reads a bounded text excerpt only when you request Quick Preview.

## Run

```sh
npm ci
npm run tauri dev
```

A regular browser at the Vite dev URL runs a **clearly labeled synthetic sample workspace**. It cannot browse local files. The Tauri window uses native folder listing through `list_places` and `list_folder` Rust commands. Browser and native modes never share data.

## Controls

- Click a file once to inspect its metadata. Double-click a folder, or select it and press Enter, to open it.
- Select a file and press Space, or use **Quick Preview** in Details, to view up to 64 KB of inert plain text. Escape closes the preview and returns focus. Enter or double-click a supported file, or use **Open with default app**, to hand it to the operating system. The browser demo shows synthetic previews and never opens local files.
- On Linux, a regular file inside your home folder can be **Renamed**, **Moved** to another home folder, or **Moved to Trash** from Details. F2 opens Rename and Delete opens a Trash confirmation. Move uses a folder picker. A collision or failed Trash leaves the source file in place; the app never silently replaces a file. These actions are unavailable on Windows and macOS until their safety and native behavior are verified.
- Use the toolbar for Back, Forward, Parent, breadcrumbs, list/grid views, scoped find, sidebar, and details.
- Open **Settings** in the toolbar or press `⌘,` on macOS / `Ctrl+,` elsewhere. Appearance offers System, Light, Dark, Linen, and Lagoon. The separate **Islands** switch adds spacing and rounded surfaces around Places, files, and Details; it starts off. Changes apply immediately and are stored locally in the webview. Escape closes Settings and returns focus to its toolbar button.
- Arrow keys move selection; Enter opens a selected folder; Backspace visits its parent. `⌘F` focuses find. `⌘[` and `⌘]` navigate history. `⌘↑` visits the parent. `⌘B` and `⌘I` toggle the side panes. `⌘1` and `⌘2` switch views. Control is also accepted in the web demo.
- Escape clears search or selection. The hidden-file toggle applies only to the current listing.

## Scope

The backend canonicalizes requested paths and rejects anything outside the user's canonical home directory, including symlink escapes. File preview reads at most 64 KB of UTF-8 text and renders it literally; unsupported, binary, and oversized files have clear states. OS opening requires an explicit action on a regular file with an allowed document or image extension; scripts and executables are blocked. The Rust backend calls the opener library directly, with no frontend opener grant. On Linux, regular-file Rename and Move use `renameat2(RENAME_NOREPLACE)` with directory handles; cross-volume and unsupported filesystem moves fail without a copy/delete fallback. Trash requires an existing, private FreeDesktop system Trash on the same volume; it writes the restore record before an atomic rename and has no permanent-delete fallback. If the desktop Trash is unavailable, the source stays in place and the app reports why. Only an explicit confirmation invokes Trash. There is no permanent delete, indexing, sync, telemetry, or filesystem plugin grant. Only Appearance preferences use local webview storage. Directory and file errors are shown in the workspace. The app uses the operating system's window controls.

## Verification

```sh
npm run build
python scripts/verify_demo.py
python scripts/verify_appearance.py
python scripts/verify_native_bridge.py
python scripts/verify_preview_demo.py
python scripts/verify_file_actions_demo.py
rustc --edition=2024 --test src-tauri/src/filesystem.rs -o /tmp/wanderer-filesystem-tests
/tmp/wanderer-filesystem-tests
cargo test --manifest-path src-tauri/Cargo.toml --locked
```

The Python browser checks need Playwright and Chromium, plus a running Vite server at `127.0.0.1:1420`. Set `PLAYWRIGHT_CHROMIUM` if Chromium lives elsewhere. `verify_appearance.py` covers themes, Islands, settings focus, OS preference overrides, narrow panes, reduced motion, and reload persistence using synthetic files. `verify_preview_demo.py` uses `WANDERER_DEMO_URL` if the Vite port differs. The bridge check uses synthetic Tauri responses; it does **not** prove a native desktop run. Full `cargo test` / `tauri dev` need the platform's Tauri system libraries. This Cloud workspace lacks GLib/GTK/WebKit development packages, so native builds run in CI.

The pull request's **Native PR check** installs those system libraries on an Ubuntu runner, compiles the Tauri binary, and runs `scripts/verify_native.py` under Xvfb with `tauri-driver`. That check creates a temporary synthetic folder under the runner's ephemeral home, opens it through the actual desktop window, inspects a synthetic file, switches Appearance, relaunches the native app to check preference persistence, captures the synthetic folder only, then removes the fixture. `verify_native_open_preview.py` additionally checks literal markup, bounded previews, selection and focus, and the exact non-ASCII OS handoff path using an isolated launcher receipt. `verify_native_file_actions.py` checks Rename, collision survival, Move, Trash confirmation, failed-Trash survival, and the system Trash receipt using fictional files. Rust tests also use the system Trash implementation to restore a synthetic file. These native checks do not use a browser bridge mock.

## Windows x64 downloads

Open [GitHub Releases](https://github.com/khayalsan/wanderer/releases) while signed in with repository access. Download the versioned `Wanderer-<version>-windows-x64-setup.exe`; compare its SHA-256 with `SHA256SUMS.txt` before running it. Releases also include the changelog. The installer is unsigned; CI verifies installation and startup, not in-app Windows interactions. Ubuntu's native CI verifies file browsing and the Linux-only file actions. There is no automatic updater.

## Versioning and releases

Use `major.minor.patch`. Before 1.0, keep major at zero, bump minor for features (reset patch to zero), and bump patch for fixes. After stable 1.0, use major for breaking changes, minor for backward-compatible features, and patch for fixes. Keep package.json, both lockfiles, Cargo.toml, and Tauri config in sync and add a dated section to CHANGELOG.md. Run `python3 scripts/release_version.py` to verify the preparation.

Merging a new changelog version into `main` runs **Windows preview and release**. You can also run it manually on the same version's `main` commit with **Publish the version on main to GitHub Releases** enabled. It tests the exact installer and publishes `v<version>` with its notes, installer, changelog and checksum. Zero-major releases are prereleases. Published versions are never overwritten. If a failed publish leaves a draft, inspect it and remove only that unpublished draft before retrying at the same commit. Leaving publish disabled creates a 14-day, commit-specific preview artifact only.
