# S-23 harness. Needs: a shallow clone of xtermjs/xterm.js (read-only) and any already-installed esbuild >= 0.18.
#   powershell -File run.ps1 -XtermSrc C:\path\to\xterm.js -Esbuild C:\path\to\node_modules\esbuild\bin\esbuild
# Bundles s23-test.ts + xterm.js src/headless into out\s23.cjs (no npm install needed) and runs it with node.
param([Parameter(Mandatory)] [string]$XtermSrc, [Parameter(Mandatory)] [string]$Esbuild)
$ErrorActionPreference = 'Stop'
$out = Join-Path $PSScriptRoot 'out'; New-Item -ItemType Directory -Force $out | Out-Null
$src = (Join-Path $XtermSrc 'src') -replace '\\','/'
& node $Esbuild (Join-Path $PSScriptRoot 's23-test.ts') --bundle --platform=node --format=cjs --target=node20 `
  "--alias:xterm-src=$src" "--tsconfig=$XtermSrc/src/tsconfig-library-base.json" "--outfile=$out/s23.cjs" --log-level=warning
if ($LASTEXITCODE -ne 0) { throw 'esbuild failed' }
& node "$out/s23.cjs"
