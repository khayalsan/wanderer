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
if (-not $fixture.StartsWith("$temp\WandererInstalled-", [StringComparison]::OrdinalIgnoreCase)) { throw 'Copy UIA requires synthetic home' }
$studio = Join-Path $fixture 'Studio'
$source = Join-Path $studio 'copy-fixture.txt'
$copied = Join-Path $studio 'Archive\copy-fixture.txt'
$duplicate = Join-Path $studio 'copy-fixture copy.txt'
if (-not (Test-Path -LiteralPath $source -PathType Leaf) -or (Test-Path -LiteralPath $copied) -or (Test-Path -LiteralPath $duplicate)) { throw 'Copy fixture is missing or changed' }
$bytes = [Convert]::ToHexString([IO.File]::ReadAllBytes($source))
$root = [System.Windows.Automation.AutomationElement]::FromHandle([IntPtr]$WindowHandle)
function Find-Item([string]$pattern, [string]$kind, [int]$seconds=8) {
  $until=(Get-Date).AddSeconds($seconds)
  do {
    $items=$root.FindAll([System.Windows.Automation.TreeScope]::Descendants,[System.Windows.Automation.Condition]::TrueCondition)
    foreach($item in $items) { if($item.Current.Name -match $pattern -and $item.Current.ControlType.ProgrammaticName -eq $kind) { return $item } }
    Start-Sleep -Milliseconds 200
  } while((Get-Date) -lt $until)
  throw "UIA missing $pattern ($kind)"
}
function Find-LastItem([string]$pattern, [string]$kind) {
  $found=$null
  $items=$root.FindAll([System.Windows.Automation.TreeScope]::Descendants,[System.Windows.Automation.Condition]::TrueCondition)
  foreach($item in $items) { if($item.Current.Name -match $pattern -and $item.Current.ControlType.ProgrammaticName -eq $kind) { $found=$item } }
  if(-not $found) { throw "UIA missing $pattern ($kind)" }
  return $found
}
function Invoke-Item($item) {
  $pattern=$null
  if(-not $item.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern,[ref]$pattern)) { throw "UIA Invoke missing on $($item.Current.Name)" }
  $pattern.Invoke()
}
function Wait-Path([string]$path) {
  $until=(Get-Date).AddSeconds(10)
  do { if(Test-Path -LiteralPath $path -PathType Leaf) { return }; Start-Sleep -Milliseconds 200 } while((Get-Date) -lt $until)
  throw "Missing copied file: $path"
}
$folder=Find-Item '^Studio(,|$)' 'ControlType.ListItem'
Invoke-Item $folder
$folder.SetFocus(); [System.Windows.Forms.SendKeys]::SendWait('{ENTER}')
$file=Find-Item '^copy-fixture\.txt(,|$)' 'ControlType.ListItem'
Invoke-Item $file
Invoke-Item (Find-Item '^Copy(…|\.\.\.)?$' 'ControlType.Button')
Find-Item '^Copy file$' 'ControlType.Text' | Out-Null
Invoke-Item (Find-Item '^Copy here$' 'ControlType.Button')
Find-Item 'already exists' 'ControlType.Text' | Out-Null
if([Convert]::ToHexString([IO.File]::ReadAllBytes($source)) -ne $bytes) { throw 'Copy collision changed source bytes' }
Invoke-Item (Find-Item '^Archive$' 'ControlType.Button')
Invoke-Item (Find-Item '^Copy here$' 'ControlType.Button')
Wait-Path $copied
if([Convert]::ToHexString([IO.File]::ReadAllBytes($copied)) -ne $bytes -or [Convert]::ToHexString([IO.File]::ReadAllBytes($source)) -ne $bytes) { throw 'Installed Copy changed bytes' }
Invoke-Item (Find-Item '^copy-fixture\.txt(,|$)' 'ControlType.ListItem')
Invoke-Item (Find-LastItem '^Duplicate$' 'ControlType.Button')
Find-Item '^Duplicate file$' 'ControlType.Text' | Out-Null
Invoke-Item (Find-Item '^Duplicate$' 'ControlType.Button')
Wait-Path $duplicate
if([Convert]::ToHexString([IO.File]::ReadAllBytes($duplicate)) -ne $bytes) { throw 'Installed Duplicate changed bytes' }
Invoke-Item (Find-Item '^Back' 'ControlType.Button')
Find-Item '^Studio(,|$)' 'ControlType.ListItem' | Out-Null
Write-Host 'PASS: installed Windows UIA Copy rejected collision, copied and duplicated exact bytes'
