# Tags on Windows

Create a tag in the Tags section of the sidebar, select a local file or folder, and toggle the tag in Details. A tag folder shows references, not copies. Selecting a reference opens its folder in Wanderer. Removing a reference or tag only changes the tag catalog.

The local app profile stores a bounded catalog. It records the item's checked local path, volume GUID and serial, Windows file ID, creation time, and kind. Numeric identity fields use strings across the JS bridge so 64-bit values stay exact. This is not shared with Explorer, other accounts, or other devices.

Wanderer checks the stored reference against the local item rather than following the path alone. It keeps checked handles during a reveal and does not hand the file to a third-party application. Tags follow in-app moves and renames, including tagged descendants of moved folders. Wanderer checks only saved tag paths and uses the folder’s old and new locations to verify each item by identity. It does not traverse the folder or guess at files moved outside the app. A different drive or replacement at the same path does not inherit a reference. Junctions, links, and volumes without stable identity are not supported. The app does not scan for moved files.

If Explorer moved or renamed an item on its original Windows volume, choose **Find** on its unavailable tag. Wanderer asks Windows to open the saved file ID, then rechecks its current path and full identity before moving the tag reference. This is on demand, not a disk scan. It depends on filesystem open-by-ID support and access to the current path. It does not find an Explorer cross-drive move, a deleted item, or an item in the Recycle Bin; a cross-drive move creates a different object and must be tagged again manually.

The first implementation is Windows-only. Native acceptance is in the main TODO checklist.
