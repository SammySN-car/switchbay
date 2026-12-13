# Checks the produced installer and the exact file list supplied to MakeNSIS.
[CmdletBinding()]
param([string]$ReleaseDir = (Join-Path $PSScriptRoot '..\target\release'))

$ErrorActionPreference = 'Stop'
$installers = @(Get-ChildItem -LiteralPath (Join-Path $ReleaseDir 'bundle\nsis') -Filter '*-setup.exe')
if ($installers.Count -ne 1) { throw "Expected one NSIS installer, found $($installers.Count)" }
$installer = $installers[0]
if ($installer.Length -gt 25000000) { throw "Installer is $($installer.Length) bytes; maximum is 25000000" }

$sources = @(Get-ChildItem -LiteralPath (Join-Path $ReleaseDir 'nsis') -Recurse -Filter 'installer.nsi')
if ($sources.Count -ne 1) { throw "Expected one generated NSIS script, found $($sources.Count)" }
$listing = Get-Content -LiteralPath $sources[0].FullName
$files = @($listing | Where-Object { $_ -match '^\s*File\s+' })
if (-not ($listing -match '^!define MAINBINARYSRCPATH ".*[\\/]Switchbay\.exe"$') -or
    -not ($files -match '^\s*File "\$\{MAINBINARYSRCPATH\}"$')) {
  throw 'Switchbay.exe is missing from the generated NSIS file list'
}
foreach ($name in @('switchbayd.exe', 'switchbay-ctrl.exe', 'switchbay-hook.exe',
                     'conpty.dll', 'OpenConsole.exe', 'payload-manifest.json')) {
  $basename = [Regex]::Escape($name)
  if (-not ($files -match "/oname=payload[\\/]${basename}`"")) {
    throw "$name is missing from the generated NSIS file list"
  }
}
if (-not ($listing -contains '!define INSTALLMODE "currentUser"') -or
    -not ($listing -match '^\s*RequestExecutionLevel user$')) { throw 'Expected a per-user installer' }
$shortcuts = Get-Content -LiteralPath (Join-Path $sources[0].DirectoryName 'shortcuts.nsh')
if (-not ($listing -contains '!define BUNDLEID "dev.switchbay.app"') -or
    -not ($shortcuts -match 'SetLnkAppUserModelId "\$SMPROGRAMS')) {
  throw 'The Start-menu shortcut is missing its Switchbay AppUserModelID'
}
# The pre-install hook moves the default install folder out of the data folder; the output path
# must move with it, or Switchbay.exe is written to %LOCALAPPDATA%\Switchbay (VT-16 finding).
$hooks = Get-Content -Raw -LiteralPath (Join-Path $PSScriptRoot '..\packaging\nsis\hooks.nsh')
if ($hooks -notmatch '(?s)StrCpy \$INSTDIR "\$LOCALAPPDATA\\Programs\\Switchbay".*?\$\{EndIf\}\s*(;[^\r\n]*\s*)*SetOutPath \$INSTDIR') {
  throw 'NSIS_HOOK_PREINSTALL must call SetOutPath $INSTDIR after changing the install folder'
}
if (-not ($listing -match '^\s*SetOutPath \$INSTDIR$')) { throw 'Expected SetOutPath $INSTDIR in the Install section' }
Write-Output "$($installer.Name): $($installer.Length) bytes. Per-user install, AUMID and payload verified."
