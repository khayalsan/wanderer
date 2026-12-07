# Cross-drive Move (Windows dev)

The dev build supports cross-drive Move for one regular file at a time. In
the Move dialog, enter a full destination path, choose Go, review the notice,
and choose Move here. Test with disposable files only. Keep this out of a
release until native Windows verification confirms the recovery behavior.

1. Bind both paths to checked local volume GUIDs and keep their parents held.
2. Stage the copy in an exclusively created, owner-private destination folder.
   Compare length, SHA-256, supported timestamps, attributes, and checked
   owner/group/DACL. Refuse unverified representation rather than degrade it.
3. Flush the copy and journal the source, destination, and recovery identities
   in an exclusive, owner-private file under Wanderer's local profile.
4. Publish the staged file without replacing any existing file. Recheck the
   published handle and flush the retirement intent.
5. Rename the exact held original, on its own volume, into the reserved
   **Wanderer Recovery** folder with a protected directory ACL. The rename
   does not set a new file ACL. Don't assume the recovered original is private
   just because other users cannot list its folder. Never permanently delete
   the original. Flush completion; an ambiguous result identifies both
   locations to check.

The recovery copy stays on the source volume and must be removed or restored
manually for now. This does not reclaim space on that drive. If source
retirement fails, the dialog reports the verified destination plus the
original still in place, rather than claiming Move succeeded. Empty staging
directories and recovery journals remain for now; no cleanup by path is done.

## Native Windows acceptance required

- Use disposable fixtures on two local NTFS drives in an ordinary account.
  Confirm source/destination timestamp, attributes, and file security match,
  and byte-check the destination and recovery files.
- Check the recovery directory and file separately. Verify a second
  unprivileged account cannot list the protected directory. Check access
  using the exact recovery file path, with one fixture private to the owner
  and another deliberately readable by the second account. Compare the
  recovered file's ACL and effective access with its pre-move baseline;
  unexpected changes block release.
- Verify the owner can restore the original under a vacant name and
  reopening the app does not replay the operation.
- Verify both original and destination behavior for same-name collisions,
  locked source, lost permissions, insufficient space, drive remapping, and
  interruption before publication, before retirement, and after retirement.
- Confirm a refused copy, failed retirement, and uncertain final receipt are
  distinct and actionable, without source data loss or automatic overwrites.
- Choose a valid destination, then type a nonexistent path. Move must stay
  disabled before and after Go fails, including if the field is cleared.
  Confirm another valid path or choose Use previous folder to re-enable Move.
- Retest same-drive Move, and show the path chooser only on Windows. In this
  draft folders, multiple selections, links, streams beyond the default, and
  files over 1 GiB are not supported cross-drive. Organize/Merge and session
  Undo are unchanged. Transferring tags across volumes needs a separate native
  receipt-based mapping and is not wired.
