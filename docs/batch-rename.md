# Batch rename

In the main file pane on Windows or Linux, select multiple regular files in
one folder. Choose **Batch rename** from the file menu or press F2. Single-file
F2 is unchanged.

Find replaces literal text. Prefix and suffix go before the original
extension by default; turn off **Keep extensions** if you want to edit the full
name. Numbering appends a counter in the same order the files appear in the
pane. Hidden files with no second dot have no separate extension. File names
that do not change stay untouched.

The preview marks invalid, duplicate, occupied, and case-only names. Change
the rule before continuing; there is no swap, temporary-name, or overwrite
mode. One review covers up to 256 files, matching the existing native batch
review limit. A fresh native review captures the current file and folder
identities. The review is single use and expires after five minutes. A file
that changes or a name that becomes occupied before execution is not renamed.
After an uncertain publish, the result includes both paths and stops the
remaining items.

**Undo rename** is a same-session operation built on the current native batch
receipt. It restores only verified results if the file identity and revision
still match and its original name is free. Do not claim a whole batch
succeeded when an item failed or could not be verified. Batch rename does not
persist an Undo offer after restarting Wanderer.

## Native review checklist

- Select IMG_01.PNG, IMG_02.png, and .env in a disposable folder. Check prefix,
  suffix, literal replacement, number order based on sorting, preserved
  extension case, and no-op rows. Enable extension editing separately.
- Try duplicate, occupied, reserved, case-only, and overlong names; no rename
  should start. Create the planned target after review, then apply; the
  existing target must remain unchanged.
- Replace or modify one reviewed source before applying. It must remain in
  place, and unrelated verified outcomes must be reported individually.
- Check Undo after a full and a partial batch; recreate one original name
  first and confirm it is not replaced. Check that tags follow only verified
  changes and remain available after Undo.
- Use keyboard selection, F2, the file context menu, Escape, and an outside
  click. Check focus return and that no second submission can start while busy.
- On Linux exercise a local filesystem with stable identities and checked
  paths. On Windows include Unicode names on an ordinary local volume. These
  cases require the native app and have not been run in this source pass.
