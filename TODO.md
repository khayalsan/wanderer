# To be tested

- On Windows and Linux, use Move on one regular file to a same-drive folder without changing its name. Right-click the file pane and choose Undo last move. Confirm Undo restores the file and tags; an edited destination or a new file at the old path must block restoration. Check that ordinary Move still works without Undo where a receipt cannot be prepared, and never retries after an unverified move.

- Search subfolders: try mixed-case names and literal brackets in nested Windows and Linux folders, hidden entries with Show hidden on and off, unreadable branches, and a link to another drive. Confirm bounded searches show incomplete status, Show in folder selects a still-present match without opening it, and closed or stale searches do not change the active tab. Find in folder and indexed search stay separate.

- Quick Preview navigation on Windows and Linux: open a PNG/JPEG or supported text file in a sorted, filtered folder containing a link, subfolder, and unsupported file. Use both header buttons and Left/Right; follow visible order, skip ineligible entries, and stop at either end. Hold a key and reverse direction while images load; only the final item should appear. Check a broken image reports an error without trapping navigation, then press Escape and verify focus and selection return to the original file or Quick Preview button.

- Popups: click just outside the edge, then farther away. Only the second click should dismiss. A right-click or a drag that starts inside should leave the popup open. Repeat with a native dialog (Search or Merge), a busy transfer, and the editor with unsaved changes.

- Default apps and Open With on Windows and Linux: open MP4, MP3, DOCX, and a registered custom document; choose a second installed app once and confirm the default is unchanged. Try Unicode and spaced names, cancel the chooser, remove the file, and check a link or script is refused. On Windows verify the chooser can open volume-bound paths and local EXE still opens via Windows. ZIP double-click still opens Wanderer’s archive browser.

- System Copy/Paste: exchange files, folders, and mixed selections with Explorer, Nautilus, Dolphin, and Thunar. Verify Ctrl+C/Ctrl+V and menus, text clipboard unaffected by Paste, invalid source identities rejected, no overwrite on collisions, and Cancel leaves originals unchanged. Pasting a foreign Cut copies rather than moves.

- System Cut/Paste: use Ctrl+X/Ctrl+V and the menus for a file, a folder with tagged descendants, and a mixed selection on the same drive. Check Cancel, a taken name, clipboard replacement during review, replaced sources, and a partial move. Confirm the originals stay until approval, a completed cut clears only its own clipboard, and no destination is overwritten. Verify pasting onto another drive leaves the sources in place, and that Explorer/Nautilus/Dolphin/Thunar see Cut exports as copies.

- Stable transfer review: review disposable selection A, then drop B before and after the review is ready, including an oversized B. A’s destination, items and conflict choice should stay fixed. Confirm only A transfers. After Cancel or dismissing an expired review, B can start a fresh review. Repeat with A from an owned Cut.

- Linux staged copy: try a rejected folder followed by a valid item in the same selection. With disposable files, also check a taken target, interrupted writes, and a changed staging entry. A verified copy should publish only complete data; an uncertain outcome should identify where to check and leave originals in place.

- Transfer conflicts: paste or drop duplicate file and folder names. Verify Skip is the default, Keep both chooses an unused numbered name, and a late collision does not overwrite anything. Repeat with owned Cut; tags should follow the actual new path and skipped originals should stay in place.

- Transfer progress: paste or drop several disposable files and a large folder. Check the active item and count, that verification does not show a completed bar while still running, and that progress disappears on success, interruption, or error.

- Drag out: drag beyond Wanderer’s window to Explorer on Windows or a desktop file manager on Linux. Check one file, a folder with nested content, a mixed selection, Unicode names, and a destination on another drive. Verify Copy only, source unchanged, and that the destination handles collisions. On Windows verify Explorer accepts volume-rooted paths and test a destination at the source drive root.
- Drag handoff: verify ordinary internal Move still works. Leave the window and press Escape, release outside a valid target, or bring the native drag back into Wanderer. None should open an internal Move or an incoming-copy prompt. On Linux check native Wayland and X11/XWayland separately.

- Windows breadcrumbs: open Home and a nested folder on another local drive. Check clickable ancestors, clean drive labels, Path editing, and tab switches without stale breadcrumbs.

- Theme presets: switch among Catppuccin Latte, Frappé, Macchiato, Mocha, Nord and Ember with Islands on and off. Check selection, menus, terminal colors, keyboard focus, and persistence after relaunch on Windows and Linux. Confirm Custom colors and System behavior are unchanged.

