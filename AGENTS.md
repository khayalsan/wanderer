# Wanderer contributor instructions

## UI copy

Keep Wanderer’s interface quiet. If removing visible text would not change what the user understands or can do, remove it.

- Name actions and states directly. A clear heading, button, or icon label usually does not need a second line saying the same thing. Skip decorative subtitles, marketing filler, and generic reassurances such as “On this device” or “Changes are saved on this device.”
- Leave trailing ellipses off context menu and Details action labels, even when an action opens a dialog.
- Put guidance where it changes a decision. Keep meaningful errors, empty states, limits, permission boundaries, and confirmations. Say what happened and what to do next. Don’t remove a warning people need to avoid losing or replacing files.
- Keep tab labels and breadcrumbs stable during loading. Don't render temporary path text or a lone Path button before a folder is ready. Render the confirmed path and its controls together.
- Keep the file pane and tab icon visually steady during short reads. Delay loading text and use the existing status area instead of flashing a full-pane placeholder.
- Visual brevity must not remove accessible names, keyboard cues, or screen-reader status. Use an accessible label without repeating it visibly when the control is already clear.
- Before submitting UI changes, read the new and nearby text in context across the relevant menu, dialog, tooltip, or panel. Remove repeated ideas and tighten the space left behind.
