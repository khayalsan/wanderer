param([string]$InstallerPath, [switch]$RequireUiaActions, [switch]$RequireBatchActions, [switch]$RequireTabs, [switch]$RequireNavigation)

$ErrorActionPreference = 'Stop'

$bundle = if ($InstallerPath) { @(Get-Item -LiteralPath $InstallerPath -ErrorAction Stop) } else {
  @(Get-ChildItem 'src-tauri/target/x86_64-pc-windows-msvc/release/bundle/nsis/*.exe' -ErrorAction Stop)
}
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
[IO.Directory]::CreateDirectory((Join-Path $fixture 'Studio\Archive')) | Out-Null
[IO.File]::WriteAllText((Join-Path $fixture 'Studio\fictional élan.txt'), 'synthetic installed-app fixture')
[IO.File]::WriteAllText((Join-Path $fixture 'Studio\Existing.txt'), 'existing bytes')
[IO.File]::WriteAllText((Join-Path $fixture 'Studio\batch-one.txt'), 'one synthetic bytes')
[IO.File]::WriteAllText((Join-Path $fixture 'Studio\batch-Existing.txt'), 'collision source bytes')
[IO.File]::WriteAllText((Join-Path $fixture 'Studio\batch-three.txt'), 'three synthetic bytes')
[IO.File]::WriteAllText((Join-Path $fixture 'Studio\copy-fixture.txt'), 'exact synthetic copy bytes')
[IO.File]::WriteAllText((Join-Path $fixture 'Studio\Archive\batch-Existing.txt'), 'collision destination bytes')
$sortLab = Join-Path $fixture 'Studio\Sort Lab'
[IO.Directory]::CreateDirectory((Join-Path $sortLab 'Alpha')) | Out-Null
[IO.Directory]::CreateDirectory((Join-Path $sortLab 'Bravo')) | Out-Null
[IO.File]::WriteAllText((Join-Path $sortLab 'small.txt'), 'one')
[IO.File]::WriteAllText((Join-Path $sortLab 'large.txt'), 'larger synthetic content')
$previousHome = $env:HOME
$previousWebViewArgs = $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS
$env:HOME = $fixture
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--remote-debugging-port=9222 --remote-allow-origins=*'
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
  & "$PSScriptRoot/verify_windows_uia_copy.ps1" -WindowHandle $app.MainWindowHandle -FixturePath $fixture
  & node scripts/verify_windows_installed_actions.mjs $fixture 9222
  if ($LASTEXITCODE -eq 2) {
    if ($RequireUiaActions) { Write-Host 'WebView2 CDP unavailable; verifying installed file actions through UI Automation' }
    else { Write-Warning 'Installed Windows file actions remain unverified: WebView2 CDP target unavailable' }
    try {
      Add-Type -AssemblyName UIAutomationClient
      Add-Type -AssemblyName UIAutomationTypes
      $root = [System.Windows.Automation.AutomationElement]::FromHandle([IntPtr]$app.MainWindowHandle)
      $seen = $false
      $uiDeadline = (Get-Date).AddSeconds(12)
      do {
        $elements = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
        foreach ($element in $elements) {
          if ($element.Current.Name -match '^Studio(,|$)') { $seen = $true; break }
        }
        if (-not $seen) { Start-Sleep -Milliseconds 300 }
      } while (-not $seen -and (Get-Date) -lt $uiDeadline)
      if ($seen) {
        Write-Host 'PASS: installed Windows UI displayed the synthetic Studio folder through UI Automation'
      }
      else { Write-Warning 'Installed UI Automation did not expose the synthetic folder' }
    } catch {
      Write-Warning "Installed UI Automation was unavailable on this runner: $_"
    }
    if ($RequireUiaActions) {
      if (-not $seen) { throw 'Installed UIA file-action check cannot locate the synthetic Studio folder' }
      & "$PSScriptRoot/verify_windows_uia_actions.ps1" -WindowHandle $app.MainWindowHandle -FixturePath $fixture
    }
  } elseif ($LASTEXITCODE -ne 0) {
    throw "Installed Windows UI check failed with exit code $LASTEXITCODE"
  }
  if ($RequireBatchActions) {
    & "$PSScriptRoot/verify_windows_uia_batch.ps1" -WindowHandle $app.MainWindowHandle -FixturePath $fixture
  }
  if ($RequireTabs) {
    & "$PSScriptRoot/verify_windows_uia_tabs.ps1" -WindowHandle $app.MainWindowHandle -FixturePath $fixture
  }
  if ($RequireNavigation) {
    # Run last: this fixture gracefully relaunches the installed app to verify Pins.
    & "$PSScriptRoot/verify_windows_uia_navigation.ps1" -WindowHandle $app.MainWindowHandle -AppProcessId $app.Id -InstalledExe $installedExe -FixturePath $fixture
  }
} finally {
  if (-not $app.HasExited) { & taskkill.exe /PID $app.Id /T /F | Out-Null }
  $env:HOME = $previousHome
  $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = $previousWebViewArgs
  Remove-Item -LiteralPath $fixture -Recurse -Force
}


