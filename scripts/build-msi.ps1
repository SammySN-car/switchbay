# Builds and inspects Switchbay's MSI bundle (P-04: WiX, per machine, same payload as NSIS).
# The MSI is never installed; the check opens its database read-only.
[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$oldManifest = $env:SWITCHBAY_BUILD_PAYLOAD_MANIFEST
Push-Location -LiteralPath $repo
try {
  cargo build --release --offline -p sb-daemon -p sb-hook -p sb-ctrl
  if ($LASTEXITCODE -ne 0) { throw 'Release payload build failed' }
  $payload = & (Join-Path $PSScriptRoot 'stage-release-payload.ps1')
  $env:SWITCHBAY_BUILD_PAYLOAD_MANIFEST = $payload.Manifest
  cargo build --release --offline -p switchbay-native
  if ($LASTEXITCODE -ne 0) { throw 'Window build failed' }
  Push-Location app/native
  # The bundler downloads the WiX 3 toolset on first use.
  & (Join-Path $PSScriptRoot 'tauri-cli.ps1') bundle --bundles msi --no-binary-patching --config $payload.Config
  Pop-Location
  if ($LASTEXITCODE -ne 0) { throw 'MSI bundle build failed' }
  & (Join-Path $PSScriptRoot 'test-msi-bundle.ps1')
} finally {
  $env:SWITCHBAY_BUILD_PAYLOAD_MANIFEST = $oldManifest
  Pop-Location
}
