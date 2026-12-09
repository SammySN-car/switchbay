# Switchbay Windows spikes (S-01, S-02, S-11, S-17, S-23, U-30)

Regression harnesses for the ConPTY / Job Object / xterm.js unknowns. Findings and verdicts:
`research_notes/Unknowns resolution/windows-conpty.md`.

No Rust, no .NET SDK, no downloads: the probe is C# 5 compiled with the `csc.exe` that ships in
`%WINDIR%\Microsoft.NET\Framework64\v4.0.30319`. The fake agent is plain node (22+).

| Dir | What |
|---|---|
| `conpty-probe/` | `ConptyProbe.cs` + `build.ps1` -> `conpty-probe.exe`. Raw Win32: CreatePipe, CreatePseudoConsole (inbox kernel32 or `--conpty-dll`), PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, CreateProcessW (optionally CREATE_SUSPENDED), Job Object (KILL_ON_JOB_CLOSE + completion port), ResizePseudoConsole, ClosePseudoConsole on a separate thread. |
| `fake-agent/fake-agent.js` | Modes `seq` (OSC + query matrix), `q2` (more queries), `order`, `same` (ordering), `fd` (OSC 7501 `?` + DA1 feature detection; run with `--respond all`), `argv`, `sig` (SIGINT/SIGBREAK/0x03 logger), `tree` (spawns grandchildren). |
| `fake-agent/npm-prefix/` | `fakeagent.cmd` = byte-for-byte npm cmd-shim template (copied from `%APPDATA%\npm\codex.cmd`, target changed); `naiveagent.cmd` = shim without npm's `goto #_undefined_#` trick (control). |
| `shim-launch/` | `shimlaunch.js` = reference algorithm (quoting, validation, npm-shim parser) to port to `sb-pty/src/shim.rs`; `s02-argv.js` = argv matrix. |
| `ctrl-break/s11.ps1` | S-11 matrix: helper does FreeConsole/AttachConsole/GenerateConsoleCtrlEvent. |
| `xterm-suppress/` | `s23-test.ts` + `run.ps1`: bundles xterm.js 6 `src/headless` from a source checkout with an existing esbuild and checks which queries still produce `onData` replies. |
| `results/` | Raw captures (`*.bin` = exact output-pipe bytes, `*.bin.events.txt` = timeline) from the last run. |

## Rerun

```powershell
cd spikes
powershell -File conpty-probe\build.ps1
$node = (Get-Command node).Source; $fa = "$PWD\fake-agent\fake-agent.js"

# S-01: OSC passthrough + query handling (flags 7 = portable-pty; try 0, 6, 8, 15)
conpty-probe\conpty-probe.exe capture --cmd "`"$node`" `"$fa`" seq $PWD\results\s01-f7.log raw" --flags 7 --respond cpr --out results\s01-f7.bin
#   then: results\s01-f7.log lines with ev=stdin are the replies the AGENT received (from conhost, not from us)
conpty-probe\conpty-probe.exe capture --cmd "`"$node`" `"$fa`" q2 $PWD\results\s01-q2.log" --out results\s01-q2.bin
conpty-probe\conpty-probe.exe capture --cmd "`"$node`" `"$fa`" same" --out results\s01-same.bin
conpty-probe\conpty-probe.exe capture --cmd "`"$node`" `"$fa`" order" --out results\s01-order.bin
#   bundled OpenConsole variant (CI): add  --conpty-dll <dir>\conpty.dll   (OpenConsole.exe must be in the same dir)

# S-02: argv matrix (A cmd-quoted, A! unvalidated, E env-indirection, D node-direct)
node shim-launch\s02-argv.js            # -> results\s02\summary.json, expect A/D = EXACT or REJECTED
# S-02: Ctrl+C through the shim and job kill
$shim = "$PWD\fake-agent\npm-prefix\fakeagent.cmd"
conpty-probe\conpty-probe.exe capture --cmd "C:\Windows\System32\cmd.exe /d /v:off /s /c `"`"$shim`" `"sig`" `"$PWD\results\sig.log`" `"cooked`" `"4`"`"" --send-on "READY=03"
conpty-probe\conpty-probe.exe capture --cmd "C:\Windows\System32\cmd.exe /d /v:off /s /c `"`"$shim`" `"tree`" `"$PWD\results\tree.log`" `"3`"`"" --kill-at 1500

# S-11
powershell -File ctrl-break\s11.ps1     # -> results\s11\summary lines

# S-17 job race (200 launches each; post-spawn assignment vs CREATE_SUSPENDED; --delay-us widens the window)
conpty-probe\conpty-probe.exe race --n 200 --mode post
conpty-probe\conpty-probe.exe race --n 200 --mode suspended
conpty-probe\conpty-probe.exe race --n 50 --mode post --delay-us 20000

# S-23 (needs a read-only clone of xtermjs/xterm.js and any existing esbuild >= 0.18)
powershell -File xterm-suppress\run.ps1 -XtermSrc <xterm.js clone> -Esbuild <node_modules\esbuild\bin\esbuild>
```

Every probe run kills its tree through the Job Object; after a run `Get-Process node,cmd,ping` should show nothing new.

## Expected results (inbox conhost, Windows 11 build 26300, conhost 10.0.26100.10068)

- S-01: unknown OSCs (7501, 9, 777, 7, 1337, 9;4) pass byte-exact; OSC 0/2 are re-emitted by conhost as `ESC]0;…BEL`; DA1/DA2/DSR/CPR/DECXCPR/DECRQM/CSI 18 t/DA3 are answered **by conhost** and never reach the host; OSC 10/11/12/52 queries and XTGETTCAP are swallowed with no reply; OSC 4 query, CSI 14 t, CSI ? u and CSI > q are forwarded.
- S-02: A and D give EXACT for every allowed argument; A! shows `%PATH%` expansion and quote breakage.
- S-11: CTRL_BREAK and CTRL_C (group 0) arrive; group=pid works only for a CREATE_NEW_PROCESS_GROUP leader.
- S-17: `suspended` = 0 escapes always; `post` = 0 escapes at natural window, escapes once the window exceeds the child's time-to-first-CreateProcess.
- S-23: `final` column all `-`.

## CI design for the bundled OpenConsole variant

The NuGet package `Microsoft.Windows.Console.ConPTY` is not on this machine (no downloads allowed). CI job
`spikes-conpty` on `windows-2022` and `windows-2025` runners:

1. `nuget install Microsoft.Windows.Console.ConPTY -Version 1.25.261109001 -OutputDirectory $env:RUNNER_TEMP\conpty`
   (or `Invoke-WebRequest https://www.nuget.org/api/v2/package/Microsoft.Windows.Console.ConPTY/1.25.261109001` and unzip).
2. Copy `runtimes\win-x64\native\conpty.dll` and `build\native\runtimes\x64\OpenConsole.exe` (paths per the package
   layout; the job lists the nupkg tree and fails loudly if either file is missing) into `$env:RUNNER_TEMP\oc\`.
3. Build the probe and run the S-01 commands twice: without and with `--conpty-dll $env:RUNNER_TEMP\oc\conpty.dll`.
4. `spikes/ci/assert-s01.js` (to be written with the Rust port; the expected values are the tables in the findings
   doc) compares each `results\*.bin` and agent `*.log` against the golden expectations per variant and fails on
   any difference, so a ConPTY update that starts forwarding queries or reordering OSCs is caught.
