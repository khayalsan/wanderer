# Review Undo from File activity

The first slice covers reviewed Organize, Merge and Batch Rename. A result gets
an activity action only if the native command returned a current Undo receipt
and at least one item completed. A history row by itself cannot authorize an
operation. Existing Undo remains available through its previous entry points.

## Keep the receipt in the running app

The log hook returns the exact row object it just added, as well as storing the
normal descriptive record. The app pairs that object with the returned receipt
ID and original tab/folder in memory. The persisted history schema is unchanged.
Use object identity rather than matching timestamps, path strings or IDs read
from storage. After restarting Wanderer, opening history, or loading a record
from storage, no receipt is reconstructed.

Present **Review Undo** on that one row when the original tab and confirmed
folder are active. Never navigate based on a history path to create
eligibility. Check the live binding again when the action is selected and
before the confirmation issues the existing native Undo command. The
confirmation uses the original operation summary for context, not as write
arguments. Closing the review performs no action.

The native command still accepts only the latest eligible receipt from its
in-memory batch state, verifies folder and file identities and revisions, and
uses no-replacement restore. A stale receipt or occupied original is not
permission to replay a logged path. On an ambiguous command failure remove the
front-end offer and show the error. A partial Undo may leave its same receipt
eligible for the remaining items; no new activity row receives that receipt.
Replacing the receipt or clearing history removes the old history action. A
history clear does not discard the separate existing Canvas Undo offer.

This does not add a transfer retry, cross-drive Undo, or new persistence. A
future retry must create a new native review from a live user selection and
newly checked destination, not replay logged paths. The ordinary reviewed
single-file move also remains outside this first history-action slice.

## Native checks (not run)

- In one folder, complete a reviewed batch. Open File activity, expand that
  exact row, and verify Review Undo opens a separate confirmation. Cancel and
  verify the files are untouched. Confirm the next time; verify the outcomes
  and the Undo record reflect the exact batch only.
- Create a later native receipt and verify the earlier row cannot offer Undo.
  Change tabs, open a different folder, restart the app, or clear the log.
  Confirm persisted rows never offer executable Undo and that clearing the
  log does not revoke the separate existing Canvas action.
- Change one reviewed item or occupy one original name after opening the
  confirmation. Confirm native Undo refuses the changed item and does not
  overwrite an existing file. An eligible same-ID partial receipt still
  works through the established review, never by replaying history paths.
