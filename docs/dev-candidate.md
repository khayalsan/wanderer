# Wanderer dev candidate

`dev` is a manual test branch, not the released installer or a 1.0 build. Main remains unchanged by this candidate. The new New Folder, Copy, and Duplicate native commands are disabled in a normal build. Editor Save As has its own native opt-in and exclusively creates a new .txt file; it never replaces the original. Existing Rename, Move, and Linux Trash retain their prior availability. Selected Windows roots outside Home remain read only; the new writes stay inside Home.

## Start with a disposable synthetic Home

These commands are a **planned manual entry point**, not an executed verification. Use a fresh directory containing only fictional test files. Do not point `HOME` at a real profile for this pass. From the repository root:

Linux shell:

```sh
wanderer_original_home=${HOME:?}
wanderer_cargo_home=${CARGO_HOME:-$wanderer_original_home/.cargo}
wanderer_rustup_home=${RUSTUP_HOME:-$wanderer_original_home/.rustup}
wanderer_fixture=$(mktemp -d "${TMPDIR:-/tmp}/wanderer-dev-XXXXXX")
mkdir -p "$wanderer_fixture/Studio"
printf 'synthetic source bytes\n' > "$wanderer_fixture/Studio/example.txt"
printf 'Synthetic fixture retained at %s\n' "$wanderer_fixture"
HOME="$wanderer_fixture" CARGO_HOME="$wanderer_cargo_home" RUSTUP_HOME="$wanderer_rustup_home" npm run tauri -- dev --features dev-file-writes,dev-editor-save-as,dev-linux-terminal,dev-zip-writes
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
    npm run tauri -- dev --features dev-file-writes,dev-editor-save-as,dev-zip-writes,dev-windows-folder-terminal
} finally {
    if ($wandererHadHome) { $env:HOME = $wandererOriginalHome }
    else { Remove-Item Env:HOME -ErrorAction SilentlyContinue }
}
```

The comma-separated feature list is the combined manual entry point. `dev-linux-terminal` applies only on Linux and permits an explicitly opened Bash PTY dock; Windows has no embedded Bash capability. Windows `dev-windows-folder-terminal` adds an explicit folder context action that opens System32 Command Prompt (`cmd.exe /D`) in a new console using the checked folder as its working directory; it does not embed Bash or choose a custom shell. User commands in that console run with their normal OS permissions. Omit any feature to keep its respective commands unavailable: `dev-file-writes` controls New Folder/Copy/Duplicate, `dev-editor-save-as` controls exclusive text Save As, and `dev-zip-writes` controls bounded Create ZIP and single-member Extract As. Frontend state alone cannot turn them on. No installer or release uses these feature switches.

## Manual acceptance checklist

- Build and launch the exact `dev` SHA on Windows and Linux. Confirm New Folder, Copy, and Duplicate are absent without the native opt-in and present with it. Check an installed app separately before any release.
- Editor Save As: new .txt only, existing name, source link/junction or replacement, 64 KB boundary, partial write disclosure, saved-draft cache and failed-save retention. Never replace the original.
- New Folder: occupied file/folder name, concurrent same name, Home boundary, symlink/junction parent, Windows reserved names, unchanged existing bytes, tab switch and focus after refresh.
- Copy: exact source and destination bytes, occupied destination, concurrent same target, source link/junction and parent swap, locked source, partial write disclosure, selection and focus. Duplicate: next unused suffix, collisions, failure without source loss.
- ZIP writes: confirm Create ZIP/Extract As are absent without `dev-zip-writes`; use only synthetic regular files. Check exact member bytes/CRC, collisions, malformed archives, unsafe names, links/junctions, 32-file/16 MB each/64 MB total limits, staging cleanup, and no replacement. On Windows check stale listing/reopen after archive replacement, >64 MB browse-only behavior, and Explorer visibility of published files. Whole-archive extraction is unavailable.
- Linux Bash dock: confirm absent without `dev-linux-terminal`; explicitly open it with the toolbar button or Ctrl+backtick, verify fixed Home cwd, no profile startup, resizing, tab/Settings shortcuts, closing/reopening and process cleanup. User-entered commands run with their OS permissions.
- Windows folder terminal: confirm absent without `dev-windows-folder-terminal`; right-click a synthetic Home folder to launch a separate Command Prompt. Check exact cwd with spaces/non-ASCII, alias/junction/reparse and network paths rejected, folder rename/reparse races, locked folders failing closed, tab/menu focus and launch errors. No application-generated shell command is run. Linux external terminal stays unavailable.
- Sidebar Move: drag selected regular files onto available Places and Pins; reject same folder, unavailable Pin and stale tab/target. Verify no native Move until confirmation, then collision/partial results and cancellation.
- Regression: session restore, Tree isolation, selected read-only roots, context menus, foreground refresh, inline Rename, typed suggestions, list/grid and windowed selection, narrow/dark/Islands, keyboard and reduced motion.
- Do not exercise writes on personal files. Windows Trash remains disabled. Cross-app drag, embedded Windows Bash, whole-archive extraction, and release publication are outside this candidate.

All of these checks remain pending. The branch was integrated by source review only while Khayal's testing pause is active.
