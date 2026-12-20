# File activity

Open **File activity** from the toolbar to see recent results reported by
Wanderer. The log is local to the app profile on this device and is restored
when the app reopens. It keeps the latest 100 operations. For large operations
it preserves the outcome counts, but only shows the first 32 item details.
Neither limit affects how many files Wanderer can operate on. **Clear history**
clears the display history only; it does not change any files.

The first version records reviewed paste and drop operations, standalone file
actions such as Move, Copy, Rename, Duplicate and Trash, and Organize, Merge
and their Undo results. It is not a system audit log: it does not record
terminal commands, operations in other apps, or the final copy reported by a
different desktop file manager after drag-out. A crash or a failed result
delivery is not considered proof that a move happened. Entries may say
**Not verified** or **Needs review** instead of guessing.

**Open destination** browses the reported folder through the regular checked
navigation path. A log entry is not an authorization to replay an operation
or an Undo receipt. Retry and expanded Undo must be separately reviewed from
current file identities and state. Existing eligible Undo still works in its
current location; this panel does not change its behavior.

## Native review (Windows and Linux)

- Use disposable folders. Copy a file between panes, then try a same-name
  input with Skip. Verify the batch records the actual destination and
  distinguishes completed and skipped items.
- Move a file, move multiple items to Trash, and run one Organize operation.
  Verify item and batch statuses. A cross-drive move with an original left
  in recovery should retain the reported recovery detail.
- Quit the app, reopen it, and verify the same entries are still present.
  Change or remove a destination outside the app and confirm opening it
  produces the normal navigation result without a write.
- Clear history; close and reopen the app. Verify only the log changes.
- Open and dismiss the panel by keyboard and by clicking beyond the backdrop
  gap. Focus should return to the toolbar and file shortcuts should not
  act behind the panel.
