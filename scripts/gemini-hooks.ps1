<#
.SYNOPSIS
  Optional: installs Switchbay's Gemini hooks where Gemini CLI 0.73+ accepts them (11 section 4.6).

.DESCRIPTION
  Gemini CLI loads a system settings file only when the file and every folder above it are owned by
  an administrator or SYSTEM and no ordinary user can write them. Switchbay's per-session settings
  file lives in the user's profile, so Gemini skips it and Switchbay falls back to the window title.
  This script puts a copy under "%ProgramFiles%\Switchbay", which passes that check. It is the only
  Switchbay step that needs administrator rights (one UAC prompt), and nothing else changes.

  What it writes, all under "%ProgramFiles%\Switchbay":
    bin\switchbay-hook.exe          a copy of the hook relay
    gemini\system-defaults.json     the hooks, rendered by `switchbayd --print-gemini-machine-defaults`

  Gemini reads that file only when Switchbay launches it: the daemon points
  GEMINI_CLI_SYSTEM_DEFAULTS_PATH at it for Switchbay sessions. Gemini started anywhere else is
  unaffected, and the hooks do nothing without SWITCHBAY_HOOK_CFG. Nothing is written to ~/.gemini.

  After a Switchbay update, run `install` again: the daemon ignores the machine copy (and falls back
  to the per-session file) when it no longer matches the relay it ships.

.PARAMETER Action
  install | uninstall | status (default).

.PARAMETER Daemon
  Path to switchbayd.exe of the installed version. Default: the newest under %LOCALAPPDATA%\Switchbay\bin.

.PARAMETER Relay
  Path to switchbay-hook.exe of the same version. Default: next to the daemon.
#>
[CmdletBinding()]
param(
  [ValidateSet('install', 'uninstall', 'status')][string]$Action = 'status',
  [string]$Daemon,
  [string]$Relay
)

$ErrorActionPreference = 'Stop'
$Root = Join-Path $env:ProgramFiles 'Switchbay'
$RelayDest = Join-Path $Root 'bin\switchbay-hook.exe'
$DefaultsDest = Join-Path $Root 'gemini\system-defaults.json'

function Test-Admin {
  ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole(
    [Security.Principal.WindowsBuiltInRole]::Administrator)
}

# The rule Gemini CLI applies (owner trusted, no untrusted writer), for one path.
function Test-GeminiTrusted([string]$Path) {
  $acl = Get-Acl -LiteralPath $Path
  $ownerSid = $acl.GetOwner([Security.Principal.SecurityIdentifier]).Value
  $trustedOwner = $ownerSid -in @('S-1-5-32-544', 'S-1-5-18', 'S-1-3-0', 'S-1-3-1') -or $ownerSid -like 'S-1-5-80-*'
  $writers = $acl.Access | Where-Object {
    $_.AccessControlType -eq 'Allow' -and
    $_.FileSystemRights -match 'Write|Modify|FullControl|CreateFiles|AppendData|CreateDirectories|Delete|TakeOwnership|ChangePermissions'
  } | Where-Object {
    $sid = $_.IdentityReference.Translate([Security.Principal.SecurityIdentifier]).Value
    -not ($sid -in @('S-1-5-32-544', 'S-1-5-18', 'S-1-3-0', 'S-1-3-1') -or $sid -like 'S-1-5-80-*')
  }
  [pscustomobject]@{
    Path = $Path; Trusted = ($trustedOwner -and -not $writers)
    Owner = $acl.Owner; UntrustedWriters = (($writers | ForEach-Object { $_.IdentityReference.Value }) -join ', ')
  }
}

function Test-InstallTrusted {
  $paths = @($DefaultsDest, (Split-Path $DefaultsDest), $Root, $env:ProgramFiles) | Where-Object { Test-Path -LiteralPath $_ }
  $paths | ForEach-Object { Test-GeminiTrusted $_ }
}

function Resolve-Tools {
  if (-not $script:Daemon) {
    $bin = Join-Path $env:LOCALAPPDATA 'Switchbay\bin'
    $found = Get-ChildItem -LiteralPath $bin -Directory -ErrorAction SilentlyContinue |
      Sort-Object LastWriteTime -Descending |
      ForEach-Object { Join-Path $_.FullName 'switchbayd.exe' } |
      Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
    if (-not $found) { throw 'switchbayd.exe not found under %LOCALAPPDATA%\Switchbay\bin; pass -Daemon.' }
    $script:Daemon = $found
  }
  if (-not $script:Relay) { $script:Relay = Join-Path (Split-Path $script:Daemon) 'switchbay-hook.exe' }
  foreach ($p in @($script:Daemon, $script:Relay)) {
    if (-not (Test-Path -LiteralPath $p -PathType Leaf)) { throw "Not found: $p" }
  }
}

