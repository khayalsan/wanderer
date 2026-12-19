# Side-by-side folders

Use **Open split view** in the toolbar. The other pane starts in another open
tab's folder if one is available, or in the current folder otherwise. It has its
own path, Back, Forward, Up, filter, selection, and scroll position. The path
field takes an absolute or folder-relative path. Use the arrow keys in the
list to select and Enter to open. At narrow widths the panes stack.

The left pane keeps the regular tabs, Details, Tree, and file actions.
The extra pane is for browsing. Direct Copy/Move to Other Pane is separate
work. Native desktop drops are turned off while both panes are open so a drop
cannot accidentally target the active tab. Left-pane clipboard paste still
uses its existing reviewed destination.

## Native review

- Open and close split view on Windows and Linux, with Islands on and off.
  Navigate independently, then change left tabs and check that the right
  folder, selection and history stay in place.
- Enter a path, go Back/Forward/Up, filter each pane independently, and move
  focus through a long list without selecting or scrolling the other pane.
- Open folders A and B in separate tabs, make inactive B unavailable, and
  open Split View from A. Check that B’s path remains visible, Retry retries
  that path, and Use current folder loads A on the right without changing the
  left tab. If A also becomes unavailable, confirm Retry still works after
  reconnecting. Earlier reads must not replace the recovered folder.
- Try a rapid navigation followed by closing split view. Late results should
  not change the active tab or a reopened pane.
- Resize with Details and Terminal open. Check the stacked layout, zoom,
  keyboard focus and path overflow at narrow widths. Verify a desktop drop
  into either split pane never opens a review for the wrong folder.
