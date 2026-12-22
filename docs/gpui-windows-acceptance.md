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
- In both split panes, Tab and Shift+Tab through the active pane's List,
  Grid, Find, Search subfolders, Types and Sort controls. At narrow widths,
  verify that the active pane's scoped Search stays reachable, even when its
  label is shortened to Search or the toolbar wraps. The separate Search
  this PC action must not change which folder a scoped search uses. Ctrl+Tab
  must still switch folder tabs. A menu or Find should keep its own keyboard
  input until dismissed. New folder remains gated in the Windows UI.
- In an ordinary local fixture folder, create two inert files named
  `WindowsRevealTarget.log` and `Unrelated.txt`. In that pane, set Types to
  `.txt` and Find to `Unrelated` so the log is hidden. Search subfolders for
  `WindowsRevealTarget`, then use Show in folder. Verify the log becomes a
  visual selection, only the originating pane clears its filters, and Enter
  does not launch the visually selected log. Repeat from the other pane.
  An unavailable installed Windows Search index is not a scoped-search
  failure or evidence that indexed search works.
- Save a named workspace containing a third fixture folder and a different
  Other folder. Return to the live filtered split with a selected text file.
  Open the saved workspace: existing selection, filter, and active folder
  must remain; new folder tabs should be inactive until selected, and the
  occupied Other pane should remain in place. Open the same name again (no
  duplicate tabs), then close the Other pane and reopen the saved name.
  Verify that only the empty Other slot opens the saved folder, without
  stealing focus or changing dock preferences.
- Compare the centered Details empty state and ordinary selected-file
  details in a wide and narrow window. Dark Islands should show a subtle
  upper tint on Details; Joined and light themes should remain flat.
  Check both on the actual Windows renderer; testing on a second display
  scale is separate evidence. Do not expect the Linux-only Crop action in
  Windows Quick Preview.
- In both Joined and Islands, drag Places over Details and compare the
  highlighted target with the committed drop. Repeat near the target
  boundary, at the original scale and, if available, a second display
  scale. Record the visual placement without assuming either renderer is
  wrong; the native Windows drag has not been run here.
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

## Dormant Tags identity acceptance

There is no live Tags capture in the GPUI app. Before enabling it, use a
disposable ordinary directory on an existing supported local volume as a
standard user. Record the filesystem and operating system, and require the
actual native identity probe to succeed, not just a matching filesystem name:
local NTFS with volume and file identity on Windows, or supported ext-family,
XFS, or Btrfs with filesystem identity, durable object handle, and creation
time on Linux. Do not elevate, add mounts, or use a real profile.

Capture one ordinary fixture file and directory twice from explicit live
selection, matching each durable identity. Rename an item within the fixture:
its old path should be unavailable; a fresh explicit nomination can match the
same object at the new path without automatically relinking. Put a new file
with the same bytes at the old name; it must not match. Reject linked sources,
multiple names for a regular file, and unsupported volumes rather than using
creation time, file content, or saved paths as substitute identity. Only test
reparse or cross-mount cases when suitable fixtures already exist. No saved
path hint should start a lookup or authorize selection, opening, or a write.
These are pending acceptance checks, not native results.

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

## Offline MSVC stage and Explorer shortcut smoke

This checks a local, unpacked GPUI build, not an installer or a distributable
artifact. Use a fresh standard Windows test account or a disposable VM. Keep
Defender and SmartScreen enabled. If anything is blocked, stop and record the
warning; do not allow, unblock, elevate or set exclusions. Do not touch an
actual person's profile, shortcuts, pins, Desktop or Start Menu.

From the repository root on `gpui`, use a fresh **x64 Native Tools Command
Prompt for VS** (CMD). Stay in this disposable prompt and record the commit,
Windows build and graphics adapter. Use existing stable Rust 1.100 or newer,
an already installed MSVC target and SDK, and cached locked dependencies. No
toolchain updates, downloads or installs are part of this smoke.

```cmd
git rev-parse HEAD
ver
rustc +stable -vV
rustup target list --installed --toolchain stable
where cl
where link
where rc
where mt
where dumpbin
where powershell
```

The locked GPUI Direct3D 11 renderer needs the existing SDK's `fxc.exe`. It
can find the SDK compiler even if it isn't on PATH. If lookup fails, set
`GPUI_FXC_PATH` in this prompt only to the exact already installed SDK compiler.
Linux-to-Windows debug checks may use empty shader placeholders; those cannot
paint a window. A native build must use the SDK compiler, not foreign shader
objects or a reused cross-build target.

### Build and check the staged files

Confirm `%TEMP%` is an ordinary local NTFS directory in the disposable account,
not redirected, a junction, a sync folder or a network path. Run these lines
in interactive CMD (`%G`, not `%%G`); stop on any failed command.

