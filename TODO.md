# To be tested

- ZIP browser: native Linux and Windows scope/link races, malformed and ZIP64 cases, path collisions, size limits, nested navigation, keyboard focus, and narrow layouts.
- Linux Create ZIP: exact bytes/CRC, competing archive names, source changes, O_TMPFILE/procfd link support, no overwrite, original preservation, and disabled Windows/macOS write paths.
- Linux ZIP Extract As: mixed ASCII/flagged UTF-8 Create → Browse → single Extract As, malformed headers, unsupported entries, CRC/truncation/size limits, exact bytes, occupied output, competing outputs, private staging, stale archive replacement after listing, and disabled Windows/macOS extraction.
- Windows Create ZIP development gate: compile, native Home/reparse/ADS/reserved-name and locked-source fixtures, occupied and competing targets, exact bytes/CRC, bounded reads, source changes, stage disposal/crash leftovers, Explorer visibility after publication, UI capability and focus. Normal builds keep Windows ZIP writes unavailable.
- Windows Extract As development gate: compile, archive-handle write/delete sharing, full local-header/descriptor preflight, malformed/CRC/truncation/ratio limits, occupied and competing output, exact bytes, failed-stage disposal and UI focus. Check same-path replacement and in-place mutation after listing, 64 MiB revision cutoff, stale Reopen ZIP flow, and mapped-write interference before enabling in normal builds. Linux listing/extraction revision binding remains separate.
- Whole-archive extraction remains disabled: prove a restrictive staged directory keeps partial contents out of the destination, anchor every nested write, and use renameat2 RENAME_NOREPLACE without fallback. Verify staged-directory name swaps and failure cleanup against same-user interference; never unlink an uncertain replacement. Check unsupported filesystems and crash leftovers before enabling it.

- Windows installer install, launch, and upgrade.
- Home-folder browsing, tabs, typed paths, pins after restart, sorting, and keyboard navigation.
- Large folders: scrolling, bulk selection, and focus after switching tabs, views, or window sizes.
- Themes, Islands, narrow layouts, reduced motion, and screen-reader navigation.
- Open with default app and Quick Preview, including large text excerpts and focus return.
- Context menu: right-click, Shift+F10, multi-select, Escape, and focus return.
- Rename, Move, batch Move, and drag-to-Move: confirmation, collisions, and partial results.
- Trash: recoverable on Linux; unavailable on Windows.
- New Folder and Copy/Duplicate (drafts): Home scope, links, collisions, and data preservation.
