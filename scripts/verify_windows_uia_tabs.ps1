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
# The batch test leaves its results dialog open; close it before tab shortcuts.
Invoke-Element (Find-Element '^Done$' 'ControlType.Button') 'batch results Done'
Add-Type -AssemblyName System.Windows.Forms
$root.SetFocus()
[System.Windows.Forms.SendKeys]::SendWait('^t')
if (-not (Find-Element '^Studio(,|$)' 'ControlType.ListItem')) { throw 'New tab did not expose synthetic Home' }
Invoke-Element (Find-Element '^Studio(,|$)' 'ControlType.ListItem') 'Studio folder in new tab'
$studio=Find-Element '^Studio(,|$)' 'ControlType.ListItem'
# Folder item activation follows the same UIA pattern as the installed file-action test.
$studio.SetFocus()
Add-Type -AssemblyName System.Windows.Forms
[System.Windows.Forms.SendKeys]::SendWait('{ENTER}')
if (-not (Find-Element '^Archive(,|$)' 'ControlType.ListItem')) { throw 'New tab did not open Studio' }
Invoke-Element (Find-Element '^Archive(,|$)' 'ControlType.ListItem') 'Archive folder'
(Find-Element '^Archive(,|$)' 'ControlType.ListItem').SetFocus()
[System.Windows.Forms.SendKeys]::SendWait('{ENTER}')
if (-not (Find-Element '^Archive$' 'ControlType.Text')) { throw 'New tab did not open Archive' }
$tabs=@($root.FindAll([System.Windows.Automation.TreeScope]::Descendants,[System.Windows.Automation.Condition]::TrueCondition) | Where-Object {$_.Current.ControlType.ProgrammaticName -eq 'ControlType.TabItem'})
if ($tabs.Count -lt 2) { throw 'Installed WebView did not expose both tabs through UIA' }
Invoke-Element $tabs[0] 'first tab'
if (-not (Find-Element '^Studio$' 'ControlType.Text')) { throw 'First tab lost its location' }
Invoke-Element (Find-Element '^Back \(') 'Back in first tab'
if (-not (Find-Element '^Studio(,|$)' 'ControlType.ListItem')) { throw 'First tab Back did not show its parent' }
$tabs=@($root.FindAll([System.Windows.Automation.TreeScope]::Descendants,[System.Windows.Automation.Condition]::TrueCondition) | Where-Object {$_.Current.ControlType.ProgrammaticName -eq 'ControlType.TabItem'})
Invoke-Element $tabs[1] 'second tab'
if (-not (Find-Element '^Archive$' 'ControlType.Text')) { throw 'Second tab lost Archive after first Back' }
Write-Host 'PASS: installed Windows UIA opened a second tab, browsed Archive, and kept Back independent'
