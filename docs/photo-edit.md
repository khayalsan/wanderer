# Photo editing

Open a PNG or JPEG in Quick Preview and choose **Edit photo**. Drag across
the image to set a crop. Drag the crop frame to move it, or its lower-right
handle to resize it. The pixel fields let you set its position and exact
dimensions in the rotated or mirrored image. **Save copy** writes a PNG
next to the original. It never replaces an existing name. The PNG
preserves the exported pixels, including transparency, not source metadata.

Editing starts from the same bounded image as Quick Preview. An exported
PNG can be larger than the original JPEG and may exceed Quick Preview's
input byte limit; it still opens in an external image viewer.

## Native review (Windows and Linux)

- Use an asymmetric PNG with transparent pixels. Draw, move, and resize a
  crop, then enter exact dimensions. Rotate and flip in both directions;
  verify export dimensions and corner pixels against the editor.
- Open a JPEG with EXIF orientation and verify preview and exported
  orientation agree. Confirm that the exported extension is PNG and the
  JPEG stays unchanged.
- Try saving over an existing PNG and try an invalid copy name; neither
  should modify the existing file. Check a writable folder outside Home
  and a location that denies writes.
- Use only Tab, arrow keys in the pixel fields, Enter, and Escape. Escape
  returns from editing to Quick Preview, and saving leaves the dialog
  usable without exposing its backdrop shortcuts.
