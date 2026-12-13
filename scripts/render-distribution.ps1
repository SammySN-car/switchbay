# D-01: renders the winget and Scoop manifests for a released NSIS installer and validates them.
# The installer is hashed, never executed. Output: <OutDir>/winget/*.yaml, <OutDir>/scoop/switchbay.json.
[CmdletBinding()]
param(
  [Parameter(Mandatory)] [string]$Version,
  [Parameter(Mandatory)] [string]$Installer,
  [Parameter(Mandatory)] [string]$Repository,
  [string]$OutDir = (Join-Path $PSScriptRoot '..\target\distribution'),
  [switch]$SkipWingetValidate
)

$ErrorActionPreference = 'Stop'
if ($Version -notmatch '^\d+\.\d+\.\d+(-[0-9A-Za-z.]+)?$') { throw "Not a release version: $Version" }
if ($Repository -notmatch '^[A-Za-z0-9-]+/[A-Za-z0-9._-]+$') { throw "Not an owner/name repository: $Repository" }
$repo = Split-Path -Parent $PSScriptRoot
$file = Get-Item -LiteralPath $Installer
$values = @{
  VERSION          = $Version
  REPOSITORY       = $Repository
  RELEASE_DATE     = [DateTime]::UtcNow.ToString('yyyy-MM-dd')
  INSTALLER_URL    = "https://github.com/$Repository/releases/download/v$Version/$([uri]::EscapeDataString($file.Name))"
  INSTALLER_SHA256 = (Get-FileHash -Algorithm SHA256 -LiteralPath $file.FullName).Hash
}
function Expand-Template([string]$source, [string]$target, [bool]$lowerHash) {
  $text = Get-Content -Raw -LiteralPath $source
  foreach ($key in $values.Keys) {
    $value = if ($key -eq 'INSTALLER_SHA256' -and $lowerHash) { $values[$key].ToLowerInvariant() } else { $values[$key] }
    $text = $text.Replace('${' + $key + '}', $value)
  }
  if ($text -match '\$\{[A-Z_]+\}') { throw "Unrendered placeholder in $target" }
  New-Item -ItemType Directory -Force (Split-Path -Parent $target) | Out-Null
  [IO.File]::WriteAllText($target, $text, [Text.UTF8Encoding]::new($false))
}
$winget = Join-Path $OutDir 'winget'
Get-ChildItem -LiteralPath (Join-Path $repo 'packaging\winget') -Filter '*.yaml' | ForEach-Object {
  Expand-Template $_.FullName (Join-Path $winget $_.Name) $false
}
$scoop = Join-Path $OutDir 'scoop\switchbay.json'
Expand-Template (Join-Path $repo 'packaging\scoop\switchbay.json') $scoop $true
$parsed = Get-Content -Raw -LiteralPath $scoop | ConvertFrom-Json
if ($parsed.version -ne $Version -or $parsed.architecture.'64bit'.hash.Length -ne 64) { throw 'Scoop manifest did not render' }
if (-not $SkipWingetValidate) {
  winget validate --manifest $winget --disable-interactivity
  if ($LASTEXITCODE -ne 0) { throw "winget validate failed ($LASTEXITCODE)" }
}
Write-Output "Rendered winget and Scoop manifests for $Version in $OutDir"