- System file manager: open a folder from its row and the current folder from blank space, on Windows and Linux. Check paths with spaces or Unicode and verify links and missing folders are refused.
- Windows Open: double-click a known local EXE and open a supported document with its associated app; check Enter, list/grid, and a normal ZIP. Confirm a missing or invalid EXE reports an error and shortcuts or scripts do not use the EXE path.

- Indexed search thumbnails: search for PNG/JPEG on Windows and Linux, scroll results, toggle thumbnails in Settings, and confirm unsupported or stale hits show a file icon.

- Embedded terminal: end the old session, open a folder outside Home with spaces or Unicode, and check `Get-Location` or `pwd`. On Windows try a second drive. Switch tabs, then hide and reopen the terminal without changing its session or shell directory.

- Cross-drive Move on Windows and Linux: files above 1 GiB, folders, mixed selections, progress/Cancel, conflicting names, recovery, and tagged descendants. See the [native checklist](docs/cross-drive-move.md).

- Linux Organize, Merge and Undo: review regular files and nested folders; use new and existing destinations; reject collisions, linked paths, different and bind-mounted filesystems, unsupported volumes, expired reviews, and replaced sources. Verify empty-source cleanup and restored mode/group; changed or occupied Undo destinations must be left untouched. Confirm interruption preserves files and the journal, and does not offer unverified Undo.

- Linux original-file Save: ordinary text inside and outside Home, preserve BOM/CRLF and mode, save twice, then try stale content, external replacement, hard links, ACLs/xattrs, read-only paths, unsupported filesystem, and interrupted publication. If a concurrent replacement is detected after exchange, verify the displaced copy is reachable at the reported recovery path.

- Linux outside-Home browsing: File System, removable mounts, path bar, parent navigation, Tree, Pins, and tab restore. Check a denied folder and a symlink separately.
- Linux outside-Home writes: New Folder, Rename, same-filesystem file and mixed-folder Move, Copy, and Duplicate. Check conflicts, denied folders, symlink ancestry, and an unsupported filesystem.
- Linux outside-Home Trash: move a disposable file on the Home filesystem to Trash and restore it. On another mount without a safe Trash destination, confirm the file stays put.
- Linux outside Home: text and image previews, default-app open, desktop terminal, Save As, ZIP browsing, Compress, Extract As, and Extract All. Check access errors, collisions, symlinks, and removable media.

- Linux Extract All: ZIP context menu and browser, nested folders and empty directories, exact contents, alternate destination, existing output name, stale/replaced ZIP, malformed late member, oversized ZIP, and linked destination. Confirm no output on preflight failures and no overwrite on interruption.

- Linux drag-to-Move: nonempty folder, mixed items, list/grid and Places/Tree destinations, cancel, collisions, symlink/descendant refusal, and a different mount. Verify no item is overwritten.

- Linux Open in Terminal: folder row and blank space, correct working directory with spaces and Unicode, desktop default via xdg-terminal-exec, installed fallback, and no launcher present.

- Linux pane resize: sweep dividers over rows and headings, resize the compact terminal, release or cancel, and confirm text colors stay steady and terminal size settles without losing input or scrollback.

- Linux thumbnails: portrait and EXIF-rotated photos in list and grid, crisp Details, Settings switch, sparse and large folders, and rapid tab switches.

- Linux Quick Preview: open small PNG/JPEG files (including uppercase extensions); reject oversized, malformed, animated PNG and symlinks; preview an ordinary PNG outside Home. Check regular text previews and Windows image previews remain unchanged.

- Details: PNG, JPEG and other known binary files should not show Edit text. TXT, SVG and extensionless text still can be edited; preview and file actions still work. Check action labels have no trailing ellipses for single or mixed selections.

- Linux file-manager drops: on X11 and Wayland, use disposable files and nested folders from Nautilus, Dolphin or Thunar. Test Cancel, copy-only modifiers, duplicates, already-taken names, stale review, linked items, nested mounts, and dropping a folder into itself (including aliases). Confirm no originals change, files match, blocked views refuse drops, limits and per-item failures display correctly, and an interrupted copy never publishes partial data. Check regular Wanderer drag and WebView navigation remain unchanged.

- Linux indexed search: verify absent plocate, missing index, no matches, mixed-case names, literal wildcard syntax, inaccessible and stale index entries, 50-result cap, and Show in folder after a result has been renamed or replaced. Find in folder must still work without plocate.

