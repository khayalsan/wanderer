# Changelog

Before 1.0, GitHub releases are marked as prereleases.

## [Unreleased]

## [1.5.0]
- Windows refuses copies and ZIP extraction when it cannot preserve Windows file protections, rather than silently dropping them.
- Updated the bundled JSON dependency to address published security advisories.
- Folder tabs start wider and compress as the row fills. Dragged tabs, Places, and pins follow the pointer while neighboring items slide aside, then settle into their new spot when released. Neighboring items also slide into place when you close a tab or remove a sidebar item.
- Use Ctrl+scroll to change file size in list, grid, or the other folder pane without zooming the rest of the app.
- Right-click folders in Places and Pins for Wanderer’s folder actions.

- Windows has a themed title bar that shares a row with folder tabs. The navigation toolbar sits directly below it.
- Choose from 12 folder-and-W logo colors without changing your theme. On Windows, the existing Wanderer desktop shortcut can match your choice.
- Choose Emerald, Amber, Violet, or Rose accents on Obsidian’s near-black surfaces. Settings has a tighter theme grid and a compact Windows terminal shell picker.

- Windows terminals can find tools on Windows PATH by default. Settings lets you choose PowerShell or Command Prompt for new sessions.
- Open Settings → Shortcuts to review commands, reassign them, or restore the defaults.
- Open With uses the Windows app chooser for supported documents on the system drive.
- Copy selected text with Ctrl+C or Ctrl+Shift+C in the terminal. Ctrl+C still interrupts when nothing is selected. The last line has more room below it.
- Read local PDFs page by page in Quick Preview on Windows and Linux. Larger or password-protected documents can still open in the default app.
- Play, pause, and seek in supported local audio and video files in Quick Preview without bundling codecs.
- Save a subfolder search and reload its filters without starting a new scan.
- Search inside local text files when you choose Contents. Name search stays the default, and Wanderer tells you when a content scan is incomplete.
- See recognized local drives in Places, with read-only and removable drive labels where available. Open Safe removal help for the operating system’s eject steps.
- See already-mounted network shares in Places without probing or connecting to them. Windows mapped drives are listed for reference.
- Review Undo directly from an eligible same-session File activity entry. It never replays a saved history path.

- Check for signed updates automatically. Use **Update and restart** in Settings to install updates inside Wanderer on Windows and Linux AppImage builds.
- Choose Obsidian, Dracula, Tokyo Night, or Gruvbox Dark. The theme picker highlights only the active theme.
- Quick Preview grows from the selected file’s icon or thumbnail and respects reduced-motion preferences.
- Keyboard focus uses a quiet surface change or text cue instead of a bright ring. Selection highlights are unchanged.
- Review recent file activity across restarts.
- Preview batch renames before applying them, with per-file outcomes and Undo for eligible batches.
- Review Retry from File activity when a batch rename was blocked by an existing filename before making changes.
- Calculate and sort by recursive folder size in either pane. Automatic calculation is optional.
- Compare the two folders in Split view without copying or deleting anything. The comparison uses file size and modified time, not contents.
- Use the same type, extension, modified-date, and size filters in subfolder and indexed search. Enter multiple extensions and set a maximum file size. The Type selection slides, and the date picker follows your theme.
- Dropdowns use Wanderer’s styling and slide open. A thin line marks the selected option while the highlight follows what you hover or reach with the keyboard.
- Save named workspaces and reopen their folders without replacing your current tabs. Restore the saved dock layout if you choose.

## [1.4.0]

- Open subfolders from the breadcrumb arrows without opening the parent first.
- Zoom around the cursor in image Quick Preview using the mouse wheel, and drag to pan.
- Let the open or reopened terminal follow the current folder at an idle prompt while keeping the shell and scrollback.
- Browse a themed Sort menu and a reorganized Settings popup with clearer theme choices.
- Keep tabs and the file pane steady on fast folder loads, and show the Windows error code when a folder cannot be opened.

- Crop, rotate, and mirror PNG and JPEG previews. Use eight crop handles, exact pixel fields, or aspect ratio presets, then save an edited PNG copy without changing the original.

- Filter a folder view by file extension, folders, or any combination of both.

- Use compact icons for Settings, tagging, copying, and deleting from Details. Calculate a folder’s total file size on demand, including nested folders.
- Give Wanderer a more layered workspace, with clearer active tabs and selections, refined panels and dialogs, and motion that respects system preferences.
- Dismiss a popup by clicking the backdrop. Clicks near the popup edge do not close it, and unsaved edits still ask before closing.
- Browse two folders in separate docks. Resize them or dock the second folder beside another pane. It opens and closes with a short transition that respects reduced motion.
- Drag files and folders between split panes or from Tree into a folder pane. Drop to review a move, or hold Ctrl to copy. Choose Skip or Keep both for conflicting names.

## [1.3.0]

Source milestone on `dev`. No installers have been published for this version.

- Browse neighboring images and text files from Quick Preview with the arrow keys or header controls, without closing the preview.

- Open more documents and media with the system default app, or use Open With to choose an app for one file without changing its default.

- Copy files and folders to and from the desktop clipboard on Windows and Linux. Cut and paste within Wanderer moves files and folders on the same drive after review, without overwriting. Use Move for transfers between drives; clipboard exchange with other apps remains copy-only.

- See the current item during clipboard and drop transfers. Cross-drive Move distinguishes copying from verification.

