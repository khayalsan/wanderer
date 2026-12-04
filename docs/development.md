# Wanderer development

[Back to Wanderer](../README.md) · [Changelog](../CHANGELOG.md)

## Run locally

```sh
npm ci
npm run tauri dev
```

A regular browser at the Vite dev URL runs a **clearly labeled synthetic sample workspace**. It cannot browse local files. The Tauri window uses native folder listing through `list_places` and `list_folder` Rust commands. Browser and native modes never share data.

## Build a Windows installer locally

On Windows x64, use Node.js 24, Rust’s MSVC toolchain, Visual Studio C++ Build Tools, and WebView2. Run from the repository root in PowerShell:

```powershell
npm ci
npm run tauri -- build --target x86_64-pc-windows-msvc --bundles nsis --no-sign -- --locked
```

The unsigned, versioned `*-setup.exe` is written to `src-tauri/target/x86_64-pc-windows-msvc/release/bundle/nsis/` unless you configured a different Cargo target directory. This builds locally and does not use GitHub Actions or create a GitHub release. The terminal, editor Save, ZIP writes, and supported file actions are included in a normal build without extra flags. The Windows installer supports browsing and file actions on checked local drives, with Home as the starting location.

## Controls

- Click a file once to inspect its metadata. Double-click a folder, or select it and press Enter, to open it.
- Select a file and press Space, or use **Quick Preview** in Details, to view up to 64 KB of inert plain text. Escape closes the preview and returns focus. Enter or double-click a supported file, or use **Open with default app**, to hand it to the operating system. The browser demo shows synthetic previews and never opens local files.
- On Linux, a regular file inside your home folder can be **Renamed**, **Moved** to another home folder, or **Moved to Trash** from Details. Windows offers Rename and Move, while Recycle Bin remains unavailable. F2 opens Rename; Delete opens the Linux Trash confirmation. Move uses a folder picker. A collision or failed action leaves the source file in place; the app never silently replaces a file. File actions remain unavailable on macOS.
- Use the toolbar for Back, Forward, Parent, breadcrumbs, list/grid views, scoped find, sidebar, and details. On the development branch, click **Path** or press Ctrl/Command+L (Alt+D on Windows) to type a folder path. Enter opens an existing home-scoped folder; Escape cancels and restores focus. The Places sidebar can pin the current folder and remove a pin. Pins are validated before opening and stored locally in the webview.
- Open **Settings** in the toolbar or press `⌘,` on macOS / `Ctrl+,` elsewhere. Appearance offers System, Light, Dark, Linen, and Lagoon. The separate **Islands** switch adds spacing and rounded surfaces around Places, files, and Details; it starts off. Changes apply immediately and are stored locally in the webview. Escape closes Settings and returns focus to its toolbar button.
- Ctrl/Command+T opens a tab, Ctrl/Command+W closes the active tab, Ctrl+Tab switches tabs, and Left/Right arrows move between focused tabs. Each tab keeps its own location, history, selection, and search. Arrow keys move selection; Shift extends a range, Ctrl/Command toggles an item, and Ctrl/Command+A selects all visible items. Enter opens a single selected folder; Backspace visits its parent. `⌘F` focuses find. `⌘[` and `⌘]` navigate history. `⌘↑` visits the parent. `⌘B` and `⌘I` toggle the side panes. `⌘1` and `⌘2` switch views. Control is also accepted in the web demo.
- Escape clears search or selection. The hidden-file toggle applies only to the current listing.

## Scope

Windows navigation and file actions accept checked local drives, with Home as the startup location. Mutations use a pinned volume identity and keep checked directory handles until the operation finishes; display drive letters are not used to reopen write targets. Linux navigation remains Home-scoped. Network and reparse escape paths are not supported by the Windows workspace. File preview reads at most 64 KB of UTF-8 text and renders it literally; unsupported, binary, and oversized files have clear states. OS opening requires an explicit action on a regular file with an allowed document or image extension; scripts and executables are blocked. The Rust backend calls the opener library directly, with no frontend opener grant. On Linux, regular-file Rename and Move use `renameat2(RENAME_NOREPLACE)` with directory handles. On Windows, they use `SetFileInformationByHandle(FileRenameInfo)` with replacement disabled and held non-reparse ancestor handles. Cross-volume and unsupported filesystem moves fail without a copy/delete fallback. Linux Trash requires an existing, private FreeDesktop system Trash on the same volume; it writes the restore record before an atomic rename and has no permanent-delete fallback. Windows Trash remains unavailable. If the desktop Trash is unavailable, the source stays in place and the app reports why. Only an explicit confirmation invokes Trash. There is no permanent delete, indexing, sync, telemetry, or filesystem plugin grant. Appearance preferences and development-branch Pins use local webview storage. Directory and file errors are shown in the workspace. The app uses the operating system's window controls.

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

