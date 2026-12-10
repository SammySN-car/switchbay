<#
.SYNOPSIS
  Fetches the pinned Microsoft.Windows.Console.ConPTY NuGet package (C-24, docs/04 §1, docs/13 §3)
  and extracts conpty.dll + OpenConsole.exe for one architecture into a gitignored directory.

.DESCRIPTION
  1. Downloads the .nupkg from nuget.org only (flat container).
  2. Reads nuget.org's published packageHash (SHA-512) from the catalog leaf of the registration entry
     and checks the download against it AND against the hash pinned in this script.
  3. Extracts exactly two files, unchanged (Microsoft's Authenticode signatures are kept):
       runtimes\win-<arch>\native\conpty.dll
       build\native\runtimes\<arch>\OpenConsole.exe
  4. Checks that both files carry a valid Microsoft Authenticode signature.
  5. Checks each file's SHA-256 against the value pinned in this script and writes
     payload-manifest.json (SHA-256 per file) next to them for the SC-H01 host check.

  The binaries are never committed: the default output directory .cache\conpty\ is gitignored.

.PARAMETER OutDir
  Destination directory. Default: <repo>\.cache\conpty\<version>\<arch>

.PARAMETER Arch
  x64 (default) or arm64.
#>
[CmdletBinding()]
param(
  [string]$OutDir,
  [ValidateSet('x64', 'arm64')]
  [string]$Arch = 'x64'
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

# ---- Pins (change only through a PR in which VT-02 passes, docs/04 §1) ----
$PackageId = 'Microsoft.Windows.Console.ConPTY'
$Version = '1.25.261109001'
# nuget.org packageHash (SHA-512, base64) of microsoft.windows.console.conpty.1.25.261109001.nupkg
$PinnedNupkgSha512 = 'wA6Fbai2mUlsF2J+pmtWEoRTHiAisIGobFxJ9u4r9XFEug9JnOn0zucPLIb/ez93Jm4JUXr8pj+XAswWZpzLXg=='
# SHA-256 of the extracted files (lowercase hex), measured from the verified package.
$PinnedFileSha256 = @{
  'x64'   = @{
    'conpty.dll'      = 'e971856f89748dc3b458125e9afdd79b5e9574a7c937676116d3cbbd3b71f492'
    'OpenConsole.exe' = 'b17e48b07ef153b420f0a6e178bacd31fb4c3390e21ae746586213fc0719a775'
  }
  'arm64' = @{}
}

$lowerId = $PackageId.ToLowerInvariant()
$repoRoot = Split-Path -Parent $PSScriptRoot
if (-not $OutDir) { $OutDir = Join-Path $repoRoot ".cache\conpty\$Version\$Arch" }

$archRuntime = "win-$Arch"
$entries = @{
  'conpty.dll'      = "runtimes/$archRuntime/native/conpty.dll"
  'OpenConsole.exe' = "build/native/runtimes/$Arch/OpenConsole.exe"
}

$tempRoot = (Get-Item -LiteralPath ([IO.Path]::GetTempPath())).FullName
$work = Join-Path $tempRoot ("switchbay-conpty-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $work | Out-Null
try {
  $nupkg = Join-Path $work "$lowerId.$Version.nupkg"
  $contentUrl = "https://api.nuget.org/v3-flatcontainer/$lowerId/$Version/$lowerId.$Version.nupkg"
  $registrationUrl = "https://api.nuget.org/v3/registration5-semver1/$lowerId/$Version.json"

  Write-Host "Downloading $contentUrl"
  Invoke-WebRequest -UseBasicParsing -Uri $contentUrl -OutFile $nupkg

  Write-Host "Reading nuget.org published hash ($registrationUrl)"
  $registration = Invoke-RestMethod -UseBasicParsing -Uri $registrationUrl
  $catalogUrl = [string]$registration.catalogEntry
  if (-not $catalogUrl.StartsWith('https://api.nuget.org/')) { throw "unexpected catalog URL $catalogUrl" }
  $leaf = Invoke-RestMethod -UseBasicParsing -Uri $catalogUrl
  if ($leaf.packageHashAlgorithm -ne 'SHA512') { throw "unexpected hash algorithm $($leaf.packageHashAlgorithm)" }
  $publishedSha512 = [string]$leaf.packageHash

  $sha512 = [System.Security.Cryptography.SHA512]::Create()
  $stream = [System.IO.File]::OpenRead($nupkg)
  try { $actualSha512 = [Convert]::ToBase64String($sha512.ComputeHash($stream)) } finally { $stream.Dispose() }

  if ($actualSha512 -ne $publishedSha512) {
    throw "nupkg SHA-512 mismatch: nuget.org publishes $publishedSha512, downloaded $actualSha512"
  }
  if ($actualSha512 -ne $PinnedNupkgSha512) {
    throw "nupkg SHA-512 differs from the pinned hash: pinned $PinnedNupkgSha512, downloaded $actualSha512"
  }
  Write-Host "SHA-512 OK (matches nuget.org and the pin): $actualSha512"

  Add-Type -AssemblyName System.IO.Compression.FileSystem
  New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
  $zip = [System.IO.Compression.ZipFile]::OpenRead($nupkg)
  try {
    foreach ($name in $entries.Keys) {
      $entry = $zip.GetEntry($entries[$name])
      if ($null -eq $entry) { throw "package entry missing: $($entries[$name])" }
      $dest = Join-Path $OutDir $name
      [System.IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $dest, $true)
    }
  } finally { $zip.Dispose() }

  $manifestFiles = [ordered]@{}
  foreach ($name in @('OpenConsole.exe', 'conpty.dll')) {
    $path = Join-Path $OutDir $name
    $sig = Get-AuthenticodeSignature -FilePath $path
    if ($sig.Status -ne 'Valid' -or $sig.SignerCertificate.Subject -notmatch 'O=Microsoft Corporation') {
      throw "$name is not validly signed by Microsoft (status $($sig.Status), signer $($sig.SignerCertificate.Subject))"
    }
    $sha256 = (Get-FileHash -Algorithm SHA256 -LiteralPath $path).Hash.ToLowerInvariant()
    $pinned = $PinnedFileSha256[$Arch][$name]
    if ($pinned -and $pinned -ne $sha256) {
      throw "$name SHA-256 differs from the pin: pinned $pinned, extracted $sha256"
    }
    Write-Host "$name signature Valid ($($sig.SignerCertificate.Subject)); SHA-256 $sha256"
    $manifestFiles[$name] = $sha256
  }

  $manifest = [ordered]@{ version = $Version; files = $manifestFiles }
  $manifestJson = $manifest | ConvertTo-Json -Depth 4
  [System.IO.File]::WriteAllText((Join-Path $OutDir 'payload-manifest.json'), $manifestJson, (New-Object System.Text.UTF8Encoding($false)))
  Write-Host "Wrote $OutDir\payload-manifest.json"
} finally {
  $downloadDir = Get-Item -LiteralPath $work
  if (-not $downloadDir.PSIsContainer -or
      $downloadDir.Parent.FullName.TrimEnd('\') -ne $tempRoot.TrimEnd('\') -or
      ($downloadDir.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
    throw "Unexpected download directory: $work"
  }
  Remove-Item -Recurse -Force -LiteralPath $downloadDir.FullName
}
