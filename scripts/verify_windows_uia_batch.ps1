param(
  [Parameter(Mandatory = $true)][long]$WindowHandle,
  [Parameter(Mandatory = $true)][string]$FixturePath
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName System.Windows.Forms
$fixture = [IO.Path]::GetFullPath($FixturePath)
$temp = [IO.Path]::GetFullPath($env:TEMP).TrimEnd('\')
if (-not $fixture.StartsWith("$temp\WandererInstalled-", [StringComparison]::OrdinalIgnoreCase)) {
  throw 'Batch UIA requires the ephemeral synthetic home'
}
$studio = Join-Path $fixture 'Studio'
$archive = Join-Path $studio 'Archive'
$names = @('batch-one.txt', 'batch-Existing.txt', 'batch-three.txt')
$payloads = @{}
foreach ($name in $names) {
  $path = Join-Path $studio $name
  if (-not (Test-Path -LiteralPath $path -PathType Leaf)) { throw "Missing synthetic batch source: $name" }
  $payloads[$name] = [Convert]::ToHexString([IO.File]::ReadAllBytes($path))
}
$collisionPath = Join-Path $archive 'batch-Existing.txt'
$collisionBytes = [Convert]::ToHexString([IO.File]::ReadAllBytes($collisionPath))
$root = [System.Windows.Automation.AutomationElement]::FromHandle([IntPtr]$WindowHandle)
function Find-Element([string]$pattern, [string]$kind, [int]$seconds = 8) {
  $deadline = (Get-Date).AddSeconds($seconds)
  do {
    $all = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
    foreach ($item in $all) {
      if ($item.Current.Name -match $pattern -and (!$kind -or $item.Current.ControlType.ProgrammaticName -eq $kind)) { return $item }
    }
    Start-Sleep -Milliseconds 250
  } while ((Get-Date) -lt $deadline)
  return $null
}
function Invoke-Element($element, [string]$label) {
  if (-not $element) { throw "UIA missing $label" }
  $pattern = $null
  if (-not $element.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$pattern)) { throw "UIA $label lacks Invoke" }
  $pattern.Invoke()
}
function Wait-Path([string]$path, [bool]$present) {
  $deadline = (Get-Date).AddSeconds(10)
  do {
    if ((Test-Path -LiteralPath $path -PathType Leaf) -eq $present) { return }
    Start-Sleep -Milliseconds 250
  } while ((Get-Date) -lt $deadline)
  throw "Timed out checking $path present=$present"
}
$search = Find-Element 'Find in this folder|Find in folder' 'ControlType.Edit'
if (-not $search) { throw 'UIA could not focus scoped Find' }
$search.SetFocus()
[System.Windows.Forms.SendKeys]::SendWait('^a')
[System.Windows.Forms.SendKeys]::SendWait('batch-')
$first = Find-Element '^batch-one\.txt(,|$)' 'ControlType.ListItem'
if (-not $first) { throw 'UIA could not find filtered synthetic file' }
$first.SetFocus()
[System.Windows.Forms.SendKeys]::SendWait('^a')
if (-not (Find-Element '^3 items selected$' 'ControlType.Text')) { throw 'Installed app did not select all three filtered files' }
Invoke-Element (Find-Element '^Move 3 files' 'ControlType.Button') 'batch Move'
if (-not (Find-Element '^Move files$' 'ControlType.Text')) { throw 'UIA batch Move dialog did not open' }
Invoke-Element (Find-Element '^Archive$' 'ControlType.Button') 'Archive destination'
$move = Find-Element '^Move here$' 'ControlType.Button'
$deadline = (Get-Date).AddSeconds(8)
while ($move -and -not $move.Current.IsEnabled -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 200 }
if (-not $move -or -not $move.Current.IsEnabled) { throw 'Batch Move destination did not become available' }
Invoke-Element $move 'Move here'
if (-not (Find-Element '^Action results$' 'ControlType.Text' 15)) { throw 'Installed app did not show batch results' }
if (-not (Find-Element '2 of 3 completed' 'ControlType.Text')) { throw 'Installed app did not report partial result' }
foreach ($name in @('batch-one.txt', 'batch-three.txt')) {
  Wait-Path (Join-Path $archive $name) $true
  Wait-Path (Join-Path $studio $name) $false
  if ([Convert]::ToHexString([IO.File]::ReadAllBytes((Join-Path $archive $name))) -ne $payloads[$name]) {
    throw "Batch Move changed bytes: $name"
  }
}
if ([Convert]::ToHexString([IO.File]::ReadAllBytes((Join-Path $studio 'batch-Existing.txt'))) -ne $payloads['batch-Existing.txt'] -or
    [Convert]::ToHexString([IO.File]::ReadAllBytes($collisionPath)) -ne $collisionBytes) {
  throw 'Batch collision changed source or destination bytes'
}
if (-not (Find-Element 'already exists' '')) {
  $all = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
  $nearby = @($all | Where-Object { $_.Current.Name -match 'batch-|collision|exists' } | ForEach-Object { "$($_.Current.ControlType.ProgrammaticName): $($_.Current.Name)" })
  throw "Installed app did not expose collision reason through UIA. Related elements: $($nearby -join '; ')"
}
if (Find-Element '^Move 3 files to Trash' 'ControlType.Button' 1) { throw 'Windows batch Trash was exposed' }
Write-Host 'PASS: installed Windows UIA selected three filtered files, batch Moved two, rejected collision, and preserved every payload'
