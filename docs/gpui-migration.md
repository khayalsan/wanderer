# Wanderer 2.0: GPUI migration

Develop the port on `gpui`. Keep `main`, `dev` and published 1.x artifacts independent. This branch combines the Windows file-protection fixes and current reference UI from `main` with the Linux AppImage desktop-entry export from `dev`. Keep running the Tauri build as the behavior and design reference until the native app meets the acceptance checks below.

## Try the first slice

Use stable Rust 1.100 or newer (the Linux baseline was verified with 1.100.1). Update it with `rustup update stable`. If your default toolchain is older, use `cargo +stable` in the commands below without changing that default.

From the repository root:

```sh
cargo test --locked --manifest-path gpui/Cargo.toml --lib
cargo run --locked --manifest-path gpui/Cargo.toml --features ui
```

The native entry point uses GPUI 0.3.0 and its default platform backends. Linux needs the GPUI build dependencies for Wayland/X11 and a Vulkan-capable desktop session. Windows uses MSVC and the Windows SDK; run from x64 Native Tools CMD or Developer PowerShell. The non-UI tests do not need a GPU or either desktop backend.

The preview is intentionally read-only: tabs, independently navigable split panes, history, breadcrumbs, virtualized list and grid views, basic Details, and selected shortcuts. Use Split or Ctrl+Shift+F6 to toggle the second pane, and F6 to switch keyboard focus between panes. Drag the split divider, or focus it with Ctrl+F6 and use the arrows, Home, or End. Escape cancels a drag. The split can stack and retains separate side-by-side and stacked sizes for the session. Each tab has its own layout, Name, Modified, Size, or Kind sorting, and type filter. Use Ctrl+1 for List, Ctrl+2 for Grid, and the arrow keys to move selection. Ctrl+F filters names in the current folder of the active pane. Enter returns focus to the files without clearing the filter; Escape in the field clears and closes it. Ctrl+scroll zooms just the pane under the pointer, from 75% to 150%. Zoom is kept per pane for the current session. It uses Obsidian surface and selection colors from `src/ThemePresets.css` and the same checked path readers used by Wanderer 1.x. It does not ship file mutation, integration actions, an updater, or full visual/motion parity.

## Migration order

| Slice | Reference and acceptance |
| --- | --- |
| Workspace and browsing | Port tab navigation and restoration, per-tab state, sorting/filtering, list/grid/zoom, Tree/Places/Pins, split panes, named workspaces, Joined/Islands and drag/resize. A late tab/directory response must not replace a newer selection or resurrect a closed tab. Match the 1.5 screenshots and document intentional platform differences. |
| Input, motion and appearance | Match `WorkspaceVisual.css`, theme tokens, logo variants, window chrome, menus, shortcut editing and keyboard focus restoration. Compare tab/sidebar neighbor motion, drop settling, popup direction, Quick Preview origin, and reduced motion. Test dense lists, narrow layouts, and mixed DPI. |
| File operations and recovery | Extract transport-free services with checked paths, scoped action tickets, no-follow/no-overwrite behavior, staged writes, deliberate conflict choices, cancellation, recovery, and identity-bound Undo. Preserve Windows stream/EFS protection checks; do not implement a second permissive path. Port batch rename, file activity, history, comparison, tags, folder sizes, archives and AppImage desktop-entry export. |
| Native integration | Verify Windows Explorer and Linux Wayland/X11 drag and file clipboard separately. Reuse OLE/checked Windows paths where appropriate. Replace Linux GTK/WebView-dependent clipboard, drag-out and chooser transports explicitly. Preserve `Open With`, terminal working-directory follow, scrollback and session teardown; keep PTY/ConPTY separate from emulation. |
| Search, editing and Quick Preview | Port file lists, indexed/scoped search and filters; keep scan bounds and stale-response protection. Replace PDF.js, browser media code and Canvas editing with native equivalents, retaining text/image/ZIP preview, cancellation and safe editing/export. Test representative and unsupported inputs. |
| User data and releases | Port validated, versioned app data independently of GPUI view state; preserve settings/tabs/pins/tags/history/workspaces through explicit 1.x migration. Never replay historical file paths as writes. Verify separate Windows and Linux packages, retained update trust, and a signed 1.5-to-2.0 install and restart on both platforms before release. Do not substitute a same-version manifest check for an upgrade test. |

## Dock acceptance

- Folder split resizing keeps independent horizontal and vertical ratios. A narrow workspace may temporarily stack a horizontal split without changing its stored orientation or ratio. Exercise pointer and keyboard resizing, Home/End, Escape cancellation, and resize → narrow → widen while each pane holds a different folder, selection, and filter.
- Dock placement must support workspace edges and nesting beside or above an existing dock. Terminal participates as a dock. The dragged dock lifts from its old slot and shrinks under the pointer; hovering a valid target previews the actual resized split, not just a label or marker.
- Compute the candidate from the layout with the source removed and retain its measured size as input. Render and commit the same candidate tree. Cancel or drop outside a valid target to restore the original arrangement. Compare preview and committed bounds, and ensure that moving a dock does not recreate its view or restart its terminal session.
- Joined and Islands change visual treatment and spacing, not available placements or resize behavior. Check normal and reduced motion separately.

