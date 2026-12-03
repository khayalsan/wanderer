# Context menu verification after the testing pause

The in-app menu uses the existing Open, Quick Preview, Rename, Move and
platform-gated Trash actions. It adds no filesystem command or permission.
`scripts/verify_context_menu_demo.py` is a small synthetic browser check, not
native desktop evidence.

When testing resumes, use synthetic files on the exact candidate commit:

| Case | Expected result |
| --- | --- |
| Right-click an unselected file or folder | Target only that item; Open uses existing navigation or default-app handoff. |
| Right-click one of several selected regular files | Preserve the selection; Move and, only where supported, Trash use existing batch confirmation and per-item results. |
| Mixed file/folder selection or symbolic link | Show no unsupported mutation action. Windows never exposes Trash. |
| Mixed or otherwise actionless selection | A focusable Close menu item remains available; Tab and Escape dismiss and return focus. |
| Shift+F10 and ContextMenu key | Open beside the focused file; arrows, Home/End and Enter operate the menu; Escape returns focus to its source. |
| Long folder, source row scrolls out of the viewport | Dismiss cleanly; focus falls back to the file canvas. An offscreen selected item can open a keyboard menu without a mounted row. |
| Tab switch, folder navigation, outside click and resize | Close the old menu without acting in another tab or reopening stale rows. |
| Folder refresh, filter or selection change while menu is open | Dismiss or reject activation when the folder snapshot, visible paths or exact selected paths differ; never act on a stale target. |
| Narrow window, light/dark and Islands | Menu remains within the viewport, readable and keyboard accessible. Reduced motion adds no required animation. |
| Rename, Move and Trash | Existing dialogs still require deliberate confirmation; collision and partial-result safeguards remain intact. |

Check these in the actual Tauri windows on Linux and installed Windows when
native testing resumes. No test here establishes native pointer, screen-reader
or file-action behavior.
