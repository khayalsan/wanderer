# To be tested

- Enlarged transparent icon at tiny Windows taskbar and macOS Dock sizes.
- Independent Tree island: open/close while Places and files stay visible, compact layouts, both Islands settings, and keyboard focus return.
- Lazy Home tree: keyboard expansion/opening, explicit Retry/Refresh, matching active-folder updates, hidden items, stale reads, list-selection restoration, and large folders on native Windows and Linux.
- Windows installer install, launch, and upgrade.
- Home-folder browsing, tabs, typed paths, pins after restart, sorting, and keyboard navigation.
- Windows Path Bar outside Home: open the native picker, cancel or choose a folder, then verify focus returns and access stays read-only.
- Typed-path suggestions: Windows separators and drive-relative input, Linux literal backslashes, Up/Down/Enter/Escape, stale results, and screen readers.
- Session restore: duplicate tabs, missing folders, lazy loading, and relaunch.
- Foreground folder refresh: external add/remove, stable selection and scroll, and deferred updates while menus, drags, dialogs, or typed paths are open.
- Large folders: scrolling, bulk selection, and focus after switching tabs, views, or window sizes.
- Themes, Islands, narrow layouts, reduced motion, tonal focus in forced colors, and screen-reader navigation.
- Concise copy in sample, Home tree, preview, Settings, and narrow layouts; retain clear action scope and accessible labels.
- Open with default app and Quick Preview, including large text excerpts and focus return.
- Read-only ZIP browse: supported/unsupported encodings and records, malformed and oversized archives, Windows Home/reparse checks, keyboard focus, and no extraction in release builds.
- In-session text draft: supported/unsupported and oversized files, Unicode limit, keep/discard, Escape, tab/focus return, and no disk write in release builds.
- Dev text Save As: exact bytes, source and parent link/junction races, existing-name no overwrite, partial-write disclosure, 64 KB limit, and draft-cache behavior.
- Context menu: right-click, Shift+F10, multi-select, Escape, and focus return.
- Folder and empty-space menus: Pin/Unpin, Refresh, no stale activation, actionless selections, hidden Tree, and narrow menu placement.
- Rename, Move, batch Move, and drag-to-Move: confirmation, collisions, and partial results.
- Inline Rename: Enter/Escape, blur, offscreen scroll, list/grid, error placement, focus return, and screen-reader semantics.
- Confirm single-file names/icons and multi-file counts in the drag preview across themes and narrow windows.
- Trash: recoverable on Linux; unavailable on Windows.
- Dev New Folder and Copy/Duplicate: Home scope, links/junctions, collisions, concurrent targets, partial copies, and exact data preservation.
- Windows drag single folder: list/grid, Places/Pins, cancel, existing-name refusal, descendant/cross-volume rejection, locked children and intact contents.
- Sidebar drag-to-Move onto available Places/Pins: hit testing, stale targets, confirmation and cancel.
- Compile and exercise Windows selected-root picker/read-only browser: cancellation, child navigation, junctions, path races, stale IDs, focus, and unchanged Home writes.
- Windows feedback: investigate the blank embedded Git Bash prompt; check empty-space Open in Terminal, Compress to ZIP in the file menu, and explicit non-conflicting batch Move.
- Windows selected-root release: rename a disposable folder after Close, Escape, and backdrop; stale release ID and immediate new selection while a listing finishes.
- Linux dev terminal: explicit start, trusted Bash/cwd, resize, themed dock, shortcuts, rapid close/reopen, process group/job cleanup and screen readers.
- Windows Git Bash dev dock: compile against pinned Win32 APIs, Windows 10 1809+ ConPTY, fixed Program Files install and sanitized environment, no-profile startup and visible prompt, Home cwd with spaces/non-ASCII, suspended Job assignment and nested-job failure, input cancellation, final output before close, pre-24H2 drain, rapid reopen/window teardown, descendant containment and screen readers.
- Windows PowerShell: user confirmed the selected shell works. Retest the shorter prompt, fallback with Git absent, Home cwd with spaces/non-ASCII, no profile, clean close/reopen, and no fallback after PTY startup failure.
- Windows dev folder terminal: exact synthetic cwd, junction/alias/network rejection, rename and reparse races through process creation, locked-folder failure, focus and launch errors; Linux external terminal remains unavailable.
- ZIP dev writes: native compile, exact bytes/CRC, malformed/oversized archives, links/junctions, concurrent collisions, staging cleanup, Linux stale listing, Windows stale revision, Explorer visibility and installed UI. Windows Extract All: nested classic ZIP, new folder/no-overwrite, filename limits, late CRC failure before writes, stale revision and partial output disclosure.
- Windows editor original Save: outside-edit and replaced-file refusal, verified recovery copy, failed-write rollback/readback, locked and linked files, CRLF/BOM preservation. Linux original Save remains unavailable.

- Windows local-drive workspace: typed non-Home folder, drive roots, Home/~, permission and junction rejection, picker-to-tab handoff, Back/Forward, pins and reopening.

- Windows local-drive actions beyond Home: preview/open, new folder, rename, Copy/Duplicate/Move, Save As, terminal and ZIP; verify collision, alias and cross-drive rejection. Check the Tree when switching drives.

- Windows ZIP menu Extract All opens the destination form directly without writing; check Cancel, focus return, malformed and oversized archives.
- Before promoting broad Windows writes: carry the checked volume GUID or held directory through each native operation. Verify simulated drive-letter reassignment fails closed without writing to a different volume.
- Windows dev user pass: Open in Terminal, Extract All, and editor Save As passed. Keep shell input/prompt, folder Move, and original-file Save as separate follow-up checks.
- Windows multi-folder drag: same-type selection, Places/Pins, cancel, a partial collision, no overwrite, and actionable native error.
