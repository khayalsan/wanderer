# Selected roots and the next desktop features

The Windows draft now offers a separate read-only picker browser for a user-chosen local folder outside Home. It has not been compiled or run. The normal workspace still opens at Home, and all existing write commands remain Home-scoped. Terminal, editor, and ZIP capabilities are not enabled on this branch.

## Read-only folders chosen outside Home

1. A native Windows Folder Picker is the sole way to add a root. Its result stays in Rust as a canonical path plus a held directory handle; the frontend receives an opaque session ID and a display label. A frontend-supplied string must never register a root. Cancellation grants nothing. Linux/macOS need their own native picker and handle semantics before claiming support.
2. The separate read command accepts the root ID and relative path. It rejects absolute, drive-relative, `..`, and ADS syntax and inspects held directory handles along the requested path to deny reparse traversal. The first UI slice lists names and navigates folders inside its own read-only dialog. Opening files and previewing outside Home are not available. A stale or removed root fails closed. No indexing or scanning other disks.
3. Existing `list_folder`, `resolve_folder_path`, `preview_file`, `open_file`, Rename, Move, Trash, New Folder, and Copy/Duplicate retain their Home scope. Selected-root reads use separate commands, so adding a root does not authorize mutations. Normal tab history, pins, and typed paths remain Home-only. No credentials or root capability are stored across relaunch.
4. Windows acceptance: cancel picker; select a folder outside Home; traverse children; reject junctions and reparse points into/out of root, `..`, drive-relative/UNC/device/ADS tricks, moved/replaced directories, stale IDs, and permission failure. Verify all existing Home write commands still reject selected-root paths. Recheck on Linux with native handles before enabling there.

The draft holds inspected directory handles from the local drive root through the selected root and through each requested child, denying delete sharing and reparse traversal during reads. It uses the existing Home-scoped write commands unchanged. The picker and separate browser need native compilation, race fixtures, and installed review before this can be treated as a supported capability. Linux/macOS remain Home-only.

## Lightweight text editor

Plain text only, inert textarea, bounded read and UTF-8 validation; no HTML rendering or script execution. Editor state owns a dirty flag, explicit Save and discard confirmation. Save remains disabled until a native write command can hold the authorized file handle, detect external changes and concurrent replacement, reject links/reparse points, and replace atomically without clobbering a changed file. Recovery of interrupted writes and Windows sharing/locked-file behavior need fixtures. Selected roots stay read-only until separately authorized write semantics exist.

## User-opened Bash terminal

A terminal must open only from an explicit user action, with an explicit authorized starting folder. Use a native PTY session, not a generic frontend command-execution bridge. On Windows detect an existing Git Bash or WSL Bash installation without installing or starting either during detection; Linux uses installed Bash. Report the exact executable and working directory before opening. User-entered commands run with the user's OS permissions and may affect files outside Wanderer's browsing scope; the UI must say so. Bound output buffering, resize the PTY, and terminate/reap the process on close or app exit. No editor or ZIP code may call the terminal bridge.

## ZIP browsing and archive actions

Read-only ZIP viewing first: bounded central-directory entries, names, byte totals and nesting, with no extraction for preview; reject malformed or encrypted/unsupported cases clearly. Later extraction/compression requires explicit destination authority and confirmation, no overwrite, bounded compressed and expanded sizes, traversal/absolute/drive/device/ADS/duplicate target rejection, no symlinks or reparse traversal, and no self-inclusion. A partial output must be reported without deleting any path that another process could have replaced. Keep these write commands disabled until Linux and installed Windows fixtures show collision, cancellation, partial output, and original-byte preservation.
