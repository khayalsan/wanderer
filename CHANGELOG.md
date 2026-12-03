# Changelog

Before 1.0, GitHub releases are marked as prereleases.

## Unreleased — native feedback draft

- Make Copy and Duplicate easier to find, and add folder Pin/Unpin and current-folder actions to context menus.
- Refresh the active folder when external contents change and offer inline Rename at the filename.
- Show a larger file-specific drag preview and allow confirmed regular-file Move onto available sidebar folders.
- Suggest scoped child folders in the Path Bar and use tonal keyboard focus with less redundant interface copy.

## [0.4.0] - 2026-12-02

- Select multiple files in list or grid view using Shift ranges, Ctrl/Command toggles, keyboard range selection, and Select All. The Details pane shows batch actions for eligible regular files.
- Move selected files within the home folder with individual no-overwrite results. Linux also offers confirmed batch system Trash; failed files stay selected. Windows Recycle Bin remains disabled because a recovery-only guarantee is not established.
- Test batch Move through the native desktop app on Linux and the installed Windows app with synthetic files.

## [0.3.0] - 2026-12-02

- Enable regular-file Rename and Move within the home folder on Windows. Moves use an operating-system no-replace operation and reject links, junctions, and unsupported paths.
- Keep Windows Recycle Bin actions disabled. Linux Rename, Move, and recoverable Trash remain available; macOS file actions remain disabled.
- Check Windows file operations with isolated synthetic fixtures, and launch the installed Windows app against a synthetic home. Installed Windows file-action interactions are not yet covered by automation.

## [0.2.1] - 2026-12-02

- Fix the Settings gear so it stays centered and readable at toolbar size.

## [0.2.0] - 2026-12-02

- Browse folders in your home directory with a folding Places sidebar, list and grid views, search, and an inspector.
- Choose System, Light, Dark, Linen, or Lagoon. The independent Islands layout and theme are saved locally.
- Open supported files in their default app or use Quick Preview for bounded plain text.
- On Linux, rename and move regular files within your home without replacing existing files, or send them to recoverable system Trash. These actions are disabled on Windows and macOS.
- The first GitHub prerelease includes an unsigned Windows x64 installer and SHA-256 checksums. Windows CI verifies installation and startup; the native interaction suite runs on Ubuntu.
