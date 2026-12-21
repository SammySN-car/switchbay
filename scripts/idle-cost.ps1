<#
.SYNOPSIS
  Measures what a running Switchbay costs while nothing happens (docs/13 section 6.4).
.DESCRIPTION
  Samples the CPU time and working set of every switchbayd process for -Seconds (default 30) and
  prints the CPU share of one core and the memory growth. Exits 1 when the CPU share or the growth
  is over the ceilings (loose by default, for shared machines). It starts and stops nothing: open
  Switchbay (with the sessions you care about) first. It reads process counters only.
#>
param(
  [int]$Seconds = 30,
  [double]$MaxCpuPercent = 5.0,
  [double]$MaxGrowthMB = 50
)
$ErrorActionPreference = 'Stop'
$procs = @(Get-Process switchbayd -ErrorAction SilentlyContinue)
if ($procs.Count -eq 0) { Write-Error 'switchbayd is not running. Open Switchbay first.'; exit 2 }
function Snap {
  $p = @(Get-Process switchbayd)
  $cpu = 0.0; foreach ($x in $p) { $cpu += $x.TotalProcessorTime.TotalSeconds }
  $mem = 0.0; foreach ($x in $p) { $mem += $x.WorkingSet64 }
  [pscustomobject]@{ Cpu = $cpu; Mem = $mem }
}
$a = Snap; Start-Sleep $Seconds; $b = Snap
$cpuPct = [math]::Round(($b.Cpu - $a.Cpu) / $Seconds * 100, 2)
$growthMB = [math]::Round(($b.Mem - $a.Mem) / 1MB, 1)
$memMB = [math]::Round($b.Mem / 1MB, 1)
"switchbayd idle for ${Seconds}s: CPU $cpuPct % of one core, working set $memMB MB (change $growthMB MB)"
if ($cpuPct -gt $MaxCpuPercent -or $growthMB -gt $MaxGrowthMB) { Write-Error "Over budget (CPU <= $MaxCpuPercent %, growth <= $MaxGrowthMB MB)."; exit 1 }
