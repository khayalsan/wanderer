param([Parameter(Mandatory = $true)][long]$WindowHandle)

# Diagnostic only. Print patterns for known app controls and synthetic names;
# never dump arbitrary file names from a runner profile.
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
$root = [System.Windows.Automation.AutomationElement]::FromHandle([IntPtr]$WindowHandle)
$elements = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
$count = 0
foreach ($element in $elements) {
  $name = $element.Current.Name
  $label = switch -Regex ($name) {
    '^Studio(,|$)' { 'Studio'; break }
    '^fictional élan\.txt(,|$)' { 'synthetic file'; break }
    '^Rename$' { 'Rename'; break }
    '^Move(…|\.\.\.)?$' { 'Move'; break }
    '^Files and folders$' { 'file list'; break }
    '^Details$' { 'Details'; break }
    default { $null }
  }
  if (-not $label) { continue }
  $patterns = @($element.GetSupportedPatterns() | ForEach-Object { $_.ProgrammaticName })
  $control = $element.Current.ControlType.ProgrammaticName
  Write-Host "UIA PROBE $label type=$control patterns=$($patterns -join ',')"
  $count++
  if ($count -ge 20) { break }
}
if ($count -eq 0) { Write-Warning 'UIA probe found no known synthetic or action controls' }

# Exercise only the fixture row. Invoke selects it, then Enter follows the
# application's documented keyboard path into the synthetic Studio folder.
function Find-KnownElement([string]$pattern, [string]$controlType, [int]$seconds = 8) {
  $deadline = (Get-Date).AddSeconds($seconds)
  do {
    $items = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
    foreach ($item in $items) {
      if ($item.Current.Name -match $pattern -and $item.Current.ControlType.ProgrammaticName -eq $controlType) { return $item }
    }
    Start-Sleep -Milliseconds 250
  } while ((Get-Date) -lt $deadline)
  return $null
}

$studio = Find-KnownElement '^Studio(,|$)' 'ControlType.ListItem'
if (-not $studio) { Write-Warning 'UIA cannot find the synthetic Studio list item'; return }
$invoke = $null
if (-not $studio.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$invoke)) {
  Write-Warning 'UIA Studio list item has no Invoke pattern'; return
}
Add-Type -AssemblyName System.Windows.Forms
$invoke.Invoke()
$studio.SetFocus()
[System.Windows.Forms.SendKeys]::SendWait('{ENTER}')
$file = Find-KnownElement '^fictional élan\.txt(,|$)' 'ControlType.ListItem'
if (-not $file) { Write-Warning 'UIA could not open synthetic Studio using Enter'; return }
Write-Host 'UIA PROBE opened synthetic Studio via Invoke and Enter'
$patterns = @($file.GetSupportedPatterns() | ForEach-Object { $_.ProgrammaticName })
Write-Host "UIA PROBE synthetic file type=$($file.Current.ControlType.ProgrammaticName) patterns=$($patterns -join ',')"
$fileInvoke = $null
if (-not $file.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$fileInvoke)) {
  Write-Warning 'UIA synthetic file has no Invoke pattern'; return
}
$fileInvoke.Invoke()
$file.SetFocus()
[System.Windows.Forms.SendKeys]::SendWait('{F2}')
$heading = Find-KnownElement '^Rename file$' 'ControlType.Text'
if (-not $heading) { Write-Warning 'UIA did not expose the Rename dialog heading after F2'; return }
$rename = Find-KnownElement '^Rename$' 'ControlType.Button'
if (-not $rename) { Write-Warning 'UIA could not expose the Rename dialog with F2'; return }
Write-Host "UIA PROBE Rename control patterns=$(@($rename.GetSupportedPatterns() | ForEach-Object { $_.ProgrammaticName }) -join ',')"
$edits = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.PropertyCondition]::new(
  [System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::Edit))
foreach ($edit in $edits) {
  $name = if ($edit.Current.Name -eq 'File name') { 'File name' } else { '(redacted)' }
  $patterns = @($edit.GetSupportedPatterns() | ForEach-Object { $_.ProgrammaticName })
  Write-Host "UIA PROBE edit $name patterns=$($patterns -join ',')"
}