function Show-Status {
  $relayThere = Test-Path -LiteralPath $RelayDest
  $defaultsThere = Test-Path -LiteralPath $DefaultsDest
  Write-Host "Machine-wide Gemini hooks (11 section 4.6): $(if ($relayThere -and $defaultsThere) { 'installed' } else { 'not installed' })"
  Write-Host "  relay:    $RelayDest  ($(if ($relayThere) { 'present' } else { 'missing' }))"
  Write-Host "  defaults: $DefaultsDest  ($(if ($defaultsThere) { 'present' } else { 'missing' }))"
  if ($relayThere -and $defaultsThere) {
    foreach ($r in Test-InstallTrusted) {
      Write-Host ("  Gemini accepts {0}: {1}" -f $r.Path, $(if ($r.Trusted) { 'yes' } else { "NO (owner $($r.Owner); untrusted writers: $($r.UntrustedWriters))" }))
    }
  }
}

function Install-Hooks {
  Resolve-Tools
  $json = & $Daemon --print-gemini-machine-defaults $RelayDest
  if ($LASTEXITCODE -ne 0 -or -not $json) { throw 'The daemon could not render the defaults file.' }
  $text = ($json -join "`n") + "`n"
  $null = $text | ConvertFrom-Json  # must be valid JSON before anything is written

  $created = $false
  try {
    if (-not (Test-Path -LiteralPath $Root)) { New-Item -ItemType Directory -Path $Root | Out-Null; $created = $true }
    New-Item -ItemType Directory -Force -Path (Join-Path $Root 'bin'), (Join-Path $Root 'gemini') | Out-Null
    Copy-Item -LiteralPath $Relay -Destination $RelayDest -Force
    [IO.File]::WriteAllText($DefaultsDest, $text, (New-Object Text.UTF8Encoding($false)))
    $bad = Test-InstallTrusted | Where-Object { -not $_.Trusted }
    if ($bad) {
      throw ("Gemini would reject the install: " + (($bad | ForEach-Object { "$($_.Path) (owner $($_.Owner); writers $($_.UntrustedWriters))" }) -join '; '))
    }
  } catch {
    Remove-Item -LiteralPath $DefaultsDest, $RelayDest -Force -ErrorAction SilentlyContinue
    if ($created) { Remove-Item -LiteralPath $Root -Recurse -Force -ErrorAction SilentlyContinue }
    throw
  }
  Write-Host 'Installed. New Switchbay Gemini sessions now run with hooks (check: Settings > Diagnostics, or run this script with -Action status).'
  Show-Status
}

function Uninstall-Hooks {
  Remove-Item -LiteralPath $DefaultsDest, $RelayDest -Force -ErrorAction SilentlyContinue
  foreach ($d in @((Join-Path $Root 'gemini'), (Join-Path $Root 'bin'), $Root)) {
    if ((Test-Path -LiteralPath $d) -and -not (Get-ChildItem -LiteralPath $d -Force)) { Remove-Item -LiteralPath $d -Force }
  }
  Write-Host 'Removed. Switchbay falls back to the per-session settings file and the window title.'
  Show-Status
}

if ($Action -eq 'status') { Show-Status; return }

if (-not (Test-Admin)) {
  # One UAC prompt, for this script only.
  Write-Host 'Administrator rights are needed once (Gemini only trusts settings under an administrator-owned folder). Windows will ask.'
  $argList = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', "`"$PSCommandPath`"", '-Action', $Action)
  if ($Daemon) { $argList += @('-Daemon', "`"$Daemon`"") }
  if ($Relay) { $argList += @('-Relay', "`"$Relay`"") }
  $self = (Get-Process -Id $PID).Path
  $p = Start-Process -FilePath $self -ArgumentList $argList -Verb RunAs -Wait -PassThru
  exit $p.ExitCode
}

try {
  if ($Action -eq 'install') { Install-Hooks } else { Uninstall-Hooks }
} catch {
  Write-Error $_
  if ($Host.Name -eq 'ConsoleHost') { Read-Host 'Press Enter to close' | Out-Null }
  exit 1
}
if ($Host.Name -eq 'ConsoleHost') { Read-Host 'Press Enter to close' | Out-Null }
