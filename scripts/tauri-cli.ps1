<#
.SYNOPSIS
  Runs the pinned Tauri CLI (installer packer and updater signer) from tools/bundler.

.DESCRIPTION
  The version and the registry integrity hashes are fixed in tools/bundler/package-lock.json,
  and install scripts are off, so nothing unreviewed is downloaded or run. Use it instead of
  `npx @tauri-apps/cli`, especially in steps that hold the updater signing key.

.EXAMPLE
  ./scripts/tauri-cli.ps1 bundle --bundles nsis --config payload.json
#>
$ErrorActionPreference = 'Stop'
$tool = Join-Path (Split-Path $PSScriptRoot -Parent) 'tools/bundler'
$entry = Join-Path $tool 'node_modules/@tauri-apps/cli/tauri.js'
if (-not (Test-Path -LiteralPath $entry)) {
  npm ci --prefix $tool --ignore-scripts --no-audit --no-fund | Out-Host
  if ($LASTEXITCODE -ne 0) { throw 'Could not install the pinned Tauri CLI.' }
}
& node $entry @args
exit $LASTEXITCODE
