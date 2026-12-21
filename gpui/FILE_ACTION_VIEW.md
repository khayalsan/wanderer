# Checked single-file Copy and Move

Select a regular file and open **Copy / move**. The dialog uses the selected
file and offers confirmed folders in open tabs or the split pane. Pick a
destination and the existing or “copy” name, then explicitly activate
Copy or Move. Both run on the GPUI background executor. Neither replaces an
existing destination. Closing an unsubmitted choice has no filesystem side
effect; closing is disabled while an operation is running.

The adapter refreshes confirmed visible folders that were affected, without
navigating to any destination automatically. The request is immutable after
submission. A pane revision prevents a stale result from updating a new
dialog. The checked service independently validates source and destination;
the location snapshots do not authorize bypassing those checks.

Linux/X11 with disposable folders: Escape before submission did not create
a file; Copy preserved source and created matching destination bytes. Move
with a conflicting original name preserved both files. Choosing the “copy”
name successfully moved the source and both visible panes refreshed. Locked
Linux tests passed. Windows native file handling and GUI are not verified.

This does not add clipboard integration, multi-file/folder actions,
cross-volume Move, Undo, permanent delete, or a Windows Recycle Bin action.
