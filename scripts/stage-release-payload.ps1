# Prepare the versioned payload and Tauri resource configuration for a release build.
[CmdletBinding()]
param([string]$ReleaseDir = (Join-Path $PSScriptRoot '..\target\release'))

$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$release = (Resolve-Path -LiteralPath $ReleaseDir).Path
$console = Join-Path $repo '.cache\conpty\1.25.261109001\x64'
$pins = Get-Content -Raw -LiteralPath (Join-Path $console 'payload-manifest.json') | ConvertFrom-Json
$config = Get-Content -Raw -LiteralPath (Join-Path $repo 'app\src-tauri\tauri.conf.json') | ConvertFrom-Json
$stage = Join-Path $release 'switchbay-payload'
New-Item -ItemType Directory -Path $stage -Force | Out-Null
$hashes = [ordered]@{}
$resources = [ordered]@{}
foreach ($name in @('switchbayd.exe', 'switchbay-ctrl.exe', 'switchbay-hook.exe', 'conpty.dll', 'OpenConsole.exe')) {
  $isConsole = $name -in @('conpty.dll', 'OpenConsole.exe')
  $source = if ($isConsole) { Join-Path $console $name } else { Join-Path $release $name }
  $hash = (Get-FileHash -LiteralPath $source -Algorithm SHA256).Hash.ToLowerInvariant()
  if ($isConsole -and $hash -ne $pins.files.$name) { throw "Pinned console payload hash mismatch: $name" }
  $target = Join-Path $stage $name
  Copy-Item -LiteralPath $source -Destination $target -Force
  $hashes[$name] = $hash
  $resources[$target] = "payload/$name"
}
$manifest = Join-Path $stage 'payload-manifest.json'
$encoding = [Text.UTF8Encoding]::new($false)
$manifestJson = @{ version = $config.version; files = $hashes } | ConvertTo-Json -Depth 4
[IO.File]::WriteAllText($manifest, $manifestJson, $encoding)
$resources[$manifest] = 'payload/payload-manifest.json'
$overridePath = Join-Path $stage 'tauri.bundle.json'
$override = @{ bundle = @{ resources = $resources } } | ConvertTo-Json -Depth 5
[IO.File]::WriteAllText($overridePath, $override, $encoding)
[PSCustomObject]@{ Config = $overridePath; Manifest = $manifest }
