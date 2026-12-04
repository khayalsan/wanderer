# Changelog

Before 1.0, GitHub releases are marked as prereleases.

## 1.0.0 (Unreleased)

This is the planned 1.0 scope, not a published release. The changes below are on main after 0.4.0; separate draft features are excluded until integrated and verified.

- Keep independent tabs with per-tab navigation and restore the selected file's focus when switching views or window sizes.
- Navigate with an editable Path Bar, pinned folders, sorting, and keyboard shortcuts.
- Suggest Home-scoped child folders as a path is typed, with keyboard selection before navigation.
- Render large folders with windowed list and grid views; retain keyboard range selection and offscreen focus.
- Show a bounded excerpt of large text files in Quick Preview.
- Browse bounded ZIP directory metadata inside Home on Linux and Windows, without unpacking member data.
- Edit bounded plain text as a temporary in-session draft, with an explicit keep or discard choice and no file saving.
- Improve focus, announcements, pane behavior, and reduced-motion handling; use a tonal keyboard focus cue in ordinary themes.
- Tighten workspace, Settings, preview, and action copy while retaining clear sample labeling, errors, confirmations, and keyboard labels.
- Refresh the active native folder while the app is in the foreground, retaining selection and scroll when contents change.
- Drag selected regular files onto a visible folder to review a Move; the existing confirmation and no-overwrite rules still apply.
- Show the dragged file's type and name, or the selected file count, during an in-app Move gesture.
- Open the in-app context menu by right-click or keyboard for existing available actions.
- Use the context menu to pin or unpin a folder, or refresh the current folder from empty canvas space.
- Rename a regular file directly at its filename, using the existing scoped, no-overwrite native action.
- Restore committed folder tabs from locally saved, Home-validated paths; native relaunch behavior remains to be verified.
- Enlarge the existing Wanderer folder mark on transparent app icons, removing its outer rectangular plate.
- Navigate an optional read-only Home tree with lazy expansion, explicit branch refresh, and keyboard controls; native interaction remains to be verified.
- Browse a picker-selected local Windows folder in a separate read-only view; existing writes remain Home-scoped, and native authorization checks are pending.

### Dev candidate only — unverified

These capabilities are on by default for debug development runs of `dev`. Native commands reject them in release builds. This defaults-only branch change is not for promotion to main.

- Stage Home-scoped New Folder and regular-file Copy/Duplicate; retain no-overwrite behavior and explicit partial-copy reporting.
- Let an internal Move gesture target available Places and Pinned folders after checking the destination, still requiring Move confirmation.
- Stage exclusive new .txt Save As from an in-session text draft on Linux and Windows; original files are not replaced.
- Stage an explicit Linux Bash PTY in a collapsible bottom dock with a toolbar control and Ctrl+backtick.
- Stage bounded regular-file Create ZIP and single-member Extract As for Home on Linux and Windows. Windows extraction compares a held archive revision with the shown listing; whole-archive extraction stays unavailable.
- Stage a Windows folder “Open in Terminal” action with fixed System32 Command Prompt and a held, checked Home working directory. Linux external launch remains unavailable.

### Developer candidate — native verification pending

- In `dev`, open the system terminal from the current folder’s blank-space menu, compress selected files from their context menu only, and explicitly move only non-conflicting files in a batch.
- Move the Home tree to its own left sidebar tab, alongside Places and Pins, with a close control and lightweight outline icons.
- Drag a single regular folder to a checked destination on Windows `dev`, with confirmation and no replacement.
- In Windows `dev`, Extract All opens bounded ZIPs into a new folder without replacing existing files. Single-file Extract As can choose a destination and defaults beside the archive.
- Use Home as the starting folder on Windows, with typed local paths and picked folders opening in the normal workspace.
- Apply supported Windows file, editor, terminal and ZIP actions in local folders beyond Home; Tree follows the active drive. No-overwrite checks remain in place and two-location operations stay on one drive.
- Open Extract All directly from a ZIP file’s context menu on Windows `dev`.
- Show Tree as an independent closable panel to the left of the main workspace without replacing Places and Pins. On Windows, navigating within one drive preserves expanded branches and Tree focus.
- Drag multiple folders together on Windows `dev`, with confirmation and per-folder no-replace results.
- Save to the original plain-text file in Windows `dev` if its checked revision still matches, with a recovery copy before writing. Save As still creates a new file. A kept draft cannot overwrite a changed original after reopening. If the source can no longer be opened for editing, the draft remains available to copy.
- On Windows, the dock uses PowerShell with the standard Git launcher available where installed. Settings links to Microsoft’s WSL Bash setup; the dock no longer switches shells.
- Keep the terminal header and ready state quiet without hiding errors or changing the shell prompt.
- Hide and restore the terminal without stopping the shell, clear the display independently, or end the session and discard its scrollback.
- Animate Tree and the terminal dock opening and closing, respecting reduced motion.
- Show the Windows error when a file rename, move, or single-file ZIP output cannot be completed, and distinguish access denial from an open handle.
- Let Windows open the checked destination for a no-overwrite rename or ZIP publication without conflicting with Wanderer’s own directory handle.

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
