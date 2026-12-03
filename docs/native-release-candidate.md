# Native release candidate verification

This inventory was read from `main` at `13d8137c8bde8f8c5cd50959444cfea44e546875`.
The published, unsigned [v0.4.0](https://github.com/khayalsan/wanderer/releases/tag/v0.4.0)
Windows installer is from tag commit `cb21e25ebed3750e113c12ee338101edeb3de727`.
Current source has additional, unreleased navigation and large-folder behavior.
No candidate build or native interaction in this checklist has run merely because it
is listed here.

## Installed and native entry points on current main

| Behavior | Ubuntu 24.04 Tauri window | Installed Windows x64 |
| --- | --- | --- |
| Home-scoped browse, metadata, Appearance | `verify_native.py` opens a synthetic folder, changes theme/Islands, and relaunches to check persistence. | `verify_windows_installer.ps1` installs and launches the NSIS app; CDP checks browsing if available, otherwise UIA locates Studio. It does not test installed Appearance. |
| Open and Quick Preview | `verify_native_open_preview.py` checks inert markup, a 64 KB excerpt, focus, blocked scripts, and an exact OS handoff receipt. | No installed preview or OS-open interaction fixture. |
| Rename, Move, batch Move, Trash | `verify_native_file_actions.py` and `verify_native_batch.py` check collisions, bytes, partial results, confirmed recoverable Trash, and failed-Trash survival. | `verify_windows_installed_actions.mjs` tests Rename/Move through CDP when attachable; `verify_windows_uia_actions.ps1` is the installed fallback. `verify_windows_uia_batch.ps1` checks partial batch Move and bytes. Windows Trash stays disabled. |
| Tabs, typed path, Pins, sorting | `verify_native_tabs.py`, `verify_native_path_ui.py`, and `verify_native_sort_keyboard.py` cover independent tabs, native paths, pin relaunch, sorting, and keyboard selection. | `verify_windows_uia_tabs.ps1` checks independent tab navigation. The new `verify_windows_uia_navigation.ps1` is wired into the exact-candidate installer check after tabs; it is **not yet run**. It checks paths with spaces, sorting in both directions, End/Home/typeahead focus, and a pin after graceful relaunch. |
| 5,000-file windowing, tab focus after view/resize changes, internal drag-to-Move | Synthetic Chromium fixtures cover these on current source. | **Neither platform has native or installed interaction proof yet.** Existing Ubuntu/Windows entry points do not exercise the pointer drag or large-folder focus case. |

`windows-installed-uia.yml` targets a historical v0.3.0 installer, so its result is
not evidence for a new candidate SHA. New Folder and Copy/Duplicate remain outside
current main; their draft fixtures are not part of this gate.

## Freeze the release candidate before building

1. When the release scope and native test window are set, put the next version
   and its dated changelog on `main`. Run `python3 scripts/release_version.py` from
   that checkout to validate version consistency and release notes. Confirm the
   corresponding `v<version>` tag and release do not already exist.
2. Record the full SHA of that versioned commit. Use it for both platforms and
   record the Windows installer checksum. If the candidate or version changes,
   the old artifact is not the next release's installer.

Building the current development version can still answer engineering questions,
but do not reuse that installer after a version bump. The Windows preview embeds
the version in the package and filename. The hosted publisher only reuses a
successful preview from this repository and the exact same `main` SHA. It
cannot reuse a locally built installer through its hosted run ID input.

## One deliberate pass per platform

After freezing the candidate, verify that both workflows check out its SHA.
Dispatch each **once** with that SHA when hosted runs are approved; do not use
routine PR activity or a previous installer as a substitute. The Windows run
below creates only a private preview artifact. It does not publish a release.

```sh
git fetch origin main
candidate_sha=$(git rev-parse origin/main)
gh workflow run native-pr.yml --ref main -f expected_sha="$candidate_sha"
gh workflow run windows-preview.yml --ref main -f expected_sha="$candidate_sha" -f publish_release=false
```

The manual workflows reject a checkout that differs from `expected_sha`. Record
the two run IDs, checked-out SHA, exact commands, Windows installer artifact name
and checksum, and any failed control or platform prerequisite. The Ubuntu job
builds a debug Tauri binary and drives its real window under Xvfb with
`tauri-driver`; it does **not** install an Ubuntu package. The Windows job runs
Rust fixture tests, builds an unsigned x64 NSIS installer, silently installs it
for an isolated runner user, and drives the installed UI with a synthetic `HOME`.
The new Windows Path/Pins/sorting UIA step needs its first Windows execution; a
local PowerShell parser and Windows UIA runtime are unavailable in this cloud.

Before release publication, use those exact candidate builds for a separate
native interaction review on **both** platforms:

1. Open a synthetic folder of at least 5,000 regular files. In tab A select a
   named file near item 3,000, switch to B, change list to wide grid, then return
   from B's canvas. Confirm A mounts the same selected item, brings it fully into
   view, and restores focus. Repeat grid to list, resize, exact same-layout scroll,
   and a removed file. Check a screen reader's position and set size for mounted
   options. No current native fixture automates this review.
2. Drag selected synthetic regular files within Home onto a visible folder.
   Check the target cue, zero filesystem mutations before **Move here**, Escape
   and tab-switch cancellation, source-row eviction during scroll, and a fresh
   drag. Confirm no-overwrite and per-item partial results after deliberate
   confirmation. No current native fixture automates pointer drag; browser mock
   results alone do not close this gate.
3. Verify keyboard Move still works, themes/Islands and narrow layout remain
   usable, and no real home files are used. Keep unsupported Windows Trash hidden.

`python3 scripts/verify_tab_view_focus.py`, `verify_windowed_large_folder.py`,
and `verify_internal_move_drop_demo.py` provide the comparable synthetic browser
cases. They are useful regressions, not native or installed-app evidence. Do not
publish a new installer until the native review, the installed Windows test step,
and exact-artifact provenance are complete.

## Local checks available before dispatch

With Node 24, Chromium, Playwright, and a Vite server on port 1461, run:

```sh
npm ci
npm run build
node --test scripts/verify_tab_navigation.mjs scripts/verify_sort_entries.mjs scripts/verify_pin_labels.mjs
python3 scripts/verify_ci_events.py
WANDERER_DEMO_URL=http://127.0.0.1:1461/ python3 scripts/verify_tab_view_focus.py
```

The complete synthetic browser suite can use that URL. These local checks cannot
compile Tauri or parse/run the new PowerShell UIA fixture in this cloud because
`rustc`, `cargo`, and `pwsh` are absent. Do not describe them as native tests.