```cmd
set "GPUI_SMOKE_TAG="
for /f %G in ('powershell.exe -NoProfile -NonInteractive -Command "[Guid]::NewGuid().ToString()"') do set "GPUI_SMOKE_TAG=%G"
if not defined GPUI_SMOKE_TAG exit /b 1
set "GPUI_SMOKE_ROOT=%TEMP%\Wanderer GPUI Smoke %GPUI_SMOKE_TAG%"
if exist "%GPUI_SMOKE_ROOT%" exit /b 1
mkdir "%GPUI_SMOKE_ROOT%" || exit /b 1
mkdir "%GPUI_SMOKE_ROOT%\Stage" "%GPUI_SMOKE_ROOT%\Home\Fixture A" "%GPUI_SMOKE_ROOT%\Home\Fixture B" "%GPUI_SMOKE_ROOT%\LocalAppData" || exit /b 1
set "CARGO_TARGET_DIR=%GPUI_SMOKE_ROOT%\Target"
set "GPUI_SHADERS_DIR="
cargo +stable build --offline --locked --release --manifest-path gpui/Cargo.toml --target x86_64-pc-windows-msvc --features ui --bin wanderer-gpui || exit /b 1
powershell.exe -NoProfile -NonInteractive -Command "$p=Join-Path $env:CARGO_TARGET_DIR 'x86_64-pc-windows-msvc\release\build'; $s=@(Get-ChildItem -LiteralPath $p -Directory -Filter 'gpui_renderer_d3d11-*' | ForEach-Object { $out=Join-Path $_.FullName 'out'; if (Test-Path -LiteralPath $out -PathType Container) { Get-ChildItem -LiteralPath $out -Filter '*.cso' -File } }); if ($s.Count -ne 16 -or @($s | Where-Object { $_.Length -eq 0 }).Count -ne 0) { throw 'Expected 16 nonempty native GPUI shader objects' }; $s | Select-Object Name,Length" || exit /b 1
set "GPUI_BUILT_EXE=%CARGO_TARGET_DIR%\x86_64-pc-windows-msvc\release\wanderer-gpui.exe"
set "GPUI_STAGED_EXE=%GPUI_SMOKE_ROOT%\Stage\wanderer-gpui.exe"
set "GPUI_ICON_SOURCE=%CD%\src-tauri\icons\icon.ico"
set "GPUI_STAGED_ICO=%GPUI_SMOKE_ROOT%\Stage\wanderer.ico"
powershell.exe -NoProfile -NonInteractive -Command "[IO.File]::Copy($env:GPUI_BUILT_EXE,$env:GPUI_STAGED_EXE,$false); [IO.File]::Copy($env:GPUI_ICON_SOURCE,$env:GPUI_STAGED_ICO,$false)" || exit /b 1
fc /b "%GPUI_BUILT_EXE%" "%GPUI_STAGED_EXE%" || exit /b 1
dumpbin /headers "%GPUI_STAGED_EXE%" || exit /b 1
dumpbin /dependents "%GPUI_STAGED_EXE%" || exit /b 1
dumpbin /imports "%GPUI_STAGED_EXE%" || exit /b 1
mt.exe -nologo "-inputresource:%GPUI_STAGED_EXE%;#1" "-out:%GPUI_SMOKE_ROOT%\gpui-manifest.xml" || exit /b 1
type "%GPUI_SMOKE_ROOT%\gpui-manifest.xml"
```

Check x64, Windows GUI subsystem, GPUI's embedded `asInvoker` manifest with
`uiAccess=false` and per-monitor DPI awareness. Record the exact import list:
expect the Windows graphics runtime (D3D11/DXGI and platform libraries) and
check any MSVC/UCRT dependencies from this PE, not from a GNU artifact. Report
missing DLLs or an unavailable compatible adapter; don't copy system DLLs or
install a runtime. An SDK prompt can hide a runtime dependency, so the normal
Explorer run below matters.

The stock icon file above is only for a scratch shortcut. GPUI draws its in-app
logo; changing its setting does not change the PE. GPUI's current manifest
resource does not supply a Wanderer executable icon. The window `app_id` is not
a verified Windows AppUserModelID; this does not establish taskbar grouping,
pinned or executable icon behavior.

### Direct launch and local shortcut

Launch the staged file directly with a synthetic process environment. The
folder argument selects the initial folder instead of restoring the saved
session; it does not bypass preference loading.

```cmd
echo Synthetic GPUI fixture>"%GPUI_SMOKE_ROOT%\Home\Fixture A\Preview.txt"
echo Synthetic second folder>"%GPUI_SMOKE_ROOT%\Home\Fixture B\Notes.txt"
set "HOME=%GPUI_SMOKE_ROOT%\Home"
set "USERPROFILE=%GPUI_SMOKE_ROOT%\Home"
set "LOCALAPPDATA=%GPUI_SMOKE_ROOT%\LocalAppData"
start "" /wait "%GPUI_STAGED_EXE%" "%HOME%\Fixture A"
```

Verify the staged executable's process path and that `Wanderer · GPUI` paints,
opens Fixture A and Quick Previews the inert text. Close it normally. This run
uses `%LOCALAPPDATA%\wanderer-gpui` for GPUI settings. Shell Known Folders and
an already-running Explorer do **not** inherit your CMD's profile overrides;
the disposable account is required even when using scratch variables.

In that test account's Explorer, use **New → Shortcut** inside the scratch
**Stage** directory only. Create a new `Wanderer GPUI smoke.lnk`. Set its target
to the quoted absolute staged exe followed by the quoted absolute Fixture A
folder, **Start in** to Stage, and **Change Icon** to the staged
`wanderer.ico`. Read these values back in Properties, then launch the scratch
shortcut from Explorer. Verify the same staged process renders, opens Fixture
A, and shows the chosen shortcut icon in Explorer. Close normally, confirm
the fixture is unchanged, and rerun `fc /b` above. The Explorer run may use the
test account's ordinary GPUI profile. Don't pin it, register it, change an
association, edit the PE, modify registry/system settings, or touch an existing
shortcut. Close the disposable CMD to discard its temporary environment.

**Trust is separate.** A local build is not a signed distribution.
Authenticode applies to the actual Windows executable or installer; changing
a signed PE's resource invalidates the signature. The shortcut icon does not
change the PE. Tauri 1.5's updater `.sig` and versioned feed are separate from
Authenticode or SmartScreen, and are not a GPUI updater. This check does not
use signing keys, Tauri/NSIS or updater tooling, a release feed, uploads, or
GitHub Actions. It does not lift any existing native gate above.
