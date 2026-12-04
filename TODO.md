# To be tested

- Linux terminal dock: explicit open, Ctrl+backtick, Ctrl+T coexistence, resize, typed input, bounded output, rapid reopen, cleanup, focus return, themes and Islands. Verify shell profile suppression and SIGHUP/direct-child reap with background jobs; full job-tree cleanup is not claimed.
- Windows embedded Bash remains unavailable: locate an installed Git for Windows Bash from a trusted system location, attach it to ConPTY with fixed no-profile arguments and scoped Home cwd, drain both pipes without close deadlock, and contain/reap descendants on close and rapid reopen before enabling the dock.

- Windows installer install, launch, and upgrade.
- Home-folder browsing, tabs, typed paths, pins after restart, sorting, and keyboard navigation.
- Large folders: scrolling, bulk selection, and focus after switching tabs, views, or window sizes.
- Themes, Islands, narrow layouts, reduced motion, and screen-reader navigation.
- Open with default app and Quick Preview, including large text excerpts and focus return.
- Context menu: right-click, Shift+F10, multi-select, Escape, and focus return.
- Rename, Move, batch Move, and drag-to-Move: confirmation, collisions, and partial results.
- Trash: recoverable on Linux; unavailable on Windows.
- New Folder and Copy/Duplicate (drafts): Home scope, links, collisions, and data preservation.
