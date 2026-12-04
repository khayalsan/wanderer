# Changelog

Before 1.0, GitHub releases are marked as prereleases.

## Unreleased — ZIP browsing draft

- Open Home-scoped ZIP files in a bounded in-app directory browser. On Linux, explicitly selected regular files can be compressed into a new, non-overwriting ZIP where private staging is supported. Linux Extract As writes one checked regular member to a new file in Home, with private staging, exact length and CRC validation, and no replacement. Whole-archive extraction and Windows/macOS ZIP writing remain unavailable; this draft has not been built or run.
- Stage Windows Create ZIP for 1–32 regular files with bounded reads, held Home-scoped source handles, the shared ZIP encoder, and a no-replace staged publisher. It requires the native `windows-zip-create-dev` feature and is unavailable in normal builds. Windows extraction remains unavailable and this draft has not been built or run.
- Stage Windows single-member Extract As behind a separate `windows-zip-extract-dev` native feature. It reuses the strict whole-archive header preflight and bounded length/CRC decoder, holds a scoped archive handle, and publishes one new file without replacement. Normal builds keep it unavailable; whole-archive extraction remains disabled.
- Bind Windows Extract As to the opened listing with a bounded archive digest and file identity, rejecting a changed archive before staging or publication; archives above the revision limit remain browse-only.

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
