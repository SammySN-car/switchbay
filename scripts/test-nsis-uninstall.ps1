# VT-14 runs the installer on a clean runner. This check inspects the hooks only.
[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$hooks = Get-Content -Raw -LiteralPath (Join-Path $root 'packaging/nsis/hooks.nsh')
$uninstall = Get-Content -Raw -LiteralPath (Join-Path $root 'packaging/nsis/uninstall.nsh')
if ($hooks -notmatch '!include.*uninstall\.nsh') { throw 'Uninstall hooks are not included by the bundle' }

function Assert-StepOrder([string]$source, [string[]]$steps) {
  $at = 0
  foreach ($step in $steps) {
    $found = $source.IndexOf($step, $at, [StringComparison]::Ordinal)
    if ($found -lt 0) { throw "Missing or out-of-order uninstall step: $step" }
    $at = $found + $step.Length
  }
}

$pre = [regex]::Match($uninstall, '(?s)!macro NSIS_HOOK_PREUNINSTALL\b(.*?)!macroend').Groups[1].Value
$post = [regex]::Match($uninstall, '(?s)!macro NSIS_HOOK_POSTUNINSTALL\b(.*?)!macroend').Groups[1].Value
Assert-StepOrder $pre @('${If} $UpdateMode != 1', '!insertmacro CheckIfAppIsRunning', '${If} ${Silent}',
  '!insertmacro SwitchbayShutdown "--force"', '${Else}', '!insertmacro SwitchbayShutdown ""',
  'MessageBox', '!insertmacro SwitchbayShutdown "--force"')
Assert-StepOrder $post @('${If} $UpdateMode != 1', 'DeleteRegValue HKCU',
  '${If} ${Silent}', '${un.GetParameters}', '"/PURGE"', '${IfNot} ${Errors}',
  'RMDir /r "$LOCALAPPDATA\Switchbay"', '${ElseIf}', 'MessageBox',
  'RMDir /r "$LOCALAPPDATA\Switchbay"', 'SetErrorLevel 0')
$app = Get-Content -Raw -LiteralPath (Join-Path $root 'app/native/src/uninstall.rs')
Assert-StepOrder $app @('fn stop_daemon(', 'if force && !stop_sessions(', '"daemon.shutdown"',
  'fn stop_sessions(', '"session.list"', '"session.stop"')
Write-Output 'Verified graceful stop before forced shutdown, purge, update protection and the success exit code.'
