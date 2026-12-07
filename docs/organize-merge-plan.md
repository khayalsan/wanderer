# Organize and Merge

`src/operationPlan.ts` produces an advisory preview. The Windows-only dialog then requests a checked native plan before showing confirmation. Moving sends the opaque plan ID, not a fresh list of paths.

## User flow

- **Organize** starts from an open folder's context menu. Add rules such as `.png` + `.jpg` → Images and `.mp4` → Videos. Each destination can be a new child folder or an existing folder chosen by path. Extension rules apply to direct regular files. Others can also include folders if enabled. Links and folders containing an output stay put; without Others, unmatched files stay put. The review shows every proposed move, every untouched item, and conflicts before confirmation.
- **Merge** starts from two or more selected items, including at least one folder and optionally loose files. Inspect each selected folder's *immediate* children. The output may be an existing selected folder, another chosen folder on the same local drive, or a new folder. Other selected folders contribute their immediate files and regular folders. Nested folders move intact rather than being flattened or recursively merged; links and the source folders themselves stay in place. Files in a selected output folder already belong there.
- Offer the selected existing folder with the most movable immediate children as a **suggestion**, never an automatic choice. On the same volume, retaining that folder avoids the most individual child moves. Equal counts break by canonical path. An explicitly chosen output always wins. Counts are not a substitute for checking write authority, parent/descendant relationships, collisions, or whether a different volume is involved. Current Move is same-volume only; do not silently substitute a copy/delete operation.
- Rule and destination issues block the entire review. Item-level conflicts list the items left in place and permit an explicit non-conflicting-only move, Back, or Cancel. Two proposed items with the same output name both stay put, so traversal order never decides a winner. Replacement is a separate feature with its own reviewed recovery design.

## Review and execution

Mount a fresh instance for a single tab and folder; suspend conflicting actions and unmount if its context becomes invalid. Folder listings are advisory. The native plan checks source and destination identities, same-volume eligibility and no-replace behavior. Execution applies only reviewed moves, not new files or rerun extension rules. The dialog shows per-item outcomes and requests a folder refresh.

Review is bounded to 256 moves. Create only new child folders of the current folder; existing destinations may be entered by absolute path on the same drive. No automatic cross-volume copy/delete or replacement is offered.

## Undo

Use Undo after moving or from the folder canvas menu for the latest eligible batch in the current session. An item must still be in the checked destination and the original name must be vacant. For a moved folder, Undo checks a bounded snapshot of its descendants (names, identity and revision metadata). Changes or an unavailable item leave it in place. Folder moves are checked against 512 descendants per subtree, 4,096 per review, and at most 24 levels. Linked, uncheckable, or oversized subtrees require a narrower selection. Neither newly created folders nor the source folders are removed. The journal is not an automatic replay queue; restart recovery is not offered in the UI.

## Preview-model limits

The pure model accepts already-listed `PlanEntry` objects and destination snapshots. The caller must supply whether this folder's names are case-sensitive. It normalizes extensions case-insensitively; a dotfile such as `.env` has no extension, and `archive.tar.gz` matches `.gz`. Overlapping extension rules to different destinations are rejected. It detects names already reported in an existing output, duplicates among planned moves (including two rules targeting the same existing folder), and an occupied new-folder name. This is advisory because the filesystem can change after the snapshot. Canonical paths, same-volume eligibility, permission, filename legality, aliasing, and source identity must be established in native code.

## To be tested later

- Rules with mixed-case extensions, dotfiles, duplicate rules, unmatched files, and an output folder that already exists.
- Mixed files/folders Merge, nested folders, explicit output versus largest-folder suggestion, count ties, many-item preview, and destination inside a source.
- Collisions present at preview and introduced after confirmation; locked files, links/junctions, volume remapping, cross-volume destinations, cancellation and partial results.
- App restart mid-operation does not replay files or present stale Undo. Verify Undo after later edits, occupied original names, partial Undo, and retention of emptied output folders.
- Windows installed behavior, unavailable on Linux, keyboard and screen-reader review, narrow layouts and both Islands settings.
