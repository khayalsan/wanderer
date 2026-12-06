# Tags on Windows

Create a tag in the Tags section of the sidebar, select a local file or folder, and toggle the tag in Details. A tag folder shows references, not copies. Selecting a reference opens its folder in Wanderer. Removing a reference or tag only changes the tag catalog.

The local app profile stores a bounded catalog. It records the item's checked local path, volume GUID and serial, Windows file ID, creation time, and kind. Numeric identity fields use strings across the JS bridge so 64-bit values stay exact. This is not shared with Explorer, other accounts, or other devices.

Wanderer checks the stored reference against the local item rather than following the path alone. It keeps checked handles during a reveal and does not hand the file to a third-party application. A directly tagged item keeps its tag after Wanderer moves or renames it if the new location contains the same checked item. Items moved outside Wanderer and tagged children of a moved folder aren’t automatically tracked; they can be tagged again at their new location. A different drive or replacement at the same path does not inherit a reference. Junctions, links, and volumes without stable identity are not supported. The app does not scan for moved files.

The first implementation is Windows-only. Native acceptance is in the main TODO checklist.
