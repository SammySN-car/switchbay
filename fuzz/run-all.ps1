# V-03: runs every fuzz target for -Seconds (default 3600, the 14 V-03 acceptance bar) in
# parallel and fails if any target finds a crash. Needs nightly + cargo-fuzz and the MSVC
# AddressSanitizer runtime (clang_rt.asan_dynamic-x86_64.dll) on PATH.
param([int]$Seconds = 3600, [int]$RssMb = 2048)
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
$targets = 'frame_codec', 'osc_parser', 'hook_bodies', 'title_json'
New-Item -ItemType Directory -Force logs | Out-Null
$jobs = foreach ($t in $targets) {
  $seeds = if (Test-Path "seeds/$t") { "seeds/$t" } else { $null }
  $argv = @('+nightly', 'fuzz', 'run', $t, "corpus/$t") + @($seeds | Where-Object { $_ }) +
    @('--', "-max_total_time=$Seconds", "-rss_limit_mb=$RssMb", '-print_final_stats=1')
  New-Item -ItemType Directory -Force "corpus/$t" | Out-Null
  Start-Process cargo -ArgumentList $argv -NoNewWindow -PassThru `
    -RedirectStandardError "logs/$t.log" -RedirectStandardOutput "logs/$t.out"
}
$jobs | Wait-Process
$failed = @()
foreach ($i in 0..($targets.Count - 1)) {
  $t = $targets[$i]; $code = $jobs[$i].ExitCode
  $runs = (Select-String -Path "logs/$t.log" -Pattern 'stat::number_of_executed_units:\s+(\d+)' |
    Select-Object -Last 1).Matches.Groups[1].Value
  "$t exit=$code runs=$runs"
  if ($code -ne 0) { $failed += $t }
}
if ($failed) { "crashes or errors: $($failed -join ', ') (see fuzz/artifacts and fuzz/logs)"; exit 1 }
"fuzz: no crashes in $Seconds s per target"
