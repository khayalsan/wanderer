# Folder size in Details

Select a folder and click Calculate folder size next to Size. The total
includes files in nested folders, including hidden files. It is the sum of
file lengths, not space allocated on disk. The size tooltip shows exact bytes;
use the same button to recalculate. If parts of the folder could not be read
or were skipped, the display marks the result as partial.

## Native review

- Put a 1,000-byte file at the root, a 2,500-byte file two levels down, and a
  hidden 500-byte file inside. The result should be 4,000 bytes. An empty
  folder should return 0 B.
- Add a link or junction pointing outside the folder and an unreadable child
  under a non-elevated account. Verify the total excludes those entries and is
  labeled partial. On Linux, also check a nested mount.
- Start a size calculation, then select a different folder or switch tabs.
  The old result must not appear in the new selection. Change a nested file,
  recalculate, and confirm the new total.
- Tab to Settings, Tags, Copy, Delete, and Calculate folder size. Check the
  accessible names, that Copy supports a mixed selection, and that Delete
  still opens the existing confirmation without deleting anything on click.
