# Installs an earlier release and then the setup file under test over it, the way the updater
# does, checks what is there, and uninstalls it. For a throwaway machine: it installs for real.
[CmdletBinding()]
param([Parameter(Mandatory)] [string]$Earlier, [Parameter(Mandatory)] [string]$Setup)

$ErrorActionPreference = 'Stop'
if (-not $env:CI) { throw 'This installs and removes Switchbay. Run it on a CI machine.' }
$folder = Join-Path $env:LOCALAPPDATA 'Programs\Switchbay'
$uninstall = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Switchbay'

function Invoke-Setup([string]$File, [string[]]$Arguments) {
  $run = Start-Process -FilePath $File -ArgumentList $Arguments -PassThru -Wait
  if ($run.ExitCode -ne 0) { throw "$File ended with $($run.ExitCode)" }
}

Invoke-Setup $Earlier '/S'
$before = (Get-ItemProperty $uninstall).DisplayVersion
Invoke-Setup $Setup '/P', '/UPDATE'
$after = Get-ItemProperty $uninstall
Write-Output "Upgraded $before to $($after.DisplayVersion) in $($after.InstallLocation)"
if ($before -eq $after.DisplayVersion) { throw 'The upgrade did not change the version.' }

$pins = Get-Content -Raw (Join-Path $folder 'payload\payload-manifest.json') | ConvertFrom-Json
foreach ($file in $pins.files.PSObject.Properties) {
  $hash = (Get-FileHash (Join-Path $folder "payload\$($file.Name)") -Algorithm SHA256).Hash
  if ($hash -ne $file.Value) { throw "$($file.Name) is not the file this setup came with" }
}
$exe = Get-Item (Join-Path $folder 'Switchbay.exe')
if (-not $after.DisplayVersion.StartsWith($exe.VersionInfo.ProductVersion)) {
  throw "Switchbay.exe is $($exe.VersionInfo.ProductVersion)"
}

# _?= keeps the uninstaller in this process, so -Wait waits for all of it.
Invoke-Setup (Join-Path $folder 'uninstall.exe') '/S', "_?=$folder"
if (Test-Path $exe.FullName) { throw 'The uninstaller left Switchbay.exe behind.' }
if (Test-Path $uninstall) { throw 'The uninstaller left its registry entry behind.' }
Write-Output 'Uninstalled.'