The Python browser checks need Playwright and Chromium, plus a running Vite server at `127.0.0.1:1420`. Set `PLAYWRIGHT_CHROMIUM` if Chromium lives elsewhere. `verify_appearance.py` covers themes, Islands, settings focus, OS preference overrides, narrow panes, reduced motion, and reload persistence using synthetic files. `verify_preview_demo.py` uses `WANDERER_DEMO_URL` if the Vite port differs. The bridge check uses synthetic Tauri responses; it does **not** prove a native desktop run. Full `cargo test` / `tauri dev` need the platform's Tauri system libraries. The Ubuntu native workflow installs GLib, GTK, and WebKit development packages before building.

The manual **Ubuntu native candidate check** installs those system libraries on an Ubuntu runner, compiles the Tauri binary, and runs `scripts/verify_native.py` under Xvfb with `tauri-driver`. That check creates a temporary synthetic folder under the runner's ephemeral home, opens it through the actual desktop window, inspects a synthetic file, switches Appearance, relaunches the native app to check preference persistence, captures the synthetic folder only, then removes the fixture. `verify_native_open_preview.py` additionally checks literal markup, bounded previews, selection and focus, and the exact non-ASCII OS handoff path using an isolated launcher receipt. `verify_native_file_actions.py` checks Rename, collision survival, Move, Trash confirmation, failed-Trash survival, and the system Trash receipt using fictional files. `verify_native_batch.py` checks partial batch Move results, no-overwrite, payload preservation, and failed-item selection. Rust tests also use the system Trash implementation to restore a synthetic file. These native checks do not use a browser bridge mock. The manual Windows job runs the exact Rust file-action module against synthetic fixtures before compiling Tauri. It installs and launches the app against a synthetic home, checks the product window, and attempts to exercise Browse, Rename, and Move through the installed WebView2. If the runner exposes no local WebView2 debugging target, Windows UI Automation drives the installed Rename, Move, and batch Move flows against the same isolated fixture. Its current-main candidate path also includes Path Bar, Pins, and sorting UIA checks, which have not yet run. Run these checks deliberately at an exact candidate commit; ordinary PR activity does not start them. [The native release candidate checklist](native-release-candidate.md) lists coverage and remaining windowing/drag gates. Windows Trash remains disabled; see [the safety decision](windows-recycle-bin-safety.md).

## Windows x64 downloads

Open [GitHub Releases](https://github.com/khayalsan/wanderer/releases). Download the versioned `Wanderer-<version>-windows-x64-setup.exe`; compare its SHA-256 with `SHA256SUMS.txt` before running it. Releases also include the changelog. The installer is unsigned; CI verifies installation and startup, and attempts installed Windows UI interactions when available. Ubuntu's native CI verifies file browsing and Linux file actions. There is no automatic updater.

## Versioning and releases

Use `major.minor.patch`. Before 1.0, keep major at zero, bump minor for features (reset patch to zero), and bump patch for fixes. After stable 1.0, use major for breaking changes, minor for backward-compatible features, and patch for fixes. Keep package.json, both lockfiles, Cargo.toml, and Tauri config in sync and add a dated section to CHANGELOG.md. Run `python3 scripts/release_version.py` to verify the preparation.

Merging a new changelog version into `main` does not start a hosted job. Dispatch **Windows preview and release** deliberately at the exact `main` commit with **Publish the verified version on main to GitHub Releases** enabled. It tests the exact installer and publishes `v<version>` with its notes, installer, changelog and checksum. A successful exact-commit preview artifact can be reused without rebuilding; see [the CI budget plan](ci-budget-plan.md) for its provenance checks. Zero-major releases are prereleases. Published versions are never overwritten. If a failed publish leaves a draft, inspect it and remove only that unpublished draft before retrying at the same commit. Leaving publish disabled creates a 14-day, commit-specific preview artifact only.

## Path model in development

The read-only `resolve_folder_path` command returns a canonical folder target, a human-readable path, and native ancestor labels. It resolves relative input against a scoped base folder and rejects paths outside the home directory. The development-branch Path Bar uses those labels and targets; it validates and reads a folder before committing navigation. Saved Pins retain canonical paths and are checked again on load and click. A missing pin remains visible as unavailable, without changing the current folder. `scripts/verify_native_path_ui.py` checks pin persistence after a real Tauri relaunch with an ephemeral fictional folder. The UI is not yet available in the published v0.4.0 build.
