# To be tested

- Enlarged transparent icon at tiny Windows taskbar and macOS Dock sizes.
- Lazy Home tree: keyboard expansion/opening, explicit Retry/Refresh, matching active-folder updates, hidden items, stale reads, list-selection restoration, and large folders on native Windows and Linux.
- Windows installer install, launch, and upgrade.
- Home-folder browsing, tabs, typed paths, pins after restart, sorting, and keyboard navigation.
- Session restore: duplicate tabs, missing folders, lazy loading, and relaunch.
- Large folders: scrolling, bulk selection, and focus after switching tabs, views, or window sizes.
- Themes, Islands, narrow layouts, reduced motion, tonal focus in forced colors, and screen-reader navigation.
- Open with default app and Quick Preview, including large text excerpts and focus return.
- Context menu: right-click, Shift+F10, multi-select, Escape, and focus return.
- Rename, Move, batch Move, and drag-to-Move: confirmation, collisions, and partial results.
- Trash: recoverable on Linux; unavailable on Windows.
- New Folder and Copy/Duplicate (drafts): Home scope, links, collisions, and data preservation.
- Compile and exercise Windows selected-root picker/read-only browser: cancellation, child navigation, junctions, path races, stale IDs, focus, and unchanged Home writes.
- Development-gated Open in Terminal: Windows System32 cmd /D and configured console host; folder scope/path races, launch errors and focus return. Linux remains unavailable: Ubuntu 24.04 xdg-terminal-exec 0~20230318 lacks a safe --dir contract. Require a trusted configured-terminal cwd handoff, cold/warm launches, spaced fixture, no cwd race, and asynchronous launcher reap before enabling it.
- Editor conflict-safe Save, explicit terminal PTY lifecycle, and bounded ZIP browse/extract/compress designs.
