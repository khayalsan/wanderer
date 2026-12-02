$ErrorActionPreference = 'Stop'

$bundle = @(Get-ChildItem 'src-tauri/target/x86_64-pc-windows-msvc/release/bundle/nsis/*.exe' -ErrorAction Stop)
if ($bundle.Count -ne 1) { throw "Expected one NSIS installer, found $($bundle.Count)" }
$installer = $bundle[0]
Write-Host "Installing $($installer.Name) silently for the current runner user"
$setup = Start-Process -FilePath $installer.FullName -ArgumentList '/S' -Wait -PassThru
if ($setup.ExitCode -ne 0) { throw "NSIS install failed with exit code $($setup.ExitCode)" }

$entry = Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*' -ErrorAction SilentlyContinue |
  Where-Object { $_.DisplayName -eq 'Wanderer' } | Select-Object -First 1
if (-not $entry) { throw 'Installed Wanderer is missing from the current-user uninstall registry' }
Write-Host "Registered product name: $($entry.DisplayName)"
$installDirectory = $entry.InstallLocation
if ($installDirectory) { $installDirectory = $installDirectory.Trim('"') }
if (-not $installDirectory -and $entry.UninstallString) {
  $uninstaller = $entry.UninstallString.Trim('"')
  $installDirectory = Split-Path $uninstaller -Parent
}
if (-not $installDirectory) { throw 'Could not resolve installed application directory' }
$installedExe = Join-Path $installDirectory 'Wanderer.exe'
if (-not (Test-Path -LiteralPath $installedExe -PathType Leaf)) { throw "Installed executable not found: $installedExe" }

$fixture = Join-Path $env:TEMP ('WandererInstalled-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path (Join-Path $fixture 'Studio') -Force | Out-Null
[IO.File]::WriteAllText((Join-Path $fixture 'Studio\fictional élan.txt'), 'synthetic installed-app fixture')
$previousHome = $env:HOME
$env:HOME = $fixture
$app = Start-Process -FilePath $installedExe -PassThru
try {
  $deadline = (Get-Date).AddSeconds(45)
  do {
    Start-Sleep -Milliseconds 500
    $app.Refresh()
    if ($app.HasExited) { throw "Installed Wanderer exited with code $($app.ExitCode) before showing a window" }
    if ($app.MainWindowHandle -ne 0 -and $app.MainWindowTitle -eq 'Wanderer') { break }
  } while ((Get-Date) -lt $deadline)
  if ($app.MainWindowHandle -eq 0 -or $app.MainWindowTitle -ne 'Wanderer') {
    throw "Installed app did not show the expected Wanderer window (observed '$($app.MainWindowTitle)')"
  }
  Write-Host "PASS: installed executable opened a window titled $($app.MainWindowTitle)"
} finally {
  if (-not $app.HasExited) { & taskkill.exe /PID $app.Id /T /F | Out-Null }
  $env:HOME = $previousHome
  Remove-Item -LiteralPath $fixture -Recurse -Force
}


