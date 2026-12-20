# Search subfolders

Open **Search subfolders** in the main folder toolbar and enter 2–128
characters from a file or folder name. The path at the top is the scope.
Search includes that folder's entries and descendants, stays on the same
local filesystem or drive and skips linked folders and nested mounts. The
default **Names** mode does not open files for their contents.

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

## Search inside files

Select **Contents**, enter a literal phrase, and select **Search**. This
compares case-insensitively inside common UTF-8 text files (for example TXT,
Markdown, CSV, logs, configuration files and source code), not PDFs,
archives or other binary formats. Results show filenames and paths only,
not snippets. The same local folder, extension, date, size, and hidden-item filters apply.
Text replaces the name criterion, and directories are traversed but not returned.

A candidate must fit within 1 MiB. The scan reads no more than 24 MiB in
total, subject to the same bounded traversal as Names. Eligible files that
are oversized, inaccessible, changed during the read, non-UTF-8, or outside
the read budget cause an incomplete result rather than a claim of no matches.
Other file types are outside Contents scope. On Windows, remote-placeholder
attributes and reparse entries are not used to read file data. Contents does
not index, persist file bytes, or start automatically.

## Save and reuse a search

After a submitted search returns, use **Save search** and name it. Wanderer
stores the folder path, query, mode, filters and hidden-item choice locally,
not the result list. Older saved searches remain in Names mode. Editing a draft after running a search does not change what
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

- Use a phrase that appears in a UTF-8 text file's bytes but not its name,
  and a different file whose name contains the phrase. Verify Names and
  Contents return the appropriate entries. Test case variation, literal
  punctuation and a multi-byte character on both sides of a read chunk.
- In Contents mode combine extension, date, size and hidden-item filters.
  Verify UTF-8 BOM files, an invalid UTF-8 file, an oversized eligible text
  file, an unreadable regular file, and more than 24 MiB of eligible data.
  Check that partial work is labeled, and that only filenames/paths are
  returned. Put linked, nested-mount and offline Windows placeholder entries
  in disposable search trees and confirm no contents are obtained from them.
- Save a Contents search, reload it once and check the selected mode.
  There must be no scan until you press Search. Change the mode back to
  Names, and confirm regular directories can match again.
