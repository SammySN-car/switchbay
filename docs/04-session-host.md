# 04. Session host

Related: [02 architecture](02-architecture.md) · [03 IPC](03-ipc-protocol.md) · [05 adapters](05-agent-adapters.md) · [12 security](12-security-privacy.md) · [16 runtime self-checks](16-runtime-self-checks.md)

Crates: `sb-pty` (ConPTY, spawn, Job Objects, I/O threads, shim launcher), `sb-vt` (VT pipeline, mirror, OSC router, query responder, ring), `sb-daemon::session` (session manager).

Evidence for every Windows behaviour in this document: [windows-conpty.md](../research_notes/Unknowns%20resolution/windows-conpty.md) (measured on Windows 11 build 26300, inbox conhost 10.0.26100.10068), with regression harnesses in `spikes/` ([14 §2](14-implementation-plan.md#2-verification-and-regression-tests)).

## 1. Dependencies (pinned)

| Crate | Version | Use |
|---|---|---|
| `windows` | 0.101.0 | Pseudoconsole, `CreateProcessW`, Job Objects + completion port, `LoadLibraryExW`, process snapshot, security descriptors, `GetNamedPipeServerProcessId` |
| `vt100` | 0.18.1 | VT mirror: `Parser`, `Screen::contents_formatted`, `rows_formatted`, `input_mode_formatted`, `cursor_state_formatted`, `set_scrollback`, and `Callbacks` (`unhandled_csi`, `unhandled_osc`, `audible_bell`, `set_window_title`) for query detection and OSC extraction |
| `tokio` | 1.54.1 | channels, timers |
| `which` | 8.0.7 | NOT used for resolution (we implement PATHEXT rules ourselves, §2); used only in tests |

`portable-pty` is **not** used ([15 ADR-018](15-risks-open-questions.md#4-architecture-decision-records)): version 0.9.0 hard-codes `INHERIT_CURSOR | RESIZE_QUIRK | WIN32_INPUT_MODE`, has no `CREATE_SUSPENDED`, no Job support, no raw command line (so the cmd-shim line cannot be expressed and individually quoted shim args are injectable), silently falls back to `%USERPROFILE%` for a bad cwd, and wezterm #4206 is still open (evidence: [windows-conpty.md, job race and portable-pty](../research_notes/Unknowns%20resolution/windows-conpty.md#s-17--u-22-job-assignment-race-and-portable-pty)).

**Console host.** Bundled next to `switchbayd.exe` in `<data>\bin\<version>\`: `conpty.dll` and `OpenConsole.exe` from NuGet package **Microsoft.Windows.Console.ConPTY 1.25.261109001** (MIT, Microsoft-signed; files `runtimes\win-x64\native\conpty.dll` and `build\native\runtimes\x64\OpenConsole.exe`, arm64 equivalents for the arm64 build). This is the **primary** host and is always created with `PSEUDOCONSOLE_PASSTHROUGH_MODE` ([15 ADR-019](15-risks-open-questions.md#4-architecture-decision-records)). The inbox conhost (`kernel32!CreatePseudoConsole`) is the automatic **fallback** (self-check SC-H01). The pinned version changes only through a PR that passes the CI regression test VT-02; if VT-02 fails for a new version, the build keeps the previous pinned version.

### 1.1 Backend: `DirectConptyBackend` (the only backend)

```rust
// crates/sb-pty/src/lib.rs (normative interface)
pub struct SpawnRequest {
    pub program: PathBuf,              // absolute path of the program actually executed (claude.exe, node.exe, agy.exe or cmd.exe)
    pub cmdline: OsString,             // the complete command line, already quoted (§3.1) or raw (§3.3 cmd mode)
    pub cwd: PathBuf,
    pub env: BTreeMap<OsString, OsString>, // the complete environment block (§4)
    pub size: PtySize,                 // cols, rows
}
pub struct SpawnedPty {
    pub pid: u32,
    pub host: ConsoleHost,             // OpenConsole{version, passthrough: bool} | Inbox
    pub process: OwnedHandle,
    pub job: JobHandle,                // created before spawn (§5)
    pub reader: Box<dyn std::io::Read + Send>,
    pub writer: Box<dyn std::io::Write + Send>,
    pub resizer: Box<dyn Fn(PtySize) -> Result<(), PtyError> + Send + Sync>,
    pub closer: Box<dyn FnOnce() + Send>,  // ClosePseudoConsole on a separate thread (§1.3)
}
pub fn spawn(req: SpawnRequest) -> Result<SpawnedPty, PtyError>;
```

Module `crates/sb-pty/src/direct/` (≈ 500 lines on `windows` 0.101, `unsafe` with `// SAFETY:` comments). There is no backend trait and no cargo feature: this is the only implementation.

### 1.2 Spawn sequence (normative)

1. `CreatePipe(&in_r, &in_w, NULL, 0)` and `CreatePipe(&out_r, &out_w, NULL, 0)`. Both non-inheritable; synchronous I/O.
2. **Resolve the host** (once per daemon, SC-H01): if `<exe dir>\conpty.dll` and `<exe dir>\OpenConsole.exe` exist and match the payload manifest, `LoadLibraryExW(<exe dir>\conpty.dll, NULL, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32)` and `GetProcAddress` for `CreatePseudoConsole`, `ResizePseudoConsole`, `ClosePseudoConsole`; otherwise use kernel32's. Record the host in `launch.json` and `SpawnedPty.host`.
3. `CreatePseudoConsole(COORD{X: cols, Y: rows}, in_r, out_w, flags, &hpc)` with `flags = PSEUDOCONSOLE_RESIZE_QUIRK (0x2) | PSEUDOCONSOLE_PASSTHROUGH_MODE (0x8)` on the OpenConsole host and `flags = PSEUDOCONSOLE_RESIZE_QUIRK (0x2)` on the inbox host (0x8 is a no-op inbox, measured). **Never** `PSEUDOCONSOLE_INHERIT_CURSOR` (an unanswered startup CPR hangs the child forever, measured) and never `PSEUDOCONSOLE_WIN32_INPUT_MODE` (no effect). On a failing `HRESULT` on OpenConsole: SC-H02 (retry with 0x2, then inbox).
4. `CloseHandle(in_r); CloseHandle(out_w);` (the host holds duplicates; otherwise EOF never arrives).
5. **Start the reader thread on `out_r` now**, before `CreateProcessW`: blocking `ReadFile` loop with a 64 KiB buffer. Per chunk, in order: the query responder (§8, writes replies to `in_w` synchronously in this thread), then hand the chunk to the VT pipeline (ring, mirror, IPC).
6. Job: `CreateJobObjectW(NULL, NULL)`; `SetInformationJobObject(JobObjectExtendedLimitInformation, LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION)`; `port = CreateIoCompletionPort(INVALID_HANDLE_VALUE, NULL, 0, 1)`; `SetInformationJobObject(JobObjectAssociateCompletionPortInformation, {CompletionKey: job, CompletionPort: port})`. No `JOB_OBJECT_LIMIT_BREAKAWAY_OK` (children cannot escape); nested jobs of agents (Codex sandbox, Claude background tasks) are allowed by Windows 8+.
7. `InitializeProcThreadAttributeList(NULL, 1, 0, &size)`, allocate, `InitializeProcThreadAttributeList(list, 1, 0, &size)`, `UpdateProcThreadAttribute(list, 0, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE /*0x00020016*/, hpc /*the HPCON value itself*/, sizeof(HPCON), NULL, NULL)`.
8. `STARTUPINFOEXW si = {0}; si.StartupInfo.cb = sizeof(STARTUPINFOEXW); si.StartupInfo.dwFlags = STARTF_USESTDHANDLES; si.StartupInfo.hStdInput = hStdOutput = hStdError = INVALID_HANDLE_VALUE; si.lpAttributeList = list;` (mandatory: without `STARTF_USESTDHANDLES` the child writes to the daemon's redirected stdout instead of the pseudoconsole, measured).
9. `CreateProcessW(lpApplicationName = absolute program, lpCommandLine = mutable UTF-16 copy of req.cmdline, NULL, NULL, bInheritHandles = FALSE, EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | CREATE_SUSPENDED, env block (§4), cwd, &si.StartupInfo, &pi)`. **Never** `CREATE_NEW_PROCESS_GROUP` (it disables Ctrl+C in the agent, §6).
10. `AssignProcessToJobObject(job, pi.hProcess)`. On failure: `TerminateProcess(pi.hProcess, 1)`, clean up, fail the launch with `-32013 {step:"job_assign"}`.
11. `ResumeThread(pi.hThread)`. On `(DWORD)-1`: `TerminateJobObject(job, 1)` and fail with `-32013 {step:"resume"}`. Then `CloseHandle(pi.hThread)`, `DeleteProcThreadAttributeList(list)`, free.
12. Waiter thread: `WaitForSingleObject(pi.hProcess, INFINITE)` → `GetExitCodeProcess`. Then drain `GetQueuedCompletionStatus(port, …, 500 ms)` until `JOB_OBJECT_MSG_ACTIVE_PROCESS_ZERO` (msg 4) or timeout (→ §5.4, SC-H05).

### 1.3 Resize, kill, close

- Resize: `ResizePseudoConsole(hpc, COORD{cols, rows})`.
- Kill: `TerminateJobObject(job, 1)` → close (below) → `CloseHandle(job)`, `CloseHandle(port)`.
- Close (natural exit or kill): call `ClosePseudoConsole(hpc)` **on a separate thread** while the reader keeps draining until `ReadFile` fails with `ERROR_BROKEN_PIPE` or returns 0 bytes (output EOF only arrives after `ClosePseudoConsole`; output can arrive after the child's exit). Then `CloseHandle(out_r)`, `CloseHandle(in_w)`. Join the closer with a 5 s timeout; log `conpty_close_slow` if exceeded (SC-H07; ≈ 0.4 s measured inbox).

## 2. Agent executable detection

`sb-adapters::detect` runs at daemon start, on `agents.refresh`, and lazily before each launch if the cached path no longer exists.

Algorithm (normative):

1. Candidate names per adapter: `claude`, `codex`, `gemini`, `agy`; generic presets define their own (`opencode`, `aider`, `copilot`, `amp`, `qwen`).
2. If `config.toml` has `agents.<id>.path`, use it (must exist; must end in `.exe`, `.cmd` or `.bat`).
3. Else search, in order: each directory of the daemon's `PATH` (read from the user's environment at daemon start: `HKCU\Environment\Path` + `HKLM\…\Session Manager\Environment\Path`, expanded; the daemon may have been started before the user changed PATH), then these well-known dirs if not already on PATH: `%USERPROFILE%\.local\bin`, `%APPDATA%\npm`, `%LOCALAPPDATA%\Microsoft\WinGet\Links`, `%LOCALAPPDATA%\pnpm`, `%USERPROFILE%\scoop\shims`, and for `agy` additionally `%LOCALAPPDATA%\agy\bin` then `%USERPROFILE%\.gemini\bin` (the copy the Antigravity IDE extension manages; labelled "managed by Antigravity IDE").
4. In each dir try extensions in this order: `.exe`, `.cmd`, `.bat`, `.com`. Ignore extensionless files (npm also installs an extensionless `sh` shim, e.g. `%APPDATA%\npm\codex`, which Windows cannot execute) and `.ps1` (execution-policy dependent).
5. **Exclusions:** any candidate whose path contains `\bin\copilot-shim\` (VS Code's Copilot CLI installer stub; reported as "Copilot CLI not installed (VS Code launcher found)" and never executed, SC-P01).
6. Normalise: `GetFullPathNameW`, then `GetLongPathNameW` (expand 8.3 names), strip any trailing `\r` or whitespace (Maestro #1718).
7. Classify `kind`: `exe`, `cmd_shim`, `bat_shim`. For `cmd_shim` also run the npm-template parser (§3.3) and record `launch = node_direct | npm_exe | cmd`.
8. Version probe: run `<resolved> --version` (through §3 launch rules, without a PTY, `CREATE_NO_WINDOW`, 10 s timeout, stdin null). Parse with the adapter's regex: Claude `^(\d+\.\d+\.\d+) \(Claude Code\)` (output `2.1.340 (Claude Code)`), Codex `^codex-cli (\d+\.\d+\.\d+)` (`codex-cli 0.174.0`), Gemini `^(\d+\.\d+\.\d+)$` (`0.55.1`), agy `^(\d+\.\d+\.\d+)` (`1.5.9`), opencode `^opencode v(\d+)\.(\d+)\.(\d+)` (`opencode v2.4.1`). Local runs, 2026-12-09. A non-zero exit for a generic preset → `installed_broken` (SC-P01). agy is re-probed at every launch (it self-updates; cached by exe mtime + size).
9. Cross-check with `where.exe <name>` output in diagnostics only (not for launching).
10. Process exclusion (session discovery and diagnostics): `agy` processes started with `--hub` (spawned by the Antigravity IDE) are never treated as sessions.

Observed on the reference machine: `C:\Users\<u>\.local\bin\claude.exe` (native installer, no npm package); `C:\Users\<u>\AppData\Roaming\npm\codex` and `codex.cmd`; `…\npm\gemini` and `gemini.cmd`; `…\npm\opencode.cmd` (npm exe template → `opencode.exe`); `%USERPROFILE%\.gemini\bin\agy.exe` (IDE-managed, not on PATH).

## 3. Launch

### 3.1 Program and arguments

The adapter returns a `LaunchPlan` ([05 §1](05-agent-adapters.md#1-the-agentadapter-trait)) with `args: Vec<String>` *as the agent should receive them*. The session host turns it into a `SpawnRequest`:

- `kind = exe` (and npm-exe template, §3.3): `program = <resolved path>`, `cmdline = quote(program) + " " + join(quote(arg))` with the MSVCRT rules (`crates/sb-pty/src/quote.rs`): an argument is wrapped in `"` when it is empty or contains space, tab, LF, VT or `"`; inside, each run of *n* backslashes before a `"` becomes *2n+1* backslashes + `"`, a run of *n* backslashes at the end becomes *2n*. NUL is rejected (`-32017`). Limit: 32,767 UTF-16 units (`-32013 {step:"cmdline_too_long"}`).
- `kind = cmd_shim | bat_shim`: §3.3.

### 3.2 Working directory

- `cwd` MUST exist and be a directory (`-32014` otherwise; no fallback to another directory). It is canonicalised with `GetFinalPathNameByHandleW` and the `\\?\` prefix stripped when the path is < 260 chars.
- For "new worktree" launches with an agent flag (Claude `--worktree`, Gemini `--worktree` Mode A, Codex `tui` mode `--worktree`) the cwd is the repo root and the daemon discovers the real cwd after start (Claude hook `cwd`, Gemini hook `cwd`, Codex [16 SC-X13](16-runtime-self-checks.md#4-codex), or `git worktree list --porcelain` diff) and updates `worktree.path`.
- For Switchbay-created worktrees (Codex `app_server` mode, Gemini Mode B; [11 §5](11-quota-inventory-profiles.md#5-worktrees)) and "existing worktree", the cwd is that worktree path.

### 3.3 npm and cmd shim launch

npm installs Codex and Gemini (and opencode) as `.cmd` shims. They are not executables; `CreateProcessW` cannot run them directly (error 193). The launcher ports `spikes/shim-launch/shimlaunch.js` verbatim to `crates/sb-pty/src/shim.rs` (normative algorithm, [15 ADR-020](15-risks-open-questions.md#4-architecture-decision-records)):

1. Read the shim (≤ 64 KiB, UTF-8, else ANSI code page). Split into trimmed, non-empty lines.
2. **Recognise the npm cmd-shim:** require a line `SET dp0=%~dp0` and a line `:find_dp0` (case-insensitive), and exactly one line ending in `%*`.
   - **node template:** the run line matches (case-insensitive)
     `^(?:endLocal & goto #_undefined_# 2>NUL \|\| title %COMSPEC% & )?"%_prog%"\s+"%dp0%\\([^"%*?<>|]+\.(?:js|cjs|mjs))"\s+%\*$`
     and some line starts with `IF EXIST "%dp0%\node.exe"`. Then `script = <shimDir>\<group 1>` (must exist), and `program = <shimDir>\node.exe` if it exists, else the first `node.exe` on the session PATH (only `.exe`). → **node-direct:** `program = <node.exe>`, `args = [script, …plan.args]`, quoted as `kind = exe` (§3.1). No character restriction except NUL; limit 32,767.
   - **exe template:** the run line matches `^"%dp0%\\([^"%*?<>|]+\.exe)"\s+%\*$` → treat as `kind = exe` with `<shimDir>\<group 1>` (opencode).
   - Anything else (pnpm, Volta, nvm-windows, custom shims, shebang args, `NODE_PATH` setters) → step 3.
3. **cmd mode (fallback):** `program = %SystemRoot%\System32\cmd.exe` (from `GetSystemDirectoryW`; never `cmd` from PATH), raw command line
   ```
   "C:\Windows\System32\cmd.exe" /d /v:off /s /c ""<shim>" "<a1>" "<a2>""
   ```
   `/d` disables AutoRun, `/v:off` disables delayed expansion (`!`), `/s` + the outer quotes make cmd strip exactly the first and last quote. Each argument and the shim path are wrapped in `"`, with any run of **trailing** backslashes doubled. **Validation (cmd mode only, normative):** an argument MUST NOT contain `"` (U+0022), `%` (U+0025), CR, LF or NUL → `-32017 UnsafeArgumentForShim` naming the character. Inside double quotes cmd treats `& | < > ^ ( )` literally, and with `/v:off` `!` is literal; `%` is still expanded and `"` would end the quoted region (the BatBadBut class, CVE-2024-24576). Total command line > 8191 characters → `-32013 {step:"cmdline_too_long"}`.
4. Graceful stop in cmd mode with a non-npm shim: do not try to answer `Terminate batch job (Y/N)?`; after `graceMs`, `TerminateJobObject`.
5. `launcher.npm_shim_mode = "auto"` (default: steps 1–3) or `"cmd"` (always step 3).

Measured (`spikes/shim-launch/s02-argv.js`): node-direct and validated cmd mode both deliver every allowed argument byte-exact (spaces, tabs, empty, `& | < > ( ) ; , =`, `^`, `!`, Unicode, trailing backslashes); without validation `%PATH%` expands and `"` breaks quoting. Ctrl+C reaches node through the npm shim without a batch prompt (npm's `goto #_undefined_#` line); a job kill leaves zero processes.

Adapters MUST build args that satisfy cmd-mode validation even when node-direct is expected, because the fallback can apply: TOML overrides use single quotes (`-c tui.notifications=['approval-requested']`), handoff prompts use the safe character set ([08 §6](08-handoff.md#6-launching-the-target)), long content goes into files, never argv. agy and other native exes are always launched directly.

### 3.4 Exit codes and process identity

- The session PID is the direct child: `claude.exe`, `node.exe` (node-direct), `agy.exe`, a native exe, or `cmd.exe` in cmd mode (then the agent is the grandchild `node.exe`; Job Objects make this irrelevant for kill). With node-direct the session PID is the agent's PID, which helps Ctrl+Break and PID-based mapping. Claude is always spawned directly, so `sessions/<pid>.json` and `claude agents --json` entries match by `pid`.
- Exit code: `GetExitCodeProcess` of the direct child (cmd.exe propagates `%ERRORLEVEL%`).

## 4. Environment construction

The environment block is built explicitly (never inherited implicitly from the daemon, which may be stale):

1. Start from the user's current environment as Explorer would provide it: `CreateEnvironmentBlock(token, inherit=FALSE)` for the daemon's own user token.
2. Remove variables that would change agent behaviour invisibly or leak Switchbay internals: `ELECTRON_RUN_AS_NODE`, `NODE_OPTIONS` (unless `agents.<id>.keep_node_options = true`), any `SWITCHBAY_*` inherited from elsewhere.
3. Ensure `HOME` is **not** synthesised (agents use `USERPROFILE` on Windows). If the user has HOME set, keep it.
4. Set terminal vars: `TERM=xterm-256color`, `COLORTERM=truecolor`, `TERM_PROGRAM=Switchbay`, `TERM_PROGRAM_VERSION=<version>`, and `COLORFGBG=15;0` when the terminal theme at launch is dark or `0;15` when it is light (inbox conhost swallows OSC 10/11 queries, so agents learn the theme from this variable). Do NOT set `WT_SESSION`. (Codex removes `TERM_PROGRAM` again in step 7, [05 §3.3](05-agent-adapters.md#33-launch-argv-templates).)
5. Set Switchbay vars (all sessions): `SWITCHBAY_SESSION_ID=<ses_id>`, `SWITCHBAY_RUN_ID=<run_id>`, `SWITCHBAY_AGENT=<agent id>`, `SWITCHBAY_HOOK_CFG=<ses>\hook.json`. These names avoid the substrings `TOKEN`, `SECRET`, `KEY`, `AUTH`, `PASSWORD`, `CREDENTIAL`, `CERT`, `PRIVATE` so Gemini's and Claude's env scrubbers keep them. The nonce is NOT put in env; it lives in `hook.json` (§9). There is no `SWITCHBAY_OSC7501` variable: no agent reads one; OSC 7501 support is advertised only by answering the query (§8.2).
6. Apply profile vars ([11 §4](11-quota-inventory-profiles.md#4-per-pane-profiles)): `CLAUDE_CONFIG_DIR`, `CODEX_HOME`, `GEMINI_CLI_HOME` (+ the Gemini profile variables), and **remove** the agent's credential variables for non-default profiles unless the variable's **name** is listed in the profile's `keep_env` list (names only; the value still comes from the user's own environment and is never stored by Switchbay; a credential variable placed in the profile env map is rejected with `-32060 {key, reason:"credential vars cannot be stored; add the name to keep_env"}`) (Claude: `ANTHROPIC_API_KEY`, `ANTHROPIC_AUTH_TOKEN`, `CLAUDE_CODE_OAUTH_TOKEN`, `ANTHROPIC_PROFILE`, `CLAUDE_CODE_USE_BEDROCK`, `CLAUDE_CODE_USE_VERTEX`, `CLAUDE_CODE_USE_FOUNDRY`, `ANTHROPIC_BASE_URL`; Gemini: [05 §4.3](05-agent-adapters.md#43-launch-argv-templates)). For the default profile (`prf_default`) Switchbay sets and removes nothing: the default profile means "whatever your environment says". agy has no profiles.
7. Apply adapter vars and removals from the `LaunchPlan` (e.g. Gemini `GEMINI_CLI_SYSTEM_DEFAULTS_PATH`; Codex removals `TMUX`, `TMUX_PANE`, `STY`, `VTE_VERSION`, `TERM_PROGRAM`, `WT_SESSION`, `ZELLIJ*`).
8. **Proxy bypass for loopback:** if `HTTP_PROXY`, `HTTPS_PROXY` or `ALL_PROXY` (any case) is set in the block, append `127.0.0.1` to `NO_PROXY` and `no_proxy` (comma-separated, created if absent).
9. Apply `agents.<id>.env` from `config.toml` (user extras; checked against the forbidden list, e.g. `CLAUDE_CODE_DISABLE_TERMINAL_TITLE` is allowed but warned because it disables OSC 7501).
10. Sort case-insensitively and build the UTF-16 block (`CREATE_UNICODE_ENVIRONMENT`).

## 5. Job Objects and process trees

### 5.1 Creation

One Job Object per run, created in the spawn sequence (§1.2 step 6) with `KILL_ON_JOB_CLOSE | DIE_ON_UNHANDLED_EXCEPTION` and a completion port for `JOB_OBJECT_MSG_ACTIVE_PROCESS_ZERO`.

### 5.2 Assignment race (closed by design)

The child is created with `CREATE_SUSPENDED`, assigned to the job, then resumed, so it runs no user code before it is in the job. Measured: post-spawn assignment loses 49–50 of 50 grandchildren once the spawning thread stalls ≥ 20 ms; the suspended sequence loses 0 even with a 50 ms injected delay. IT-PTY-04 keeps this as a regression test (VT-03).

### 5.3 Kill

- `session.kill`: `TerminateJobObject(job, 1)`, then close (§1.3), then close the job handle.
- Daemon exit (any reason, including crash): the OS closes the job handle → `KILL_ON_JOB_CLOSE` terminates every process in the tree, and the host (`OpenConsole.exe` or the headless conhost) exits when its pipes break (measured). **This is intentional** (NFR-013, no orphans); sessions are recovered by native resume (FR-108, [15 ADR-014](15-risks-open-questions.md#4-architecture-decision-records)).
- Codex `app-server` children (`app_server` mode, [05 §3.5](05-agent-adapters.md#35-app-server-client)) run in a second Job Object owned by the session (the *server job*), created with the same flags, so a session kill or daemon exit also ends the server.

### 5.4 Natural exit

The waiter thread (§1.2 step 12) reads the exit code, then waits up to 500 ms for `ACTIVE_PROCESS_ZERO`; if processes remain (background tasks the agent left running), keep the job open until the user closes the pane or `session.kill`; show "N background processes still running" in the session footer (SC-H05). Then close (§1.3).

## 6. Ctrl+C and Ctrl+Break

- **Startup Ctrl+C reset (normative):** `switchbayd` (and any host/test process spawning ConPTY children) MUST call `SetConsoleCtrlHandler(NULL, FALSE)` once at startup before any ConPTY spawn so an inherited `ignore Ctrl+C` flag (e.g. when launched by a parent created with `CREATE_NEW_PROCESS_GROUP` or detached from another runner) is never inherited by ConPTY children. The desktop UI must spawn `switchbayd.exe` without `CREATE_NEW_PROCESS_GROUP` (use `DETACHED_PROCESS | CREATE_NO_WINDOW`).
- **Ctrl+C:** xterm.js emits `\x03`; the daemon writes the byte to the ConPTY input. With `ENABLE_PROCESSED_INPUT` (cooked mode) the host turns it into `CTRL_C_EVENT` for all processes on the console (measured: SIGINT in node, direct and through the npm shim, no batch prompt). TUIs in raw mode receive `0x03` as input and handle it themselves (Claude, Codex, Gemini, agy).
- **Copy vs interrupt:** if the xterm.js selection is non-empty, Ctrl+C copies and sends nothing; otherwise it sends `\x03`. Ctrl+Shift+C always copies.
- **Ctrl+Break:** `session.interrupt{kind:"ctrl_break"}` spawns `switchbay-ctrl.exe --pid <direct child pid> --event break` with `DETACHED_PROCESS | CREATE_NO_WINDOW` (no console of its own) and a 5 s timeout. Normative helper body (crate `sb-ctrl`):
  ```
  FreeConsole();                                   // harmless if none
  if (!AttachConsole(pid)) exit(2);                // any process on the pseudoconsole; use the direct child
  SetConsoleCtrlHandler(NULL, TRUE);               // ignore CTRL_C ourselves
  SetConsoleCtrlHandler(swallow_all, TRUE);        // BOOL WINAPI swallow_all(DWORD){ return TRUE; } — REQUIRED for CTRL_BREAK
  if (!GenerateConsoleCtrlEvent(event /*CTRL_BREAK_EVENT=1 or CTRL_C_EVENT=0*/, 0 /*process group 0 = all on the console*/)) exit(3);
  Sleep(100);                                      // let the console deliver before detaching
  FreeConsole();
  exit(0);
  ```
  Always group **0**: group = pid fails with error 87 unless the child is a new-group leader, and agents are never started with `CREATE_NEW_PROCESS_GROUP` (it disables Ctrl+C). Without the real handler (only `SetConsoleCtrlHandler(NULL, TRUE)`) CTRL_BREAK kills the helper (`0xC000013A`, measured). Failure → SC-H06.
- `session.interrupt{kind:"ctrl_c"}` writes `\x03`; when the session is known to be in cooked mode and `\x03` had no effect within 1 s, it uses the helper with `--event c` as a fallback.
- **Graceful stop** (`session.stop`): `\x03`, wait 500 ms, `\x03` again (Claude and Codex exit on double Ctrl+C), wait `graceMs`, then `TerminateJobObject`.

## 7. Keyboard, IME and paste

- The host writes exactly the bytes xterm.js produces (VT input). The host never sends win32-input-mode sequences except the one Codex fallback below. Conhost emits `CSI ? 9001 h` and `CSI ? 1004 h` itself at startup even without the flag; the VT pipeline drops `?9001h` and keeps `?1004h` (focus reports are consumed by the host, measured).
- IME: handled by xterm.js composition in WebView2; committed text arrives via `onData` as UTF-8.
- Paste: xterm.js `paste()` applies bracketed paste when the app enabled mode 2004. The UI confirms pastes > 5,000 chars or > 50 lines.
- **Shift+Enter (and Ctrl+Enter, Alt+Enter) per agent** — `terminal.shift_enter` map, defaults:

  | Agent | Bytes sent | Evidence |
  |---|---|---|
  | Claude | `0x0A` (LF = Ctrl+J, "works in every terminal with no setup"); `\` + `0x0D` when SC-C11 finds `ctrl+j` rebound | [claude-code-notes.md, newline key](../research_notes/Unknowns%20resolution/claude-code-notes.md#u-29-claude-part-newline-key) |
  | Codex | `ESC CR` (`\x1b\r`, read by the TUI as Alt+Enter = `editor.insert_newline`); self-check SC-X12 switches to the win32-input-mode pair or disables | [codex.md, newline insertion](../research_notes/Unknowns%20resolution/codex.md#u-29-codex-part-newline-insertion-what-should-shiftenter-send) |
  | Gemini, agy, generic | `\r` (plain Enter, xterm.js default; identical to Windows Terminal before 1.25). No newline mapping is sent because none was verified for these TUIs; users use the agent's own newline key | — |

  Allowed values per agent: `lf`, `esc_cr`, `cr`, `backslash_cr`.
- Backspace: xterm.js sends `\x7f`. Claude documents a `^H` quirk (`CLAUDE_CODE_BS_AS_CTRL_BACKSPACE`); we do not set it.

## 8. Terminal query answering

### 8.1 Rule: answer only what reaches the daemon

The daemon's VT pipeline is the **only** responder (UI swallows xterm.js replies, [03 §8.5](03-ipc-protocol.md#85-who-answers-terminal-queries)). The responder runs in the reader thread (§1.2 step 5) and answers a query **only if it appears in the output stream**, in stream order, before any later byte is processed. A host that answers a query itself never forwards it, so there are never double replies.

Measured on the inbox host: DA1, DA2, DA3, DSR, CPR, DECXCPR, DECRQM and `CSI 18 t` are answered **by conhost** and never reach the daemon; OSC 10/11/12/52 queries and XTGETTCAP are swallowed with no reply; `OSC 4 ; n ; ?`, `OSC 7501 ; ?`, `CSI 14 t`, `CSI ? u` and `CSI > q` are forwarded; every OSC the host writes to the input pipe (including OSC 7501 and OSC 11 replies) is **dropped** before the agent; CSI replies on input pass. The OpenConsole passthrough host forwards queries instead of answering them; VT-02 records its exact list per pinned version.

| Query (when it reaches the daemon) | Reply written to input |
|---|---|
| `ESC ] 7501 ; ? ST` (BEL or ST) | `ESC ] 7501 ; ? : states=idle,working,done,blocked,error : kinds=permission,question,auth ESC \` (without the spaces), within 50 ms and before the DA1 reply the program sends next (§8.2) |
| `CSI c` / `CSI 0 c` (DA1) | `CSI ? 62 ; 22 c` |
| `CSI > c` / `CSI > 0 c` (DA2) | `CSI > 0 ; 10 ; 1 c` |
| `CSI = c` (DA3) | no reply |
| `CSI 5 n` (DSR status) | `CSI 0 n` |
| `CSI 6 n` (CPR) | `CSI <row> ; <col> R` from the VT mirror cursor (1-based). Defence in depth: no host flag requests a startup CPR any more (§1.2 step 3), but any CPR seen is answered. |
| `CSI ? 6 n` (DECXCPR) | `CSI ? <row> ; <col> R` |
| `OSC 10 ; ? ST` / `OSC 11 ; ? ST` / `OSC 12 ; ? ST` | `OSC 10 ; rgb:RRRR/GGGG/BBBB ST` etc., from the active theme (pushed from the UI via `config.set terminal.theme`) |
| `OSC 4 ; n ; ? ST` | Palette colour n from the theme |
| `CSI ? Ps $ p` (DECRQM private) | `CSI ? Ps ; Pm $ y` with Pm from the mirror for modes 1, 7, 25, 47, 1000, 1002, 1003, 1004, 1006, 1049, 2004; `0` for others, including 2026 and 2027 |
| `CSI > q` (XTVERSION) | No reply |
| `CSI ? u` (kitty keyboard query) | No reply |
| `CSI 14 t` / `CSI 18 t` | `CSI 4 ; <h px> ; <w px> t` / `CSI 8 ; <rows> ; <cols> t` (pixel size from UI cell metrics, else rows×17, cols×8) |
| OSC 52 query, XTGETTCAP | No reply |

On the inbox host a written OSC reply is counted in `queries.osc_reply_dropped` (diagnostics) because conhost drops it; it is written anyway so a host build that starts delivering input OSCs works without a code change. Detection uses `vt100::Callbacks::unhandled_csi` / `unhandled_osc` plus a pre-scan for OSC 7501/10/11/12/4 queries.

### 8.2 OSC 7501 handshake

Per run, the daemon records `osc7501.querySeen` (a `ESC]7501;?` reached it) and replies as in §8.1. The session's `capabilities.osc7501` is `active` only after a **valid root record** (no `id=` key) arrives; `query_seen` if only the query was seen; `not_seen` otherwise (SC-H03). Claude reports only after a successful handshake, so on the inbox host Claude's OSC 7501 is unavailable and its status comes from hooks + `sessions/<pid>.json` + `claude agents --json` ([05 §2.4](05-agent-adapters.md#24-status-sources-and-mapping)); Codex emits without a handshake and works on both hosts; agy is forced on by SC-A03 when needed.

### 8.3 OSC router rules

- Accept BEL and ST terminators. Treat OSC 0 and OSC 2 the same (conhost rewrites OSC 2 → OSC 0 and ST → BEL).
- **Drop host-generated titles:** ignore a title that equals, case-insensitively after trimming whitespace, the direct child's image path, `%SystemRoot%\System32\cmd.exe` or `%COMSPEC%`.
- Never use OSC position relative to text: 7501/9/777 are out-of-band events stamped with arrival time (conhost flushes them ahead of text written in the same `write()`; order between writes is preserved). OSC 133 may be used positionally.
- OSC 8: expect host-injected `id=<n>-<m>` parameters; pass them through.
- `OSC 9 ; 4 ; …` is a progress report (ConEmu/Windows Terminal), never a notification.
- C1 (8-bit) OSC is not a sequence (the host prints its payload).

## 9. Per-session runtime directory

`<ses>` = `<data>\run\sessions\<ses_id>\`, DACL `D:P(A;OICI;FA;;;<user-sid>)`. Contents (written before spawn, deleted 24 h after the session is removed):

| File | Purpose |
|---|---|
| `hook.json` | `{ "sessionId", "runId", "agent", "endpoint": "http://127.0.0.1:<port>/v1/<nonce>", "statuslineChain": {...} \| null, "titleChain": "<user agy title command>" \| null, "stripKeys": ["email"] (agy), "daemonPid" }` read by `switchbay-hook.exe` |
| `claude-plugin\` | Claude plugin dir ([05 §2.5](05-agent-adapters.md#25-injected-files)); absent when SC-C03 selected `--settings`-only |
| `claude-settings.json` | Claude `--settings` file (statusLine relay, optional `preferredNotifChannel`, and `hooks` in `--settings`-only mode) |
| `gemini-system-defaults.json` | Gemini per-session system defaults ([05 §4.5](05-agent-adapters.md#45-injected-files)) |
| `agy-settings.json` | agy `--settings` file ([05 §4A.6](05-agent-adapters.md#4a6-injected-files)) |
| `launch.json` | The exact program, command line (prompt redacted), cwd, console host, launch mode and env *names* (not values) used, for diagnostics |

Codex `app_server` sockets live outside `<ses>`: `%LOCALAPPDATA%\Switchbay\cx\<8 lowercase hex>\s.sock`, where Switchbay creates only `…\cx\` and Codex creates the leaf directory itself with a user-only DACL ([05 §3.5](05-agent-adapters.md#35-app-server-client)).

The nonce is 16 random bytes, base64url (22 chars), unique per run.

## 10. Output pipeline, scrollback and VT mirror

Per session:

- **Raw ring:** byte ring buffer of `terminal.raw_ring_bytes` (default 4 MiB, 1 to 64 MiB) with absolute sequence numbers. Used for fast reattach (`fromSeq`) and resync.
- **VT mirror:** `vt100::Parser::new(rows, cols, scrollback_lines)` with `scrollback_lines = terminal.scrollback_lines` (default 10,000). Every output byte goes through it.
- **Snapshot** ([03 §8.3](03-ipc-protocol.md#83-snapshot-format-scrollback-replay)): built by walking scrollback offsets (`set_scrollback(n)` … `rows_formatted`) from oldest to newest, then the live screen, modes, cursor; then `set_scrollback(0)`. Cost target: ≤ 50 ms for 10,000 lines (NFR-012).
- **Persistence:** scrollback is in memory only. `terminal.persist_scrollback = false` by default; when true, on run exit the plain-text scrollback is written to `<data>\scrollback\<ses_id>\<run_id>.txt` (user-only DACL) and kept per retention ([10 §5](10-data-model.md#5-retention)). Secrets warning in [12 §5](12-security-privacy.md#5-handling-the-users-data).
- **Titles:** OSC 0/2 (after §8.3 filtering) are captured (control characters stripped, ≤ 256 chars), passed to the adapter (`on_title`, used by Gemini, [05 §4.4](05-agent-adapters.md#44-hooks-and-status-mapping)) and surfaced as `term.titleChanged`.

### 10.1 Power throttling (normative)

At startup, after logging is set up, the daemon calls `SetProcessInformation(GetCurrentProcess(), ProcessPowerThrottling, {Version 1, ControlMask EXECUTION_SPEED, StateMask 0})`. This opts it out of efficiency mode (EcoQoS). It does not change the priority class. Failure is logged (`power_throttling_opt_out_failed`) and ignored.

**Why:** a windowless background process can be put in efficiency mode, which on hybrid CPUs runs it on efficiency cores. Measured on an i5-12450H with IT-PTY-08 (200 MB):
- Efficiency mode on: VT ingestion 13.1–13.3 s, total 15.3–15.5 s on both hosts, so NFR-011 fails.
- Opted out: ingestion 4.4–4.6 s, total 5.2–8.0 s.

Pinning to the efficiency cores reproduces the slowdown; a below-normal or idle priority class does not. A laptop on battery is throttled by the OS in ways this does not override; NFR-011 is measured on AC power.

## 11. Resize

- `term.resize` → `ResizePseudoConsole(hpc, COORD{X: cols, Y: rows})` → `vt100::Parser::set_size(rows, cols)`.
- `PSEUDOCONSOLE_RESIZE_QUIRK` avoids the host repainting the whole buffer on resize.
- Debounce in the UI: 100 ms. Minimum size 2×1; maximum 1000×500.
- Known issue: Claude agent view has a stale-ConPTY-width bug (anthropics/claude-code #80123); noted in diagnostics.

## 12. Session persistence across UI restarts and reattach

- Sessions live in the daemon; the UI holds nothing. On UI start: `daemon.subscribe(["sessions",…])` gives the fleet; for each visible pane, `term.attach` with `resize` only for the focused pane.
- Brief disconnect (UI reload): the UI remembers `lastSeq` per stream and reattaches with `fromSeq`; if still in the raw ring, no snapshot is needed.
- The `sessions` table records `agent_session_id`, cwd, worktree, profile, adapter launch options, so a session can be resumed after daemon loss.

## 13. Resuming via the agents' native resume

`session.resume` asks the adapter for a resume `LaunchPlan` using `agent_session_id`:

| Agent | ID source | Resume argv core | Notes |
|---|---|---|---|
| Claude | `--session-id <uuid>` at first launch; confirmed by hook `session_id` (a `/clear` successor reported by `SessionStart` replaces it) | `claude --resume <uuid>` + all injection flags again (`--plugin-dir`, `--settings` are not restored on resume) | Session started with `--worktree <name>`: `claude --worktree <name> --resume <uuid>` from the repo root |
| Codex | In order ([codex.md, session id without app-server](../research_notes/Unknowns%20resolution/codex.md#u-17-s-10-session-id-without-app-server)): (1) `app_server`: `thread.id` from `thread/resume`/`thread/started`; (2) PTY exit text: strip SGR (`\x1b\[[0-9;]*m`) from the last 8 KiB, match `(?m)^\s*codex(?:\s+--remote\s+\S+)?\s+resume\s+([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})\s*$` or `(?m)^Session ID: ([0-9a-f-]{36})\s*$`; (3) rollout **file names** in `$CODEX_HOME\sessions\<today and yesterday local>\` (`rollout-YYYY-MM-DDThh-mm-ss-<uuid>.jsonl[.zst]`, timestamp ≥ launch − 5 s); if several match, read **only the first line** (≤ 64 KiB, plain `.jsonl`) and pick `payload.cwd` == session cwd, keeping only `payload.id`, `payload.cwd`, `payload.timestamp`; (4) Codex-managed worktree: `git -C <wt> rev-parse --git-path codex-thread.json` → `ownerThreadId`; (5) unknown | `app_server`: new TUI `codex --remote <addr> -C <cwd> <N> resume <id>`; `tui`: `codex --no-daemon <N> resume <id>` | Unknown ID → `codex resume` with no ID (Codex's cwd-filtered picker). SC-X10 prefers (3) over (2) on mismatch |
| Gemini | `--session-id <uuid>` at first launch; confirmed by hook `session_id` | `gemini --resume <uuid>` + same env | Sessions are per project (cwd) **and per `GEMINI_CLI_HOME`**: resume only under the profile that created the session |
| agy | `conversation_id` from the title relay (latest wins); fallback SC-A05 | `agy --conversation <id> --settings <S> [-i <prompt>]` | Unknown → `agy --continue --settings <S>` with the warning "may resume a different conversation in this folder" |
| Generic | Preset `resume_args` with `{agentSessionId}` (user-supplied) | preset-defined | Built-in presets ship without `resume_args` (not resumable until the user adds them) |

## 14. Tests for this doc

All tests run against both hosts in CI (inbox and the pinned OpenConsole, VT-01/VT-02) unless stated.

- IT-PTY-01 spawn `fake-agent.exe` (`sb-testkit`) in ConPTY; echo input; exit code propagates; no startup `\e[6n` with flags 0x2.
- IT-PTY-02 shim launch matrix (port of `spikes/shim-launch/s02-argv.js`): node-direct and cmd mode deliver every allowed argument byte-exact; cmd mode rejects `"`, `%`, CR, LF, NUL with `-32017`; trailing backslashes survive; unrecognised shims fall back to cmd mode.
- IT-PTY-03 Ctrl+C: cooked-mode fake agent gets SIGINT (direct and via npm shim, no batch prompt); raw mode receives `0x03`.
- IT-PTY-04 kill tree: fake agent spawns 3 grandchildren (one detached); `session.kill` and daemon kill both leave zero processes. Race variant (port of `conpty-probe race`): 200 launches, plus a 20 ms injected delay between `CreateProcessW` and assignment that MUST escape in post-spawn mode (test-only) and MUST NOT escape with `CREATE_SUSPENDED`.
- IT-PTY-05 query answering: the fake agent writes the VT-01 query matrix (`fake-agent seq`/`q2`); assert per host which queries reach the daemon and that only those are answered, in order; OSC 7501 `?` reply precedes the DA1 reply when both reach the daemon.
- IT-PTY-06 OSC router: byte-exact passthrough of 7501/9/777/7/1337/`9;4`; title rewrite and host-title filtering; out-of-band OSC ordering within one write.
- IT-PTY-07 snapshot fidelity: recorded VT streams (`tests/fixtures/vt/*.bin`) replayed into a second parser match.
- IT-PTY-08 throughput 200 MB without loss (checksum).
- IT-PTY-09 Ctrl+Break helper (port of `spikes/ctrl-break/s11.ps1`): CTRL_BREAK and CTRL_C via group 0 arrive as SIGBREAK/SIGINT, direct and through the shim; the helper exits 0.
- IT-PTY-10 stdio isolation: with the daemon's stdout redirected, child output appears only in the pseudoconsole.

## 15. Agents inside WSL

An agent can run inside a WSL 2 distribution. The session's folder says so: a `cwd` of the form `\\wsl.localhost\<distribution>\…` (or `\\wsl$\…`) starts the agent in that distribution, and any other folder starts it on Windows. The daemon, its pipe, the terminal host and every file Switchbay keeps stay on Windows.

- **Start.** ConPTY hosts `%SystemRoot%\System32\wsl.exe -d <distribution> --cd <Linux path> --exec <command>`. The command and its arguments are passed one by one, never through a shell. Ending `wsl.exe` ends the Linux processes it started.
- **Finding agents.** A short probe runs in the user's login shell and reports the home folder and the path and version of each known command. It runs when the user chooses a distribution or starts a session there, never in the background, because it starts the distribution. Distributions are listed from the registry, which starts nothing. Those of Docker Desktop and Rancher Desktop are left out.
- **Hooks.** The relay is the same `switchbay-hook.exe`, started from Linux through WSL's Windows interop and reached under the distribution's Windows drive mount. When interop or the mount is off, the session runs without hooks and its status comes from the terminal's title and screen.
- **Environment.** `WSLENV` carries only the variables Switchbay sets for the session and those the profile keeps or defines. Paths are translated on the way.
- **Profiles.** A profile's own config directories stay on Windows and the agent reaches them through the drive mount. The default profile uses the agent's own directory in the Linux home.
- **git.** Status and worktree commands run as `git` inside the distribution, so the files have Linux owners and line endings.

| In WSL | Behavior |
|---|---|
| Claude Code | Hooks, inbox approvals and handoffs as on Windows. A `statusLine` the user has in Linux is kept, and quota is then not read |
| Codex CLI | Hooks. No app-server, so approvals are answered in the terminal |
| Antigravity CLI, Gemini CLI | Status from title and screen |
| Gemini CLI | Cannot start in a new worktree |
| Folders under `/mnt/` | Refused, because Windows cannot open them under `\\wsl.localhost`. Such a project is on a Windows drive: run the agent on Windows |
| Inventory, footprint check | Cover Windows only |
