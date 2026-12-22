# Wanderer 1.5 appearance transfer
GPUI has a model for reviewing the appearance subset of an explicit 1.5 transfer document. A Linux-only backend can review one explicitly selected local .json path. On Linux, open Settings → Appearance → Import appearance, enter the absolute transfer path, and choose Review file. A separate Apply appearance can create initial settings when none exist. There is no 1.x exporter, replacement/backup path, or Windows reader or writer. The released 1.5 app does not produce this file; an approved exporter in the old app must read only its own selected native appearance/brand keys after the user requests export. Do not read or copy live WebView storage from GPUI.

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

The Linux reader binds one absolute path under a checked local parent, rejects links, aliases, nonregular items and reserved recovery paths, reads no more than 32 KiB, then verifies the original file and exact visible path again. It does not look for old profiles or defaults. The destination is independent of the selected input: the existing native Appearance Store can prepare an explicitly reviewed initial import only when appearance.json is absent in its exact checked local, owner-controlled settings folder. Prepare writes nothing. A distinct confirmed Apply consumes the short-lived review, shares the existing appearance.lock and publishes complete owner-only settings without replacing anything. This assumes native cooperating writers use the same live lock under the reviewed, trusted owner-controlled ancestry (no writable group/other), not that a same-UID editor or administrator cannot relocate a profile or ignore its lock. No backup is needed for an absent file; existing files, including malformed files, are refused rather than replaced. A separate post-publication uncertainty result advises verification, not retries or rollback. Typing a path alone does not read it. Cancel and Review do not write. Only a distinct Apply starts creation, never startup or session restore. A verified create updates the native appearance controller without a second save.
