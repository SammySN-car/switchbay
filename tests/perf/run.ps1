# V-01 performance suite (docs/01-product-spec.md §5, NFR-001 … NFR-012).
#
#   ./tests/perf/run.ps1            # daemon-side suite, release build
#   ./tests/perf/run.ps1 -Filter perf_nfr008
#
# Daemon side: crates/sb-testkit/tests/perf_nfr.rs (ignored in the normal test run), built
# with the `perf` profile (release code generation plus debug assertions, so the test-only
# data-folder override stays compiled in; plain --release would use the real data folder).
# Window side: scripts/click-native.ps1 prints the start time and the memory use.
# Results: target/perf-report/report.md. Exit code 1 if any target is missed.

[CmdletBinding()]
param(
    [string]$Filter = 'perf_',
    [int]$Jobs = 4
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$out = Join-Path $root 'target/perf-report'
New-Item -ItemType Directory -Force $out | Out-Null
$log = Join-Path $out 'daemon.log'

Push-Location $root
try {
    cargo build --profile perf --offline -j $Jobs -p sb-daemon -p sb-ctrl -p sb-hook -p sb-testkit
    if ($LASTEXITCODE -ne 0) { throw 'release build failed' }
    cargo test --profile perf --offline -j $Jobs -p sb-testkit --test perf_nfr -- `
        --ignored --test-threads=1 --nocapture $Filter 2>&1 | Tee-Object -FilePath $log
    $daemonExit = $LASTEXITCODE
} finally {
    Pop-Location
}

# A PERF line can follow the test name on the same output line.
$lines = @(Get-ChildItem $out -Filter '*.log' | Get-Content |
    ForEach-Object { if ($_ -match '(PERF \S+ \S+ \S+ target .*)$') { $Matches[1] } })
$rows = foreach ($line in $lines) {
    $parts = $line -split ' '
    "| $($parts[1]) | $($parts[2]) $($parts[3]) | $($parts[5..($parts.Count - 1)] -join ' ') |"
}
$report = @(
    "# Performance report",
    "",
    "Commit $(git -C $root rev-parse --short HEAD), $(Get-Date -Format 'yyyy-MM-dd HH:mm'), $([Environment]::OSVersion.VersionString), $([Environment]::ProcessorCount) logical CPUs.",
    "",
    "| NFR | Measured | Target |",
    "|---|---|---|"
) + $rows
$report | Set-Content -Encoding utf8 (Join-Path $out 'report.md')
$report | Write-Output

if ($daemonExit -ne 0) { exit 1 }
