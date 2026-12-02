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
