# Checked Copy core slice

`copy_core::copy_file_no_replace(home, source, directory, name)` copies one
regular file of at most 1 GiB. The caller supplies a confirmed source path,
destination folder and explicit leaf name. A collision returns an error; the
caller must offer another name or destination. This slice has no folder copy,
merge, overwrite, background progress or GPUI command binding.

The adapter imports the existing 1.x `file_actions` and `windows_streams`
sources into the GPUI library. On Windows it calls the checked copy engine
unchanged: guarded directory chains, reparse-point refusal, EFS and named
stream checks (including MOTW), private staging and handle-based no-replace
publication remain in that source. On Linux the adapter uses the existing
engine to copy into a mode-0700 temporary directory under the destination,
then publishes with `renameat2(RENAME_NOREPLACE)` against checked directory
handles. It closes the temporary directory after success or failure. If cleanup
fails, the error reports that temporary content may remain. No unchecked copy
fallback is offered on other platforms.

The 1.x Linux policy allows supported data volumes outside Home after its
checked `write_root` checks. GPUI uses that same policy. Source and folder
symlinks and escaping leaf names are refused. This adapter does not yet accept
arbitrary folder trees or resolve conflicts automatically.

## Verification

Run `cargo test --locked --lib` in `gpui/` for synthetic file, collision,
symlink, access refusal, escaping-name and staged cleanup tests, along with the imported 1.x
file-action regressions. Run `cargo check --locked --lib --target
x86_64-pc-windows-gnu` to compile the Windows core. Cross compilation does not
exercise native Windows filesystems, GUI actions, MOTW, EFS or access controls.

## Next seams

Move can call `file_actions::move_file_no_replace` behind the same explicit
single-file API. It needs a separate decision for cross-volume requests and
same-name conflicts. Trash can call `file_actions::trash_file`, but its Linux
path depends on the recoverable system Trash layout and its Windows path on
Recycle Bin behavior. Both require their own synthetic regressions and native
checks before GPUI exposes them. The folder move routine remains separate.
