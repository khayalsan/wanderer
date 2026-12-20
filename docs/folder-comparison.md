# Compare folders

Open two different folders in Split view and choose **Compare** in the second
pane. The dialog shows names unique to either side and same-name entries
whose file kind, size, or modified time differ. Use **Show** to view other
groups. The folder paths stay visible above the results.

This is a read-only snapshot of the two folder listings. It creates no writes,
does not follow links, and does not descend into matching subfolders. Matching
file sizes and dates do not prove identical contents. Entries with ambiguous
display names, missing metadata, or matching folders/links are marked **Not
compared** rather than equated. Names are paired by exact spelling. The pane's
Find in folder input does not narrow the comparison; the app's Show hidden
setting applies to both sides. Close the dialog and refresh a pane before
reopening if files change externally.

## Native review

- In disposable left and right folders, check a left-only file, a right-only
  file, a same-name file with different sizes, and a same-name folder. Check
  the displayed paths, group counts and filtering. The matching folders
  must be **Not compared** even if both are empty.
- Set a different modified time on two same-size files, then verify they are
  listed as different. With both size and date equal, verify the UI does not
  say the contents match. Repeat with hidden files on and off.
- In a folder with more than 100 matching rows, check that all rows remain
  accessible by changing pages. Use keyboard controls and Escape; no keys
  should trigger copy or move in the panes underneath.
