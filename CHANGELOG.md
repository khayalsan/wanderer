# Changelog

Before 1.0, GitHub releases are marked as prereleases.

## [1.0.0] - 2026-12-04

The source is versioned 1.0.0. The Windows installer is not published; native acceptance is tracked in [TODO.md](TODO.md).

### In the installer build

- Open independent tabs, restore the previous session, and navigate with typed paths, suggestions, Pins, sorting, and keyboard shortcuts.
- Browse large folders in windowed list and grid views. Foreground refresh preserves selection and scroll, and pane transitions respect reduced motion.
- On Windows, browse checked local drives outside Home through the path bar or folder picker. Open the independent Tree panel without replacing Places and Pins.
- Use file and folder context menus, inline Rename, and drag-to-Move with confirmation. Windows installer Rename and Move remain inside Home; existing files are never replaced.
- Preview a bounded excerpt of large text files, edit plain text as an in-session draft, and browse supported ZIP contents without extracting.
- Use the larger transparent icon and quieter interface. Windows Recycle Bin remains unavailable.

### In development builds only

- New Folder, Copy and Duplicate, with no-overwrite checks.
- Text Save As on Windows and Linux, and original-file Save on Windows when the checked revision is unchanged. Kept drafts cannot overwrite a changed original and remain copyable when the source cannot open.
- Compress and extract individual ZIP members on Windows and Linux. Windows also offers Extract All into a new folder. No existing file is replaced.
- A bottom Bash dock on Linux and a PowerShell dock on Windows, with hide, clear, and end controls. On Windows, Settings links to Microsoft’s WSL setup and folders can open in the system terminal.
- Windows folder and multi-folder drag-to-Move with confirmation and per-item results. The normal installed build does not enable broad Windows writes.
- Windows Rename, Move, and ZIP publication distinguish sharing conflicts from permission errors and avoid the app’s own destination-handle conflict.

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