- Linux tags: use disposable ext4/XFS and Btrfs files and folders; verify mixed tagging, restart/remount persistence, folder moves with tagged descendants, similar path prefixes, Organize/Merge/Undo, and Details images. External moves without a native identity match, replacements, symlinks, hard links, Btrfs snapshots and unsupported mounts must not inherit the original tag or supply its thumbnail.

- Tagged items: right-click a row or press Shift+F10. Check arrow-key navigation, Escape, Show in folder, Find moved item, and Remove tag without deleting the file. Normal file menus should no longer show trailing ellipses.

- Merge cleanup: merge disposable sibling folders into an existing and a new destination. Fully emptied sources should disappear; sources with conflicts and the destination stay. Undo should recreate each removed source, restore untouched items, and refuse to reuse an occupied source name.

- Delete: use disposable files, a folder with children, and a mixed selection. Cancel first, then confirm and restore from the Windows Recycle Bin or Linux Trash. Check per-item errors with a locked or replaced item, and verify a volume without recycling leaves originals intact.

- Windows file-action sheets: check the redesigned Organize/Merge review, skipped items and Undo, Move/Copy destination picker, external drops, and ZIP create/extract. Confirm native drive prefixes are hidden in labels, checked paths still work, and narrow windows keep action buttons and keyboard focus available.

- Windows Search this PC: find an indexed file outside the current folder, a folder, and names with apostrophes, percent signs, underscores, brackets or non-ASCII letters; verify Show in folder selects the original and refuses stale results. Check empty/unindexed queries, unavailable index, keyboard focus, and that Find in folder beside New folder still filters only the current folder.

- Windows file Rename: retest the original error 87 case, a fresh file with a different name, a case-only rename, and a taken name. Verify bytes and tags stay with the renamed file. Confirm Move into another folder is unchanged.


- Windows external tag relink: Explorer rename and same-volume move, unavailable/unsupported volume, recycle bin, duplicate or replaced old path, network/reparse paths, insufficient access, drive remapping, stale replies, and no cross-drive guess. After cross-drive Move, Find must not reattach to the verified recovery original; after restoration outside Recovery, Find should reattach. A similarly named ordinary folder must not block Find.

- Windows thumbnails: toggle on/off and relaunch. Check bounded PNG/JPEG previews in list and grid at 399, 400, 401, and 1,521 entries, fast scroll and tab switches, and replacement at the same path. Check oversized, malformed, linked, or unsupported files fall back to icons, and file/thumbnail selection and dragging still work. Compare portrait and mirrored EXIF JPEG thumbnails with Quick Preview, including a normal-orientation control.

- Windows photo layout: portrait and landscape thumbnails stay above their filenames in grid at normal and narrow widths. In Details, switch between two photos, scroll a selected photo offscreen, resize the dock and verify the photo scales without stretching or cropping, then select a non-photo or turn Thumbnails off; no stale photo should remain. Check a detailed JPEG looks sharp after widening the pane and that fast selection changes never show a previous photo. Quick Preview still opens separately.

- Windows image Quick Preview: PNG/JPEG on local drives, size and dimension limits, animated or malformed images, links, stale selection, and text preview/editor parity.

- Windows Organize/Merge: context menu and focus return, rule and optional Others destinations, Include folders and folders containing an output, same-drive existing/new paths, largest-folder suggestion, intact nested folders, links, size/depth bounds and subtree edits before Undo, conflicts, stale reviews, and partial results. Verify Undo only restores unchanged files with vacant original names; keep folders intact.
- Windows Merge error 87: merge disposable sibling folders into an existing selected folder, including a loose file from the parent and a same-name conflict. Verify Move non-conflicting moves the loose file without changing either conflicting file, then Undo. Repeat with a new output folder and confirm a denied move is not labeled a name conflict.

- Windows batch results: approve Organize and Merge and confirm the app stays visible and lists each result, including partial failures. Use Undo from the results dialog and confirm restored and failed items are shown without losing the workspace.

- Windows tag badges: with Places and Details closed, open Tags… from a file’s context menu and create/apply a new tag. Select a folder and file with mixed tags, apply to both, then clear from both. Check Details badges, keyboard focus return, stale selections, and no partial changes if one target cannot be checked.

- Windows tag folders: clicking a tag shows its files and folders in the main pane, not the sidebar. Close the sidebar, open/reveal a tagged item, return with Back or Escape, and check the previous folder selection and scroll. Switch tags or tabs during a lookup; stale results must not take over the current view.

