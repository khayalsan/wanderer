# Linux feature parity

Use the same controls and workflow on both desktops. The operating system decides
which mounts, file identities, Trash locations and desktop integrations are available.

## On dev

- Drop local files and folders from a Linux file manager onto Wanderer, then review and confirm Copy. Drops never request Move or overwrite existing items. Copy handles up to 32 top-level items, 2,048 total entries and 4 GiB on supported local filesystems. New copies use private permissions and do not inherit extended metadata. Links, nested mounts and self-drops are refused. Uncertain or partial staging is reported and left for review, never replayed automatically.

- Search indexed file and folder names with the top toolbar or Ctrl+Shift+F. Linux uses the installed plocate system index, returns up to 50 checked matches, and never scans drives or builds the index. Install and initialize plocate separately if the index is unavailable. Find in folder is unchanged.

- Persistent tags for ordinary files and folders on supported ext4, XFS and Btrfs volumes. Tags follow checked same-filesystem renames and moves in Wanderer, including tagged descendants and moves from Organize, Merge and Undo. Tags are references, not copies. They require a kernel/filesystem that exposes durable IDs. External moves, cross-filesystem moves, and replacements leave the old reference unavailable rather than guessing a new identity.

- Cross-filesystem Move supports one owned regular file up to 1 GiB on supported, separately mounted local filesystems. The staged copy is checked and published without replacement before the original is relocated into a private recovery folder on its source filesystem. Links and extended metadata are refused; folders, multiple items, and aliases of one filesystem remain unsupported. Keep the recovery copy until the new file is confirmed.

- Organize and Merge use the existing review dialog on Linux. Mutations are same-mount, no-replace, and guarded by item and parent revisions. Eligible empty Merge sources are cleaned up; session Undo revalidates the receipts and never replays them at startup.

- Save back to an eligible UTF-8 text file on supported Linux filesystems. Preserve LF/CRLF, BOM, and ordinary mode bits. A stale revision before publication refuses Save; a concurrent change detected after the atomic exchange leaves the displaced entry at a reported recovery path. Files with links, executable bits, extended metadata, or unsupported formats use Save As instead.

- Recoverable Trash also accepts items outside Home on the same filesystem as the Home Trash. Other mounts report that recoverable Trash is unavailable; deletion never falls back to permanent.

- Preview and open files, hand off to the desktop terminal, Save As, and use ZIP actions outside Home. Existing file-type, size, and no-overwrite limits still apply.

- Create folders, rename or move files and folders, copy files, and duplicate files on supported local filesystems outside Home. Move remains same-filesystem only.

- Browse outside Home from the path bar, Tree, File System, and mounted-drive shortcuts. Links are not followed.

- PNG/JPEG Quick Preview, thumbnails in list and grid, and larger previews in Details.
- Open in Terminal for a folder or the current location, using the desktop's configured terminal when available.
- Don't reflow the Linux terminal on each intermediate size during a divider drag.
- Move folders and mixed selections on the same filesystem without replacing anything.
- Extract an entire reviewed ZIP into a new folder without replacing existing items.

Native checks for these changes are in [TODO.md](../TODO.md).

## Validation

The seven parity steps are on dev. Native checks remain pending, including desktop drop behavior on X11 and Wayland. Outbound native drag is not included.

Avoid weakening no-overwrite, conflict review, ZIP limits or recovery behavior to
enable a feature. Use the platform's mechanisms instead of emulating Windows APIs.
