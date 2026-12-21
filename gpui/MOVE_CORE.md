# Checked Move core slice

`move_core::move_file_no_replace(home, source, directory, name)` moves one
checked regular file to a new entry on the same volume. It uses the existing
1.5 `file_actions::move_file_no_replace` implementation imported by the Copy
slice. It never invokes a copy/delete fallback. Existing destination entries
remain intact, and a collision is returned to the caller for an explicit
decision. A same-path request is refused.

On Linux, the adapter selects the same checked write root as the 1.5 command.
The engine checks symlink boundaries and file identity, then calls
`renameat2(RENAME_NOREPLACE)` using directory handles. It reports `EXDEV` as
"Moving between volumes is not supported". On Windows, the caller must pass
the already bound workspace root and paths. The engine guards directory
chains, refuses reparse points, and uses a no-replace rename on the held file.
It reports `ERROR_NOT_SAME_DEVICE` as an unsupported cross-volume move. The
same-volume rename does not copy file bytes or transform named streams or EFS
data. These statements describe the imported source; native Windows behavior
has not been exercised by this slice.

This API does not move folders, resolve conflicts, bind a GPUI command, or
send files to Trash. The 1.5 Linux policy permits checked paths on supported
data volumes outside Home; this adapter retains that policy.

## Verification

From `gpui/`, run `cargo test --locked --lib move_core` for synthetic success,
collision, link and escaping-name refusals, and destination access refusal.
Run `cargo test --locked --lib` for all GPUI and imported 1.5 regressions.
Run `cargo check --locked --lib --target x86_64-pc-windows-gnu` for the Windows
core compile. A cross-compile does not test Windows permissions, reparse
points, volumes, or the GUI. A GPUI Move UI entry point is not part of this
slice.
