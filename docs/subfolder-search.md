# Name search in subfolders

Open **Search subfolders** in the main folder toolbar and enter 2–128
characters from a file or folder name. The path at the top is the scope.
Search includes that folder's entries and descendants, stays on the same
local filesystem or drive, skips linked folders and nested mounts, and
does not read file contents, change files, or build an index.

Open **Filters** before running a search to combine any of the following:

- **Type**: any, files, or folders.
- **Extension**: the final suffix of a file, with or without the leading dot;
  for example, `.PDF` matches `report.pdf`. A leading dot alone is not an
  extension, so a name like `.env` should be searched by name.
- **Modified since**: midnight of the chosen date in local time, including the
  boundary. Folder matches use the folder's own timestamp.
- **Minimum file size**: logical file bytes, with SI units; exact boundary
  sizes match. This does not calculate recursive folder totals.

Extension and size filter files only. Filtering out a directory as a result
does not prevent searching its children. Filters are applied during the
native walk, before the 100-match limit, not just to already shown results.
The normal traversal budget, path checks and hidden-item setting still
apply. A search marked incomplete may have more matches. Editing controls
does not change the shown result list until Search is pressed again; the
labels below the result count show the applied filters.

## Save and reuse a search

After a submitted search returns, use **Save search** and name it. Wanderer
stores the folder path, name text, filters and hidden-item choice locally, not
the result list. Editing a draft after running a search does not change what
**Save search** captures.

Open **Saved searches** to load the criteria back into the controls. A saved
search is loadable only if the open folder is its original scope. The picker
shows where to go for entries saved elsewhere; it never navigates to them.
Loading does not run the search. Select **Search** to read that folder again;
the same checked native walk applies. The saved hidden-item choice affects
search only, not the file pane. If you want to reveal a hidden hit, turn on
hidden items in the file pane first. **Remove search** deletes only that
saved setup, not any files.

## Native review

- Make more than 100 name matches with the wrong extension and a few with
  the right extension. In a disposable folder, check that the latter can
  appear without the wrong types exhausting the result slots. Verify
  case-insensitive suffix matching and explicitly try a dotfile.
- Search for files only where matches are inside directories that do not
  match any filter. Verify that navigation, selecting the result, and
  revealing it in its parent still work.
- Set a cutoff date and include files immediately before and after local
  midnight. With a 1 KB minimum, compare 999-, 1000- and 1001-byte files.
  Combine the filters, try files with the hidden setting off and on, and
  confirm a folder is not assigned a file size.
- While results are showing, edit the controls without submitting. The
  previous result count and applied filter labels must not change. Submit,
  reset filters, and try an invalid extension and an out-of-range minimum.
- On Windows and Linux, repeat with local links, nested mounts, an
  unreadable folder and a tree large enough to reach the walk budget.
  Confirm linked paths stay out of scope and incomplete search is labeled.

- Run a search, edit the query and filters without submitting, then save and
  load it. The submitted values and hidden choice, not the unsubmitted draft,
  must be restored. Neither loading nor opening the picker should run a scan.
- Save two searches with the same name in different folders; duplicate names
  within a folder should be refused. Reopen the dialog in another folder and
  verify the other root is shown but Load stays disabled. Press Search only
  after explicitly returning to the correct folder. Remove a saved entry and
  confirm no files or other saved entries change.
