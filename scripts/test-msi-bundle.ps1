# Checks the produced MSI without installing it: opens the database read-only and checks the
# payload files, per-machine scope, the pinned upgrade code and the shortcut's AppUserModelID.
[CmdletBinding()]
param([string]$ReleaseDir = (Join-Path $PSScriptRoot '..\target\release'))

$ErrorActionPreference = 'Stop'
$msis = @(Get-ChildItem -LiteralPath (Join-Path $ReleaseDir 'bundle\msi') -Filter '*.msi')
if ($msis.Count -ne 1) { throw "Expected one MSI, found $($msis.Count)" }
$msi = $msis[0]

$installer = New-Object -ComObject WindowsInstaller.Installer
$db = $installer.GetType().InvokeMember('OpenDatabase', 'InvokeMethod', $null, $installer, @($msi.FullName, 0))
function Get-Rows([string]$sql, [int]$columns) {
  $view = $db.GetType().InvokeMember('OpenView', 'InvokeMethod', $null, $db, @($sql))
  $view.GetType().InvokeMember('Execute', 'InvokeMethod', $null, $view, $null) | Out-Null
  $rows = @()
  while ($true) {
    $record = $view.GetType().InvokeMember('Fetch', 'InvokeMethod', $null, $view, $null)
    if ($null -eq $record) { break }
    $row = for ($i = 1; $i -le $columns; $i++) {
      $record.GetType().InvokeMember('StringData', 'GetProperty', $null, $record, @([int]$i))
    }
    $rows += , @($row)
  }
  $view.GetType().InvokeMember('Close', 'InvokeMethod', $null, $view, $null) | Out-Null
  $rows
}
try {
  $files = @(Get-Rows 'SELECT `FileName` FROM `File`' 1 | ForEach-Object { ($_[0] -split '\|')[-1] })
  foreach ($name in @('Switchbay.exe', 'switchbayd.exe', 'switchbay-ctrl.exe', 'switchbay-hook.exe',
                       'conpty.dll', 'OpenConsole.exe', 'payload-manifest.json')) {
    if ($files -notcontains $name) { throw "$name is missing from the MSI File table" }
  }
  $props = @{}
  foreach ($row in Get-Rows 'SELECT `Property`, `Value` FROM `Property`' 2) { $props[$row[0]] = $row[1] }
  if ($props['UpgradeCode'] -ne '{57C50A74-76AA-561A-8B5A-E229E4EACF63}') { throw "Unexpected UpgradeCode $($props['UpgradeCode'])" }
  if ($props['ALLUSERS'] -ne '1') { throw "Expected a per-machine MSI (ALLUSERS=1), found '$($props['ALLUSERS'])'" }
  $aumid = @(Get-Rows 'SELECT `PropVariantValue` FROM `MsiShortcutProperty` WHERE `PropertyKey` = ''System.AppUserModel.ID''' 1)
  if (-not ($aumid | Where-Object { $_[0] -eq 'dev.switchbay.app' })) { throw 'The Start-menu shortcut is missing its Switchbay AppUserModelID' }
} finally {
  [Runtime.InteropServices.Marshal]::ReleaseComObject($db) | Out-Null
  [Runtime.InteropServices.Marshal]::ReleaseComObject($installer) | Out-Null
}
Write-Output "$($msi.Name): $($msi.Length) bytes. Per-machine, upgrade code, AUMID and payload verified."
