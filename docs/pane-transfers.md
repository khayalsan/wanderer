# Transfer between folder panes

Drag selected files or folders onto the other folder pane, or drag a displayed
file or folder from Tree onto either folder pane. Hold Ctrl while dragging to
copy instead of move. The destination highlights and the drag preview names
the operation; drop to review before anything changes. To do this without
dragging, open a file's context menu (Shift+F10 or the Menu key) and choose
**Copy to other pane** or **Move to other pane**. The review shows the source,
destination and selected item names. Choose **Skip** or **Keep both** for occupied names. Neither
choice replaces files, folders or links. Direct transfers leave the system
clipboard unchanged. Direct Move does not create an Undo entry. **Undo previous
eligible move** still opens the review for an earlier recorded move, if one exists.

Copy uses the existing checked desktop copy engine, including its filesystem
and tree validation. Direct Move is for one drive on Windows or one mount on
Linux. For cross-drive Move, use the existing Move flow in the main pane. It
provides separate recovery and progress for that operation. Inbound desktop
drops still stay disabled while split view is showing.

## Native checks

On Windows and Linux, use disposable directories and files with known content.

- Copy in both directions with Ctrl during a drag. Press and release Ctrl
  over a target and verify the preview updates and the review matches the
  released operation. Drop outside the pane or press Esc without changing files.
- Drag a file and a folder from Tree; verify the review uses the containing
  folder even when another location is open. Collapse or leave the source
  during a drag and verify no stale transfer.
- Select a folder and files together, including with
  Shift and Ctrl in the second pane. Verify source remains, destination gets
  the right bytes, and a pre-existing system Clipboard item does not change.
- Move in both directions within the same volume/mount. Verify both listings
  refresh, skipped items stay selected, and tags follow verified moves.
- With both Skip and Keep both, include an occupied regular file, a directory,
  and a dangling link; confirm no existing item changes. Cancel or dismiss a
  review before confirming and confirm contents are identical.
- Open the same folder in both panes, then test an unavailable pane, a link,
  a source folder whose descendant is the destination, and a source containing
  the startup Home folder. None should permit a mutation.
- During review, remove the source or redirect/rename the destination from
  another app where permitted. Confirmation must not redirect the operation;
  examine both real locations for interrupted or unverified outcomes.
- Make an eligible regular move, then a direct pane move. Verify the Undo
  review still names the earlier recorded move, without suggesting it covers
  the pane move. Copying, canceling, or skipping all items must not clear it.
- Verify cross-volume Copy on supported local filesystems and refusal of
  cross-volume direct Move without changes; ordinary cross-volume Move remains
  separately available. Retest regular Cut/Paste and external copy when
  split view is closed, including changing Clipboard ownership before Cut/Paste.
- With keyboard only, start a review in either pane, check focus stays in the
  review, then dismiss it and check focus returns to the source control or list.
