# PDF Quick Preview

On Windows or Linux, select a local PDF and press Space. Use **Previous page**
and **Next page** to browse it. The top-row arrows still browse neighboring
files, not PDF pages. **Open in default app** is available directly from the
preview, including if the preview fails.

This is an offline, visual preview, not a full viewer or editor. The renderer
draws an inert canvas: document actions, links, forms, annotations, scripting,
attachments, and text selection are not available in this view. The default
app is better for accessibility, password-protected PDFs, complex documents
and missing fonts/encodings.

## Bounds and implementation

- A dedicated command in the main window accepts only checked local regular
  files with a PDF extension and header. It reads at most 16 MiB plus a
  one-byte overflow probe and sends raw binary bytes. The Windows path uses
  the same volume-bound, no-reparse, no-write-sharing reader as image
  preview; the Linux path uses the checked regular-file descriptor and
  rejects detected changes. Both reject hard links.
- PDF.js loads on demand from the app bundle and parses in a dedicated local
  worker. The document is passed as bytes, not a URL. No external assets,
  browser PDF plug-in, generic viewer, or broad file asset protocol is used.
- A single displayed page canvas has at most four megapixels and a 3,200-pixel
  edge. The embedded-image limit is 16 million pixels. Open and page-render
  timeouts stop the preview and release the worker. These are resource bounds,
  not guarantees about rendering every valid PDF.
- Third-party component: [Mozilla PDF.js](https://github.com/mozilla/pdf.js),
  Apache-2.0. The [license](../public/licenses/pdfjs-Apache-2.0.txt) is shipped
  with the app's web assets.

## Native verification (Windows and Linux)

After a normal local build, use disposable fixtures:

- Open the same ordinary 1-page and multi-page local PDFs on Windows WebView2
  and Linux WebKitGTK, offline. Verify the first and last page controls,
  scroll, keyboard focus, and Escape. Check short and long page aspect ratios.
- From a folder containing a PNG, PDF, and text file, navigate rapidly among
  previews, change PDF pages rapidly and close while loading; verify no stale
  document/page appears and repeat opens work.
- Confirm readable errors and the default-app button for encrypted, malformed,
  oversized, unavailable, linked and renamed non-PDF files. Try replacing
  or changing a local file during the snapshot. Browser demo and text editor
  must still use their prior preview paths.
- Use an inert test document with a link and an annotation. Verify the preview
  cannot activate them and no document-triggered request is sent.
- Inspect the produced frontend bundle for the local PDF worker and license.
  No PDF library/worker request should occur on initial launch or when viewing
  an image or text file.