- Choose Skip or Keep both in the Paste and desktop-drop review. Keep both adds a numbered name without replacing the existing item.

- Search file and folder names in the current folder and its subfolders without a system index.

- Undo a verified move of one file to another folder on the same drive on Windows or Linux. Undo does not replace a file at the original location.

- Organize and Merge show both reviewed locations when a move or undo cannot be verified, and distinguish untouched items from failed moves.

## [1.2.0]

Source milestone. No installers have been published for this version.

- Move files and folders between supported drives on Windows and Linux, including mixed selections and files over 1 GiB. Review progress, cancel before publication, and keep the original in recovery on the source drive. Verified moves carry tags.
- Drag files and folders to a desktop file manager to copy them. Moving items within Wanderer is unchanged.
- Browse drives and folders outside Home on Linux, and use supported file actions, text editing, and ZIP operations there.
- On Linux, use image thumbnails and previews, indexed search, desktop drops, Organize, Merge, and Undo. Trash outside Home is available on the Home Trash filesystem.
- Search results show PNG and JPEG thumbnails. New terminal sessions open in the current folder, and the folder menu can open Explorer or the Linux file manager.
- Restore clickable Windows drive breadcrumbs, open local executables through Windows, and choose Catppuccin, Nord, or Ember themes.

## [1.1.0] - 2026-12-07

- Merge removes checked source folders emptied by successful moves. Undo recreates them at their original paths without replacing a folder that has appeared there.

- Delete files, folders, or a mixed selection from the context menu, Details, or the Delete key. Items move to the Windows Recycle Bin or Linux Trash, with no permanent-delete fallback.

- File-action dialogs use shorter path labels, clearer destinations, and grouped batch review and results. Details hides Edit text for known binary formats.

- Use Find in folder next to the file toolbar controls. On Windows, Search this PC searches indexed file and folder names across local locations.

- On Windows, PNG and JPEG thumbnails appear in the list and grid, and Details loads a sharper preview of the selected photo. Turn them off in Settings to show file-type icons instead.

- Create a Custom theme with editable workspace, panel, text, and accent colors. Preview changes live and keep them when switching back to a built-in theme.

- On Windows, move one regular file at a time between supported local drives. Wanderer verifies the copy and keeps the original in a recovery folder on the source drive.

- On Windows, Find can reconnect an unavailable tag after an Explorer move or rename on the same volume, when the filesystem supports opening the saved file ID.

- On Windows, open small PNG and JPEG images in Quick Preview without launching another app.

- On Windows, organize files by extension or merge files and nested folders from selected folders. Review conflicts before moving, and undo eligible moves from the latest batch during the same session.

- On Windows, apply tags to files, folders, or mixed selections from the context menu or Details. Details shows applied tags as badges. Pick a tag to browse its items with thumbnails and Details, then use the right arrow or the item’s context menu to jump to its location. Tags follow items and tagged descendants of folders moved or renamed in Wanderer when their identities still match.

- Resize and rearrange Places, Tree, Details, and Terminal in either appearance mode. Islands adds space between the panes without changing their layout. Drag a pane out to preview its real split and size before dropping.

- Drag from empty space in the file list or grid to select items; the selection follows the active Types filter.

- Choose file types for Select All and Shift-range selection without hiding files.

- Check for stable updates from Settings and open the official GitHub release to install manually.

- Keep folder tabs steady during refresh, simplify the drive-root header, and remove the redundant folder-picker shortcut.
- Show distinct video and audio file icons in the list, grid, Details, and drag preview.

## [1.0.0] - 2026-12-04

[Windows x64 installer](https://github.com/khayalsan/wanderer/releases/tag/v1.0.0) · [Verification checklist](TODO.md)

### In the installer build

- Open independent tabs, restore the previous session, and navigate with typed paths, suggestions, Pins, sorting, and keyboard shortcuts.
- Browse large folders in windowed list and grid views. Foreground refresh preserves selection and scroll, and pane transitions respect reduced motion.
- On Windows, browse checked local drives through the path bar or folder picker and use supported file actions outside Home. Home remains the starting folder. Open the independent Tree without replacing Places and Pins.
- Use file and folder context menus, inline Rename, and drag-to-Move with confirmation. File moves never replace existing files.
- Preview a bounded excerpt of large text files, edit plain text as an in-session draft, and browse supported ZIP contents without extracting.
- Use the larger transparent icon and quieter interface. Windows Recycle Bin remains unavailable.
- Use the bottom Bash dock on Linux or PowerShell dock on Windows, with hide, clear, and end controls. Windows also offers Open in Terminal for checked folders and links to Microsoft’s WSL setup.

- New Folder, Copy and Duplicate, with no-overwrite checks.
- Text Save As on Windows and Linux, and original-file Save on Windows when the checked revision is unchanged. Kept drafts cannot overwrite a changed original and remain copyable when the source cannot open.
- Compress and extract individual ZIP members on Windows and Linux. Windows also offers Extract All into a new folder. No existing file is replaced.
- Drag files and folders together to a folder or Tree destination in Wanderer, with a Move confirmation.
- On Windows, drop files or folders from Explorer into Wanderer and confirm a copy. Source items stay put and existing destinations are not replaced.
- Review known move conflicts before proceeding. Choose another name for a single item, or explicitly move only the non-conflicting items in a batch.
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
