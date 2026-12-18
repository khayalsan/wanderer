# Recoverable transfers

This is the design for Replace and ordinary Move/Delete Undo. It does not
enable Replace or change existing Trash behavior.

## Replace

Start with one regular-file copy. Reuse the reviewed transfer ticket, but review
the exact two paths and the current occupant separately from the batch's
Skip/Keep both choice. Capture the destination folder and occupant's native
identity and revision, plus the incoming item's identity. Do not offer Replace
for folders, links, unsupported mounts or a changed occupant.

1. Stage and verify the incoming file on the destination filesystem before
   touching the existing item. Flush the new file and give the operation a
   recoverable location independent of the renderer and the clipboard.
2. Durably record the intended names, the three object identities, the checked
   parents and the recovery slot before the first filesystem change. Do not
   continue if writing or flushing the record fails.
3. On Windows, park the existing item via its exact held handle in the recovery
   slot. Publish the staged file with a no-replace rename. If publication
   fails, restore only the verified parked file and only if the old name is
   still vacant; never erase an occupant that arrived in the meantime.
4. On Linux, use a same-mount exchange of the complete staged and existing
   entries only on supported filesystems. Keep both entries after the exchange.
   Exchange is not compare-and-swap by inode: verify the displaced and
   published identities afterwards through the held parents. If either fails,
   stop and report both locations as needing review. Do not reverse-exchange
   uncertain entries, delete anything, or label the operation successful.
5. Record the verified outcome and the post-operation revisions. If the app is
   interrupted anywhere after intent, show the recovery location. Do not
   replay an incomplete record on restart, erase staged originals, or offer an
   Undo button for an unverified result.

Undo is another explicit reviewed operation. Restore only if the replaced
file and the new occupant still match the recorded revisions. Preserve the
new occupant as well; an intervening edit or newly taken name stops the restore.

## Ordinary Move and Delete

- For a same-filesystem Move, reuse the existing batch journal's intent and
  no-replace restore checks rather than trusting a frontend path pair.
  Cross-drive Move uses a different receipt: the source recovery object and
  verified destination copy have different identities and both must be checked.
- For Delete, keep OS Trash/Recycle Bin behavior. App Undo needs an exact,
  recoverable item receipt from that operation, not a lookup by filename.
  If the platform cannot establish the receipt, do not pretend app Undo is
  possible or silently fall back to permanent deletion.

Before exposing Replace or Undo, verify interruption on either side of
publication, a concurrent change of occupant, failed sync, and app restart
with disposable files on Windows and Linux. Keep native checks in TODO.md.
