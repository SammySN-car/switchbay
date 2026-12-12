# Builds and inspects Switchbay's NSIS bundle. The installer is never executed.
[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$oldManifest = $env:SWITCHBAY_BUILD_PAYLOAD_MANIFEST
$oldOffline = $env:CARGO_NET_OFFLINE
Push-Location -LiteralPath $repo
try {
  cargo build --release --offline -p sb-daemon -p sb-hook -p sb-ctrl
  if ($LASTEXITCODE -ne 0) { throw 'Release payload build failed' }
  $payload = & (Join-Path $PSScriptRoot 'stage-release-payload.ps1')
  $env:SWITCHBAY_BUILD_PAYLOAD_MANIFEST = $payload.Manifest
  $env:CARGO_NET_OFFLINE = 'true'
  pnpm -C app tauri build --bundles nsis --config $payload.Config
  if ($LASTEXITCODE -ne 0) { throw 'NSIS bundle build failed' }
  & (Join-Path $PSScriptRoot 'test-nsis-bundle.ps1')
} finally {
  $env:SWITCHBAY_BUILD_PAYLOAD_MANIFEST = $oldManifest
  $env:CARGO_NET_OFFLINE = $oldOffline
  Pop-Location
}
