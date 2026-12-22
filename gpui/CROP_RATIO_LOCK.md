# Crop ratio editing scope

The checked Linux/X11 original Crop editor offers nine persistent ratio presets. **Fit once** still fits the current rectangle without a lock. **Lock ratio** constrains later whole-pixel width/height changes and the existing checked draw/resize gestures. **Free** removes the lock without moving the rectangle. This is local to one Crop editor; there is no saved setting.

While typing into a locked field, the original text remains in the input and the fitted rectangle can preview separately. Tab and Enter commit the rounded width/height pair if valid. Invalid or unfinished values cannot start Review. An accepted pointer release commits; pending pointer movement does not. Free gestures, including existing modifier behavior, are unchanged. In particular this patch does not add the 1.5 Free+Shift temporary aspect gesture.

The transformed view only displays the ratio. Odd turns, including diagonal reflections, transpose its label; no fields or handles are editable in that view. Returning to the original restores its existing bounds, lock, and filename. The review worker receives only the exact validated untagged rectangle. Original-file provenance, measured paint, cancellation and separate confirmation are unchanged. This scope makes no Windows/Wayland runtime or packaging claim.
