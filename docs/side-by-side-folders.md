# Side-by-side folders

Use **Open split view** in the toolbar. The other pane starts in another open
tab's folder if one is available, or in the current folder otherwise. It has its
own path, Back, Forward, Up, filter, selection, and scroll position. The path
field takes an absolute or folder-relative path. Use the arrow keys in the
list to select and Enter to open.

Drag the divider to resize. With the divider focused, use the arrow keys to
adjust it, or Shift plus an arrow for a larger step. Drag the other folder's
dotted handle to dock it beside another pane or at a workspace edge. Click
the handle for the same placement choices without dragging. Islands gives
each folder its own surface and gap; the connected layout uses a thin seam.
Compact windows keep the folders together in the file area and stack them
when needed, without changing the saved desktop placement. Settings → Reset
layout restores the original split.

The main pane keeps the regular tabs, Details, Tree, and file actions.
You can [copy or move selections between panes](pane-transfers.md).
Native desktop drops are turned off while both panes are open so a drop
cannot accidentally target the active tab. Main-pane clipboard paste still
uses its existing reviewed destination.

## Native review

- Open and close split view on Windows and Linux, with Islands on and off.
  Navigate independently, then change main-pane tabs and check that the right
  folder, selection and history stay in place.
- Enter a path, go Back/Forward/Up, filter each pane independently, and move
  focus through a long list without selecting or scrolling the other pane.
- Open folders A and B in separate tabs, make inactive B unavailable, and
  open Split View from A. Check that B’s path remains visible, Retry retries
  that path, and Use current folder loads A in the other pane without changing the
  main tab. If A also becomes unavailable, confirm Retry still works after
  reconnecting. Earlier reads must not replace the recovered folder.
- Try a rapid navigation followed by closing split view. Late results should
  not change the active tab or a reopened pane.
- Resize with Details and Terminal open. Check the stacked layout, zoom,
  keyboard focus and path overflow at narrow widths. Verify a desktop drop
  into either split pane never opens a review for the wrong folder.
- Dock the other folder beside Tree or Details and at a workspace edge. Check the
  ghost matches the drop location and Escape cancels without changing the
  current layout. Use the handle's choices and the divider from the keyboard.
  Close and reopen Split View and confirm the placement and sizing persist.
  Cross the compact breakpoint with both folders open; their history and
  selection should stay intact when the second dock moves into the file area.
- Open, close, and quickly reopen the second folder in both layouts. Its
  transition stays at the dock position. Reduced motion closes immediately.
