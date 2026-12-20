# Workspace visual direction

The file list is the work surface. Navigation and Details sit around it, while
menus and sheets sit above it. The blue seam on an active tab and the slim
selection rail give Wanderer a recognizable detail without adding chrome to
every row. Light is strongest in the frame and along raised edges; file names,
thumbnails, and the terminal remain quiet.

## Surface and motion rules

| Layer | Treatment |
| --- | --- |
| Frame | A wide, low-contrast highlight across the toolbar and a quieter tab strip. |
| Work surfaces | Flat file canvas, subtly lit navigation and Details, inset preview wells and terminal. Islands adds separation without changing dock behavior. |
| Controls | Small edge highlights on raised controls, separate treatment for inset inputs, and more contrast on the local primary action. |
| Menus and sheets | An opaque palette-derived surface, a clear edge, and successively stronger shadows. Content remains readable without relying on blur. |

Use the existing palette for text, data and state colors. Derive decorative
light, shadow, and depth from it rather than adding a second set of theme values.
Use a short press, a slightly slower state transition, and a longer sheet or
dock arrival. Only animate existing dock geometry; don't add scroll-linked
or ambient movement to the file list or introduce motion during divider drag.

## Review checklist

- Compare list and grid in dark, light, a preset, and Custom, with Islands on and
  off. At a narrow width, check path, tabs, wrapping actions, and both Details
  and Tree. Verify selected, hovered, keyboard-focused, and drop-target items
  stay distinct.
- Open Settings, Search, Quick Preview, a context menu, a transfer sheet, ZIP
  browser and text editor. Check focus, readable text, and primary actions on
  both light and dark surfaces. Check the on/off switch by keyboard.
- Resize and rearrange panes, then show and hide Terminal. Confirm the prompt
  stays put during resize and no pane moves from an unrelated origin on reveal.
- Open split view and compare the two folder toolbars and selection states.
  With Islands off, both panes should still read as one file workspace.
- Check Windows high contrast and reduced motion, plus reduced motion on Linux.
  No native appearance or frame timing is claimed until those checks run.
