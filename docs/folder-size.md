# Folder sizes

Select a folder and click Calculate folder size next to Size. The total
includes files in nested folders, including hidden files. It is the sum of
file lengths, not space allocated on disk. The size tooltip shows exact bytes;
use the same button to recalculate. If parts of the folder could not be read
or were skipped, the display marks the result as partial.

## Folder panes

Choose **Sizes** to calculate the totals for folders matching the current
view's filters. **Stop sizes** stops the current walk and drops the remaining
requests. Choose the **Size** sort to measure missing totals first; folders
remain grouped before files. The complete folder totals are ordered together,
while partial or unavailable totals stay at the end of that group. A partial
total is a lower bound, shown as **≥**. Nothing unreadable is treated as 0 B.

**Settings → Workspace → Automatic folder sizes** is off by default. When
enabled, Wanderer only schedules folders in the visible portion of the
foreground file panes, with a short delay after navigation or scrolling.
It does not scan unrelated folders or run a drive-wide background index. The
second pane has its own Sizes control and sort order. All measurements are
snapshots: use **Sizes** to refresh after edits deeper in the folder tree.
Requests are serialized with the Details calculator on Windows and Linux.
Navigation abandons an old scan before starting work for a new view.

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

- Compare two folders with misleading first-level sizes. In the main pane,
  sort by Size in both directions; folders must use recursive totals and stay
  grouped before files. An oversized partial result and an unreadable folder
  should never rank as complete sizes. Repeat with a name or type filter set.
- On a wide folder, enable automatic calculation and scroll or switch tabs
  while a scan is running. Only visible rows are scheduled, old results never
  enter the new view, and an unchanged automatic folder refresh must not reset
  progress. Confirm Stop leaves completed results visible and Details can run
  while a list scan is queued. Repeat on Windows and Linux.
- Open two different folders with Split view. Set Size sort in only one pane;
  the other pane's sort and selection should stay unchanged. Scroll both
  panes with automatic sizes enabled, then close or redock one while a
  calculation is active. Details and both panes should continue to share
  the same serial scan without publishing stale data.
