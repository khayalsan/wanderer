param(
  [Parameter(Mandatory = $true)][long]$WindowHandle,
  [Parameter(Mandatory = $true)][int]$AppProcessId,
  [Parameter(Mandatory = $true)][string]$InstalledExe,
  [Parameter(Mandatory = $true)][string]$FixturePath
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName System.Windows.Forms
$fixture = [IO.Path]::GetFullPath($FixturePath)
$temp = [IO.Path]::GetFullPath($env:TEMP).TrimEnd('\')
if (-not $fixture.StartsWith("$temp\WandererInstalled-", [StringComparison]::OrdinalIgnoreCase)) {
  throw 'Navigation UIA requires the ephemeral synthetic home'
}
if (-not (Test-Path -LiteralPath $InstalledExe -PathType Leaf)) { throw 'Installed executable is missing' }
$lab = Join-Path $fixture 'Studio\Sort Lab'
$archive = Join-Path $fixture 'Studio\Archive'
if (-not (Test-Path -LiteralPath (Join-Path $lab 'small.txt') -PathType Leaf) -or
    -not (Test-Path -LiteralPath (Join-Path $lab 'large.txt') -PathType Leaf)) {
  throw 'Navigation UIA synthetic fixture is missing or already changed'
}
$root = [System.Windows.Automation.AutomationElement]::FromHandle([IntPtr]$WindowHandle)

function Find-Element([string]$pattern, [string]$kind, [int]$seconds = 8) {
  $deadline = (Get-Date).AddSeconds($seconds)
  do {
    $all = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
    foreach ($item in $all) {
      if ($item.Current.Name -match $pattern -and $item.Current.ControlType.ProgrammaticName -eq $kind) { return $item }
    }
    Start-Sleep -Milliseconds 200
  } while ((Get-Date) -lt $deadline)
  throw "UIA missing $pattern ($kind)"
}

function Invoke-Element($element, [string]$label) {
  $pattern = $null
  if (-not $element.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$pattern)) {
    throw "UIA $label lacks Invoke"
  }
  $pattern.Invoke()
}

function Wait-Until([scriptblock]$condition, [string]$label, [int]$seconds = 10) {
  $deadline = (Get-Date).AddSeconds($seconds)
  do {
    if (& $condition) { return }
    Start-Sleep -Milliseconds 200
  } while ((Get-Date) -lt $deadline)
  throw "Timed out waiting for $label"
}

function Open-Folder([string]$name) {
  $item = Find-Element "^$([regex]::Escape($name))(,|$)" 'ControlType.ListItem'
  Invoke-Element $item "$name folder"
  $item.SetFocus()
  [System.Windows.Forms.SendKeys]::SendWait('{ENTER}')
}

function Enter-Text($field, [string]$value, [string]$label) {
  $pattern = $null
  if (-not $field.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$pattern)) {
    throw "UIA $label lacks Value"
  }
  $field.SetFocus()
  [System.Windows.Forms.SendKeys]::SendWait('^a')
  [System.Windows.Forms.SendKeys]::SendWait($value)
  Wait-Until { $pattern.Current.Value -eq $value } "$label keyboard entry"
}

function Assert-FolderPath([string]$expected) {
  Invoke-Element (Find-Element '^Edit path ' 'ControlType.Button') 'Edit path'
  $field = Find-Element '^Folder path$' 'ControlType.Edit'
  $value = $null
  if (-not $field.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$value)) {
    throw 'UIA Folder path lacks Value'
  }
  if (-not [string]::Equals($value.Current.Value, $expected, [StringComparison]::OrdinalIgnoreCase)) {
    throw "Folder path mismatch: expected '$expected', observed '$($value.Current.Value)'"
  }
  return $field
}

function Navigate-Path([string]$from, [string]$to) {
  $field = Assert-FolderPath $from
  Enter-Text $field $to 'Folder path'
  Invoke-Element (Find-Element '^Open folder$' 'ControlType.Button') 'Open folder'
  Wait-Until { $null -eq $root.FindFirst([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.PropertyCondition]::new([System.Windows.Automation.AutomationElement]::NameProperty, 'Folder path')) } 'path editor to close'
}

function File-Names {
  $all = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
  $names = @()
  foreach ($item in $all) {
    if ($item.Current.ControlType.ProgrammaticName -eq 'ControlType.ListItem' -and $item.Current.Name -match '^(small|large)\.txt(,|$)') {
      $names += $Matches[1]
    }
  }
  return $names
}

