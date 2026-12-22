# Checked Linux thumbnail decoder

The Linux UI-enabled decoder waits for one nominated ordinary local PNG or JPEG row. The narrow Linux/X11 List/Grid action below is the only ordinary viewport entry. There is no saved setting or automatic discovery. It never runs automatically, saves a thumbnail, writes metadata, or opens another file as a fallback.

The decoder reuses Details’ encoded-size, static-image and ancillary-metadata gates: 4 MiB input, at most 2,048 pixels per side and 4 MP, and no compressed PNG metadata. Its thumbnail-only reader takes the caller’s exact active folder, not a folder inferred from the row. It binds the folder and its exact direct child with no-follow metadata descriptors, checks their matching Linux mount IDs and supported local filesystem before opening the held file for data, and compares the held file and its current folder/attachment before and after decoding. Checks refuse unknown mounts without falling back to the generic preview reader; pathname metadata lookup is not a promise of no remote metadata traffic. This rejects a byte-identical replacement seen during the job; an earlier listing is not an inode receipt. Cancellation is checked during bounded reads and scaling, before and after the synchronous codec, and after the final validity check.

Output is tightly packed straight RGBA8, at most 96 pixels on the longer side. The decoder applies embedded orientation once before sizing, does not upscale, and alpha-weights color when reducing pixels so invisible colors do not fringe opaque edges. At original size the exact oriented RGBA bytes are kept. The caps are per input/frame/output, not a whole-process memory budget.

A future viewport caller must opt in explicitly, bound workers and retained bytes, and discard results when their selection, tab or viewport generation is no longer current. The thumbnail is an inert snapshot, not future proof of file identity, a cache key, or a renderer-ready BGRA surface. This work does not verify Windows decoding or renderer parity.

## Test-only painted viewport proof

The ignored Linux Browser X11 fixture can run the pure thumbnail planner on
known synthetic rows. It records each actual UniformList line's canvas
**paint**, not the renderer/measurement callback that constructs elements.
It then checks the contiguous painted range against the live measured body
and scroll offset and calculates visible lines from each line's clipped
bounds. It refuses missing or duplicate paints, deferred scrolling, unknown
geometry, and horizontally clipped bodies that cannot be represented by the
planner's full-line model.

Only the live active pane/tab, exact projection, focused window and current
paint epoch can nominate slots. The trace is just ranks/slot numbers, never
file authority. A prior witness deliberately expires on any newer paint,
even when the pane returns to indistinguishable geometry. The default observer
does not attach a renderer, cache, reader, or worker.

Use the Linux unit-test executable printed by the first command for TEST_BINARY:

```sh
cargo test --no-run --locked --manifest-path gpui/Cargo.toml --features ui --bin wanderer-gpui
python3 scripts/verify_gpui_thumbnail_viewport_x11.py TEST_BINARY "$(command -v Xvfb)" \
  "$(command -v xauth)" "$(command -v xdotool)"
```

The runner opens its own authenticated Xvfb and observes the synthetic
image candidates with inotify. No user profile or clipboard is accessed. It verifies real
scroll and resize, List/Grid and Find projection, peer isolation, pane and
tab away/back, and no candidate content opens.

## Separate test-only Grid render

Add `--render` to the Python command above (it also requires Pillow and
ImageMagick's `import`). A second opt-in in the ignored test harness enables
one fixed synthetic JPEG in the temporary private profile. F8 takes a fresh
painted nomination and admits only that ordinary currently fully visible
Grid slot; none of the other candidates are read. A single checked worker
loads the source with the existing admission and decoder; F11 separately
releases a settled result so the harness can reproducibly try releasing an
old result after a scope change. Both controls exist only in this ignored
test. There is no List thumbnail, generic automatic reader, setting, cache
or production render path.

The runner uses a 96×48 synthetic EXIF-rotated JPEG. Independent X11 pixel
capture checks the correct red top / blue bottom orientation after one
straight RGBA→BGRA conversion, the contained 16×32 image, and no changed
pixels outside that image. It checks read/open masks on only the selected
fixture photo, no reads while inactive/offscreen/on the peer or during a
measurement pass, and disposal through pane, filter, scroll, resize and
tab/navigation changes. The settled fixture result is a view snapshot, not
a durable source receipt.

## Explicit native List and Grid action (Linux/X11)

The active ordinary List or Grid folder's footer has **Preview visible images**.
One press attempts at most eight ranked local PNG/JPEG files whose entire row
or tile and icon well painted inside the actual viewport. In List, it draws
inside the existing file glyph well; the column widths and row height stay
unchanged. Both views share two worker reservations, including workers that
are still stopping after an earlier batch is canceled. A settled worker frees
capacity, but the original batch refills only after a new compatible body
paint confirms the same fully visible wells and current workspace geometry.
**Hide image previews** clears it. Scrolling or changes to the view, filter,
folder, pane, tab, window/dock geometry, focus, or starting a marquee selection
clear the batch instead of rereading files.

There is no saved setting, idle scanning, disk cache, automatic fallback, or
equivalent route for Details, Wayland or Windows. The F8/F11 private fixture
controls above are separate and not compiled into the ordinary application.

`scripts/verify_gpui_visible_images_x11.py BINARY XVFB XAUTH XDOTOOL` checks
Grid. `scripts/verify_gpui_visible_list_images_x11.py BINARY XVFB XAUTH XDOTOOL`
checks List. They run the normal Linux binary on independent authenticated
Xvfb with isolated HOME/XDG and synthetic images. xdotool, xmessage,
ImageMagick's `import`, Tesseract, and Pillow drive the real footer and check
pixels. Inotify verifies observed open/access/close cycles on nominated
sources; it does not count individual read calls or show all metadata access.
