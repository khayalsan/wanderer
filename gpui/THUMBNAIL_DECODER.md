# Checked Linux thumbnail decoder

This is a dormant decoder for a single nominated ordinary local PNG or JPEG row in the Linux UI-enabled build. It is not connected to the viewport planner or any app setting. It never runs automatically, saves a thumbnail, writes metadata, or opens another file as a fallback.

The decoder reuses the Details reader’s encoded-size, static-image and ancillary-metadata gates: 4 MiB input, at most 2,048 pixels per side and 4 MP, and no compressed PNG metadata. The reader compares the held file and the currently attached path after decoding and scaling. This rejects a byte-identical replacement seen during the job; an earlier listing is not an inode receipt. Cancellation is checked during bounded reads and scaling, before and after the synchronous codec, and after the final validity check.

Output is tightly packed straight RGBA8, at most 96 pixels on the longer side. The decoder applies embedded orientation once before sizing, does not upscale, and alpha-weights color when reducing pixels so invisible colors do not fringe opaque edges. At original size the exact oriented RGBA bytes are kept. The caps are per input/frame/output, not a whole-process memory budget.

A future viewport caller must opt in explicitly, bound workers and retained bytes, and discard results when their selection, tab or viewport generation is no longer current. The thumbnail is an inert snapshot, not future proof of file identity, a cache key, or a renderer-ready BGRA surface. This work does not verify Windows decoding or renderer parity.
