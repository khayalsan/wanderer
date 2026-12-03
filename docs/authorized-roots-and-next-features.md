# Selected roots and the next desktop features

The Windows backend now has a draft native folder picker and opaque, session-only read-root IDs. No UI invokes these commands yet, and they have not been compiled or tested. Terminal, editor, and ZIP capabilities are not enabled here. Home remains the default and the only current write scope.

## Read-only folders chosen outside Home

1. A native Windows Folder Picker is the sole way to add a root. Its result stays in Rust as a canonical path plus a held directory handle; the frontend receives an opaque session ID and a display label. A frontend-supplied string must never register a root. Cancellation grants nothing. Linux/macOS need their own native picker and handle semantics before claiming support.
2. Add separate read commands accepting the root ID and relative path components. Reject absolute, drive-relative, `..`, ADS/device syntax, invalid components, and reparse/symlink traversal. Resolve each child against held handles and deny reparse points. Opening files and previewing need the same read authority. A stale or removed root fails closed. File lists contain only the selected subtree. No indexing or scanning other disks.
3. Existing `list_folder`, `resolve_folder_path`, `preview_file`, `open_file`, Rename, Move, Trash, New Folder, and Copy/Duplicate retain their Home scope. Selected-root reads must use separate commands/types, so adding a root cannot silently authorize mutations. Tab history, pins, and typed paths carry root identity; moving between roots requires a fresh picker selection. No credentials or persistent root capability are stored. Only a display label may survive relaunch, marked unavailable until selected again.
4. Windows acceptance: cancel picker; select a folder outside Home; traverse children; reject junctions and reparse points into/out of root, `..`, drive-relative/UNC/device/ADS tricks, moved/replaced directories, stale IDs, and permission failure. Verify all existing Home write commands still reject selected-root paths. Recheck on Linux with native handles before enabling there.

The draft holds inspected directory handles from the local drive root through the selected root and through each requested child, denying delete sharing and reparse traversal during reads. It uses the existing Home-scoped write commands unchanged. This handle protocol and the Windows Shell picker need native compilation, race fixtures, and installed review before any UI advertises broader access. Linux/macOS remain Home-only.

## Lightweight text editor

Plain text only, inert textarea, bounded read and UTF-8 validation; no HTML rendering or script execution. Editor state owns a dirty flag, explicit Save and discard confirmation. Save remains disabled until a native write command can hold the authorized file handle, detect external changes and concurrent replacement, reject links/reparse points, and replace atomically without clobbering a changed file. Recovery of interrupted writes and Windows sharing/locked-file behavior need fixtures. Selected roots stay read-only until separately authorized write semantics exist.

## User-opened Bash terminal

A terminal must open only from an explicit user action, with an explicit authorized starting folder. Use a native PTY session, not a generic frontend command-execution bridge. On Windows detect an existing Git Bash or WSL Bash installation without installing or starting either during detection; Linux uses installed Bash. Report the exact executable and working directory before opening. User-entered commands run with the user's OS permissions and may affect files outside Wanderer's browsing scope; the UI must say so. Bound output buffering, resize the PTY, and terminate/reap the process on close or app exit. No editor or ZIP code may call the terminal bridge.

## ZIP browsing and archive actions

Read-only ZIP viewing first: bounded central-directory entries, names, byte totals and nesting, with no extraction for preview; reject malformed or encrypted/unsupported cases clearly. Later extraction/compression requires explicit destination authority and confirmation, no overwrite, bounded compressed and expanded sizes, traversal/absolute/drive/device/ADS/duplicate target rejection, no symlinks or reparse traversal, and no self-inclusion. A partial output must be reported without deleting any path that another process could have replaced. Keep these write commands disabled until Linux and installed Windows fixtures show collision, cancellation, partial output, and original-byte preservation.