## Engineering boundaries

- Keep navigation, file capabilities, and session ownership independent of UI otherwise. App handles/events are an adapter, not the authority to access a path.
- Until a file operation is backed by its checked service and acceptance cases, don't add a shortcut or menu item that appears to perform it.
- Run I/O outside render. Track request revisions per pane or tab. Keep committed titles, paths, rows and focus stable through short reads and surface actual errors.
- The existing `TODO.md`, `scripts/` fixtures, screenshot artifacts and native checks stay the baseline. Verify each completed slice on its actual entry point, and distinguish model tests, build checks, and native runtime checks.

## Current checkpoint

- The standalone GPUI crate runs without Tauri or Node. The existing Tauri entry point remains a separate reference. For a read-only smoke test, pass a disposable absolute folder to the native binary: `cargo run --locked --manifest-path gpui/Cargo.toml --features ui -- "/path/to/test folder"`.
- The model tests cover stale reads, tab closure, independent background tabs, failed navigation history, and checked Linux link handling. Windows cross-target checking of the read-only core is not a native Windows window test.
- List and grid share a virtualized view of the checked snapshot. Linux/X11 smoke covered changing one pane's layout and type filter, arrow selection, returning to list view, and opening a child on the other side without changing the first pane. Core tests cover natural numeric sorting, unknown sizes, per-tab state, and path-based selection across filtering. The Windows core also cross-checks; native Windows GUI remains unverified.
- Linux/X11 zoom smoke: Ctrl+scroll on a far-down right-grid tile moved from three columns to two. Its filename stayed within 3 pixels vertically, and the left pane (including its focus border and selection) was pixel-identical. Trackpad and native Windows behavior remain unverified.
- Linux/X11 Find in folder smoke: typed separate filters in split panes, switched tabs and restored the previous query, replaced the query with Ctrl+A, cleared it with Escape, and copied/pasted an accented query between panes. This uses GPUI’s native text input; IME composition, Wayland, and Windows GUI still need desktop verification.
- Linux/X11 sort smoke: in a filtered split pane, selected Modified and Kind with the keyboard and checked both directions. The selected file stayed in Details while its row changed position; the other pane stayed unchanged. Modified uses timestamps from the existing checked folder snapshot, without new file reads. Locale collation and native Windows GUI remain unverified.
- Linux/X11 split resize smoke: dragged the divider, nudged it with the keyboard, and canceled a second drag with Escape. Narrowing the window stacked the panes; widening restored the previous horizontal division and preserved folders, filters, and selections. Native Windows GUI and Wayland still need verification.
- Linux/X11 outer dock smoke: dragged both Places and Details, nudged Places with the keyboard, and canceled a Details drag with Escape. The opposite dock was pixel-identical during intermediate frames. A filtered list and a filtered grid kept different folders and selections through a narrow/wide cycle. Dock fitting uses one width budget; widening through the old breakpoints no longer stacks the split. Narrow windows temporarily clamp or hide docks; widening restores their session widths. Ctrl+F6 cycles the visible grips; arrows nudge, Home/End set the range, and Escape cancels a drag. Windows GUI and Wayland remain unverified.
- Linux/X11 sidebar restart smoke: pinned two checked folders, reordered Places and Pins independently, and relaunched the app with one folder missing. The missing Place dropped out; its Pin stayed in order, failed without changing folders, and worked again when the folder returned. Removing the Pin persisted after another restart. Sidebar data lives in a separate versioned GPUI config, not the 1.x WebView profile. Pins are resolved only when opened, so a late navigation result cannot add or restore a Pin. Core tests cover literal backslashes, malformed/future settings, and conflicting saves. The Windows core cross-check passed; native Windows and Wayland are unverified.
- Next: workspace restoration, then drag placement and sidebar motion. Sidebar ordering currently uses arrow buttons; importing the 1.x profile and Windows Drives/Network sections are separate work. Keep the current file layout and per-pane snapshot authoritative; don't wire up a transfer UI until checked transfers are available.
- First native smoke: the locked Linux/X11 build rendered a disposable directory using Xvfb and Mesa llvmpipe. Down/Enter opened a child folder, Alt+Left restored the parent, and Ctrl+T/Ctrl+W opened and closed a Home tab. Physical-GPU, Wayland, and Windows GUI smoke tests remain outstanding.
- Pane reads carry a lifetime ID as well as their local tab and request revision. The test suite closes and reopens the right pane before releasing a stale response and checks both resulting pane locations.
- At root cutover, first extract checked path and file services into shared crates. The preview deliberately imports some reference modules from `src-tauri/src`; do not remove that tree or move the default entry point until those imports are gone and parity checks pass. Plain `cargo run --locked` should then start GPUI at the repository root.
- Split smoke passed in the native Linux/X11 build with synthetic folders: open split, switch panes, open a child on the right while left remains unchanged, go back on the right, switch focus, close, and reopen. Split resizing is covered separately above. File transfer and dock animation are not implemented yet.
