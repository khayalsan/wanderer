# Wanderer interface direction

**Use scene.** A person scanning and opening local folders during long desktop sessions, in either bright or dim ambient light. System follows the operating system's light or dark preference by default; explicit palettes remain independent of that preference.

**Shell choice.** Two layouts were considered: a floating command bar above a large canvas, and a continuous top toolbar with a three-region split. The integrated toolbar was chosen because history, location, and current-folder find stay in one predictable line while the files keep the largest region. Places folds away; details folds away. At narrow widths Places becomes an icon rail and Details becomes a temporary overlay.

**Visual system.** Cool slate surfaces frame a white or charcoal file canvas. Blue is reserved for navigation, selection, and focus. System type, small labels, and tabular metadata preserve scan speed. The app icon is original vector artwork in `assets/wanderer-icon.svg`; toolbar and file symbols are authored SVG paths.

**Appearance extension.** Islands is an independent, initially off composition setting. It places only Places, the file canvas, and Details on subtly separated rounded surfaces over a quieter frame, following [JetBrains' Islands composition](https://blog.jetbrains.com/platform/2025/12/meet-the-islands-theme-the-new-default-look-for-jetbrains-ides/) without borrowing IDE tabs or branding. The edge-to-edge shell remains when off. Light and Dark retain the original cool slate identity; Linen uses warm paper and amber, and Lagoon uses deep teal. The same semantic color tokens cover controls, selection, metadata, and the settings dialog. Preferences live in local webview storage and never alter folder data.

**Motion.** Sidebar and inspector changes use short continuous transitions, with immediate press feedback. No input waits for a transition. Reduced-motion preference removes positional movement and loading spin. Focus, selection, labels, and state copy carry meaning without animation.

**Reference interpretation.** [SearchBrowser](https://searchbrowser.app/) informed the folding navigation column and restrained chrome. Its brand, paintings, and browser controls were not reused. [Apple's Motion guidance](https://developer.apple.com/design/human-interface-guidelines/motion.md), [Sidebars](https://developer.apple.com/design/human-interface-guidelines/sidebars.md), and [Toolbars](https://developer.apple.com/design/human-interface-guidelines/toolbars.md) guided familiar placement, brief feedback, and cancelable reveals.
