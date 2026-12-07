# Linux feature parity

Use the same controls and workflow on both desktops. The operating system decides
which mounts, file identities, Trash locations and desktop integrations are available.

## On dev

- Preview and open files, hand off to the desktop terminal, Save As, and use ZIP actions outside Home. Existing file-type, size, and no-overwrite limits still apply.

- Create folders, rename or move files and folders, copy files, and duplicate files on supported local filesystems outside Home. Move remains same-filesystem only.

- Browse outside Home from the path bar, Tree, File System, and mounted-drive shortcuts. Links are not followed.

- PNG/JPEG Quick Preview, thumbnails in list and grid, and larger previews in Details.
- Open in Terminal for a folder or the current location, using the desktop's configured terminal when available.
- Don't reflow the Linux terminal on each intermediate size during a divider drag.
- Move folders and mixed selections on the same filesystem without replacing anything.
- Extract an entire reviewed ZIP into a new folder without replacing existing items.

Native checks for these changes are in [TODO.md](../TODO.md).

## Remaining

1. **Outside-Home Trash:** Use the existing Home Trash where the source and Trash share a filesystem. Do not fall back to permanent deletion.
2. **Editor:** Save text back to the original with stale-content detection and a recovery path.
3. **Bulk moves:** Add Organize, Merge and session Undo using file and directory identities.
4. **Cross-filesystem moves:** Verify the destination before touching the source and keep a recovery path if interrupted.
5. **Tags:** Add persistent tags and track same-filesystem moves and renames.
6. **Search:** Expose indexed name search where a local provider is installed. Don't silently replace it with a full-disk scan.
7. **Desktop drag and drop:** Add incoming drops from Linux file managers using native desktop events, checked sources and copy confirmation. Verify X11 and Wayland where available.

Avoid weakening no-overwrite, conflict review, ZIP limits or recovery behavior to
enable a feature. Use the platform's mechanisms instead of emulating Windows APIs.
