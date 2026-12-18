# Cross-drive Move

In the Move dialog, browse to another drive or enter its full path and choose
**Go**, then confirm the move. Files, folders and mixed selections use the same
review. Moving between filesystems copies and verifies each item separately.
Cancel stops before the current item is published, or between items if
publication has already started. Completed items stay moved.

The original is moved to a recovery folder on its source drive only after the
destination is published without replacing an existing item. Wanderer does not
automatically purge recovery originals, so this does not free space on the
source drive. If retirement fails or cannot be confirmed, the results show
where to check. Cancelled or interrupted operations can leave private staging
data behind. Check the result before retrying or removing any recovery copy.

The destination must be able to preserve the metadata Wanderer verifies.
Unsupported filesystems, links, and unsupported metadata are reported without
retiring the original. There is no fixed file-size cap. The tree verifier keeps
a manifest in memory and refuses a single tree beyond the bounded review
(roughly 8,000 entries or 48 nested levels) before copying. On Linux, bind
aliases of the same filesystem are not treated as separate drives. Ordinary
same-drive Move, Organize, Merge, and Undo keep their own behavior.

## Native acceptance

Use disposable fixtures and two supported local drives on Windows and Linux.

- Move one file larger than 1 GiB, a folder with nested and empty directories,
  and mixed selections. Verify names, contents, metadata, and byte hashes.
- Tag the root and a nested descendant. Confirm tags follow verified moves, not
  copies or uncertain outcomes. Replace a formerly tagged source and confirm its
  old tags do not transfer to the replacement.
- Cancel during copy and verification, then try stopping the remainder of a
  mixed selection while one item finishes. Confirm originals not yet moved stay
  in place and completed items remain in the destination.
- Exercise an already-taken name, insufficient space, changes during copying,
  unsupported metadata, links, nested mounts, and Windows drive-letter remaps.
  Verify the destination is never overwritten and no unverified original is
  retired. A failure in one item must not be reported as whole-batch success.
- Check the recovery path, interrupted-operation journal, and manual restoration
  under a vacant name. Restart must not silently retry the move. On Windows,
  check effective access with a second unprivileged account, not just whether
  that account can list the protected recovery folder.
- On each platform, confirm same-drive Move remains unchanged. Type an invalid
  destination and confirm Move stays disabled until a valid folder is selected.
