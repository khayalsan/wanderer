# Wanderer 1.3 roadmap

Wanderer 1.2.0 is the development milestone for cross-drive Move and copy-only
desktop drag-out. This roadmap tracks the next milestone, not shipped features.

1. **Open with the system.** Let ordinary files, including media and office
   documents, open through their OS associations. Add **Open With**. Keep the
   existing path checks and separate behavior for executable files and links.
2. **System clipboard.** Add Cut, Copy and Paste for files, folders and mixed
   selections. Make copying between Wanderer and the system file manager feel
   the same on Windows and Linux.
3. **Transfers and split view.** Give transfers one predictable progress and
   conflict UI with Skip, Replace and Keep both. Keep replacement explicit and
   [recoverable](transfer-recovery.md). Add Undo for ordinary moves and deletes, then let users browse
   two independent folders and transfer between them. Start with explicit
   **Copy to Other Pane** and **Move to Other Pane** actions tied to the
   destination pane’s committed folder. Native desktop drops in split view
   must use the actual drop point, not the focused pane; keep them unavailable
   there until both platforms can resolve the drop target.
4. **Preview and search.** Extend Space previews to PDFs, media and more image
   types. Step through adjacent files without closing Preview. Add an explicit
   current-folder-and-subfolders search alongside indexed system search.
5. **Later parity.** Batch rename with review, richer Properties, removable
   drives, and network locations. Cloud provider integration can wait.

Target equivalent Windows and Linux workflows. Keep 1.2 native verification
separate from this roadmap; do not treat an untested build as release-ready.
