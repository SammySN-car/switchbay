<#
.SYNOPSIS
  Clean the Switchbay working folder before pushing or sharing it.

.DESCRIPTION
  Safe by design: it only ever removes files that .gitignore already ignores
  (build output, node_modules, logs, tmp). Tracked files and your uncommitted
  or untracked source changes are never touched.

  Default is a preview. Nothing is deleted until you pass -Apply.

  Kept unless you ask:
    .env              (local settings, may hold secrets)
    .cache\           (pinned OpenConsole payload; refetch with scripts\fetch-conpty.ps1)

.PARAMETER Apply
  Actually delete. Without it the script only lists what it would delete.

.PARAMETER IncludeCache
  Also remove .cache\ (the OpenConsole payload; the daemon tests need it back afterwards).

.PARAMETER Zip
  Write a clean source zip to this path. It holds every tracked file plus any new
  source files you have not committed yet, and leaves out .git, build output and
  anything ignored. Works with or without -Apply.

.EXAMPLE
  pwsh scripts\clean.ps1                       # preview
  pwsh scripts\clean.ps1 -Apply                # clean
  pwsh scripts\clean.ps1 -Zip C:\temp\switchbay-clean.zip
#>
[CmdletBinding()]
param(
  [switch]$Apply,
  [switch]$IncludeCache,
  [string]$Zip
)

$ErrorActionPreference = 'Stop'
$root = (git -C $PSScriptRoot rev-parse --show-toplevel 2>$null)
if (-not $root) { throw 'Run this inside the Switchbay git checkout.' }
$root = (Resolve-Path $root).Path
Set-Location $root

function Format-Size([long]$bytes) {
  if ($bytes -ge 1GB) { '{0:N1} GB' -f ($bytes / 1GB) }
  elseif ($bytes -ge 1MB) { '{0:N1} MB' -f ($bytes / 1MB) }
  else { '{0:N0} KB' -f ($bytes / 1KB) }
}

# Warn about programs that hold build folders open.
$busy = Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.Name -in 'node', 'cargo', 'rustc' }
if ($busy -and $Apply) {
  Write-Warning ("Running: " + (($busy | Select-Object -ExpandProperty Name -Unique) -join ', ') + '. Stop dev servers and builds first, or some folders cannot be removed.')
}

# 1. Work out what is ignored. -X = only ignored files, -d = include folders, -n = dry run.
# Protect paths by filtering the listing (git clean has no "keep this" switch).
$protect = @('.env')
if (-not $IncludeCache) { $protect += '.cache/' }

$listing = git clean -ndX 2>&1 | ForEach-Object { $_ -replace '^Would remove ', '' }
$targets = foreach ($item in $listing) {
  $keep = $false
  foreach ($p in $protect) {
    if ($item -eq $p -or $item.StartsWith($p) -or $item -like "*/$p*") { $keep = $true }
  }
  if (-not $keep) { $item.TrimEnd('/') }
}
$targets = @($targets | Where-Object { $_ })

# 2. Show sizes.
$total = 0L
Write-Host ''
Write-Host ($(if ($Apply) { 'Removing' } else { 'Would remove (preview)' }) + ':') -ForegroundColor Cyan
foreach ($t in $targets) {
  $full = Join-Path $root $t
  if (-not (Test-Path -LiteralPath $full)) { continue }
  $size = if (Test-Path -LiteralPath $full -PathType Container) {
    (Get-ChildItem -LiteralPath $full -Recurse -Force -File -ErrorAction SilentlyContinue | Measure-Object Length -Sum).Sum
  } else { (Get-Item -LiteralPath $full -Force).Length }
  $total += [long]$size
  '{0,10}  {1}' -f (Format-Size ([long]$size)), $t
}
Write-Host ('{0,10}  total' -f (Format-Size $total)) -ForegroundColor Cyan
if ($protect) { Write-Host ('Kept: ' + ($protect -join ', ')) -ForegroundColor DarkGray }

# 3. Delete only when asked, and only the listed ignored paths.
if ($Apply) {
  foreach ($t in $targets) {
    $full = Join-Path $root $t
    if (Test-Path -LiteralPath $full) {
      # Safety net: never delete anything git tracks.
      $tracked = git ls-files -- $t
      if ($tracked) { Write-Warning "Skipping $t (contains tracked files)"; continue }
      Remove-Item -LiteralPath $full -Recurse -Force -ErrorAction Continue
    }
  }
  Write-Host 'Done. Rebuild with: pnpm -C app install --frozen-lockfile' -ForegroundColor Green
} else {
  Write-Host 'Preview only. Re-run with -Apply to delete.' -ForegroundColor Yellow
}

# 4. Optional clean zip of the source.
if ($Zip) {
  Add-Type -AssemblyName System.IO.Compression.FileSystem
  $zipPath = [IO.Path]::GetFullPath($Zip)
  if (Test-Path -LiteralPath $zipPath) { throw "$zipPath already exists. Pick a new name or delete it." }
  $files = git ls-files -co --exclude-standard | Where-Object { Test-Path -LiteralPath $_ -PathType Leaf }
  $archive = [IO.Compression.ZipFile]::Open($zipPath, 'Create')
  try {
    foreach ($f in $files) {
      [IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive, (Join-Path $root $f), ($f -replace '\\', '/'), 'Optimal') | Out-Null
    }
  } finally { $archive.Dispose() }
  Write-Host ("Zip: {0} ({1} files, {2})" -f $zipPath, @($files).Count, (Format-Size (Get-Item $zipPath).Length)) -ForegroundColor Green
}
