# Windows ConPTY unknowns: S-01, S-02, S-11, S-17, S-23, U-30

Date: 2026-12-09. Machine: Windows 11 Home, `ver` = **Microsoft Windows [Version 10.0.26300.10075]**,
`C:\Windows\System32\conhost.exe` FileVersion **10.0.26100.10068 (WinBuild.160101.0800)** (the inbox ConPTY host;
it runs as `conhost.exe --headless --inheritcursor --width 80 --height 25 --signal 0x… --server 0x…`), node v22.23.2.

Harnesses (regression tests, rerun instructions in `spikes/README.md`):

- `spikes/conpty-probe/ConptyProbe.cs` → `conpty-probe.exe` (C# 5, built with the inbox .NET Framework `csc.exe`; raw
  CreatePseudoConsole / PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE / CreateProcessW / Job Object / completion port P/Invoke).
- `spikes/fake-agent/fake-agent.js` (+ `npm-prefix/fakeagent.cmd`, a byte-identical copy of npm's cmd-shim template).
- `spikes/shim-launch/shimlaunch.js` (reference launch algorithm) and `s02-argv.js` (argv matrix).
- `spikes/ctrl-break/s11.ps1`, `spikes/xterm-suppress/s23-test.ts` + `run.ps1`.
- Raw evidence: `spikes/results/` (`*.bin` are exact output-pipe bytes; `*.log` are what the agent received).

In byte quotes below, `\e` = 0x1B, `\a` = 0x07, `\e\` = ST.

**Not available here:** the bundled `Microsoft.Windows.Console.ConPTY 1.25.261109001` (`conpty.dll` + `OpenConsole.exe`)
could not be tested (no downloads). The probe accepts `--conpty-dll <path>` (LoadLibrary + GetProcAddress, same as
portable-pty's sideload). The CI job that runs the same matrix against it is specified in `spikes/README.md`
("CI design for the bundled OpenConsole variant"). Every verdict below is for the **inbox conhost**. The design does
not depend on the bundled variant behaving differently: it works with whichever host forwards or answers what.

---

## S-01 / U-10: OSC passthrough and terminal queries through ConPTY

**Verdict: PARTIAL.** Unknown OSCs pass through byte-exact. But conhost **answers most CSI queries itself**,
**silently drops OSC 10/11/12/52 queries**, **re-emits titles**, **reorders OSCs ahead of text written in the same
write() call**, and **drops every OSC the host writes to the input pipe**. That last point means the daemon can
never deliver an OSC reply (OSC 7501 `?`, OSC 4/10/11) through inbox ConPTY.

### Evidence 1: output passthrough (`fake-agent seq`, flags 0x7, `results/s01-f7.bin`)

Each test was written as `<<name>>` + SEQ + `<</name>>\r\n` in one `process.stdout.write`, 60 ms apart.

| Sent by agent | Bytes on the host output pipe | Result |
|---|---|---|
| `\e]7501;state=working;kind=x\a` | `\e]7501;state=working;kind=x\a` | byte-exact |
| `\e]7501;state=blocked;kind=permission;msg=Allow%20Bash?\e\` | identical | byte-exact (ST kept) |
| `\e]7501;?\e\` (and `\e]7501;?\a`) | identical | **forwarded, not answered** |
| `\e]9;Build finished\a`, `\e]9;Needs approval\e\` | identical | byte-exact |
| `\e]9;café ✓ 🚀\a` | `\e]9;caf\xc3\xa9 \xe2\x9c\x93 \xf0\x9f\x9a\x80\a` | UTF-8 byte-exact |
| `\e]777;notify;Claude Code;Permission needed\a` | identical | byte-exact |
| `\e]7;file://host/C:/x\e\`, `\e]1337;SetUserVar=a=Yg==\a`, `\e]9;4;1;50\a` | identical | byte-exact |
| `\e]133;A\e\` | identical, **kept in place** within the text | conhost handles FTCS marks in-band |
| `\e]0;title-zero\a` | `\e]0;title-zero\a`, emitted **after** the line's text | re-emitted |
| `\e]2;title-two\e\` | `\e]0;title-two\a` | **rewritten**: OSC 2 → OSC 0, ST → BEL |
| `\e]8;;https://x.test\e\link\e]8;;\e\` | `\e]8;id=15136-1;https://x.test\e\link\e]8;;\e\` | rewritten (conhost adds `id=`) |
| `\e[>q` (XTVERSION), `\e[14t`, `\e[?u` (kitty), `\e]4;1;?\e\` | identical | forwarded, unanswered |
| `\x07` (BEL) | `\a` | forwarded |
| C1 OSC `U+009D … U+009C` | `9;c1-osc` (C1 bytes dropped, payload printed as text) | not a sequence |

PSEUDOCONSOLE_PASSTHROUGH_MODE (0x8) changes nothing on this build: flags 0x0, 0x6, 0x8 and 0xF give
identical OSC/query behaviour (`results/s01-f{0,6,8,15}.bin`). Flag 0x1 only adds the startup `\e[6n` handshake.

Conhost preamble at startup (flags 0x7): `\e[6n` (waits for CPR) then `\e[?9001h\e[?1004h\e[m\e]0;C:\Program Files\nodejs\node.exe\a\e[?25h`.
Without INHERIT_CURSOR (flags 0x0/0x6/0x8): `\e[?9001h\e[?1004h` … `\e[?25l\e[2J\e[m\e[H` (clears the screen).
At ClosePseudoConsole: `\e[?9001l\e[?1004l`. `\e[?9001h` is sent **even without** PSEUDOCONSOLE_WIN32_INPUT_MODE.
Plain VT input (`0x03`, text, CSI) works regardless, as S-02 shows.

**Titles:** conhost emits its own title `\e]0;<image path of the direct child>\a` at startup. Through an npm shim it
emits `\e]0;C:\Windows\System32\cmd.exe\a` and then `\e]0;C:\WINDOWS\system32\cmd.exe \a`, from the shim's
`title %COMSPEC%`. Note the trailing space (`results/s02-sig-npmshim-cooked.bin`).

### Evidence 2: queries (agent in raw mode logs exactly what arrives on its stdin)

| Query from agent | Reaches host? | What the agent received (hex → text) | Who answered |
|---|---|---|---|
| `\e[c` DA1 | no | `\e[?61;6;7;21;22;23;24;28;32;42c` | **conhost** |
| `\e[>c` DA2 | no | `\e[>0;10;1c` | **conhost** |
| `\e[=c` DA3 | no | `\eP!\|00000000\e\` | **conhost** |
| `\e[5n` DSR | no | `\e[0n` | **conhost** |
| `\e[6n` CPR | no | `\e[15;10R` (conhost's own buffer cursor) | **conhost** |
| `\e[?6n` DECXCPR | no | `\e[?3;12;1R` | **conhost** |
| `\e[?2026$p` / `\e[?1$p` / `\e[?2004$p` | no | `\e[?2026;0$y` / `\e[?1;2$y` / `\e[?2004;2$y` | **conhost** |
| `\e[18t` | no | `\e[8;30;120t` | **conhost** |
| `\e]10;?\e\`, `\e]11;?\a`, `\e]12;?\e\`, `\e]52;c;?\e\` | **no** | nothing, ever | **swallowed** |
| `\eP+q544e\e\` (XTGETTCAP) | no | nothing | swallowed |
| `\e]4;1;?\e\`, `\e]7501;?`, `\e[14t`, `\e[?u`, `\e[>q` | **yes**, byte-exact | nothing unless the host replies | forwarded |

### Evidence 3: host → agent input (`results/s01-input.log`)

Written to the ConPTY input pipe, and what the raw-mode agent read:

| Host wrote | Agent got |
|---|---|
| `abc` | `abc` |
| `\e[?62;22c`, `\e[5;5R`, `\e[200~paste\e[201~` | identical |
| `\e]7501;?:states=idle\e\` and the `\a` variant | **nothing (dropped)** |
| `\e]11;rgb:1111/1111/1111\e\` | **nothing (dropped)** |
| `\e[I` (focus in) | nothing (conhost consumes it: it enabled `?1004h` itself) |
| `x\xc2\x9dy` (C1) | `xy` |

### Evidence 4: OSC 7501 rev 0.4 feature detection (`fake-agent fd`, probe `--respond all`)

The agent writes `\e]7501;?\e\` + `\e[c` (one write, or two writes 1 ms or 30 ms apart). The host saw the `7501;?`
and wrote the reply at about 75 ms. In all three variants the agent received **only** conhost's DA1
(`\e[?61;6;7;21;22;23;24;28;32;42c`, 4–50 ms) and logged `DA1 only (7501 reply missing)`.
**OSC 7501 feature detection cannot succeed through inbox ConPTY.**

### Evidence 5: ordering (`results/s01-same.bin`, `results/s01-order.bin`)

- One write `S1a` + `\e]7501;…\e\` + `S1b\r\n` → pipe: `\e]7501;state=working;n=1\e\` then `S1aS1b\r\n`. The OSC
  **jumps ahead** of text written before it in the same write. This was the same for OSC 9, 777 and 7501, including
  across an embedded `\r\n`. OSC 133 stayed in place (`S4a\e]133;A\e\S4b`). A title in the same write came out
  **after** all the text (`S6aS6bS6c\r\n\e]0;t6\a`).
- Separate writes ≥ 1 ms apart (`[T1-n]`, OSC, `[T2-n]`, 10 delays from 0 to 50 ms) arrived in exact order, each as
  its own pipe read.
- Rule: conhost flushes passthrough OSCs immediately and paints the text of that write batch at the next frame.
  Order is preserved **between writes**, not **inside one write**.

### Evidence 6: INHERIT_CURSOR hang

With flags 0x7 and no CPR answer: the pipe shows only `\e[6n`, and `cmd /c echo hello` never runs (TIMEOUT at
4 s, `results/s01-cpr-unanswered.bin`). The S-17 first run hit the same hang by accident: the probe set its
responder after the reader thread had already seen `\e[6n` (`results/s17-race-run1-cpr-bug.txt`, 50/50 launches
stalled, plus slow ClosePseudoConsole).

### Evidence 7: stdio leak without STARTF_USESTDHANDLES

With the probe's stdout redirected to a file and `--no-stdhandles`, `cmd /c echo LEAKTEST` printed to the
**probe's redirected stdout**, not to the pseudoconsole (`results/s01-nostdhandles.stdout.txt`). With
`STARTF_USESTDHANDLES` + `INVALID_HANDLE_VALUE` ×3 (portable-pty's choice), the output goes to the ConPTY.

### DESIGN DECISIONS (S-01)

1. **Pseudoconsole flags = `PSEUDOCONSOLE_RESIZE_QUIRK` (0x2) only.** Drop INHERIT_CURSOR (a mandatory CPR
   handshake that hangs the child if missed; it brings nothing to a fresh pane) and WIN32_INPUT_MODE (no effect;
   conhost sends `?9001h` anyway). Update 04 §1.1 and IT-PTY-06: with 0x2 there is no startup `\e[6n`.
   Defence in depth: the reader thread still answers any `\e[6n` it sees in output with `\e[<row>;<col>R` from the
   VT mirror, **inside the reader thread before the bytes are queued**.
2. **STARTUPINFOEXW:** `dwFlags = STARTF_USESTDHANDLES`, `hStdInput = hStdOutput = hStdError = INVALID_HANDLE_VALUE`
   (mandatory; the daemon's stdio is redirected to log files).
3. **Query responder rule: "answer only what is forwarded".** The responder answers a query only if it appears in
   the output stream, in stream order, synchronously in the reader thread. Inbox conhost answers DA1/DA2/DA3/DSR/
   CPR/DECXCPR/DECRQM/`18t` itself and they never appear, so there are no double replies. A host that forwards them
   (OpenConsole, CI) gets the 04 §8 replies. Per forwarded query on inbox:
   - `CSI 14 t` → `\e[4;<h>;<w>t` (CSI replies pass the input path).
   - `CSI > q`, `CSI ? u` → no reply (as 04 §8).
   - `OSC 4/10/11/12 ; ?` and `OSC 7501 ; ?` → **do not reply.** Conhost drops OSC on input, so a reply only wastes
     bytes. Record `queries.osc_reply_dropped += 1` for diagnostics.
4. **OSC 7501 feature detection is impossible through inbox ConPTY.** Advertise support out of band:
   `TERM_PROGRAM=Switchbay` is already set (04 §4). Add `SWITCHBAY_OSC7501=0.4` (no `TOKEN`/`KEY` substring, so it
   survives the scrubbers). Adapters MUST NOT depend on the `?` handshake. Agents that only emit 7501 after a
   successful `?` handshake will never emit it on Windows inbox; the hook path (05) stays primary. Re-test with
   OpenConsole in CI: if it forwards input OSC, the bundled host restores the handshake automatically (no code
   change, because of rule 3).
5. **Theme queries:** OSC 10/11 never get an answer on inbox, so agents fall back after conhost's DA1. To pass the
   theme anyway, set `COLORFGBG=15;0` (dark theme) or `0;15` (light) in the environment (04 §4 step 4).
6. **OSC router:** accept BEL and ST terminators. Treat OSC 0 and OSC 2 the same (conhost rewrites 2→0). **Drop
   titles generated by conhost:** ignore a title that equals, case-insensitively after trimming whitespace, the
   direct child's image path, `%SystemRoot%\System32\cmd.exe`, or `%COMSPEC%`. Never use OSC position relative to
   text: treat 7501/9/777 as out-of-band events with arrival-time timestamps (they can precede the text of the same
   frame). OSC 133 may be used positionally.
7. **OSC 8:** expect conhost-injected `id=<n>-<m>` parameters; pass them through.

---

## S-02 / U-09: npm `.cmd` shims inside ConPTY

**Verdict: CONFIRMED for both launch modes, with corrections.** argv survives byte-exact under the validation rules
(with a fix: trailing backslashes are allowed if doubled). Ctrl+C reaches node. The npm template's
`goto #_undefined_#` line prevents the "Terminate batch job" prompt. A job kill leaves zero processes.
**node-direct is strictly more robust** and becomes the default for recognised npm shims.

Real shim (read only, `%APPDATA%\npm\codex.cmd`, the same template as `gemini.cmd`):

```
@ECHO off
GOTO start
:find_dp0
SET dp0=%~dp0
EXIT /b
:start
SETLOCAL
CALL :find_dp0

IF EXIST "%dp0%\node.exe" (
  SET "_prog=%dp0%\node.exe"
) ELSE (
  SET "_prog=node"
  SET PATHEXT=%PATHEXT:;.JS;=;%
)

endLocal & goto #_undefined_# 2>NUL || title %COMSPEC% & "%_prog%"  "%dp0%\node_modules\@openai\codex\bin\codex.js" %*
```

`opencode.cmd` is a different npm template that runs a native exe:
`"%dp0%\node_modules\@opencode\cli\bin\opencode.exe"   %*`.

### argv matrix (`node spikes/shim-launch/s02-argv.js`, `results/s02/summary.json`)

A = `cmd.exe /d /v:off /s /c ""<shim>" "a1" …"` with validation and trailing-backslash doubling. A! = A without
validation. E = env indirection (`"%SB_ARG_n%"`). D = node-direct (`"node.exe" "<script>" <MSVCRT-quoted args>`).

| Case | Args | A | A! | E | D |
|---|---|---|---|---|---|
| plain / spaces / tab | `a b`, `  lead and trail  `, `C:\Program Files\x y`, `a<TAB>b` | EXACT | EXACT | EXACT | EXACT |
| empty | `""`, `x`, `""` | EXACT | EXACT | n/a | EXACT |
| metachars | `a&b`, `a\|b`, `a<b>c`, `x && echo PWNED`, `(paren)`, `semi;colon,comma=eq` | EXACT | EXACT | EXACT | EXACT |
| caret | `^`, `a^b`, `^^`, `a^&b` | EXACT | EXACT | EXACT | EXACT |
| bang | `!`, `hi!`, `!PATH!`, `a!b!c` | EXACT | EXACT | EXACT | EXACT |
| unicode | `café`, `日本語`, `🚀 rocket`, `İstanbul ß` | EXACT | EXACT | EXACT | EXACT |
| backslash | `C:\dir\`, `a\\b`, `\\server\share\`, `trail\\` | **EXACT** (doubling) | EXACT | MISMATCH | EXACT |
| percent | `100%`, `%PATH%`, `%NOPE_SB%`, `%%`, `%~dp0`, `50% off %USERNAME%` | REJECTED | **`%PATH%` → full PATH value, `%USERNAME%` → `samar`** | EXACT | EXACT |
| dquote | `say "hi"`, `"`, `a\"b`, `""` | REJECTED | **`["say hi","\" a\"b \"\""]`** (quoting broken; injectable) | n/a | EXACT |
| newline | `a\nb` | REJECTED | `["a"]` (truncated) | n/a | EXACT |

### Ctrl+C and kill (`results/s02-sig-*.bin/.log`, `s02-tree.bin`)

The probe wrote `0x03` to the input pipe as soon as `READY` appeared:

| Launch | Agent mode | Agent log | Pipe output / exit |
|---|---|---|---|
| node direct | cooked | `SIGINT` at t=10 ms | `GOT SIGINT`, exit 0 when the agent exits |
| npm shim via cmd (A) | cooked | `SIGINT` at t=14 ms | `GOT SIGINT`, cmd exit 0, **no prompt** |
| naive shim (no goto trick) | cooked | `SIGINT` at t=6 ms | **`Terminate batch job (Y/N)? `**; cmd hangs until TIMEOUT |
| npm shim via cmd (A) | raw | `stdin 03` | `GOT DATA 03` (no signal: raw mode clears ENABLE_PROCESSED_INPUT for the whole console, cmd included) |

Kill: npm shim → node → 3 grandchildren (one `detached:true`). `descendants before kill: node.exe:12672 node.exe:4784
node.exe:11620 node.exe:1520`; `TerminateJobObject=True`; 300 ms later `still alive = 0`. `tasklist /FI "PID eq …"`
reports "No tasks" for every grandchild. The completion port delivered `NEW_PROCESS` ×5 and then
`ACTIVE_PROCESS_ZERO`. A hard kill of the probe (simulated daemon crash, `Stop-Process -Force`) also removed cmd,
4× node and the headless conhost (KILL_ON_JOB_CLOSE; conhost exits when its pipes break).

### DESIGN DECISIONS (S-02)

Launch algorithm for `kind = cmd_shim | bat_shim` (port `spikes/shim-launch/shimlaunch.js` verbatim to
`sb-pty/src/shim.rs`):

1. Read the shim (≤ 64 KiB, UTF-8/ANSI). Split into trimmed, non-empty lines.
2. **Recognise npm cmd-shim:** require a line `SET dp0=%~dp0` and a line `:find_dp0` (case-insensitive). Require
   exactly one line ending in `%*`.
   - **node template:** the run line matches
     `^(?:endLocal & goto #_undefined_# 2>NUL \|\| title %COMSPEC% & )?"%_prog%"\s+"%dp0%\\([^"%*?<>|]+\.(?:js|cjs|mjs))"\s+%\*$`
     (case-insensitive), and some line starts with `IF EXIST "%dp0%\node.exe"`. Then `script = shimDir\<group1>`
     (must exist), and `program = shimDir\node.exe` if it exists, else the first `node.exe` on the session PATH
     (only `.exe`). → **node-direct:** `program = <node.exe>`, `args = [script, …plan.args]`, MSVCRT-quoted (the
     same quoting as `kind = exe`). No character restrictions except NUL. Command-line limit 32,767.
   - **exe template:** the run line matches `^"%dp0%\\([^"%*?<>|]+\.exe)"\s+%\*$` → treat as `kind = exe` with that
     path (opencode).
   - Anything else (pnpm/Volta/nvm/custom shims, shebang args, `NODE_PATH` setters) → step 3.
3. **cmd mode (fallback):** `program = %SystemRoot%\System32\cmd.exe`, raw command line
   `"C:\Windows\System32\cmd.exe" /d /v:off /s /c ""<shim>" "<a1>" "<a2>""`. Each argument (and the shim path) is
   wrapped in `"`, with any run of **trailing** backslashes doubled. Reject `"` `%` CR LF NUL with `-32017`
   (**remove the "ends with `\`" ban** from 04 §3.3: doubling makes it exact). Reject a total > 8191 chars with
   `-32013`.
4. Graceful stop in cmd mode with a non-npm shim: do not try to answer `Terminate batch job (Y/N)?`. After
   `graceMs`, `TerminateJobObject`.
5. Since node-direct makes the direct child `node.exe`, the session PID is the agent's PID. This helps S-11 and
   `claude agents`-style mapping.
6. Update 04 §3.3: node-direct becomes the default for recognised npm templates (`launcher.npm_shim_mode = "auto"`
   default, values `auto | cmd`). Reasons: it passes the argv matrix with zero restrictions, avoids the cmd
   Ctrl+C/batch-prompt class, avoids the BatBadBut class entirely, and fails closed into cmd mode.

---

## S-11 / U-18: Ctrl+Break / Ctrl+C into a ConPTY-hosted process from a helper

**Verdict: CONFIRMED** (with one required correction to the 04 §6 sequence).

`spikes/ctrl-break/s11.ps1`, `results/s11/summary.txt`. The helper is a separate process with no console of its
own (`GetConsoleWindow()=0`, `FreeConsole` → err 6). `AttachConsole(<agent pid>)` succeeded every time.
`GetConsoleProcessList` shows `[helper, node]`, or `[helper, cmd, node]` through the shim.

| Scenario | GenerateConsoleCtrlEvent | Agent received | Helper |
|---|---|---|---|
| direct, CTRL_BREAK, group 0 | TRUE | **SIGBREAK** | exit 0 |
| direct, CTRL_C, group 0 | TRUE | **SIGINT** | exit 0 |
| direct, CTRL_BREAK, group = agent pid (not a group leader) | **FALSE, err 87** | nothing | exit 0 |
| CREATE_NEW_PROCESS_GROUP, CTRL_BREAK, group = pid | TRUE | SIGBREAK | exit 0 |
| CREATE_NEW_PROCESS_GROUP, CTRL_BREAK, group 0 | TRUE | SIGBREAK | exit 0 |
| CREATE_NEW_PROCESS_GROUP, CTRL_C, group 0 | TRUE | **nothing** (new group disables Ctrl+C) | exit 0 |
| npm shim (cmd+node), CTRL_BREAK, group 0 | TRUE | SIGBREAK; cmd exit 0 | exit 0 |
| npm shim (cmd+node), CTRL_C, group 0 | TRUE | SIGINT; cmd exit 0 | exit 0 |
| direct, CTRL_BREAK, helper used **only** `SetConsoleCtrlHandler(NULL,TRUE)` | TRUE | SIGBREAK | **killed: exit 0xC000013A** |

`SetConsoleCtrlHandler(NULL, TRUE)` ignores only CTRL_C. CTRL_BREAK kills a helper that has no real handler.
In the first run the helper died before writing its log.

### DESIGN DECISION (S-11)

`switchbay-ctrl.exe --pid <direct child pid> --event break|c`, spawned by the daemon with
`DETACHED_PROCESS | CREATE_NO_WINDOW` (no console of its own) and a 5 s timeout:

```
FreeConsole();                                   // harmless if none (ERROR_INVALID_HANDLE)
if (!AttachConsole(pid)) exit(2);                // pid = any process on the pseudoconsole; use the direct child
SetConsoleCtrlHandler(NULL, TRUE);               // ignore CTRL_C ourselves
SetConsoleCtrlHandler(swallow_all, TRUE);        // BOOL WINAPI swallow_all(DWORD){ return TRUE; }  REQUIRED for CTRL_BREAK
if (!GenerateConsoleCtrlEvent(event /*CTRL_BREAK_EVENT=1 or CTRL_C_EVENT=0*/, 0 /*all processes on the console*/)) exit(3);
Sleep(100);                                      // let the console deliver before detaching
FreeConsole();
exit(0);
```

- Always group **0**. Never spawn agents with CREATE_NEW_PROCESS_GROUP: it disables Ctrl+C in the agent, which
  breaks cooked-mode `\x03` (IT-PTY-03).
- Keep the UI's Ctrl+Break action. `session.interrupt{kind:"ctrl_c"}` can use the same helper as a fallback when the
  agent is in cooked mode, but the primary Ctrl+C path stays `\x03` on input (S-02 shows it works).

---

## S-17 / U-22: job assignment race and portable-pty

**Verdict: CONFIRMED that the race is real; it was not observed at natural timing; CREATE_SUSPENDED eliminates it.
REFUTED that portable-pty 0.9.0 is usable as the default backend.** Decision: **DirectConptyBackend is the only
backend.** Drop the `portable-pty` dependency.

### Race measurement (`conpty-probe race`, `results/s17-race.txt`)

Child = `C:\Windows\System32\cmd.exe /d /c C:\Windows\System32\ping.exe -n 2 127.0.0.1`, launched in a fresh
pseudoconsole every time. The grandchild `ping.exe` was checked with `IsProcessInJob` 150–300 ms after spawn.
"Window" = time from CreateProcessW returning to AssignProcessToJobObject returning, plus an optional busy-wait
(`--delay-us`) to simulate the daemon thread being descheduled.

| Mode | Flags | Launches | Window avg / max | Escaped grandchildren |
|---|---|---|---|---|
| post-spawn assign | 0x7 | 200 | 24.5 µs / 215.6 µs | **0** |
| CREATE_SUSPENDED → assign → ResumeThread | 0x7 | 200 | 22.6 / 226.7 µs | **0** |
| post-spawn assign | 0x0 | 200 | 24.1 / 217.4 µs | **0** |
| CREATE_SUSPENDED | 0x0 | 200 | 22.3 / 205.3 µs | **0** |
| post + 1 / 2 / 5 / 10 ms delay | 0x7 and 0x0 | 50 each | 1.05 … 10.06 ms | **0** |
| post + 20 ms delay | 0x7 | 50 | 20.06 ms | **49 / 50** |
| post + 20 ms delay | 0x0 | 50 | 20.06 ms | **50 / 50** |
| post + 50 ms delay | 0x7 | 50 | 50.07 ms | **50 / 50** |
| post + 50 ms delay | 0x0 | 50 | 50.07 ms | **50 / 50** |
| **CREATE_SUSPENDED + 50 ms delay** before assign | 0x7 | 50 | 50.04 ms | **0** |
| **CREATE_SUSPENDED + 50 ms delay** before assign | 0x0 | 50 | 50.04 ms | **0** |
Reading: cmd.exe inside ConPTY takes **10–20 ms** from process start to its first CreateProcess. Post-spawn
assignment takes about 25 µs, so it wins by about 3 orders of magnitude. But any stall over about 10 ms on the
spawning thread (page faults, a loaded machine, an AV hook on CreateProcess, a debugger) lets grandchildren escape
KILL_ON_JOB_CLOSE. A native agent exe (claude.exe) can spawn sooner than cmd.exe. CREATE_SUSPENDED closes the window
completely: the child runs no user code before it is in the job.

Note: with INHERIT_CURSOR, an unanswered startup CPR blocks the child before its first instruction. The first race
run hit this through a probe bug (`results/s17-race-run1-cpr-bug.txt`: 50/50 launches "no grandchild",
ClosePseudoConsole slow, conhosts lingering until the probe exited). This is one more reason for decision S-01.1.

### portable-pty 0.9.0 source (wezterm `c2c5f3edfa21`, 2026-12-06, `pty/Cargo.toml` version = "0.9.0")

- `pty/src/win/pseudocon.rs` `PseudoCon::new`: flags **hard-coded**
  `PSEUDOCONSOLE_INHERIT_CURSOR | PSEUDOCONSOLE_RESIZE_QUIRK | PSEUDOCONSOLE_WIN32_INPUT_MODE`. `PASSTHROUGH_MODE` is
  defined but `#[allow(dead_code)]`. No way to pass flags.
- `spawn_command`: `CreateProcessW(…, 0, EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT, …)`. **No
  CREATE_SUSPENDED.** The main-thread handle is dropped immediately (`let _main_thread = OwnedHandle::from_raw_handle(pi.hThread)`),
  so even a fork could not resume. **No job object support anywhere** (`grep Job` → none). It does set
  `STARTF_USESTDHANDLES` + `INVALID_HANDLE_VALUE` (good, see S-01 evidence 7).
- `pty/src/cmdbuilder.rs` `cmdline()`: every argument goes through `append_quoted` (MSVCRT rules). It quotes only
  when the arg contains space/tab/LF/VT/`"`. **There is no raw command-line API.** Consequences: (a) the 04 §3.3
  `cmd.exe /s /c ""shim" "a""` line cannot be expressed: `"` becomes `\"`, which cmd does not understand. (b) Passing
  a shim's args individually leaves `a&b` unquoted, which is **command injection through cmd.exe** (the BatBadBut
  class).
- `current_directory()`: if the cwd is not a directory, it **silently falls back to `%USERPROFILE%`** (04 §3.2
  requires `-32014`).
- ClosePseudoConsole runs only in `Drop for PseudoCon`, which is reached only when **both** the master and the slave
  (shared `Arc<Mutex<Inner>>`) are dropped. There is no explicit closer.
- Output EOF only arrives after ClosePseudoConsole. The probe shows this every time: `child exited` at 55 ms, `hello`
  read at 66 ms (output after exit), `reader EOF` only after `ClosePseudoConsole returned`. This is the "read hangs
  after child exit" symptom in #4206.
- **wezterm issue #4206** ("portable-pty windows failed to write to pty", opened 2023-08-27): **still open**, labelled
  `T: docs`. The maintainer calls it a lifecycle/documentation issue (dropping the slave early). The workarounds are a
  waiter thread on `child.wait()`, and keeping the master alive until the child exits. There is no fix commit.

### DESIGN DECISION (S-17): DirectConptyBackend, exact call sequence (`crates/sb-pty/src/direct/`, `windows` 0.101)

Spawn (one run):

1. `CreatePipe(&in_r, &in_w, NULL, 0)` and `CreatePipe(&out_r, &out_w, NULL, 0)`. Both are non-inheritable;
   synchronous I/O.
2. Resolve ConPTY: if `<exe dir>\conpty.dll` exists, `LoadLibraryExW(that path, NULL, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32)`
   and `GetProcAddress` for `CreatePseudoConsole`/`ResizePseudoConsole`/`ClosePseudoConsole`; else kernel32.
   Record which one in `launch.json`.
3. `CreatePseudoConsole(COORD{X:cols, Y:rows}, in_r, out_w, PSEUDOCONSOLE_RESIZE_QUIRK /*0x2*/, &hpc)`; fail on
   HRESULT ≠ S_OK.
4. `CloseHandle(in_r); CloseHandle(out_w);` (conhost holds duplicates; otherwise EOF never comes).
5. **Start the reader thread on `out_r` now**, before CreateProcess: a blocking `ReadFile` loop with a 64 KiB buffer.
   Per chunk: the query responder (S-01.3, writes replies to `in_w` synchronously), then the ring, mirror and IPC.
6. Job: `CreateJobObjectW(NULL, NULL)`. `SetInformationJobObject(JobObjectExtendedLimitInformation, LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION)`.
   `port = CreateIoCompletionPort(INVALID_HANDLE_VALUE, NULL, 0, 1)`.
   `SetInformationJobObject(JobObjectAssociateCompletionPortInformation, {CompletionKey: job, CompletionPort: port})`.
7. `InitializeProcThreadAttributeList(NULL, 1, 0, &size)`, allocate, `InitializeProcThreadAttributeList(list, 1, 0, &size)`,
   `UpdateProcThreadAttribute(list, 0, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE /*0x00020016*/, hpc /*the HPCON value itself*/, sizeof(HPCON), NULL, NULL)`.
8. `STARTUPINFOEXW si = {0}; si.StartupInfo.cb = sizeof(STARTUPINFOEXW); si.StartupInfo.dwFlags = STARTF_USESTDHANDLES;`
   `hStdInput = hStdOutput = hStdError = INVALID_HANDLE_VALUE; si.lpAttributeList = list;`
9. `CreateProcessW(lpApplicationName = absolute program, lpCommandLine = mutable UTF-16 copy of the full command line
   (quoted program + args per S-02, or the raw cmd line), NULL, NULL, bInheritHandles = FALSE,
   EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | CREATE_SUSPENDED, env block (04 §4), cwd, &si.StartupInfo, &pi)`.
   Never set CREATE_NEW_PROCESS_GROUP (S-11).
10. `AssignProcessToJobObject(job, pi.hProcess)`. On failure: `TerminateProcess(pi.hProcess, 1)`, clean up, and
    fail the launch with `-32013 {step:"job_assign"}`.
11. `ResumeThread(pi.hThread)`. On a return of `(DWORD)-1`: `TerminateJobObject(job, 1)` and fail.
    Then `CloseHandle(pi.hThread)`, `DeleteProcThreadAttributeList(list)`, free.
12. Waiter thread: `WaitForSingleObject(pi.hProcess, INFINITE)` → `GetExitCodeProcess`. Then drain
    `GetQueuedCompletionStatus(port, …, 500 ms)` until `JOB_OBJECT_MSG_ACTIVE_PROCESS_ZERO` (msg 4, observed after
    every kill and natural exit in the probe) or timeout (→ "N background processes still running", 04 §5.4).

Resize: `ResizePseudoConsole(hpc, COORD{cols, rows})`.

Kill: `TerminateJobObject(job, 1)` → close (below) → `CloseHandle(job)`, `CloseHandle(port)`.

Close (natural exit or kill): call `ClosePseudoConsole(hpc)` **on a separate thread**, while the reader keeps
draining until `ReadFile` fails with `ERROR_BROKEN_PIPE` or returns 0 bytes. Then `CloseHandle(out_r)` and
`CloseHandle(in_w)`. Join the closer with a 5 s timeout and log `conpty_close_slow` if it is exceeded (observed
≈ 0.4 s inbox).

Tests to keep: IT-PTY-04 gets the S-17 race (200 launches post vs suspended, plus a 20 ms injected-delay variant
that MUST escape in post mode and MUST NOT escape in suspended mode, which proves the test still detects escapes).

---

## S-23 / U-25: suppressing xterm.js 6 replies

**Verdict: PARTIAL.** The mechanism works: custom handlers run before the built-ins and `return true` prevents the
reply. But the 03 §8.5 handler set **misses three reply paths**: kitty `CSI ? u`, DECRQSS `DCS $ q`, and the
unsolicited `CSI ? 997 ; N n` after `DECSET 2031`.

Source: xtermjs/xterm.js at `196f7bca6f8c` (2026-11-27), package version 6.0.0, read only.

- Dispatch order: `src/common/parser/EscapeSequenceParser.ts` lines 717–723. `const handlers = this._csiHandlers[ident];
  for (j = handlers.length - 1; j >= 0; j--) { if (handlers[j](params) === true) break; }`. The last registered
  handler runs first. The built-ins are registered in the `InputHandler` constructor (`InputHandler.ts` 205–375)
  before user code can run, so user handlers always run first. If any handler returns `true`, the defaults do not
  run. OSC uses the same pattern: `OscParser.ts` 156–163 (`this._active[j].end(success)` from the end, break on
  `true`); the remaining handlers get `end(false)` for cleanup only.
- The identifier is exact: `{final:'c'}` covers `CSI c` and `CSI 0 c` but not `CSI > c`. Valid prefixes are 0x3c–0x3f
  only (`_identifier`, lines 338–373).
- Public API handlers receive `params.toArray()` (`common/public/ParserApi.ts` line 14), so `p[0]` is a number.
- Reply sites (`coreService.triggerDataEvent`) in `src/common/InputHandler.ts`:
  - DA1: 1712/1714
  - DA2: 1751–1759
  - XTVERSION: 1776
  - DECRQM: 2356
  - DSR/CPR: 2748/2754
  - DECXCPR: 2769
  - colour-scheme query event: 2790 → `CoreBrowserTerminal._reportColorScheme` (267)
  - `CSI 18 t`: 2953; `CSI 14/16 t` raise an event → `CoreBrowserTerminal._reportWindowsOptions`
  - DECRQSS: 3519
  - kitty query: 3584 (only if `vtExtensions.kittyKeyboard`)
  - OSC 4/10/11/12 `?`: `onColor` REPORT → `CoreBrowserTerminal._handleColorEvent` (211ff)

Empirical check (`spikes/xterm-suppress/run.ps1`: xterm.js `src/headless` bundled with an esbuild 0.21.5 already
on disk; `results/s23-output.txt`). The terminal was created with every reply-producing option on
(`vtExtensions.kittyKeyboard`, all `windowOptions`).

| Query | baseline onData | 03 §8.5 handlers | recommended |
|---|---|---|---|
| `CSI c`, `CSI 0 c` | `\e[?1;2c` | - | - |
| `CSI > c` | `\e[>0;276;0c` | - | - |
| `CSI 5 n` / `CSI 6 n` / `CSI ? 6 n` | `\e[0n` / `\e[1;1R` / `\e[?1;1R` | - | - |
| `CSI ? 996 n` | colour-scheme event → `\e[?997;Nn` | - | - |
| `CSI ? 2004 $ p` / `CSI 4 $ p` | `\e[?2004;2$y` / `\e[4;2$y` | - | - |
| `CSI > q`, `CSI > 0 q` | `\eP>\|xterm.js(6.0.0)\e\` | - | - |
| `CSI 14 t`, `CSI 16 t` / `CSI 18 t` | window-report event / `\e[8;24;80t` | - | - |
| **`CSI ? u`** | `\e[?0u` | **`\e[?0u` (LEAKS)** | - |
| **`DCS $ q m ST`** | `\eP1$r0m\e\` | **`\eP1$r0m\e\` (LEAKS)** | - |
| `OSC 4;1;?`, `OSC 10/11/12;?` | onColor REPORT → OSC reply | - | - |
| **`CSI ? 2031 h`** | mode on → `\e[?997;Nn` on every theme change | **mode on (LEAKS later)** | - |
| `CSI = c`, `OSC 7501;?`, `ESC Z`, ENQ, XTGETTCAP | - | - | - |

With the recommended set, these still worked: OSC 10 set (`colorEvents=[{type:1,index:256,color:[255,0,0]}]`),
OSC 2 title, the `CSI 22;0 t`/`23;0 t` title stack (`title=a`), `?1049h` (alternate buffer), and `?2004h`
(bracketed paste on). None of them emitted onData.

### DESIGN DECISION (S-23): normative `app/src/lib/term/suppressReplies.ts`

```ts
import type { Terminal, IDisposable } from '@xterm/xterm';

/** Call once, right after `new Terminal(...)`, before the first write. Returns a disposable. */
export function suppressReplies(term: Terminal): IDisposable {
  const p = term.parser;
  const swallow = () => true;
  const ds: IDisposable[] = [
    p.registerCsiHandler({ final: 'c' }, swallow),                                   // DA1
    p.registerCsiHandler({ prefix: '>', final: 'c' }, swallow),                      // DA2
    p.registerCsiHandler({ prefix: '=', final: 'c' }, swallow),                      // DA3
    p.registerCsiHandler({ final: 'n' }, swallow),                                   // DSR 5n, CPR 6n
    p.registerCsiHandler({ prefix: '?', final: 'n' }, swallow),                      // DECXCPR, ?996n colour-scheme query
    p.registerCsiHandler({ intermediates: '$', final: 'p' }, swallow),               // DECRQM (ANSI)
    p.registerCsiHandler({ prefix: '?', intermediates: '$', final: 'p' }, swallow),  // DECRQM (private)
    p.registerCsiHandler({ prefix: '>', final: 'q' }, swallow),                      // XTVERSION
    p.registerCsiHandler({ prefix: '?', final: 'u' }, swallow),                      // kitty keyboard query
    p.registerCsiHandler({ final: 't' }, (ps) => [11, 13, 14, 15, 16, 18, 19, 20, 21].includes(ps[0] as number)), // window reports; 22/23 still run
    p.registerCsiHandler({ prefix: '?', final: 'h' }, (ps) => ps.length === 1 && ps[0] === 2031), // block DECSET 2031 (unsolicited ?997n)
    p.registerDcsHandler({ intermediates: '$', final: 'q' }, swallow),               // DECRQSS
    p.registerDcsHandler({ intermediates: '+', final: 'q' }, swallow),               // XTGETTCAP (future-proof)
    ...[4, 10, 11, 12, 17, 19].map((id) => p.registerOscHandler(id, (d) => d.split(';').includes('?'))), // colour queries only; sets fall through
    p.registerOscHandler(52, (d) => d.split(';')[1] === '?'),                        // clipboard read, if a clipboard addon is ever loaded
  ];
  return { dispose: () => ds.forEach((d) => d.dispose()) };
}
```

Plus: never set `windowOptions` (all false is the default). Leave `vtExtensions.kittyKeyboard` off. Do not register
an OSC 7501 handler in the UI (xterm.js has no default for it; the daemon strips nothing). Focus reports
(`\e[I`/`\e[O`, from conhost's `?1004h`) are input, not replies; conhost consumes them, so they stay enabled.
vitest (`@xterm/headless`) test = `s23-test.ts` table: every query row must produce no onData.

---

## U-30: generic preset commands

| Name | `where` | Installed | Version | Help result | Resume / prompt / worktree flags |
|---|---|---|---|---|---|
| opencode | `%APPDATA%\npm\opencode`, `opencode.cmd` | yes (npm `@opencode/cli`; the shim runs the native `node_modules\@opencode\cli\bin\opencode.exe`) | `opencode --version` → `opencode v2.4.1` | `opencode <subcommand> [flags] [<directory>]` | `--continue, -c` (last session); `--session, -s string` ("Session ID to continue, or to create if it does not exist"); `--prompt string`; `--auto` (auto-approve); positional `[directory]`; **no worktree flag**; subcommands `run`, `session`, `acp`, `serve`, … (`results/u30/opencode-help.txt`) |
| aider | `C:\Users\<u>\.local\bin\aider.exe` | yes (uv tool `aider-chat`, `dist-info` = **0.86.2**, CPython 3.13.5) | **broken**: `--help` and `--version` both crash on `ModuleNotFoundError: No module named 'audioop'` / `'pyaudioop'` (pydub on Python 3.13) | no flags observable | not verified → none |
| copilot | `…\Microsoft VS Code\bin\copilot-shim\copilot.exe` (+ extensionless `copilot` sh script) | **no**. Only VS Code's launcher stub; its strings show it offers to *install* GitHub Copilot CLI ("GitHub Copilot CLI was not found…", MSI/winget download). **Not executed** (could trigger a download prompt). | - | - | none |
| amp | not found | no | - | - | none |
| qwen | not found | no | - | - | none |

### DESIGN DECISIONS (U-30)

- All generic presets launch with **the command name only, no flags**: `opencode`, `aider`, `copilot`, `amp`,
  `qwen`. `resume_args` is unset (not resumable) for aider, copilot, amp and qwen.
- opencode is the one exception with verified flags. `resume_args = ["--session", "{agentSessionId}"]`, enabled only
  when the version probe matches `^opencode v(\d+)\.(\d+)\.(\d+)` and the version is ≥ 2.4.1. Switchbay has no
  source for the opencode session ID yet, so in practice resume shows "Continue last session" → `["--continue"]` as
  an explicit user action only. No worktree flag: worktree launches use the worktree directory as cwd.
- Detection:
  - **Exclude any candidate path containing `\bin\copilot-shim\`** (VS Code installer stub). Report it as
    "Copilot CLI not installed (VS Code launcher found)". Never run its `--version`.
  - A non-zero `--version` exit (aider) → status `installed_broken` with the first stderr line. The preset stays
    launchable, and the user sees the error in the pane.
  - `opencode.cmd` resolves through the S-02 exe template to `opencode.exe` (kind `exe`).

---

## Summary of verdicts

| Item | Verdict | Decision in one line |
|---|---|---|
| S-01 / U-10 OSC passthrough | PARTIAL | 7501/9/777/7/133 are byte-exact; titles are rewritten (2→0, ST→BEL) and conhost injects its own; OSCs jump ahead of text in the same write; PASSTHROUGH flag has no effect inbox |
| S-01 / U-10 queries | REFUTED (as specced) | Inbox conhost answers DA1/DA2/DA3/DSR/CPR/DECRQM/18t itself, swallows OSC 10/11/12/52, and drops every OSC on input. Daemon answers only forwarded queries; OSC 7501 `?` handshake is impossible → advertise via env |
| S-01 flags | DECIDED | RESIZE_QUIRK only (0x2); unanswered INHERIT_CURSOR CPR hangs the child forever; STARTF_USESTDHANDLES + INVALID_HANDLE_VALUE is mandatory |
| S-02 / U-09 shims | CONFIRMED | cmd mode exact under validation (trailing `\` allowed when doubled); node-direct exact for everything → default for recognised npm templates; Ctrl+C reaches node, npm's goto trick prevents the batch prompt; job kill leaves 0 orphans |
| S-11 / U-18 Ctrl+Break | CONFIRMED | AttachConsole + GenerateConsoleCtrlEvent(BREAK or C, group 0) delivers SIGBREAK/SIGINT; the helper MUST install a real handler (NULL handler alone → helper killed 0xC000013A); group=pid fails (err 87) unless the child is a new-group leader |
| S-17 / U-22 job race | CONFIRMED risk | 0/800 escapes at natural timing, but 49–50/50 escapes once assignment lags ≥ 20 ms; CREATE_SUSPENDED: 0 escapes even at 50 ms |
| S-17 portable-pty | REFUTED | no CREATE_SUSPENDED, no job, fixed flags, no raw cmdline (cmd-shim injection), silent cwd fallback; #4206 open → DirectConptyBackend only |
| S-23 / U-25 xterm.js | PARTIAL | Handlers run first and `true` blocks replies, but the 03 §8.5 set leaks `CSI ? u`, DECRQSS and DECSET 2031 → use the `suppressReplies()` above |
| U-30 presets | PARTIAL | opencode 2.4.1 (resume/prompt flags, no worktree); aider 0.86.2 installed but crashes; copilot = VS Code installer stub (exclude); amp/qwen not installed → command-name-only presets |
| Bundled OpenConsole | NOT TESTED | Not available offline; probe has `--conpty-dll`; CI job specified in `spikes/README.md` |

---

## OpenConsole measurements

Measured 2026-12-10 (task C-24) on Windows 11 build 26300.10075 with the pinned package
**Microsoft.Windows.Console.ConPTY 1.25.261109001**, fetched by `scripts/fetch-conpty.ps1` from nuget.org
(nupkg SHA-512 `wA6Fbai2mUlsF2J+pmtWEoRTHiAisIGobFxJ9u4r9XFEug9JnOn0zucPLIb/ez93Jm4JUXr8pj+XAswWZpzLXg==`, equal to
nuget.org's published `packageHash`). Files used unchanged, both Authenticode-valid, signer
`CN=Microsoft Corporation`:

| File (package path) | SHA-256 |
|---|---|
| `runtimes/win-x64/native/conpty.dll` | `e971856f89748dc3b458125e9afdd79b5e9574a7c937676116d3cbbd3b71f492` |
| `build/native/runtimes/x64/OpenConsole.exe` | `b17e48b07ef153b420f0a6e178bacd31fb4c3390e21ae746586213fc0719a775` |

Harness: `crates/sb-testkit/tests/vt02_openconsole.rs` (DirectConptyBackend `spawn_with_host`, `fake-agent fd`;
the test's reader loop answers `ESC]7501;?` and DA1 in stream order).

1. **Exports.** `conpty.dll` exports both the plain names (`CreatePseudoConsole`, `ResizePseudoConsole`,
   `ClosePseudoConsole`, `ClearPseudoConsole`, `ReleasePseudoConsole`) and the `Conpty…` prefixed names. The plain
   names of 04 §1.2 step 2 resolve.
2. **Flags.** `CreatePseudoConsole` with `PSEUDOCONSOLE_RESIZE_QUIRK | PSEUDOCONSOLE_PASSTHROUGH_MODE` (0xA) returns
   `S_OK` (SC-H02 passes; `SpawnedPty.host = OpenConsole{1.25.261109001, passthrough: true}`).
3. **OSC 7501 `?` forwarded: yes.** `ESC]7501;?ESC\` written by the agent reaches the output pipe byte-exact.
4. **OSC replies on input delivered: yes.** The 04 §8.1 reply
   `ESC]7501;?:states=idle,working,done,blocked,error:kinds=permission,question,auth ESC\` written to the input pipe
   reaches the agent's stdin byte-exact (inbox drops it, VT-01). The agent sees the 7501 reply **before** the DA1
   reply (`FD_FIRST:7501 before DA1`), and the root record it sends afterwards
   (`ESC]7501;state=working:app=fake-agent ESC\`) reaches the output pipe: the handshake completes end-to-end.
5. **DA1 forwarded: yes.** The agent's `CSI c` reaches the output pipe (inbox answers it itself). The DA1 reply written
   by the daemon reaches the agent.
6. **Differs from expectations:** OpenConsole sends its **own** queries at startup, before any agent output:
   `CSI 1 t` and `CSI c` (DA1). The daemon's responder therefore sees one DA1 that the host, not the agent, asked
   for; answering it is harmless (the host consumes the reply; the agent received only the reply to its own DA1).
   Not answering it was not measured.
7. **Differs from inbox:** no host-generated title (inbox injects `OSC 0 ; <child image path> BEL`); no `CSI 2 J` /
   cursor-home repaint at startup. `CSI ? 1004 h` and `CSI ? 9001 h` are still emitted at start (in the order
   `?1004h` then `?9001h`) and reset (`?1004l`, `?9001l`) at exit.
8. **Process lifetime.** After every run (including job kill) no `OpenConsole.exe` from the test bin dirs remained
   (only Windows Terminal's own instances under `WindowsApps` were running).
9. **Query matrix (C-07, IT-PTY-05, `fake-agent vtq`, one query per write, 15 ms apart).** With the `sb-vt`
   pipeline as the responder:
   - **OpenConsole 1.25.261109001 (passthrough) forwards every query of the matrix**, in order, after its own startup
     DA1: `da1(host) osc7501 da1 da2 da3 dsr cpr decxcpr osc10 osc11 osc12 osc4 decrqm2004 xtversion kitty 14t 18t
     osc52 xtgettcap`. It answers none of them itself. The agent receives exactly the daemon's replies, OSC replies
     included, in query order: `7501 reply, ?62;22c, >0;10;1c, 0n, 2;1R, ?2;1R, OSC 10/11/12 rgb, OSC 4;1 rgb,
     ?2004;2$y, 4;510;960t, 8;30;120t`. The 7501 reply comes before the DA1 reply.
   - **Inbox conhost (same machine, same run)** forwards only `osc7501 osc4 xtversion kitty 14t`, which matches the
     04 §8.1 measurement exactly. Conhost answers DA1/DA2/DA3/DSR/CPR/DECXCPR/DECRQM/18t itself and swallows OSC
     10/11/12/52 and XTGETTCAP. The daemon's 7501 and OSC 4 replies are dropped before the agent; the `CSI 14 t`
     reply arrives.
   - **OSC passthrough (IT-PTY-06, `fake-agent oscs`).** Both hosts:
     - OSC 7501 / 9 / 777 / 7 / 1337 / `9;4` pass byte-exact (BEL-terminated forms).
     - The `OSC 2` title arrives as a title.
     - The order of OSC records is kept within one write and across writes.
