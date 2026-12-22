# Wanderer 1.5 appearance transfer
GPUI has a model for reviewing the appearance subset of an explicit 1.5 transfer document. A Linux-only backend can review one explicitly selected local .json path. There is no importer UI, 1.x exporter, backup or write path yet, and Windows has no reader. The released 1.5 app does not produce this file; an approved exporter in the old app must read only its own selected native appearance/brand keys after the user requests export. Do not read or copy live WebView storage from GPUI.

Synthetic version 1 example:
```json
{
  "format": "wanderer-transfer",
  "version": 1,
  "source": "1.5.0",
  "platform": "linux",
  "appearance": {
    "theme": "catppuccin-mocha",
    "layout": "joined",
    "logo": "blue"
  }
}
```

The legacy exporter maps `wanderer.appearance.v1`'s `islands` to the literal `islands` or `joined`; the logo comes from the plain `wanderer.logoColor` ID. Omit values that weren't recorded or cannot be exported. Linux and Windows declared platforms share this appearance-only format. Source and platform are claimed labels, not verification that a particular app produced the file.

The model caps input at 32 KiB, validates the exact top-level shape/version, and rejects repeated JSON properties, including nested properties under ignored appearance fields. The only supported preferences are System or named theme, layout, and shared logo palette. Future and Custom theme IDs never pick a fallback. Unknown additional appearance fields are counted but not retained. A preview never modifies reduced motion, automatic folder sizes, or other preferences. Pins, workspaces, shortcuts, journals and all other categories are out of scope; they are not accepted as top-level transfer fields.

The Linux reader binds one absolute path under a checked local parent, rejects links, aliases, nonregular items and reserved recovery paths, reads no more than 32 KiB, then verifies the original file and exact visible path again. It does not look for old profiles or defaults. Any later picker and Apply must handle explicit selection, preview the exact changes, and approve persistence against an unchanged and verified destination with safe backup. The model does not use or confer authority to use the existing preference Store.
