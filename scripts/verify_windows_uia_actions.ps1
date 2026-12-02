param(
  [Parameter(Mandatory = $true)][long]$WindowHandle,
  [Parameter(Mandatory = $true)][string]$FixturePath
)

# Drive only the installed app and the ephemeral fixture created by the caller.
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName System.Windows.Forms

$fixture = [IO.Path]::GetFullPath($FixturePath)
$temp = [IO.Path]::GetFullPath($env:TEMP).TrimEnd('\')
if (-not $fixture.StartsWith("$temp\WandererInstalled-", [StringComparison]::OrdinalIgnoreCase)) {
  throw 'UIA file-action test requires its ephemeral synthetic home'
}
$studioPath = Join-Path $fixture 'Studio'
$original = Join-Path $studioPath 'fictional élan.txt'
$collision = Join-Path $studioPath 'Existing.txt'
$renamed = Join-Path $studioPath 'verified-rename.txt'
$moved = Join-Path $studioPath 'Archive\verified-rename.txt'
if (-not (Test-Path -LiteralPath $original -PathType Leaf) -or
    -not (Test-Path -LiteralPath $collision -PathType Leaf) -or
    (Test-Path -LiteralPath $renamed) -or (Test-Path -LiteralPath $moved)) {
  throw 'Synthetic UIA fixture is missing or already changed'
}
$originalBytes = [Convert]::ToHexString([IO.File]::ReadAllBytes($original))
$collisionBytes = [Convert]::ToHexString([IO.File]::ReadAllBytes($collision))
$root = [System.Windows.Automation.AutomationElement]::FromHandle([IntPtr]$WindowHandle)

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

function Invoke-KnownElement($element, [string]$label) {
  if (-not $element) { throw "UIA could not find $label" }
  $pattern = $null
  if (-not $element.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$pattern)) {
    throw "UIA $label has no Invoke pattern"
  }
  $pattern.Invoke()
}

function Wait-ForPath([string]$path, [bool]$present, [string]$label) {
  $deadline = (Get-Date).AddSeconds(10)
  do {
    if ((Test-Path -LiteralPath $path -PathType Leaf) -eq $present) { return }
    Start-Sleep -Milliseconds 250
  } while ((Get-Date) -lt $deadline)
  throw "Timed out waiting for $label"
}

function Enter-FileName([string]$name) {
  $input = Find-KnownElement '^File name$' 'ControlType.Edit'
  if (-not $input) { throw 'UIA Rename dialog has no File name edit' }
  $value = $null
  if (-not $input.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$value)) {
    throw 'UIA File name edit has no Value pattern'
  }
  $input.SetFocus()
  [System.Windows.Forms.SendKeys]::SendWait('^a')
  [System.Windows.Forms.SendKeys]::SendWait($name)
  $deadline = (Get-Date).AddSeconds(5)
  do {
    if ($value.Current.Value -eq $name) { return }
    Start-Sleep -Milliseconds 100
  } while ((Get-Date) -lt $deadline)
  throw 'UIA keyboard entry did not reach the File name edit'
}

$studio = Find-KnownElement '^Studio(,|$)' 'ControlType.ListItem'
Invoke-KnownElement $studio 'synthetic Studio folder'
$studio.SetFocus()
[System.Windows.Forms.SendKeys]::SendWait('{ENTER}')
$file = Find-KnownElement '^fictional élan\.txt(,|$)' 'ControlType.ListItem'
if (-not $file) { throw 'UIA could not open the synthetic Studio folder' }
Write-Host 'PASS: installed Windows UIA opened the synthetic Studio folder'

Invoke-KnownElement $file 'synthetic file'
$renameAction = Find-KnownElement '^Rename$' 'ControlType.Button'
Invoke-KnownElement $renameAction 'Rename action'
if (-not (Find-KnownElement '^Rename file$' 'ControlType.Text')) {
  throw 'UIA Rename action did not open the Rename dialog'
}
Enter-FileName 'Existing.txt'
[System.Windows.Forms.SendKeys]::SendWait('{ENTER}')
if (-not (Find-KnownElement 'already exists' 'ControlType.Text')) {
  throw 'Installed Rename did not display a collision error'
}
if ([Convert]::ToHexString([IO.File]::ReadAllBytes($original)) -ne $originalBytes -or
    [Convert]::ToHexString([IO.File]::ReadAllBytes($collision)) -ne $collisionBytes) {
  throw 'Installed Rename collision changed a synthetic payload'
}
Write-Host 'PASS: installed Windows UIA Rename rejected a collision and preserved both payloads'

Enter-FileName 'verified-rename.txt'
[System.Windows.Forms.SendKeys]::SendWait('{ENTER}')
Wait-ForPath $renamed $true 'renamed synthetic file'
Wait-ForPath $original $false 'original synthetic path to disappear'
if ([Convert]::ToHexString([IO.File]::ReadAllBytes($renamed)) -ne $originalBytes) {
  throw 'Installed Rename did not preserve original bytes'
}
Write-Host 'PASS: installed Windows UIA Rename changed the synthetic path and preserved bytes'

$move = Find-KnownElement '^Move(…|\.\.\.)?$' 'ControlType.Button'
Invoke-KnownElement $move 'Move action'
if (-not (Find-KnownElement '^Move file$' 'ControlType.Text')) { throw 'UIA did not open the Move dialog' }
$archive = Find-KnownElement '^Archive$' 'ControlType.Button'
Invoke-KnownElement $archive 'synthetic Archive destination'
$moveHere = Find-KnownElement '^Move here$' 'ControlType.Button'
if (-not $moveHere) { throw 'UIA could not find Move here' }
$deadline = (Get-Date).AddSeconds(8)
while (-not $moveHere.Current.IsEnabled -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 200 }
if (-not $moveHere.Current.IsEnabled) { throw 'UIA Move here stayed disabled for Archive' }
Invoke-KnownElement $moveHere 'Move here'
Wait-ForPath $moved $true 'moved synthetic file'
Wait-ForPath $renamed $false 'source path to disappear after Move'
if ([Convert]::ToHexString([IO.File]::ReadAllBytes($moved)) -ne $originalBytes -or
    [Convert]::ToHexString([IO.File]::ReadAllBytes($collision)) -ne $collisionBytes) {
  throw 'Installed Move changed a synthetic payload'
}
Write-Host 'PASS: installed Windows UIA Move used Archive and preserved both payloads'
