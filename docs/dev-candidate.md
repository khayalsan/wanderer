# Wanderer dev candidate

`dev` is a manual test branch, not the released installer or a 1.0 build. Main remains unchanged by this candidate. In a debug development build, New Folder, Copy/Duplicate, text editing with Windows Save and exclusive new-file Save As, ZIP writes, and the supported terminal actions are available by default. Their native commands reject calls in release builds; do not promote this defaults-only change to main or package `dev` as a release. Existing Rename, Move, and Linux Trash retain their prior availability. Windows starts in Home, but you can browse other local folders and use supported actions there. Moves, copies and ZIP extraction stay on one checked drive. Linux still uses its existing Home boundary. A disposable Home is not a Windows sandbox, so use only throwaway files for write checks.

## Start with a disposable synthetic Home

These commands are a **planned manual entry point**, not an executed verification. Use a fresh directory containing only fictional test files. Do not point `HOME` at a real profile for this pass. From the repository root, run `npm ci` after pulling changes to `package-lock.json`, then start dev:

Linux shell:

```sh
wanderer_original_home=${HOME:?}
wanderer_cargo_home=${CARGO_HOME:-$wanderer_original_home/.cargo}
wanderer_rustup_home=${RUSTUP_HOME:-$wanderer_original_home/.rustup}
wanderer_fixture=$(mktemp -d "${TMPDIR:-/tmp}/wanderer-dev-XXXXXX")
mkdir -p "$wanderer_fixture/Studio"
printf 'synthetic source bytes\n' > "$wanderer_fixture/Studio/example.txt"
printf 'Synthetic fixture retained at %s\n' "$wanderer_fixture"
HOME="$wanderer_fixture" CARGO_HOME="$wanderer_cargo_home" RUSTUP_HOME="$wanderer_rustup_home" npm run tauri dev
```

Windows PowerShell:

```powershell
$wandererHadHome = Test-Path Env:HOME
$wandererOriginalHome = if ($wandererHadHome) { (Get-Item Env:HOME).Value } else { $null }
$wandererFixture = Join-Path $env:TEMP ('wanderer-dev-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Force (Join-Path $wandererFixture 'Studio') | Out-Null
[IO.File]::WriteAllText((Join-Path $wandererFixture 'Studio\example.txt'), 'synthetic source bytes')
Write-Host "Synthetic fixture retained at $wandererFixture"
try {
    $env:HOME = $wandererFixture
    npm run tauri dev
} finally {
    if ($wandererHadHome) { $env:HOME = $wandererOriginalHome }
    else { Remove-Item Env:HOME -ErrorAction SilentlyContinue }
}
```

Plain `npm run tauri dev` uses the branch's default Cargo features and debug assertions; no feature flags are needed for the integrated candidate. The Linux dock starts Bash only when explicitly opened. On Windows, Automatic prefers checked Windows PowerShell from the system directory. Git Bash is selectable explicitly, or used by Automatic if PowerShell is unavailable. Neither shell starts before explicit Open, and both use fixed no-profile arguments. If neither executable passes native checks, the dock is unavailable. A failure after selecting a shell does not launch the other. The separate folder context action opens System32 Command Prompt (`cmd.exe /D`) in a new console with the checked folder as its working directory. User commands run with their normal OS permissions. Frontend state alone cannot enable an unavailable native command. No installer or release uses this dev candidate.

## Manual acceptance checklist

- Build and launch the exact `dev` SHA on Windows and Linux. Confirm the supported actions appear in the debug dev app and are rejected by native commands in a release build. Check an installed app separately before any release.
- Windows editor Save: save an unchanged-on-disk file; change it externally and confirm Save refuses without altering it. Check a locked file, CRLF, BOM, recovery after interrupted writes, and Save As fallback.
- Editor Save As: new .txt only, existing name, source link/junction or replacement, 64 KB boundary, partial write disclosure, saved-draft cache and failed-save retention. Never replace the original.
- New Folder: occupied file/folder name, concurrent same name, supported local Windows folder (or Home on Linux), symlink/junction parent, Windows reserved names, unchanged existing bytes, tab switch and focus after refresh.
- Copy: exact source and destination bytes, occupied destination, concurrent same target, source link/junction and parent swap, locked source, partial write disclosure, selection and focus. Duplicate: next unused suffix, collisions, failure without source loss.
- ZIP writes: use only synthetic regular files. Check exact member bytes/CRC, collisions, malformed archives, unsafe names, links/junctions, 32-file/16 MB each/64 MB total limits, staging cleanup, and no replacement. On Windows check stale listing/reopen after archive replacement, >64 MB browse-only behavior, and Explorer visibility of published files. On Windows also check Extract All into a new folder, including malformed archives and partial-output reporting; it has not been verified.
- Linux Bash dock: explicitly open it with the toolbar button or Ctrl+backtick; verify fixed Home cwd, no profile startup, resizing, tab/Settings shortcuts, closing/reopening and process cleanup. User-entered commands run with their OS permissions.
- Windows dock: use disposable Home folders with spaces/non-ASCII; verify Automatic uses PowerShell whether Git Bash is installed or not, and check explicit Git Bash selection, fixed executable paths, exact cwd, input/output, no-profile startup, close/reopen and descendant cleanup. Confirm missing/invalid executables hide the dock and a ConPTY/Job startup failure does not switch shells.
- Windows folder terminal: right-click a disposable local folder to launch a separate Command Prompt. Check exact cwd with spaces/non-ASCII, alias/junction/reparse and network paths rejected, folder rename/reparse races, locked folders failing closed, tab/menu focus and launch errors. No application-generated shell command is run. Linux external terminal stays unavailable.
- Sidebar Move: drag selected regular files onto available Places and Pins; reject same folder, unavailable Pin and stale tab/target. Verify no native Move until confirmation, then collision/partial results and cancellation.
- Regression: session restore, sidebar Tree, picker-to-tab navigation, context menus, foreground refresh, inline Rename, typed suggestions, list/grid and windowed selection, narrow/dark/Islands, keyboard and reduced motion.
- Do not exercise writes on personal files. Windows Trash remains disabled. Cross-app drag, Linux whole-archive extraction, and release publication are outside this candidate.

For an outside-Home smoke check on Windows, use two throwaway sibling folders on the same drive. Start in one, then open the other by typed path and by the picker. Right-click a supported ZIP in the second folder and choose Extract All. Cancel once and check that nothing was created. Then extract beside the ZIP. Retry with the same output name and confirm the existing folder is unchanged.

Khayal confirmed Windows dev launches after installing dependencies on `ade0f32`. The interaction, safety, and installed-app checks above are still pending.
