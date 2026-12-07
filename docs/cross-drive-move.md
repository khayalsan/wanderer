# Cross-drive Move (Windows draft)

This branch adds a single-file cross-drive Move candidate to the normal Move
dialog. Enter a full destination path, choose Go, review the cross-drive
notice, and choose Move here. This branch is not integrated into dev. Do not
promote it until native Windows acceptance proves the recovery behavior.

1. Bind both paths to checked local volume GUIDs and keep their parents held.
2. Stage the copy in an exclusively created, owner-private destination folder.
   Compare length, SHA-256, supported timestamps, attributes, and checked
   owner/group/DACL. Refuse unverified representation rather than degrade it.
3. Flush the copy and journal the source, destination, and recovery identities
   in an exclusive, owner-private file under Wanderer's local profile.
4. Publish the staged file without replacing any existing file. Recheck the
   published handle and flush the retirement intent.
5. Rename the exact held original, on its own volume, into the reserved
   owner-private **Wanderer Recovery** folder. Never permanently delete it.
   Flush completion; an ambiguous result identifies both locations to check.

The recovery copy stays on the source volume and must be removed or restored
manually for now. This does not reclaim space on that drive. If source
retirement fails, the dialog reports the verified destination plus the
original still in place, rather than claiming Move succeeded. Empty staging
directories and recovery journals remain for now; no cleanup by path is done.

## Native Windows acceptance required

- Use disposable fixtures on two local NTFS drives in an ordinary account.
  Confirm source/destination timestamp, attributes, and file security match,
  and byte-check the destination and recovery files.
- Demonstrate that recovery is accessible by the owner but not another
  unprivileged account, and that the owner can manually restore the original
  under a vacant name. Reopening the app must not replay the operation.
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
