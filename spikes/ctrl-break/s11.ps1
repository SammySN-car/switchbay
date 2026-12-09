# S-11 / U-18: can a separate helper deliver CTRL_BREAK / CTRL_C to a process hosted in a ConPTY via
# FreeConsole + AttachConsole(pid) + SetConsoleCtrlHandler(NULL,TRUE) + GenerateConsoleCtrlEvent?
# Usage: powershell -File s11.ps1   (needs ..\conpty-probe\conpty-probe.exe)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
$probe = Join-Path $root 'conpty-probe\conpty-probe.exe'
$fa = Join-Path $root 'fake-agent\fake-agent.js'
$shim = Join-Path $root 'fake-agent\npm-prefix\fakeagent.cmd'
$node = (Get-Command node).Source
$out = Join-Path $root 'results\s11'; New-Item -ItemType Directory -Force $out | Out-Null

$scenarios = @(
  @{ n='direct-break-g0';      shim=$false; newgroup=$false; ev='break'; group='0' },
  @{ n='direct-c-g0';          shim=$false; newgroup=$false; ev='c';     group='0' },
  @{ n='direct-break-gpid';    shim=$false; newgroup=$false; ev='break'; group='pid' },
  @{ n='newgroup-break-gpid';  shim=$false; newgroup=$true;  ev='break'; group='pid' },
  @{ n='newgroup-break-g0';    shim=$false; newgroup=$true;  ev='break'; group='0' },
  @{ n='newgroup-c-g0';        shim=$false; newgroup=$true;  ev='c';     group='0' },
  @{ n='shim-break-g0';        shim=$true;  newgroup=$false; ev='break'; group='0' },
  @{ n='shim-c-g0';            shim=$true;  newgroup=$false; ev='c';     group='0' },
  # control: helper with only SetConsoleCtrlHandler(NULL,TRUE) -> CTRL_BREAK also kills the helper itself
  @{ n='direct-break-g0-nullhandler'; shim=$false; newgroup=$false; ev='break'; group='0'; selfh='0' }
)
foreach ($s in $scenarios) {
  $log = Join-Path $out "$($s.n).agent.log"; Remove-Item $log -ErrorAction SilentlyContinue
  if ($s.shim) { $cmd = "C:\Windows\System32\cmd.exe /d /v:off /s /c `"`"$shim`" `"sig`" `"$log`" `"cooked`" `"5`"`"" }
  else { $cmd = "`"$node`" `"$fa`" sig `"$log`" cooked 5" }
  $cf = Join-Path $out "$($s.n).cmdline.txt"; [IO.File]::WriteAllText($cf, $cmd)
  $pidf = Join-Path $out "$($s.n).childpid"
  $pargs = "capture --cmd-file `"$cf`" --timeout 12000 --pidfile `"$pidf`" --out `"$(Join-Path $out "$($s.n).bin")`""
  if ($s.newgroup) { $pargs += ' --new-group' }
  $p = Start-Process -PassThru -WindowStyle Hidden $probe -ArgumentList $pargs
  $t = 0; while (-not (Test-Path $log) -and $t -lt 100) { Start-Sleep -Milliseconds 50; $t++ }
  Start-Sleep -Milliseconds 300
  $agentPid = (Get-Content $log | ConvertFrom-Json | Where-Object ev -eq 'ready').pid
  $grp = if ($s.group -eq 'pid') { (Get-Content $pidf) } else { '0' }
  $hl = Join-Path $out "$($s.n).helper.txt"
  $sh = if ($s.selfh) { $s.selfh } else { '1' }
  & $probe ctrl --pid $agentPid --event $s.ev --group $grp --self-handler $sh --log $hl | Out-Null
  $hexit = '0x{0:X8}' -f $LASTEXITCODE
  $p.WaitForExit(15000) | Out-Null
  $events = (Get-Content $log | ConvertFrom-Json | ForEach-Object ev) -join ','
  $gen = (Get-Content $hl -ErrorAction SilentlyContinue | Where-Object { $_ -like 'GenerateConsoleCtrlEvent*' -or $_ -like 'AttachConsole*' }) -join ' ; '
  "{0,-30} agent=[{1}] helperExit={2} {3}" -f $s.n, $events, $hexit, $gen
}
