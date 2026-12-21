# Recoverable Linux Trash core slice

`trash_core::trash_regular_file(source)` is available only on Linux. It
accepts one regular file inside the current Home directory. It obtains Home
through the existing `filesystem::home()` path and delegates the operation to
the imported 1.5 `file_actions::trash_file` implementation. The existing
backend requires a private FreeDesktop Trash layout under Home, validates
source and Trash paths and ownership, checks the filesystem identity, writes
recoverable `.trashinfo` metadata, and uses a no-replace same-filesystem
rename. If any prerequisite fails, the operation returns an error. There is
no permanent-delete or copy/delete fallback.

This core slice deliberately leaves folders, sources outside Home, and all
Windows Trash operations unavailable. The 1.5 Windows Recycle Bin path
requires selection-time `TagIdentity` and Shell integration; importing only a
bare path API would weaken its identity check. No GPUI action is bound to this
core API yet. Callers should run it away from the UI thread and refresh the
folder only after a confirmed result.

## Verification

`cargo test --locked --lib trash_core` runs the public API in a subprocess
whose `HOME` and `XDG_DATA_HOME` point to a disposable fixture. It verifies a
recoverable move and restore through the Trash library, refusal of missing or
linked Trash paths, denied writes with source preservation and no orphaned
metadata, plus link, folder and outside-Home refusals. `cargo test --locked
--lib` also runs the imported 1.5 file-action regressions. Windows cross
compilation checks the library, but Trash is intentionally not compiled into
its Windows API. Native Windows Recycle Bin behavior remains unverified.

The disposable test does not mount another filesystem; the imported backend's
same-filesystem check and `EXDEV` error path need a suitable native fixture
before supporting additional volumes. The GPUI user entry point is not
present in this slice.
