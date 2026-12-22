# GPUI native Windows acceptance

Status: these are native Windows checks to run, not passed results. Linux/X11
smoke and Windows GNU cross-compilation cannot replace them. Work on `gpui` with
disposable local fixtures, ideally in a clean Windows VM with Defender enabled.
Do not use production data, add antivirus exclusions, run the app elevated, or
enable a gated UI based on a cross-build.

## Build and app smoke

From **x64 Native Tools Command Prompt for VS**, in the checkout root:

```cmd
rustup update stable
rustc +stable --version
where cl
where link
cargo +stable run --locked --manifest-path gpui/Cargo.toml --features ui
```

Rust must be 1.100 or newer. Use two local fixture folders containing ordinary
text files. Open them in a split: verify independent navigation, selection, List
and Grid, Ctrl+scroll, sorting, Type and Compare menus. Check both a light and
dark theme and restart to verify the theme and workspace restore. Try the existing
Windows **Open With** on a disposable text file; cancel once, then verify the
intended app receives that file without changing the default association. This is
separate from default-open and the Linux-only terminal and ZIP extraction UI.

## Current native UI checks

- In a split, Ctrl+click a second fixture and Shift+click a range in one pane.
  Verify Details counts the selection, the other pane does not change, and
  Enter does not open a multi-selection. A plain click should restore normal
  single-file Quick Preview and Open With behavior.
- Tab and Shift+Tab through the active pane's List, Grid, Find, Type and
  Sort controls. Ctrl+Tab must still switch folder tabs. A menu or Find should
  keep its own keyboard input until dismissed.
- In Settings → Themes → Custom, preview four identifiable hex colors. Cancel
  once and verify the existing theme; reopen, enter an invalid value, and
  verify Save is unavailable. Save a valid palette, confirm it after restart,
  choose a named theme and verify the saved Custom values are still in the editor.
  Do not use a real existing profile for this check.

## Checked backends

Run these from the same prompt. Record the OS build, commit, toolchain, pass/fail
and exact failures. An unsupported OS or unavailable feature is not a pass.

```cmd
cargo +stable test --locked --manifest-path gpui/Cargo.toml --lib windows_batch_review::tests -- --test-threads=1
cargo +stable test --locked --manifest-path gpui/Cargo.toml --lib new_folder::tests -- --test-threads=1
cargo +stable test --locked --manifest-path gpui/Cargo.toml --lib terminal_windows_pty::tests -- --test-threads=1
```

- **Batch Rename:** check same-folder updates, refusal after source changes or
  destination conflicts, and the private journal. Windows UI remains preview-only.
- **New Folder:** check exclusive creation and collision preservation. The
  native button remains unavailable on Windows until verification.
- **ConPTY:** check checked startup folder, owner-bound I/O, actual resize, drain,
  and process exit or job teardown. Separately verify descendant cleanup, reopen
  while an older session closes, and supported Windows versions before adding a pane.

## Explicit default Open and clipboard fixtures

Create a disposable real local `.txt` using Notepad with exactly this line:
`Wanderer default-open fixture.` Save as UTF-8 without BOM. Do not set a new
default editor for the test. Use the fixture’s absolute drive-letter path in CMD:

```cmd
set "WANDERER_DEFAULT_OPEN_FIXTURE=C:\path to disposable fixtures\Default open.txt"
cargo +stable test --locked --manifest-path gpui/Cargo.toml --lib native_default_open_of_inert_text_fixture -- --ignored --test-threads=1
set "WANDERER_DEFAULT_OPEN_FIXTURE="
```

A passing assertion establishes Shell acceptance, not a visible editor. Observe
that the existing default editor opens that exact file, no chooser appears, and
there was no write or association change. The GPUI default Open action remains
gated.

Using Explorer, select a separate disposable ordinary local file and press
Ctrl+C. In the same desktop session, use its exact drive-letter path and run:

```cmd
set "WANDERER_TEST_FILE_CLIPBOARD=C:\path to disposable fixtures\Clipboard sample.txt"
cargo +stable test --locked --manifest-path gpui/Cargo.toml --lib native_explorer_fixture_is_read_without_changing_the_clipboard -- --ignored --test-threads=1
set "WANDERER_TEST_FILE_CLIPBOARD="
```

The test reads the file list twice and verifies the same exact checked path and
unchanged clipboard owner/sequence. Do not copy another item while it runs.
This check does not enable clipboard writes or file Cut/Copy/Paste in GPUI.