- Windows tag selection: single-click and keyboard selection stay in the tag folder, update Details, and never jump until Show in folder is chosen. Try a tagged folder and PNG/JPEG; verify list thumbnails and sharper Details previews, the Thumbnails toggle, and that a replacement at an old tagged path never supplies its pixels. Verify Show in folder also works from the row with Details closed.

- Windows virtual tags: assign/unassign files and folders, relaunch, delete tags without file changes, reveal files in place, move and rename in Wanderer and externally, verify tagged descendants, sibling names with a common prefix, and Organize/Merge Undo, replace a path with a different item, reassign a test drive letter, and check stale replies and keyboard access.

- Open Terminal from closed and after hiding it in each dock position. It should appear in its slot without flying in from the corner, and hiding should preserve the running shell.

- Split docks: resize dividers and move panes in both appearance modes. Toggle Islands with a running terminal and a custom layout; verify that only the gaps and styling change, including after relaunch. Check pointer and keyboard resizing. Dock Terminal beside Details, then above it; drag other panes to each workspace edge, including the top. Resize a pane then drag it. Its original slot should clear, the compact card should follow the cursor, and the real pane and surrounding layout should preview the proposed split at the new size. Check that releasing matches the preview and Escape or an invalid drop restores the original layout. Check reduced motion, constrained and compact layouts, migration, relaunch, Settings reset, and Terminal refit without losing the running session.

- Marquee selection: blank start, list/grid, offscreen virtual rows, scroll at both edges, Types filter, additive selection, Escape, tab/view change, resize, touch scrolling and existing file drag-to-Move.

- Selection types: multiple extensions, Ctrl/Command+A, Shift+A, Shift-click and Shift-arrow, active scope across tabs, clearing, keyboard/focus and large folders.

- Desktop update check: equal/newer release, malformed or unavailable response, rate limit, close Settings while checking, and official release link; no automatic install.

- Switch quickly across Home, deep Windows folders, and another drive; breadcrumbs must not flash Home or the previous tab’s path. Check lazy-restored tabs, Back/Forward, and foreground refresh.

- Check tab labels during foreground refresh and actual navigation; verify compact drive-root layout, typed navigation without the sidebar picker, and media glyphs across list, grid, Details, and drag.

- Enlarged transparent icon at tiny Windows taskbar and macOS Dock sizes.
- Pane motion: Tree and terminal open/close on narrow and wide windows, both Islands settings, rapid toggles, terminal dragging, and reduced motion.
- Independent Tree island: open/close while Places and files stay visible, compact layouts, both Islands settings, and keyboard focus return.
- Lazy folder tree: keyboard expansion/opening, re-expansion refresh without a row button, Retry on a failed read, matching active-folder updates, hidden items, stale reads, list-selection restoration, and large folders on native Windows and Linux.
- Windows installer install, launch, and upgrade; verify supported features without flags and exercise writes inside and outside Home.
- Home-folder browsing, tabs, typed paths, pins after restart, sorting, and keyboard navigation.
- Typed-path suggestions: Windows separators and drive-relative input, Linux literal backslashes, Up/Down/Enter/Escape, stale results, and screen readers.
- Session restore: duplicate tabs, missing folders, lazy loading, and relaunch.
- Foreground folder refresh: external add/remove, stable selection and scroll, and deferred updates while menus, drags, dialogs, or typed paths are open.
- Large folders: scrolling, bulk selection, and focus after switching tabs, views, or window sizes.
- Custom theme: edit workspace, panel, text, and accent colors with the picker and keyboard hex input. Check invalid input, low contrast, live changes, preset roundtrip, relaunch and reset. Switch Islands and confirm a running terminal recolors without losing its session or scrollback.