function Assert-Selected([string]$name) {
  $item = Find-Element "^$([regex]::Escape($name))(,|$)" 'ControlType.ListItem'
  $focused = [System.Windows.Automation.AutomationElement]::FocusedElement
  if (-not $focused -or $focused.Current.Name -ne $item.Current.Name) { return $false }
  $selection = $null
  if (-not $item.TryGetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern, [ref]$selection)) {
    throw "UIA $name option lacks SelectionItem"
  }
  return $selection.Current.IsSelected
}

# Earlier installed fixtures leave the second tab in Archive. Return to Home first.
Invoke-Element (Find-Element '^Home$' 'ControlType.Button') 'Home place'
Open-Folder 'Studio'
Open-Folder 'Sort Lab'
Find-Element '^small\.txt(,|$)' 'ControlType.ListItem' | Out-Null
Navigate-Path $lab $archive
Find-Element '^batch-Existing\.txt(,|$)' 'ControlType.ListItem' | Out-Null
Navigate-Path $archive $lab
Find-Element '^small\.txt(,|$)' 'ControlType.ListItem' | Out-Null
Write-Host 'PASS: installed Path Bar displayed exact paths with spaces and navigated between synthetic folders'

Invoke-Element (Find-Element '^Sort by Size$' 'ControlType.Button') 'Sort by Size'
Wait-Until { (@(File-Names) -join ',') -eq 'large,small' } 'descending size order'
Invoke-Element (Find-Element '^Sort by Size$' 'ControlType.Button') 'Sort by Size again'
Wait-Until { (@(File-Names) -join ',') -eq 'small,large' } 'ascending size order'
$small = Find-Element '^small\.txt(,|$)' 'ControlType.ListItem'
$small.SetFocus()
[System.Windows.Forms.SendKeys]::SendWait('{END}')
Wait-Until { Assert-Selected 'large.txt' } 'End to select last item'
[System.Windows.Forms.SendKeys]::SendWait('{HOME}')
Wait-Until { Assert-Selected 'Alpha' } 'Home to select first item'
[System.Windows.Forms.SendKeys]::SendWait('s')
Wait-Until { Assert-Selected 'small.txt' } 'typeahead to select small.txt'
Write-Host 'PASS: installed sorting reordered exact synthetic rows; End, Home and typeahead moved selection and focus'

Invoke-Element (Find-Element '^Pin current folder$' 'ControlType.Button') 'Pin current folder'
Find-Element '^Remove Sort Lab pin$' 'ControlType.Button' | Out-Null
Invoke-Element (Find-Element '^Home$' 'ControlType.Button') 'Home before relaunch'
Find-Element '^Studio(,|$)' 'ControlType.ListItem' | Out-Null
Assert-FolderPath $fixture | Out-Null
Invoke-Element (Find-Element '^Cancel path editing$' 'ControlType.Button') 'Cancel path editing'
$original = Get-Process -Id $AppProcessId -ErrorAction Stop
if (-not $original.CloseMainWindow() -or -not $original.WaitForExit(10000)) {
  throw 'Installed app did not close gracefully for Pin persistence check'
}
$restarted = $null
try {
  $restarted = Start-Process -FilePath $InstalledExe -PassThru
  Wait-Until {
    $restarted.Refresh()
    if ($restarted.HasExited) { throw "Relaunched app exited with $($restarted.ExitCode)" }
    $restarted.MainWindowHandle -ne 0 -and $restarted.MainWindowTitle -eq 'Wanderer'
  } 'installed app relaunch' 45
  $root = [System.Windows.Automation.AutomationElement]::FromHandle([IntPtr]$restarted.MainWindowHandle)
  Find-Element '^Remove Sort Lab pin$' 'ControlType.Button' 15 | Out-Null
  Invoke-Element (Find-Element '^Sort Lab$' 'ControlType.Button') 'persisted Sort Lab pin'
  Find-Element '^small\.txt(,|$)' 'ControlType.ListItem' | Out-Null
  Assert-FolderPath $lab | Out-Null
  Write-Host 'PASS: installed Pin persisted after a graceful app relaunch and reopened the exact synthetic folder'
} finally {
  if ($restarted -and -not $restarted.HasExited) { & taskkill.exe /PID $restarted.Id /T /F | Out-Null }
}
