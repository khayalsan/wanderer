param([Parameter(Mandatory=$true)][long]$WindowHandle,[Parameter(Mandatory=$true)][string]$FixturePath)
$ErrorActionPreference='Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
$fixture=[IO.Path]::GetFullPath($FixturePath)
$temp=[IO.Path]::GetFullPath($env:TEMP).TrimEnd('\')
if (-not $fixture.StartsWith("$temp\WandererInstalled-",[StringComparison]::OrdinalIgnoreCase)) { throw 'Tabs UIA requires synthetic home' }
$root=[System.Windows.Automation.AutomationElement]::FromHandle([IntPtr]$WindowHandle)
function Find-Element([string]$pattern,[string]$kind="",[int]$seconds=8) {
  $deadline=(Get-Date).AddSeconds($seconds)
  do {
    $all=$root.FindAll([System.Windows.Automation.TreeScope]::Descendants,[System.Windows.Automation.Condition]::TrueCondition)
    foreach($item in $all) { if($item.Current.Name -match $pattern -and (!$kind -or $item.Current.ControlType.ProgrammaticName -eq $kind)) { return $item } }
    Start-Sleep -Milliseconds 250
  } while((Get-Date) -lt $deadline)
  throw "UIA missing $pattern"
}
function Invoke-Element($element,[string]$label) {
  $pattern=$null
  if (-not $element.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern,[ref]$pattern)) { throw "UIA $label lacks Invoke" }
  $pattern.Invoke()
}
function Activate-Tab($element,[string]$label) {
  $pattern=$null
  if ($element.TryGetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern,[ref]$pattern)) {
    $pattern.Select()
  } else { Invoke-Element $element $label }
}
# The batch test leaves its results dialog open; close it before opening the next tab.
Invoke-Element (Find-Element '^Done$' 'ControlType.Button') 'batch results Done'
Add-Type -AssemblyName System.Windows.Forms
# Invoke the installed app's accessible New tab button, not the host window.
Invoke-Element (Find-Element '^New tab( \(|$)' 'ControlType.Button') 'New tab'
if (-not (Find-Element '^Studio(,|$)' 'ControlType.ListItem')) { throw 'New tab did not expose synthetic Home' }
Invoke-Element (Find-Element '^Studio(,|$)' 'ControlType.ListItem') 'Studio folder in new tab'
$studio=Find-Element '^Studio(,|$)' 'ControlType.ListItem'
# Folder item activation follows the same UIA pattern as the installed file-action test.
$studio.SetFocus()
[System.Windows.Forms.SendKeys]::SendWait('{ENTER}')
if (-not (Find-Element '^Archive(,|$)' 'ControlType.ListItem')) { throw 'New tab did not open Studio' }
Invoke-Element (Find-Element '^Archive(,|$)' 'ControlType.ListItem') 'Archive folder'
(Find-Element '^Archive(,|$)' 'ControlType.ListItem').SetFocus()
[System.Windows.Forms.SendKeys]::SendWait('{ENTER}')
if (-not (Find-Element '^Archive$' 'ControlType.Text')) { throw 'New tab did not open Archive' }
Activate-Tab (Find-Element '^Studio$' 'ControlType.TabItem') 'Studio tab'
if (-not (Find-Element '^Studio$' 'ControlType.Text')) { throw 'First tab lost its location' }
Invoke-Element (Find-Element '^Back \(') 'Back in first tab'
if (-not (Find-Element '^Studio(,|$)' 'ControlType.ListItem')) { throw 'First tab Back did not show its parent' }
Activate-Tab (Find-Element '^Archive$' 'ControlType.TabItem') 'Archive tab'
if (-not (Find-Element '^Archive$' 'ControlType.Text')) { throw 'Second tab lost Archive after first Back' }
Write-Host 'PASS: installed Windows UIA opened a second tab, browsed Archive, and kept Back independent'
