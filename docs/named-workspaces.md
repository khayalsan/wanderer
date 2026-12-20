# Named workspaces

In **Settings → Workspace → Named workspaces**, choose **Save workspace**, name it, and select the open folder tabs and any available second pane you want to save. Wanderer saves their locations and the current dock geometry locally, not file contents, terminal sessions, tab history, or filter settings.

Open a workspace to add its folders to the current window. Folders already open as tabs aren't duplicated, and the current tab stays active. If the other pane is free, Wanderer reopens the saved second folder there. If it is occupied by a different folder, the saved folder opens as a tab instead. Existing tabs and the existing pane stay open. Turn on **Use saved dock layout when opening** to restore the workspace's saved dock arrangement and narrow split; otherwise the current layout stays as it is.

Removing a workspace removes the saved setup only. It doesn't close folders, move files, or delete anything from disk.

## Native review

- On Windows and Linux, save a subset of tabs, including two tabs with matching labels but different paths, with a narrow or docked second pane. Restart and confirm the saved entry is still available.
- Open with and without the dock-layout option. Confirm existing tab selection, filters, history and active tab are unchanged. Confirm saved folders already open do not duplicate and fresh tabs load only when selected.
- Open with a free second pane, and again with a different folder active in that pane. Check that the latter doesn't replace the existing pane or its history. Review a missing or inaccessible folder in the saved set using the usual folder error and closes/retries.
- Save and open using only keyboard navigation. Try duplicate names, cancel removal, verify genuine removal does not affect tabs, and check that a storage failure shows an error rather than claiming the workspace was saved.
