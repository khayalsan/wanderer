# Organize and Merge: first 1.1 design slice

`src/operationPlan.ts` produces a preview only. It is not connected to the app, does not read or modify files, and must not be treated as a write authorization. The native backend and installed Windows behavior still need implementation and verification.

## User flow

- **Organize** starts from an open folder's context menu. Add rules such as `.png` + `.jpg` → Images and `.mp4` → Videos. Each destination can be a new child folder or an existing folder chosen by path. Rules apply to direct, regular files in the current folder only. Folders and links stay put. “Others” is optional; without it, unmatched files stay put. The review shows every proposed move, every untouched item, and conflicts before confirmation.
- **Merge** starts from a selection of folders and optionally loose files in one folder. Inspect each selected folder's *immediate* children. The output may be an existing selected folder, another chosen folder on the same volume, or a new folder. A selected output folder's contents already belong there. Other selected folders contribute their immediate children as move units. Loose selected files move into the output. Nested folders move intact, not recursively item by item.
- Offer the selected existing folder with the most immediate children as a **suggestion**, never an automatic choice. On the same volume, retaining that folder avoids the most individual child moves. Equal counts break by canonical path. An explicitly chosen output always wins. Counts are not a substitute for checking write authority, parent/descendant relationships, collisions, or whether a different volume is involved. Current Move is same-volume only; do not silently substitute a copy/delete operation.
- An Organize or Merge preview with known conflicts cannot proceed. Show the names and offer Cancel, edit destination, or an explicit non-conflicting-only operation. An occupied name must never be overwritten by default. Replacement is a separate feature with its own reviewed recovery design.

## Native execution contract still needed

1. Reopen the source and destination directories through the existing checked volume/handle model. Re-list immediately before confirmation and again at each publication. Reject stale identity, reparse links, a destination within its source, changed contents that affect the plan, and cross-volume Move. The TypeScript preview's string comparison cannot prove any of these.
2. Make the destination folder with exclusive no-replace creation if it is new. Never assume it still has the preview name. Move each source with no-replace semantics. Return a per-item success, conflict, or failure receipt. Stop on a fatal directory/volume change; leave unattempted items in place. A partial operation must say exactly which items moved and which did not.
3. Keep selected source folders until every intended child has moved. For an initial release, leave empty source folders rather than quietly deleting them. If empty-folder cleanup is added later, it must be explicitly shown, journaled, and conditional on a fresh empty/identity check. Never delete a folder with unplanned or newly arrived contents.
4. Persist a crash-recoverable operation journal in app data before the first move, not only React state. A receipt needs original and resulting checked volume/directory/file identities, full paths, action/result state, and enough revision information to distinguish user edits from the moved item. Flush the journal's intent before a filesystem mutation and flush the outcome after it. On restart, an in-between state is **needs review**, not automatic retry or undo. Atomicity across many files is not available.
5. **Undo** reverses only verified successful moves, in reverse order. Check the moved item's current identity and check that its old name is free before each inverse move. Never overwrite or pull back a file the user subsequently changed or moved. If some inverse moves cannot complete, keep the remaining receipts and show a partial-undo result. Remove a created destination only if it is still the same directory and empty. Undo should be available after app relaunch while the journal remains valid, with an explicit retention policy. Avoid promising “undo” in UI until this works on Windows and Linux.

## Preview-model limits

The pure model accepts already-listed `PlanEntry` objects and destination snapshots. The caller must supply whether this folder's names are case-sensitive. It normalizes extensions case-insensitively; a dotfile such as `.env` has no extension, and `archive.tar.gz` matches `.gz`. Overlapping extension rules to different destinations are rejected. It detects names already reported in an existing output, duplicates among planned moves (including two rules targeting the same existing folder), and an occupied new-folder name. This is advisory because the filesystem can change after the snapshot. Canonical paths, same-volume eligibility, permission, filename legality, aliasing, and source identity must be established in native code.

## To be tested later

- Rules with mixed-case extensions, dotfiles, duplicate rules, unmatched files, and an output folder that already exists.
- Mixed files/folders Merge, nested folders, explicit output versus largest-folder suggestion, count ties, many-item preview, and destination inside a source.
- Collisions present at preview and introduced after confirmation; locked files, links/junctions, volume remapping, cross-volume destinations, cancellation and partial results.
- App restart mid-operation, per-item journal recovery, undo after later edits, undo collision, partial undo, and cleanup of a new empty output folder.
- Windows and Linux installed behavior, keyboard and screen-reader review, narrow layouts and both Islands settings.
