# Photo editing

Open a PNG or JPEG in Quick Preview and choose **Edit photo**. Drag across
the image to set a crop. Drag inside the frame to move it, or drag any
of its eight handles to resize. With **Free** selected, hold Shift while
resizing to keep the ratio the crop had when the drag started, rounded
to whole pixels. A **Ratio** preset locks both handles and pixel fields
to exact integer multiples; width and height snap to the nearest size
that fits. A quarter-turn also rotates the ratio (for example, 3:4 becomes
4:3). The pixel fields still let you place the crop precisely. **Save copy**
writes a PNG
next to the original. It never replaces an existing name. The PNG
preserves the exported pixels, including transparency, not source metadata.

Editing starts from the same bounded image as Quick Preview. An exported
PNG can be larger than the original JPEG and may exceed Quick Preview's
input byte limit; it still opens in an external image viewer.

## Native review (Windows and Linux)

- Use an asymmetric PNG with transparent pixels. Draw, move, and resize a
  crop from all eight handles, including the top-left and side midpoints.
  Verify that Free keeps the opposite edge or corner fixed and that Shift
  keeps the gesture's starting ratio to the nearest whole pixel.
- On a 600 × 800 image, select 1:2 and enter width 120 to get 120 × 240;
  a clockwise turn should show 2:1 and 240 × 120. For 3:4 enter width
  304 to get 303 × 404. Drag past each image boundary and verify the
  crop stays inside and the locked dimensions remain exact. Check that
  flips and export agree with the editor’s crop and orientation.
- Open a JPEG with EXIF orientation and verify preview and exported
  orientation agree. Confirm that the exported extension is PNG and the
  JPEG stays unchanged.
- Try saving over an existing PNG and try an invalid copy name; neither
  should modify the existing file. Check a writable folder outside Home
  and a location that denies writes.
- Use only Tab, arrow keys in the pixel fields, Enter, and Escape. Escape
  returns from editing to Quick Preview, and saving leaves the dialog
  usable without exposing its backdrop shortcuts.
