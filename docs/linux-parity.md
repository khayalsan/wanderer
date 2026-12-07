# Linux feature parity

Use the same controls and workflow on both desktops. The operating system decides
which mounts, file identities, Trash locations and desktop integrations are available.

## First pass

- PNG/JPEG Quick Preview, thumbnails in list and grid, and larger previews in Details.
- Open in Terminal for a folder or the current location, using the desktop's configured terminal when available.
- Don't reflow the Linux terminal on each intermediate size during a divider drag.
- Move folders and mixed selections on the same filesystem without replacing anything.

Native checks for these changes are in [TODO.md](../TODO.md).

## Remaining

- **Locations and permissions:** Make Home a starting place, not the Linux browsing boundary. Add mounted volumes and access folders using checked directory handles. Cover read and write commands separately before widening their scope. Keep Trash recoverable on non-Home filesystems or report that it is unavailable.
- **Archives and editor:** Extract an entire ZIP into a new directory, validating the reviewed archive and all checksums before creating output. Save text back to the original with stale-content detection and a recovery path.
- **Bulk moves:** Add Organize, Merge and session Undo using file and directory identities. Cross-filesystem moves must verify the destination before touching the source, and must have a way to recover if interrupted.
- **Tags and search:** Add persistent tags, track same-filesystem moves and renames, and expose indexed name search where a local provider is installed. Don't silently replace indexed search with a full-disk scan.
- **Desktop drag and drop:** Add incoming drops from Linux file managers using native desktop events, checked sources and existing copy confirmation. Test both X11 and Wayland where available.

Avoid weakening no-overwrite, conflict review, ZIP limits or recovery behavior to
enable a feature. Use the platform's mechanisms instead of emulating Windows APIs.