- Themes, Islands, narrow layouts, reduced motion, tonal focus in forced colors, and screen-reader navigation.
- Concise copy in sample, Home tree, preview, Settings, and narrow layouts; retain clear action scope and accessible labels.
- Open with default app and Quick Preview, including large text excerpts and focus return.
- ZIP browse and extraction: supported/unsupported encodings and records, malformed and oversized archives, Windows local-volume/reparse checks, and keyboard focus.
- In-session text draft: supported/unsupported and oversized files, Unicode limit, keep/discard, Escape, tab/focus return, and typing, Keep Draft, and Discard leave the original unchanged until explicit Save.
- Text Save As: exact bytes, source and parent link/junction races, existing-name no overwrite, partial-write disclosure, 64 KB limit, and draft-cache behavior.
- Context menu: right-click, Shift+F10, multi-select, Escape, and focus return.
- Folder and empty-space menus: Pin/Unpin, Refresh, no stale activation, actionless selections, hidden Tree, and narrow menu placement.
- Move conflicts: single file/folder to an occupied destination offers a different name or Cancel, batch review shows known conflicts, and a racing collision still replaces nothing.
- Rename, Move, batch Move, and drag-to-Move: confirmation, collisions, and partial results. On Windows, retest Rename and Move after the sharing fix, including a move into a parent folder and a locked source; capture any Windows error.
- Inline Rename: Enter/Escape, blur, offscreen scroll, list/grid, error placement, focus return, and screen-reader semantics.
- Confirm single-file names/icons and multi-file counts in the drag preview across themes and narrow windows.
- Trash: recoverable on Linux; unavailable on Windows.
- New Folder and Copy/Duplicate: checked folder scope, links/junctions, collisions, concurrent targets, partial copies, and exact data preservation.
- Windows drag single folder: list/grid, Places/Pins, cancel, existing-name refusal, descendant/cross-volume rejection, locked children and intact contents.
- Sidebar drag-to-Move onto available Places/Pins: hit testing, stale targets, confirmation and cancel.
- Windows context menus: Compress on selected files and Open in Terminal from empty space; verify explicit non-conflicting batch Move.
- Linux terminal in the installed build: explicit start, trusted Bash/cwd, resize, themed dock, shortcuts, rapid close/reopen, process group/job cleanup and screen readers.
- Windows PowerShell dock in the installed build: no shell picker or repeated header path, short prompt unchanged, failures still visible, Git lookup with and without Git installed, Home paths with spaces or non-ASCII, no profile, input/output, resize, close/reopen, and process cleanup.
- Terminal controls on Windows and Linux: hide and restore with the same shell and scrollback, clear display without restarting, end and reopen a fresh session, and check keyboard focus and resizing after restoring.
- Windows Terminal settings: keyboard focus, Microsoft’s WSL guide opening in the browser, and no silent installation or change to the dock shell.
- Windows folder terminal in the installed build: exact synthetic cwd, junction/alias/network rejection, rename and reparse races through process creation, locked-folder failure, focus and launch errors.
- ZIP writes: retest Windows Compress and single-member Extract As after the sharing fix, beside the archive and into another folder, with a taken output name. Verify native compile, exact bytes/CRC, malformed/oversized archives, links/junctions, concurrent collisions, staging cleanup, Linux stale listing, Windows stale revision, Explorer visibility and installed UI. Windows Extract All: nested classic ZIP, new folder/no-overwrite, filename limits, late CRC failure before writes, stale revision and partial output disclosure.
- Windows editor original Save: Windows dev compile, successful save and Ctrl+S, outside-edit and replaced-file refusal, verified recovery copy, failed-write rollback/readback, locked and linked files, CRLF/BOM preservation. Linux original Save remains unavailable.
- Reopen a kept text draft: unchanged original allows Save; an outside edit while closed allows Save As only and leaves the newer original intact. Re-keeping a conflicted draft must not restore original Save. If an oversized replacement prevents editing, copy the draft from the read-only view and verify both Save options stay unavailable.
- Windows Tree: expand two sibling folders, open one with Enter, and keep expansion and keyboard focus. If a second drive is available, switch to it and verify the Tree resets once to the new drive.
- Windows local-drive workspace: typed non-Home folder, drive roots, Home/~, permission and junction rejection, picker cancel, focus return and picker-to-tab handoff, Back/Forward, pins and reopening.
- Windows local-drive actions beyond Home: preview/open, new folder, rename, Copy/Duplicate/Move, Save As, terminal and ZIP; verify collision, alias and cross-drive rejection.
- Windows ZIP menu Extract All opens the destination form directly without writing; check Cancel, focus return, malformed and oversized archives.
- Windows installed volume binding: verify that remapping a test drive letter during Rename, Copy, ZIP publication, or editor Save never redirects a write to the newly assigned drive. Check the reported path after remapping and rejects for junctions and cross-drive moves.
- Windows Explorer-to-Wanderer drop: copy files, mixed/nested/empty folders, cancellation, cross-drive copy, occupied names, permission and partial results, encrypted items or alternate streams rejected, and source files remain unchanged.
- Internal drag: mixed files/folders to Tree, Places and Pins; reject links, descendants, stale folders and existing-name collisions.
- Windows multi-folder drag: same-type selection, Places/Pins, cancel, a partial collision, no overwrite, and actionable native error.
