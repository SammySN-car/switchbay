# NFR-001, NFR-002, NFR-004 (`01 §5` names this script): daemon memory and idle CPU.
# NFR-003 (UI memory with 8 terminals) runs with the UI suite: ./tests/perf/run.ps1 -Ui.
& (Join-Path $PSScriptRoot 'run.ps1') -Filter perf_nfr001 @args
exit $LASTEXITCODE
