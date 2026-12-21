# 05. Agent adapters

Related: [04 session host](04-session-host.md) · [06 state machine](06-state-machine.md) · [07 approvals](07-approval-inbox.md) · [08 handoff](08-handoff.md) · [11 quota/inventory/profiles](11-quota-inventory-profiles.md) · [16 runtime self-checks](16-runtime-self-checks.md)

Crate: `sb-adapters` (`src/claude/`, `src/codex/`, `src/gemini/`, `src/agy/`, `src/generic/`, `src/common/`). Verified against local `--help` output of Claude Code 2.1.340, codex-cli 0.174.0, gemini 0.55.1 and agy 1.5.9 (2026-12-09), Claude docs (code.claude.com/docs/en/*.md), Codex source at tag `rust-v0.174.0`, Gemini CLI source at tag `v0.55.1` (commit `41327e40`), and antigravity.google/docs. Evidence per agent: [claude-code-notes.md](../research_notes/Unknowns%20resolution/claude-code-notes.md), [codex.md](../research_notes/Unknowns%20resolution/codex.md), [gemini.md](../research_notes/Unknowns%20resolution/gemini.md), [antigravity.md](../research_notes/Unknowns%20resolution/antigravity.md). Behaviour that can differ per machine, version or policy is guarded by a runtime self-check (SC-xx, [16](16-runtime-self-checks.md)) with an automatic fallback; nothing in this document waits for a manual experiment.

## 1. The `AgentAdapter` trait

```rust
// crates/sb-adapters/src/lib.rs (normative)
#[async_trait::async_trait]
pub trait AgentAdapter: Send + Sync {
    fn id(&self) -> AgentId;                                   // claude | codex | gemini | agy | generic
    fn display_name(&self) -> &str;
    fn executable_names(&self) -> &[&str];                     // for detection (04 §2)
    fn parse_version(&self, stdout: &str) -> Option<semver::Version>;
    fn compat(&self, v: &semver::Version) -> Compat;           // §6 matrix → Supported | Degraded(Vec<Cap>) | Unsupported

    /// Build everything needed to start a run. Pure: no I/O except reading user files read-only.
    fn launch_plan(&self, req: &LaunchRequest, ctx: &LaunchContext) -> Result<LaunchPlan, AdapterError>;
    fn resume_plan(&self, req: &ResumeRequest, ctx: &LaunchContext) -> Result<LaunchPlan, AdapterError>;

    /// Normalise inbound signals into claims, timeline events, approvals, quota samples.
    fn on_hook(&self, s: &SessionCtx, event: &str, body: &serde_json::Value) -> HookOutcome; // incl. agy "title" and "statusline"
    fn on_osc(&self, s: &SessionCtx, ev: &OscEvent) -> Vec<Effect>;
    fn on_title(&self, s: &SessionCtx, title: &str) -> Vec<Effect>;                         // OSC 0/2 after 04 §8.3 filtering
    fn on_output_idle(&self, s: &SessionCtx, screen: &ScreenView, idle_ms: u64) -> Vec<Effect>; // heuristic tier
    async fn poll(&self, s: &[SessionCtx]) -> Vec<(SessionId, Vec<Effect>)>;                   // e.g. claude sessions file / agents --json
    fn on_app_server(&self, s: &SessionCtx, msg: &AppServerMsg) -> Vec<Effect>;               // Codex only

    /// Answer an approval through the official channel.
    fn approval_options(&self, a: &ApprovalCtx) -> Vec<ApprovalOption>;
    fn render_decision(&self, a: &ApprovalCtx, d: &Decision) -> Result<ChannelReply, AdapterError>;

    /// Handoff support.
    fn handoff_prompt_args(&self, prompt: &str) -> Vec<String>;  // native initial-prompt argument
    fn last_message(&self, s: &SessionCtx) -> Option<LastMessage>;

    /// Inventory commands (read-only).
    fn inventory_commands(&self, scope: &InventoryScope) -> Vec<InventoryCommand>;
    fn parse_inventory(&self, cmd: &InventoryCommand, out: &CommandOutput) -> Vec<InventoryItem>;
    fn instruction_files(&self) -> &[InstructionFileRule];

    /// Zero-footprint watch set for this agent (11 §6).
    fn watch_set(&self, profile: &ProfileDirs) -> Vec<WatchRule>;
}

pub struct LaunchPlan {
    pub args: Vec<String>,                    // as the agent should receive them (04 §3)
    pub env: Vec<(String, String)>,           // adapter-specific env (profile env is added by the host)
    pub env_remove: Vec<String>,              // names (or NAME* prefixes) removed from the block (04 §4 step 7)
    pub files: Vec<GeneratedFile>,            // written into <ses> before spawn
    pub capabilities: SessionCapabilities,    // 03 §5
    pub agent_session_id: Option<String>,     // known up front (Claude/Gemini --session-id)
    pub needs_hook_receiver: bool,
    pub codex_app_server: Option<AppServerPlan>, // §3.5: server argv, socket/ws address, attach rules
    pub worktree_create: Option<WorktreeCreate>, // Switchbay-created worktree before spawn (Codex app_server, Gemini Mode B)
}

pub enum Effect {
    Claim(StateClaim),                        // 06
    Timeline(TimelineEvent),
    Approval(NewApproval),                    // 07; carries the held HTTP responder or the Codex request id
    ResolveApprovalExternally { approval_id: ApprovalId, by: ResolvedBy },
    Quota(QuotaSample),                       // 11
    LastMessage(LastMessage),                 // 08
    AgentSessionId(String),
    Cwd(PathBuf),
    Progress(Option<u8>),                     // OSC 9;4 (display only)
    Capability(CapUpdate),                    // runtime self-check results (16)
    Notice(Notice),
}
```

Forbidden-argument list (shared, normative, [07 §8](07-approval-inbox.md#8-security-rules)): every adapter's `launch_plan` and the user `extraArgs` validator reject these tokens (exact or `=`-prefixed): `--dangerously-skip-permissions`, `--allow-dangerously-skip-permissions`, `--permission-mode` with values `bypassPermissions|auto|dontAsk`, `--dangerously-bypass-approvals-and-sandbox`, `--dangerously-bypass-hook-trust`, `--approve-for-me`, `-a never`/`--ask-for-approval never`, `-y`, `--yolo`, `--approval-mode yolo`, `--approval-mode auto_edit`, `--bare`, `--safe-mode`, `--acp`, `--experimental-acp`; plus per agent:

- Claude: `-p`/`--print`, `--bg`/`--background`, `--remote-control`, `--cloud`, `--teleport`, `--desktop`. (`--bare` and `--safe-mode` disable hooks; headless and remote modes are not panes.)
- Codex: subcommands `exec`, `e`, `review`, `cloud`, `app`, `app-server`, `daemon`; flags `--cloud`, and the flags Switchbay owns: `--remote`, `--remote-auth-token-env`, `--no-daemon`, `--worktree`, `-C`/`--cd`. (Codex `-p` means `--profile` and is allowed, §3.3.)
- Gemini: `-p`/`--prompt` (headless), `-w`/`--worktree` and `--session-id`/`-r`/`--resume` (Switchbay owns them).
- agy: `--mode auto`/`--mode=auto`; headless/remote flags `-p`, `--print`, `--prompt`, `--output-format`, `--input-format`, `--json-schema`, `--print-timeout`, `--disable-slash-commands`, `--remote-agent`, `--remote-control`; flags Switchbay owns `--settings`, `--conversation`, `-c`, `--continue`; subcommands `acp`, `remote-control`, `mic-serve`, `update`, `install`, `plugin`, `plugins`, `mcp`.

## 2. Claude Code adapter

### 2.1 Detection and version check

- Executable: `claude.exe` (native installer: `%USERPROFILE%\.local\bin\claude.exe`, versions under `%USERPROFILE%\.local\share\claude\versions\`; it auto-updates; observed 2.1.340 on 2026-12-09, no npm package installed). Always `kind=exe`, spawned directly.
- Version: `claude --version` → `2.1.340 (Claude Code)`. Re-probed at every launch (auto-update; cached by exe mtime + size).
- Minimum supported: **2.1.295** (hook `onFailure` and OSC 7501 status both need 2.1.295). 2.1.257–2.1.294 = Degraded (no `onFailure`; the field is omitted). Below 2.1.257 = Unsupported for hooks (launch allowed, OSC/heuristic only). http hooks need ≥ 2.1.63 (older → command transport, SC-C01).

### 2.2 Launch argv templates

All templates add the injection flags `--plugin-dir <ses>\claude-plugin --settings <ses>\claude-settings.json` (both "for this session only"). They are not restored on resume and MUST be re-passed every time. When SC-C03 detected `disableSideloadFlags`, `--plugin-dir` is omitted and the hooks live in the `--settings` file (§2.5).

| Case | argv (after `claude.exe`) |
|---|---|
| New | `--session-id <uuid> --plugin-dir <P> --settings <S> [--name <name>] [--model <m>] [<initialPrompt>]` |
| New in worktree | `--session-id <uuid> --worktree <wtname> --plugin-dir <P> --settings <S> [--name <name>] [--model <m>] [<initialPrompt>]` (cwd = repo root; creates `.claude/worktrees/<wtname>/` on branch `worktree-<wtname>`) |
| Existing worktree | as New, cwd = that worktree |
| Resume | `--resume <uuid> --plugin-dir <P> --settings <S> [<initialPrompt>]` |
| Resume, session started with `--worktree` | `--worktree <wtname> --resume <uuid> --plugin-dir <P> --settings <S>` from the repo root |
| Handoff target | New/Existing-worktree template with `<initialPrompt>` = handoff prompt (positional `prompt`, interactive) |
| Profile | any template + env `CLAUDE_CONFIG_DIR=<dir>`; for non-default profiles the credential variables of [04 §4](04-session-host.md#4-environment-construction) step 6 are removed unless the profile sets them (otherwise an inherited key outranks the profile's login). `.claude.json` (trust, remembered API-key approval) lives inside `<dir>` for a profile |

`<uuid>` is a fresh UUIDv4 generated by the daemon. Allowed user `extraArgs`: `--model`, `--effort`, `--add-dir`, `--agent`, `--permission-mode` (only `default|acceptEdits|plan|manual`), `--mcp-config`, `--strict-mcp-config`, `--allowedTools`, `--disallowedTools`, `--setting-sources`, `--fallback-model`, `--verbose`, `--debug`. Anything else is rejected.

### 2.3 Hook transport choice

- Default: **`http` hooks** posting to `http://127.0.0.1:<port>/v1/<nonce>/claude/<Event>` — always the literal IPv4 loopback, never `localhost` (CL 2.1.340 fixed `localhost` refusals on some machines; the receiver binds IPv4 only). No `headers` and no `allowedEnvVars`: the nonce in the path is the secret, so the `httpHookAllowedEnvVars` policy cannot break us.
- `SessionStart` supports only `command` and `mcp_tool` handlers, so it always uses the relay in **exec form** (`command` + `args`, spawned directly, no shell).
- **Transport auto-selection** (`claude.hooks_transport = "auto"`, SC-C01, before each launch): use exec-form command hooks for **every** event when (a) any readable settings source (managed, user `<CONFIG>\settings.json`, project, local) defines `allowedHttpHookUrls` and no entry matches our URL (`*` wildcards, case-insensitive host; Switchbay never adds an entry: defining the list would restrict the user's other http hooks), or (b) the effective `sandbox.enabled` is true (adding `127.0.0.1` to `sandbox.network.allowedDomains` would let sandboxed Bash reach every loopback port; refused), or (c) the version is < 2.1.63, or (d) the cached `httpHooksBroken` flag is set for profile + version (SC-C02). Otherwise http. Never switch transport mid-session.
- **Proxy:** the launch env gets `127.0.0.1` in `NO_PROXY`/`no_proxy` whenever a proxy variable is set ([04 §4](04-session-host.md#4-environment-construction) step 8).
- **Sideload kill-switch:** before launch the adapter reads (read-only) `C:\Program Files\ClaudeCode\managed-settings.json` and `managed-settings.d\*.json`. If `disableSideloadFlags` is true, `--plugin-dir` is not passed and the same `hooks` object goes into `<ses>\claude-settings.json` (`--settings` hooks merge with the user's). Server/MDM-delivered managed settings cannot be read; SC-C03 relaunches once in `--settings`-only mode when Claude exits 1 within 3 s with `disabled by your organization`.
- Every handler sets `"onFailure": "continue"`. Switchbay failures MUST never block or deny (never `"block"`).
- Matchers are precise. `Notification` excludes `idle_prompt` (fires ~60 s after a finished turn; must not read as "needs input").
- We MUST NOT register `WorktreeCreate`, `WorktreeRemove`, `Elicitation`, `PreCompact` or any event whose mere presence changes Claude's behaviour.
- **Workspace trust:** Claude holds back every settings and plugin hook (and the statusline) until the user accepts the folder-trust dialog. Switchbay predicts trust (SC-C08), shows an alert-only card, and never accepts trust or sends keys for it.

### 2.4 Status sources and mapping

Priority (highest first): `hook` > `agents_json` (the `sessions/<pid>.json` registry, else `claude agents --json`) > `osc7501` > `bell` > `heuristic`. Full rules in [06](06-state-machine.md).

| Source event | Fields used | Claim |
|---|---|---|
| Hook `SessionStart` | `source` ∈ startup/resume/clear/compact/fork, `session_id`, `cwd`, `model` | `Idle` (startup/resume/clear/fork); compact → no state change. Effects: `AgentSessionId(session_id)` (a `/clear` creates a new id; the latest is the one to resume), `Cwd(cwd)`, capability `hooks=active` |
| Hook `UserPromptSubmit` | `prompt` (length + hash only unless `privacy.store_prompts`) | `Working` |
| Hook `PreToolUse` | `tool_name`, `tool_input` | `Working` (detail = tool name) |
| Hook `PermissionRequest` | `tool_name`, `tool_input`, `permission_suggestions`, `mcp_server` (no `tool_use_id` exists) | `NeedsYou{permission}` (locked, [07 §3](07-approval-inbox.md#3-claude-code-flow)); or `NeedsYou{question}` when `tool_name` ∈ {`AskUserQuestion`, `ExitPlanMode`} (they need `updatedInput` with the user's answers; Switchbay returns an empty 200 immediately) |
| Hook `PostToolUse` / `PostToolUseFailure` | `tool_name`, `sha256(canonical tool_input)`, `tool_response` (size only) | `Working`; resolves a pending approval with the same `tool_name` + input hash as `answered_in_pane` ([07 §6](07-approval-inbox.md#6-races)) |
| Hook `PermissionDenied` | — | timeline; resolves the pending approval as `answered_in_pane` |
| Hook `Notification` `permission_prompt` | `message` | `NeedsYou{permission}` (only if no pending hook approval; fires after ~6 s without typing); also input to SC-C04 |
| Hook `Notification` `elicitation_dialog`, `elicitation_url_dialog`, `agent_needs_input` | `message` | `NeedsYou{question}` |
| Hook `Notification` `auth_success` | — | clears `NeedsYou{auth}` → `Idle`; triggers SC-C12 |
| Hook `Notification` `auth_storage_failure` | — | timeline "Claude could not store the login" |
| Hook `Notification` `quota_auto_resume_fired` | — | `Working`; timeline "Claude resumed after usage limit" |
| Hook `Notification` `quota_auto_resume_stale` | — | `NeedsYou{question}` (Claude waits for Enter) |
| Hook `Notification` `quota_auto_resume_disabled` | — | timeline only |
| Hook `Stop` | `last_assistant_message`, `background_tasks`, `session_crons` | `Done` if both arrays are empty; else `Working` with detail "background tasks: N". Effect `LastMessage` |
| Hook `StopFailure` | `error`, `error_details`, `last_assistant_message` | `rate_limit` → `Error{rate_limit}` + handoff trigger; `authentication_failed`, `oauth_org_not_allowed` → `NeedsYou{auth}`; `billing_error`, `account_on_hold` → `Error{billing}`; `max_output_tokens` → `Error{max_output_tokens}`; others → `Error{api}` |
| Hook `SessionEnd` | `reason` | timeline; no state (process exit decides) |
| Hook `CwdChanged` | `cwd` | Effect `Cwd` |
| **Session registry** `<CONFIG>\sessions\<pid>.json` (CONFIG = `CLAUDE_CONFIG_DIR` or `%USERPROFILE%\.claude`) | `pid`, `sessionId`, `status` ∈ busy/waiting/idle, `waitingFor` | Watched read-only with `ReadDirectoryChangesW` (250 ms debounce); accepted only per SC-C06. busy → `Working`; waiting + `permission prompt`/`sandbox request` → `NeedsYou{permission}`; waiting + `input needed`/`worker request`/`dialog open` → `NeedsYou{question}`; idle → `Idle`. Source label `agents_json`. A different `sessionId` after `/clear` is adopted only when `SessionStart` agrees |
| `claude agents --json` (fallback when SC-C06 disabled the file) | entries with `pid` = our PID or `sessionId` = our UUID | same mapping as the registry |
| OSC 7501 **root record** (no `id=`) | `state`, `kind`, `msg` (base64 UTF-8, padding optional, control characters rejected, ≤ 4096 bytes), `app` | idle → `Idle`; working → `Working`; blocked + kind → `NeedsYou{kind}` (missing kind → `NeedsYou{question}`); done → `Done`; error → `Error{unknown}`; `clear` → deletes the root record (no claim). Only after the handshake ([04 §8.2](04-session-host.md#82-osc-7501-handshake)); reports during the folder-trust prompt count |
| OSC 7501 **child record** (`id=` present) | `id`, `state` | **never changes state**; stored for detail text "background tasks: N"; `state=clear:id=…` deletes that child |
| OSC 9;4;… | progress | Effect `Progress` only (never attention) |
| BEL | — | hint `NeedsYou{question}` at `bell` priority if nothing better within 2 s (BEL is emitted only because `preferredNotifChannel` is set to `terminal_bell`, §2.5; Switchbay swallows it and never sounds it) |
| Process exit | exit code | `Exited` |

Claude sends no OSC 9 or 777 desktop notifications in an unknown terminal (`preferredNotifChannel: auto` only targets iTerm2/Ghostty/Kitty). OSC 0/2 titles are display-only; `CLAUDE_CODE_DISABLE_TERMINAL_TITLE` is never set (it also disables OSC 7501).

**`claude agents --json` poll** (fallback only): run every `claude.agents_json_interval_s` (default 15 s) per profile only while at least one Claude session of that profile is live, SC-C06 has disabled the registry file, and no hook event arrived in the last 15 s. Env: the profile's env. stdin NUL, `CREATE_NO_WINDOW`, `DETACHED_PROCESS` (no console; avoids the raw-mode switch), timeout 10 s. SC-C07 turns it off when it adds nothing.

### 2.5 Injected files

Generated by `claude::files::render(…)` into `<ses>\`. Paths in JSON are absolute Windows paths with escaped backslashes. `<RELAY>` = `<data>\bin\<version>\switchbay-hook.exe`, `<CFG>` = `<ses>\hook.json`, `<BASE>` = `http://127.0.0.1:<port>/v1/<nonce>/claude`.

`<ses>\claude-plugin\.claude-plugin\plugin.json`:

```json
{
  "name": "switchbay-bridge",
  "version": "0.1.0",
  "description": "Switchbay per-session bridge. Loaded only with --plugin-dir for a session Switchbay launched; posts hook events to the local Switchbay daemon on 127.0.0.1. Never installed.",
  "author": { "name": "Switchbay", "url": "https://github.com/SammySN-car/switchbay" },
  "license": "Apache-2.0"
}
```

`<ses>\claude-plugin\hooks\hooks.json` (normative template; `{T}` = `approvals.timeout_s + 30`, default 150). The plugin is always a directory, never a zip (a zip is extracted to a temp dir):

```json
{
  "hooks": {
    "SessionStart": [
      { "hooks": [ { "type": "command", "command": "<RELAY>", "args": ["claude", "SessionStart", "--cfg", "<CFG>"], "timeout": 10, "onFailure": "continue" } ] }
    ],
    "UserPromptSubmit": [
      { "hooks": [ { "type": "http", "url": "<BASE>/UserPromptSubmit", "timeout": 5, "onFailure": "continue" } ] }
    ],
    "PreToolUse": [
      { "matcher": "*", "hooks": [ { "type": "http", "url": "<BASE>/PreToolUse", "timeout": 5, "onFailure": "continue" } ] }
    ],
    "PermissionRequest": [
      { "matcher": "*", "hooks": [ { "type": "http", "url": "<BASE>/PermissionRequest", "timeout": {T}, "onFailure": "continue" } ] }
    ],
    "PermissionDenied": [
      { "matcher": "*", "hooks": [ { "type": "http", "url": "<BASE>/PermissionDenied", "timeout": 5, "onFailure": "continue" } ] }
    ],
    "PostToolUse": [
      { "matcher": "*", "hooks": [ { "type": "http", "url": "<BASE>/PostToolUse", "timeout": 5, "onFailure": "continue" } ] }
    ],
    "PostToolUseFailure": [
      { "matcher": "*", "hooks": [ { "type": "http", "url": "<BASE>/PostToolUseFailure", "timeout": 5, "onFailure": "continue" } ] }
    ],
    "Notification": [
      { "matcher": "permission_prompt|elicitation_dialog|elicitation_url_dialog|agent_needs_input|auth_success|auth_storage_failure|quota_auto_resume_fired|quota_auto_resume_stale|quota_auto_resume_disabled",
        "hooks": [ { "type": "http", "url": "<BASE>/Notification", "timeout": 5, "onFailure": "continue" } ] }
    ],
    "Stop": [
      { "hooks": [ { "type": "http", "url": "<BASE>/Stop", "timeout": 5, "onFailure": "continue" } ] }
    ],
    "StopFailure": [
      { "hooks": [ { "type": "http", "url": "<BASE>/StopFailure", "timeout": 5, "onFailure": "continue" } ] }
    ],
    "SessionEnd": [
      { "hooks": [ { "type": "http", "url": "<BASE>/SessionEnd", "timeout": 1, "onFailure": "continue" } ] }
    ],
    "CwdChanged": [
      { "hooks": [ { "type": "http", "url": "<BASE>/CwdChanged", "timeout": 5, "onFailure": "continue" } ] }
    ]
  }
}
```

**Command transport variant** (SC-C01/SC-C02): every `http` handler becomes `{ "type": "command", "command": "<RELAY>", "args": ["claude", "<Event>", "--cfg", "<CFG>"], "timeout": <same>, "onFailure": "continue" }`.

Notes: the matcher `"*"` matches all; the Notification matcher uses only letters, `_` and `|`, so it is an exact-string list. The plugin never references `${CLAUDE_PLUGIN_DATA}` (Claude creates `plugins\data\<id>\` on first reference, which would break zero footprint).

**Env guard.** The hooks exist only in the per-session plugin dir (or the per-session `--settings` file), so they cannot fire outside a Switchbay session. The receiver rejects any request whose URL nonce is not the current run's (404, empty body: a non-blocking error for Claude), and the relay exits 0 with no output when `SWITCHBAY_SESSION_ID` is absent or differs from `hook.json`'s `sessionId`. A nested `claude` started from the agent's Bash tool inherits `SWITCHBAY_*` env but not the flags, so it loads no Switchbay hooks.

`<ses>\claude-settings.json` (passed with `--settings`; command-line settings override user/project/local values for this session and are never written to disk):

```json
{
  "statusLine": {
    "type": "command",
    "command": "<STATUSLINE_COMMAND>",
    "padding": <user padding or 0>,
    "refreshInterval": <user refreshInterval, omitted if the user has none>
  },
  "preferredNotifChannel": "terminal_bell"
}
```

- `statusLine` is omitted when SC-C09 says statusline injection is blocked (managed `statusLine`, `allowManagedHooksOnly`, or effective `disableAllHooks`).
- `preferredNotifChannel` is included **only** when the user's effective value is unset or `"auto"` (in Switchbay's ConPTY `auto` sends nothing, so the user's experience is unchanged). Never override `notifications_disabled` or an explicit channel.
- In `--settings`-only mode (SC-C03) the file also carries `"hooks": { …the hooks.json object… }`.

`<STATUSLINE_COMMAND>` must run in both Git Bash and PowerShell (Claude uses Git Bash when installed, else PowerShell): `<RELAY_FWD> claude statusline --cfg <CFG_FWD>`, **unquoted, with forward slashes** (both shells run an unquoted bare path). If either path contains a space or any of ``' " ` $ & ; | ( ) < > { } [ ] % ! ^``, it is replaced by its 8.3 short path (`GetShortPathNameW`). If short names are disabled (the result still contains such a character), use per-shell quoting chosen by the 11 §2.3 shell detection: Git Bash `'<RELAY_FWD>' claude statusline --cfg '<CFG_FWD>'`, PowerShell `& '<RELAY>' claude statusline --cfg '<CFG>'` (embedded `'` doubled).

The user's original statusline is resolved read-only and stored in `hook.json` `statuslineChain` for the relay to execute ([11 §2](11-quota-inventory-profiles.md#2-claude-statusline-relay-and-chaining)). Plugins cannot define `statusLine`; injection is only through `--settings`.

### 2.6 Hook relay contract (`switchbay-hook.exe`)

Normative CLI: `switchbay-hook.exe <agent> <event|statusline|title> --cfg <path>`.

1. Read `--cfg` JSON. If unreadable → behave as "daemon unreachable" (step 6).
2. Env guard: if env `SWITCHBAY_SESSION_ID` is set and differs from `cfg.sessionId` → print nothing (Gemini: `{}`), exit 0. If it is unset: for `claude` unset means foreign → exit 0 silently; for `gemini` and `agy` the relay proceeds (hook processes may run with a sanitized env) and the daemon validates the payload's session/conversation id instead.
3. Read stdin fully (Claude: max 4 MiB, larger → truncate and set header `X-Switchbay-Truncated: 1`; Gemini and agy: 1 MiB). For `agy title`, delete the keys in `cfg.stripKeys` (`email`) from the parsed JSON before sending. If parsing fails, send `{"raw_len":N,"parse_error":"…"}`.
4. POST to `cfg.endpoint + "/" + agent + "/" + event` with `Content-Type: application/json`, `Host: 127.0.0.1:<port>`, no `Origin`. Connect timeout 200 ms; read timeout: `{T}` for Claude `PermissionRequest` in command transport, 300 ms total for `statusline` and `title` (fire-and-forget), 1000 ms total deadline for Gemini events, 2 s otherwise.
5. On HTTP 200: Claude → write the response body bytes to stdout verbatim (may be empty), exit 0.
6. Output rules regardless of success: Gemini events → **always** exactly `{}` on stdout, nothing on stderr, exit 0 (any text becomes a visible `systemMessage`; exit 2 would block). agy events → `{}`. `statusline` → run the chained user statusline (if any) and print its output ([11 §2.3](11-quota-inventory-profiles.md#23-relay-behaviour-for-statusline)). `agy title` → if `cfg.titleChain` is set, run it via `cmd /c` with the **original** stdin and print its first line; else print `<session name> · <agent_state>`. Claude events on failure → print nothing. Exit 0 always. Errors are appended to `<data>\logs\hook-relay.log` (rotated at 1 MiB).
7. Chained children (statusline, agy title) run inside a Job Object with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`, so when the agent kills the relay the user's script dies too; chain timeout 5 s.

Implementation constraints: no async runtime; `std::net::TcpStream` with a hand-written HTTP/1.1 client (≤ 200 lines) to keep start-up ≤ 50 ms (NFR-019); statically linked CRT (`-C target-feature=+crt-static`); `windows_subsystem = "console"`. A relay version directory is never deleted while any live session's injected files reference it ([02 §5.4](02-architecture.md#54-upgrade-without-killing-sessions)).

### 2.7 Approval channel

`PermissionRequest` http hook, held open by the receiver per the hold policy of [07 §3.5](07-approval-inbox.md#35-hold-policy-and-timeouts). Responses:

| User option | HTTP 200 body |
|---|---|
| Allow once | `{"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":"allow"}}}` |
| Allow for session | `{"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":"allow","updatedPermissions":[<entry, 07 §3.4>]}}}` |
| Deny | `{"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":"deny"}}}` |
| Deny with message | `{"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":"deny","message":"<text>"}}}` |
| Cancel turn | `{"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":"deny","message":"Cancelled from Switchbay","interrupt":true}}}` |
| Answer in pane / hold released / timeout / no UI | empty body (2xx empty = "success … no output"), so the native dialog decides |

Details and races: [07 §3](07-approval-inbox.md#3-claude-code-flow).

### 2.8 Quota and cost source

Statusline JSON via the relay: `rate_limits.five_hour|seven_day.{used_percentage,resets_at}`, `rate_limits.spend_limit.{used_percentage,resets_at}` (≥ 2.1.251) and `{used_usd,limit_usd,period}` (≥ 2.1.284), `cost.total_cost_usd`, `context_window.used_percentage` (may be `null` early), `model.id`, `session_id`, `version`. Parser rules: every window is optional; a window that disappears after being present means "reset passed" (clear it, no error); `used_percentage` is a float 0–100; `resets_at` is epoch seconds. `rate_limits` appears only for Pro, Max and Ultra subscribers (or a Claude apps gateway) after the first API response; API-key users show cost only. Label: `Claude statusline · <age>`.

### 2.9 Inventory commands

| Command | Output | Notes |
|---|---|---|
| `claude plugin list --json` | JSON array | read-only |
| `claude plugin details <name>` | text | on demand per plugin |
| `claude mcp list` | text table | **Starts and health-checks servers.** Only on explicit user action (FR-902). Parsed with a tolerant line regex; raw text kept. |
| `claude agents --json` | JSON | also a status fallback |
| File scan | — | `<CLAUDE_CONFIG_DIR or ~/.claude>/{CLAUDE.md, rules/*.md, skills/*/SKILL.md, agents/*.md, commands/*.md, settings.json (hooks keys only)}`, repo `{CLAUDE.md, CLAUDE.local.md, .claude/CLAUDE.md, .claude/rules/*.md, .claude/skills/*/SKILL.md, .claude/agents/*.md, .claude/settings.json, .claude/settings.local.json, .mcp.json, AGENTS.md}` (AGENTS.md read natively since 2.1.277 when no CLAUDE.md exists) |

All commands run with the profile env, cwd = repo, `CREATE_NO_WINDOW`, stdin null, 20 s timeout.

### 2.10 Handoff support

- Initial-prompt argument: positional `<prompt>` (interactive).
- Last message: last `Stop.last_assistant_message`. For `StopFailure` the field holds the API error string; stored as error text, not as the last message.
- Ask-agent-to-write: `session.sendText` via PTY bracketed paste.

### 2.11 Version compatibility matrix (Claude)

| Capability | Mechanism | Min version | Status at 2.1.340 |
|---|---|---|---|
| Per-session plugin | `--plugin-dir` (directory) | — | documented; loads in place, no copy; blocked by managed `disableSideloadFlags` → SC-C03 |
| Settings injection | `--settings <file>` | — | documented; one session, never written |
| Session id up front | `--session-id <uuid>` | — | help |
| http hooks | `type: "http"` | 2.1.63 | documented; transport SC-C01/SC-C02 |
| Exec-form command hooks | `command` + `args` | — | documented |
| `onFailure` | hook field | 2.1.295 | documented |
| `StopFailure`, `Stop.background_tasks` | event / field | — | documented |
| `quota_auto_resume_*` notifications | Notification types | 2.1.234 | documented |
| OSC 7501 status | handshake + root/child records | 2.1.295 | documented; needs the OpenConsole host (SC-H03) |
| Session registry file | `<CONFIG>\sessions\<pid>.json` | — | observed (undocumented) → SC-C06 |
| `claude agents --json` | CLI | 2.1.145 | documented (`waitingFor` 2.1.162) → SC-C07 |
| Statusline `rate_limits` | statusline JSON | — | documented (`spend_limit` 2.1.251) |
| AGENTS.md read natively | memory | 2.1.277 | documented |

## 3. Codex adapter

### 3.1 Detection and version check

- Executable: `codex.cmd` npm shim (`%APPDATA%\npm\codex.cmd`, npm node template → node-direct, [04 §3.3](04-session-host.md#33-npm-and-cmd-shim-launch)) or a native `codex.exe` if present first on PATH. Version: `codex --version` → `codex-cli 0.174.0`.
- Pinned: **0.174.0** (the version the app-server types are generated from; tag `rust-v0.174.0`, commit `2d42293d`). Other versions: `tui` mode unless `codex.allow_unpinned_app_server = true` (SC-X01).

### 3.2 Integration modes

| Mode (`codex.integration`) | How | Status sources | Approvals | Quota | Default |
|---|---|---|---|---|---|
| `app_server` | Switchbay owns **one `codex app-server` per pane** (listening on a private unix socket); the pane runs the TUI as a client with `--remote`; Switchbay is a second client of the same server (§3.5) | `app_server` (`thread/status/changed`, `turn/*`), `osc7501`, `osc9` | **answer from inbox** (`item/commandExecution/requestApproval`, `item/fileChange/requestApproval`); first answer wins; the TUI dialog closes itself | `account/rateLimits/*`, `thread/tokenUsage/updated` | **yes** |
| `tui` | Plain TUI with `--no-daemon` (embedded server, no second client) | `osc7501`, `osc9`, heuristic | alert-only | unknown | automatic fallback (SC-X01..SC-X04), or when the user's extraArgs contain `--add-dir` or `-p/--profile` |

There is no `shared_daemon` mode ([15 ADR-022](15-risks-open-questions.md#4-architecture-decision-records)): Codex 0.174 auto-starts a shared daemon (`DaemonAutoStart`, default on) that runs outside Switchbay's Job Object and env, outlives the pane and is disabled for elevated sessions. `tui` mode therefore **always** passes `--no-daemon`.

Why a second client can answer (source trace, [codex.md, second-client approvals](../research_notes/Unknowns%20resolution/codex.md#u-01-can-a-second-app-server-client-receive-and-answer-approvals-for-a-thread-the-tui-is-driving)): approval requests go to every connection subscribed to the thread (one request id, one callback); any recipient may answer and the first answer wins (later answers are silently dropped); every subscriber then receives `serverRequest/resolved`, which makes the TUI dismiss its overlay without emitting an approval of its own. `kind:"humanCommand"` requests go only to connections that declared `requiredHumanApproval`; Switchbay never declares it, so those stay TUI-only by design.

### 3.3 Launch argv templates

Launched through the shim rules ([04 §3.3](04-session-host.md#33-npm-and-cmd-shim-launch)); every value below is also cmd-safe (no `"` or `%`) for the cmd-mode fallback.

Common TUI notification overrides `<N>` (every launch, both modes; the TUI reads `tui.*` locally in both):

```
-c tui.notification_method=osc9
-c tui.notification_condition=always
-c tui.notifications=['approval-requested','plan-mode-prompt','async-question']
-c approvals_reviewer=user
```

`approvals_reviewer=user` is also passed to the app-server (`app_server` mode). Codex 0.177 may default eligible OpenAI sessions to `auto_review`, where a Codex subagent approves or denies; with this override a person always decides (00-README non-negotiable: approvals need a human). Measured: on 0.177.1, `-c approvals_reviewer=auto_review` changes `thread/start`'s `approvalsReviewer` to `auto_review`, and `=user` keeps it `user`. User `-c` values that mention `approval` are already refused (§3.3 extra-argument allowlist).

`notification_condition=always` is **required** on Windows: the TUI disables focus reporting and believes it is always focused, so the default `unfocused` never emits. `agent-turn-complete` is deliberately absent: its body is model output (first ≤ 200 graphemes of the reply), unclassifiable and a text leak; "done" comes from OSC 7501 `done` or `turn/completed`. (`-c` values parse as TOML; `osc9`/`always` fall back to literal strings; the array uses TOML literal strings.)

**`app_server` mode:**

| Process | argv (after the codex launcher) | cwd / job |
|---|---|---|
| Server | `app-server --listen unix://<sock> [-c <each user -c except tui.*>] [--enable <f>…] [--disable <f>…]` | session cwd; **server job** ([04 §5.3](04-session-host.md#53-kill)); session env incl. `CODEX_HOME` |
| TUI, new | `--remote unix://<sock> -C <absolute session cwd> <N> [-m <model>] [-a on-request] [-s read-only\|workspace-write] [<initialPrompt>]` | session cwd; run job |
| TUI, new in worktree | Switchbay first creates the worktree ([11 §5](11-quota-inventory-profiles.md#5-worktrees)); then as New with `-C <worktree cwd>` | worktree |
| TUI, existing worktree | as New, `-C <worktree>` | worktree |
| TUI, resume | `--remote unix://<sock> -C <cwd> <N> resume <threadId> [<prompt>]` | |
| TUI, reattach (detached thread, §3.5 F) | `--remote unix://<sock> -C <cwd> <N> resume <threadId>` | |

`-C` is mandatory: in remote mode the TUI sends a thread cwd only from `-C`. `--no-daemon`, `--add-dir` and `--worktree` are never combined with `--remote` (Codex rejects all three).

**`tui` mode:**

| Case | argv |
|---|---|
| New | `--no-daemon <N> [-m <model>] [-p <codexConfigProfile>] [<initialPrompt>]` |
| New in worktree | `--no-daemon --worktree <N> […]` (cwd = repo; Codex creates `<CODEX_HOME>\worktrees\<4 hex>\<repo dir name>`, detached HEAD, no branch; discovery SC-X13; badge "Codex worktree (detached)") |
| Existing worktree | as New, cwd = worktree |
| Resume | `--no-daemon <N> resume <threadId> […]`; unknown id → `--no-daemon <N> resume` (Codex picker, cwd-filtered) |

Both modes: Handoff target = New/Existing template with positional `<initialPrompt>`. Profile = env `CODEX_HOME=<dir>` (must exist and be a directory). Env removals: `TMUX`, `TMUX_PANE`, `STY`, `VTE_VERSION`, `TERM_PROGRAM`, `WT_SESSION`, `ZELLIJ*` (avoid DCS wrapping, VTE gating and terminal-name heuristics); `TERM` stays `xterm-256color`.

Allowed user `extraArgs`: `-m/--model`, `-p/--profile` (→ `tui` mode), `-s/--sandbox` (`read-only|workspace-write` only), `-a on-request`, `--search`, `--add-dir` (→ `tui` mode with the notice "Codex --add-dir is not supported with app-server attach"), `--no-alt-screen`, `--enable`, `--disable`, `-c` (values containing `approval` or `sandbox_mode=danger` are rejected; `tui.*` keys go to the TUI, others to the server in `app_server` mode).

### 3.4 Status mapping

| Source | Claim |
|---|---|
| OSC 7501 root record `state=working:app=codex` | `Working` |
| OSC 7501 root `state=blocked:app=codex:kind=permission` | `NeedsYou{permission}` |
| OSC 7501 root `…:kind=question` / `…:kind=auth` | `NeedsYou{question}` / `NeedsYou{auth}` |
| OSC 7501 `done` / `idle` / `error` / root `clear` | `Done` / `Idle` / `Error{unknown}` / no claim |
| OSC 7501 child records `id=startup/trust`, `id=startup/hooks` (kind=permission) | `NeedsYou{permission}` detail "Codex startup dialog: trust/hooks" — **Codex exception** to the child-record rule: these startup dialogs are shown before the chat widget exists, so no root record can report them; accepted only while no root record has been seen in the run |
| OSC 7501 child `id=startup/update` (kind=question) | `NeedsYou{question}` "Codex update prompt" (same exception) |
| Any other child record (`id=` present) | detail only, never state |
| OSC 9 body starting `Approval requested` or `Codex wants to edit` | `NeedsYou{permission}` at osc9 priority |
| OSC 9 body starting `Plan mode prompt:` or `Question:` | `NeedsYou{question}` at osc9 priority |
| any other OSC 9 from Codex | `NeedsYou{permission}` at osc9 priority (OSC 7501 wins on conflict) |
| App-server `thread/status/changed` `{type:"active", activeFlags:[]}` | `Working` |
| … `activeFlags` contains `waitingOnApproval` | `NeedsYou{permission}` (locked when Switchbay holds the request) |
| … `activeFlags` contains `waitingOnUserInput` | `NeedsYou{question}` |
| … `{type:"idle"}` | `Done` if the previous claim was `Working` and unseen, else `Idle` |
| … `{type:"systemError"}` | `Error{api}` |
| `turn/completed` | `Done`; Effect `LastMessage` from the last `item/completed` with `item.type = "agentMessage"` |
| `serverRequest/resolved {threadId, requestId}` | resolves the matching approval (§3.6); no claim by itself |
| `account/rateLimits/updated` with `rateLimitReachedType` set | `Error{rate_limit}` only if the thread is not active; always a handoff trigger |

(ThreadStatus variants `notLoaded | idle | systemError | active{activeFlags}`, flags `waitingOnApproval | waitingOnUserInput`.) OSC 7501 is emitted without a handshake whenever stdout is a terminal, so it works on both console hosts; emission is still checked by SC-X11.

### 3.5 App-server client

**A. Topology and spawn.**

1. Create `%LOCALAPPDATA%\Switchbay\cx\` with a normal `create_dir_all`. **Do not** create the per-session leaf. Socket path: `%LOCALAPPDATA%\Switchbay\cx\<8 lowercase hex>\s.sock` (Codex creates the leaf itself with a protected user-only DACL; a pre-existing leaf must be "private to the current user" or Codex refuses). If the path is longer than 100 bytes UTF-8 (AF_UNIX limit 108), use the ws fallback directly.
2. Spawn the server (§3.3) in the server job. Readiness: every 100 ms for up to 15 s, attempt the transport handshake (B). On timeout or server exit → SC-X02 fallback.
3. Spawn the TUI in the pane (§3.3).
4. **Attach** (B, C) only after the TUI's own connection exists: trigger = the first OSC 7501 **root** record from the pane (`ESC]7501;state=…:app=codex` without `:id=`, emitted only once the TUI's chat widget exists); if none arrives within 15 s of spawn, attach anyway. This keeps the TUI's `clientInfo.name` as the process-wide originator (first wins).

**B. Transport: WebSocket text frames.** The unix-socket listener performs a WebSocket upgrade; `codex app-server proxy` copies raw bytes. The daemon spawns `codex app-server proxy --sock <sock>` (in the server job) and runs a **`tokio-tungstenite` client** over the child's stdin/stdout as one duplex stream. Handshake: `GET /rpc` with URI `ws://localhost/rpc`, **no `Origin` header**. Each JSON-RPC message is one Text frame. Envelopes have no `jsonrpc` field.

**Fallback (SC-X02 → SC-X03): ws loopback.** Generate 32 random bytes: `T` = lowercase hex, `H` = lowercase hex SHA-256 of `T`. Pick a port `P` by binding `127.0.0.1:0` and closing. Server: `codex app-server --listen ws://127.0.0.1:P --ws-auth capability-token --ws-token-sha256 H` (bind failure → new port, up to 3 tries). TUI: env `SWITCHBAY_CODEX_WS_TOKEN=T`, argv `--remote ws://127.0.0.1:P/ --remote-auth-token-env SWITCHBAY_CODEX_WS_TOKEN -C <cwd> …` (ws remote addresses need an explicit port and path `/`). Switchbay: tokio-tungstenite client to `ws://127.0.0.1:P/` with `Authorization: Bearer T`, no `Origin`. `T` is never logged and lives only in the TUI's env (agent commands run inside the server, not the TUI, so they never inherit it); `H` may appear in the process list. If ws also fails → `tui` mode for the session.

**C. Handshake and subscription (exact messages).**

```json
→ {"id":1,"method":"initialize","params":{"clientInfo":{"name":"switchbay","title":"Switchbay","version":"0.1.0"},
   "capabilities":{"experimentalApi":false,"requestAttestation":false,
   "optOutNotificationMethods":["item/agentMessage/delta","item/commandExecution/outputDelta","item/fileChange/outputDelta",
     "item/plan/delta","item/reasoning/summaryTextDelta","item/reasoning/textDelta","command/exec/outputDelta",
     "process/outputDelta","thread/realtime/item/transcript/delta","thread/realtime/outputAudio/delta","thread/realtime/transcript/delta"]}}}
← {"id":1,"result":{"userAgent":"…","codexHome":"C:\\…","platformFamily":"windows","platformOs":"windows"}}
→ {"method":"initialized"}
→ {"id":2,"method":"thread/loaded/list","params":{}}
← {"id":2,"result":{"data":["<threadId>",…],"nextCursor":null}}
→ {"id":3,"method":"thread/resume","params":{"threadId":"<threadId>","excludeTurns":true}}
← {"id":3,"result":{"thread":{"id":"<threadId>","cwd":"C:\\repo","status":{"type":"active","activeFlags":[]},…},"cwd":"C:\\repo",…}}
```

- SC-X04 validates `platformOs` and `codexHome`. `clientInfo.version` = Switchbay's version.
- Subscribe (`thread/resume {threadId, excludeTurns:true}` = pure rejoin, no history) to every id from `thread/loaded/list`; then on each broadcast `thread/started {thread:{id}}` subscribe to the new id (covers `/new`, resume, fork in the TUI). Pending requests for a thread are replayed to a new subscriber.
- All threads of a pane's server belong to that pane; `thread.cwd` updates the session cwd (Effect `Cwd`).

**D. Approvals: only these two methods are answered.**

```json
← {"id":0,"method":"item/commandExecution/requestApproval","params":{"kind":"command","threadId":"…","turnId":"…","itemId":"call_…",
    "startedAtMs":1765300000000,"environmentId":null,"reason":"…","command":"New-Item foo.txt","cwd":"C:\\repo","commandActions":[…]}}
→ {"id":0,"result":{"decision":"accept"}}          // or "acceptForSession" | "decline" | "cancel"
← {"method":"serverRequest/resolved","params":{"threadId":"…","requestId":0}}
← {"id":5,"method":"item/fileChange/requestApproval","params":{"threadId":"…","turnId":"…","itemId":"…","startedAtMs":…,"reason":null,"grantRoot":null}}
→ {"id":5,"result":{"decision":"accept"}}          // accept | acceptForSession | decline | cancel
```

- The request `id` is an integer chosen by the server; echo it exactly.
- `kind:"writeStdin"`: offer Allow once (`accept`), Deny (`decline`), Cancel turn (`cancel`) only. `kind:"humanCommand"` never reaches Switchbay (intended).
- **Never respond** to `item/permissions/requestApproval`, `item/tool/requestUserInput`, `mcpServer/elicitation/request` (shown alert-only), nor to `item/tool/call`, `account/chatgptAuthTokens/refresh`, `attestation/generate`, `applyPatchApproval`, `execCommandApproval` (ignored silently; the TUI answers them).
- Never send `acceptWithExecpolicyAmendment` or `applyNetworkPolicyAmendment` (they persist rules).
- Runtime checks SC-X05 … SC-X09 ([16 §4](16-runtime-self-checks.md#4-codex)).

**E. Other calls.** Quota: `account/rateLimits/read` once after attach, then `account/rateLimits/updated` (`RateLimitSnapshot{limitId, limitName, primary{usedPercent, windowDurationMins, resetsAt}, secondary, credits, planType, rateLimitReachedType}`), `thread/tokenUsage/updated` (`tokenUsage.total{inputTokens, cachedInputTokens, outputTokens, reasoningOutputTokens, totalTokens}`, `modelContextWindow`). Switchbay never calls `turn/start`, `turn/steer` or `turn/interrupt` except `turn/start` for the user-confirmed "Ask agent to write handoff" text and `turn/interrupt` for the user's explicit Interrupt/Stop (both the user's own actions).

**F. Lifecycle.** When the TUI exits in remote mode the thread keeps running in the server ("Disconnected from this task. Any running work continues."). The run ends (`Exited`, source `process`) as usual; then:
- if the last `thread/status/changed` was `active`: keep the server (and its job) alive and mark the session **Detached – running** (`exit.detail`), with buttons **Reattach** (new run, TUI `resume <threadId>` against the same socket) and **Stop** (`turn/interrupt {threadId, turnId}`, then terminate the server job). App-server events while detached are recorded as timeline events only;
- if idle or notLoaded: `thread/unsubscribe`, then terminate the server job after 5 s.

**G. Types.** Generated from the **installed** binary in CI: `codex app-server generate-json-schema --out <dir>` (stable surface) for pinned 0.174.0 → crate `sb-codex-proto` via `typify` at build time; nightly drift check against the latest release ([13 §5](13-repo-build-release.md#5-ci-github-actions)).

### 3.6 Approval channel

`app_server` mode: §3.5 D, cards per [07 §4](07-approval-inbox.md#4-codex-flow). `tui` mode: alert-only.

### 3.7 Quota and cost source

`app_server` only (§3.5 E). Codex reports tokens and window percentages, not dollars; the strip never computes a price. `tui` mode: `unknown (Codex app-server not attached)`.

### 3.8 Inventory commands

| Command | Notes |
|---|---|
| `codex mcp list --json` | `--json` "Output the configured servers as JSON" |
| `codex plugin list --json` | may contact remote marketplaces: on demand only |
| App-server `skills/list`, `plugin/list`, `hooks/list`, `mcpServerStatus/list`, `config/read` | `app_server` mode only |
| File scan | `<CODEX_HOME>/{AGENTS.md, config.toml (mcp_servers, hooks, profiles keys only), hooks.json, rules/*, skills/*/SKILL.md}`, `%USERPROFILE%\.agents\skills\*\SKILL.md`, `%ProgramData%\OpenAI\Codex\hooks.json`, repo `{AGENTS.md, .codex/config.toml, .codex/hooks.json, .agents/skills/*/SKILL.md}`. Never open `*.sqlite`, `auth.json`, `history.jsonl`, `session_index.jsonl`. Under `sessions/` only **file names** are listed, and only the first line (`session_meta`: keep `payload.id`, `payload.cwd`, `payload.timestamp`; drop everything else) of a plain `.jsonl` may be read, solely for session-id resolution ([04 §13](04-session-host.md#13-resuming-via-the-agents-native-resume)). |

### 3.9 Handoff support

- Initial-prompt argument: positional `[PROMPT]`.
- Last message: `app_server` `item/completed` agentMessage text; `tui` mode: none (`handoffLastMessage = "none"`).
- Ask-agent-to-write: `turn/start` with the user-approved text if attached, else PTY bracketed paste.

### 3.10 Version compatibility matrix (Codex)

| Capability | Mechanism | Status at 0.174.0 |
|---|---|---|
| `-c key=value` overrides | CLI | help |
| TUI notifications via OSC 9 | `tui.notification_*` | source; condition `always` required on Windows; SC-X11 |
| OSC 7501 emission | TUI | source; both hosts; SC-X11 |
| `--remote unix://` / `--listen unix://` / `proxy --sock` on Windows | AF_UNIX via `uds_windows` | source; SC-X02 |
| ws loopback with capability token | `--ws-auth`, `--remote-auth-token-env` | source; SC-X03 |
| Second-client approvals + TUI dismissal | app-server routing, `serverRequest/resolved` | source + upstream test; SC-X06/SC-X07/SC-X08 |
| `--worktree` (tui mode only) | CLI | source: `<CODEX_HOME>\worktrees\<4hex>\<repo>`, detached; SC-X13 |
| `resume <id>`, exit banner | CLI | source + snapshot tests; SC-X10 |
| `codex mcp list --json`, `codex plugin list --json` | CLI | help |
| `CODEX_HOME` | env | source |

### 3.11 Codex hooks and `notify`: not used

- **Native hooks** (`hooks.json`, events incl. `PermissionRequest` with allow/deny) are not used in the MVP ([15 ADR-010](15-risks-open-questions.md#4-architecture-decision-records)): a `PermissionRequest` hook runs **before** the TUI's own dialog and blocks it until it returns, whereas the app-server channel is non-blocking, two-sided and dismisses the TUI dialog; and non-managed hooks (including `-c` session-flag hooks) need a trusted hash stored in the user config layer, which would mean writing `~/.codex` or using the forbidden `--dangerously-bypass-hook-trust`. Inventory may list hooks via file scan or `hooks/list`.
- **`notify`** (legacy, `AfterAgent` only, carries model and user text, marked for removal in source) is not used.

## 4. Gemini CLI adapter

Display name: **"Gemini CLI (API key / Code Assist Standard & Enterprise)"**. Since **2026-06-18** Google no longer serves Gemini CLI to personal Google accounts (free, Google AI Pro, Ultra); it remains available with paid Gemini API keys and Gemini Code Assist Standard/Enterprise licences, which have their own deprecation schedule ([Google Developers Blog, "An important update: transitioning Gemini CLI to Antigravity CLI"](https://developers.googleblog.com/en/an-important-update-transitioning-gemini-cli-to-antigravity-cli/); [developers.google.com deprecations](https://developers.google.com/gemini-code-assist/docs/deprecations/code-assist-individuals)). The adapter is **maintenance-only** and **not the default Google agent**: Antigravity CLI (§4A) is listed first in the New-session dialog and handoff targets ([15 ADR-023](15-risks-open-questions.md#4-architecture-decision-records)).

### 4.1 Detection and version check

- Executable: `gemini.cmd` npm shim (`%APPDATA%\npm\gemini.cmd`, node template → node-direct). Version: `gemini --version` → `0.55.1`.
- Minimum supported: **0.55.0** (hooks with `Notification`, `--session-id`, `--worktree`, window-title status). Lower: Degraded (title/OSC/heuristic only).
- **Consumer-account banner** (SC-G07): read `security.auth.selectedType` from `<GEMINI_CLI_HOME or %USERPROFILE%>\.gemini\settings.json` (a settings file, not a credential file). If it is `oauth-personal` (or absent while `oauth_creds.json` **exists**, existence check only), show a dismissible banner on launch: "Google stopped serving Gemini CLI for personal Google accounts on 18 June 2026. Use Antigravity CLI, or sign Gemini CLI in with a Gemini API key (pick Use Gemini API Key in the pane) or a Code Assist Standard/Enterprise licence. Free API keys have a daily limit that resets at midnight Pacific time." The launch stays allowed. A turn that fails with an auth/eligibility error under a personal account maps to `Error{billing}` with the same hint and offers a handoff to agy.

### 4.2 Injection mechanism (no `--settings` flag)

Gemini reads, lowest to highest precedence: schema defaults → **system defaults** → user `<home>\.gemini\settings.json` → workspace `.gemini\settings.json` (only if trusted) → system settings (overrides). Env **`GEMINI_CLI_SYSTEM_DEFAULTS_PATH`** relocates the system-defaults file, and every `hooks.<Event>` uses `MergeStrategy.CONCAT` (system-defaults entries first, then user, workspace, system), so hooks from a per-session defaults file are **added** to the user's hooks while the user's own scalar settings still win.

Launch env (every Gemini pane):

| Env var | Rule |
|---|---|
| `GEMINI_CLI_SYSTEM_DEFAULTS_PATH` | `<ses>\gemini-system-defaults.json` |
| `GEMINI_CLI_SYSTEM_SETTINGS_PATH` | never set by Switchbay; **removed** if inherited (its directory is then used for the admin-defaults lookup below) |
| `GEMINI_CLI_WORKTREE_HANDLED` | **removed** (if inherited, Gemini silently ignores `-w`) |
| `GEMINI_CLI_TRUST_WORKSPACE` | not set; an inherited value is left as is |

**Admin defaults merge.** Read (read-only) `C:\ProgramData\gemini-cli\system-defaults.json` (or `<dir of the inherited GEMINI_CLI_SYSTEM_SETTINGS_PATH>\system-defaults.json`), parse with JSON-with-comments rules, and deep-merge it with ours: objects recursively; arrays under `hooks.*` concatenate with admin entries first; for scalars **the admin value wins** and ours fill gaps. Do not expand `$VAR` (Gemini does that itself).

**Gating that Switchbay cannot change:** Gemini registers *any* settings hooks (system-defaults and user alike) only when the folder is **trusted** (`security.folderTrust.enabled` defaults to true) and `hooksConfig.enabled` is true. Pre-launch the adapter computes trust with Gemini's own inputs (env `GEMINI_CLI_TRUST_WORKSPACE`, effective `security.folderTrust.enabled`, the trust file with longest-prefix `TRUST_FOLDER`/`TRUST_PARENT`/`DO_NOT_TRUST`). If untrusted, the launch dialog shows "Gemini will ask to trust this folder; Switchbay status hooks start after you trust it." Switchbay never passes `--skip-trust` itself (the user may add it in extraArgs). When the user grants trust in the pane, Gemini relaunches in the same PTY: the daemon expects `SessionEnd{reason:"exit"}` followed by a second `SessionStart{source:"startup"}` with the **same** `session_id` and no PTY exit; `SessionEnd` is a timeline event only.

**`$` hazard:** Gemini's settings loader expands `$VAR`, `${VAR}` and `${VAR:-default}` in every string, hook commands included, regardless of quoting. Injected paths therefore must not contain `$` (SC-G01: 8.3 short path, else hooks omitted). Hook commands never reference `$GEMINI_SESSION_ID` or any `$` token; `session_id` comes from stdin.

### 4.3 Launch argv templates

| Case | argv (after the gemini launcher) |
|---|---|
| New | `--session-id <uuid> [-m <model>] [-i <initialPrompt>]` |
| New in worktree, **Mode A** (default) | `--session-id <uuid> --worktree <name> […]`, cwd = the repo dir. Gemini runs `git worktree add <projectRoot>\.gemini\worktrees\<name> -b worktree-<name>` where `projectRoot = dirname(git rev-parse --git-common-dir)` (the main worktree), then chdirs. The defaults file sets `experimental.worktrees: true` |
| New in worktree, **Mode B** | when the pre-check finds an effective `experimental.worktrees: false` (system settings, trusted workspace, or user) or SC-G05 caught the gate error: Switchbay runs `git -C <projectRoot> worktree add "<projectRoot>\.gemini\worktrees\<name>" -b "worktree-<name>"` (`projectRoot = dirname(git rev-parse --path-format=absolute --git-common-dir)`), then launches as Existing worktree. Same path, branch and badge as Mode A |
| Existing worktree | as New, cwd = worktree |
| Resume | `--resume <uuid> […]` (same profile only) |
| Handoff target | New/Existing template with `-i <handoff prompt>` |
| Profile | see below |

Worktree name: `^[a-z0-9][a-z0-9._-]{0,62}$`, pre-checked with `git check-ref-format --branch worktree-<name>` and that the target path does not exist. UI notes: "Gemini worktrees are created under the main repository root, branched from the main worktree's HEAD"; offer (user click only) "Add `.gemini/worktrees/` to `.git/info/exclude`".

**Profile panes** (profile ≠ Default) set:

| Env var | Value |
|---|---|
| `GEMINI_CLI_HOME` | `<profileRoot>` — the **parent** of `.gemini` (Gemini creates `<profileRoot>\.gemini\`; Switchbay never writes inside it) |
| `GEMINI_FORCE_FILE_STORAGE` | `true` (API key, MCP OAuth and extension secrets go to the per-profile `gemini-credentials.json` instead of the shared Windows Credential Manager) |
| `GEMINI_FORCE_ENCRYPTED_FILE_STORAGE` | **removed** (keeps Google OAuth in the per-profile `oauth_creds.json`) |
| `GEMINI_API_KEY`, `GOOGLE_API_KEY`, `GOOGLE_APPLICATION_CREDENTIALS`, `GOOGLE_CLOUD_PROJECT`, `GOOGLE_CLOUD_PROJECT_ID`, `GOOGLE_CLOUD_LOCATION`, `GOOGLE_GENAI_USE_VERTEXAI`, `GOOGLE_GENAI_USE_GCA` | **removed** unless the name is in the profile's `keep_env` list (value inherited, never stored) |
| `GEMINI_CLI_TRUSTED_FOLDERS_PATH` | `%USERPROFILE%\.gemini\trustedFolders.json` (Default profile's trust file) when the profile option "Share folder trust with Default" is on (default **on**; folder trust is a machine decision, so all profiles share it; Gemini writes it only when the user picks a trust option) |

Default profile: none of these are set or removed. Not isolated by `GEMINI_CLI_HOME` (shown in the profile editor): workspace `.env` files and gcloud ADC are shared; `C:\ProgramData\gemini-cli\` is shared on purpose; resume works only in the profile that created the session.

Allowed user `extraArgs`: `-m`, `--include-directories`, `-e/--extensions`, `--policy`, `--approval-mode default|plan`, `-s/--sandbox`, `--screen-reader`, `-d/--debug`, `--skip-trust`.

### 4.4 Hooks and status mapping

Gemini runs every hook through PowerShell (`ComSpec` if it is PowerShell, else `pwsh.exe` on PATH with `-NoProfile -Command`, else `powershell.exe -NoProfile -NonInteractive -Command`) and appends `; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }`. Measured cost: ~0.3 s per hook (pwsh 7 median 367 ms end-to-end, powershell 5.1 274 ms; first cold pwsh start 2.8 s). Hooks are awaited synchronously (BeforeAgent delays a turn start, Notification delays the prompt, AfterAgent delays idle by ~0.3 s), which is acceptable for the six low-frequency events. `BeforeTool`, `AfterTool`, `BeforeModel`, `AfterModel`, `BeforeToolSelection` are never registered by default; `gemini.tool_hooks = true` (opt-in, UI warning "adds ~0.3 s per tool call") adds BeforeTool/AfterTool for observation only.

Precedence for Gemini: hooks (authoritative for `session_id`, prompt and response text) > **title** (authoritative for state transitions, including idle after a cancel) > OSC 9 > heuristic. The title arrives ~300 ms after the Notification hook.

| Source | Fields | Claim / effect |
|---|---|---|
| Hook `SessionStart` | `source` startup/resume/clear, `session_id` (must equal the `--session-id`/`--resume` UUID; other ids — e.g. a nested `gemini` that inherited the defaults path — are dropped and logged), `cwd` | `Idle`; bind session id; `Cwd`; SC-G02 `hooks=active`; SC-G05 cwd check |
| Hook `BeforeAgent` | `prompt` | `Working` |
| Hook `AfterAgent` | `prompt_response`, `stop_hook_active` | `Done`; Effect `LastMessage(prompt_response)`. Does **not** fire on cancel or error: never wait for it to leave `Working` |
| Hook `Notification` | `notification_type = "ToolPermission"`, `message` (`Tool <title> requires editing\|execution\|MCP\|information`, or `Tool requires confirmation`), `details{type,title,…}` | `NeedsYou{permission}` → alert-only card (also for subagent confirmations). Observe-only: no hook can allow |
| Hook `BeforeTool` / `AfterTool` (opt-in) | `tool_name` | `Working`; `AfterTool` clears an unlocked `NeedsYou{permission}` |
| Hook `PreCompress`, `SessionEnd` | `trigger` / `reason` | timeline |
| **Title** (OSC 0/2, §4.4.1) | prefix | source `title` |
| OSC 9 (§4.4.2) | title, subtitle, body | source `osc9` |
| OSC 7501 | — | Gemini does not emit it (absent from the 0.55.1 bundle); if seen, mapped generically |
| Heuristic | screen | labelled fallback |

#### 4.4.1 Window-title rules (normative)

`ui.dynamicWindowTitle` defaults to true; Gemini writes `ESC]0;<title>BEL` on every state change, right-padded with spaces to 80 characters. Apply to every OSC 0/2 title from a Gemini pane:

1. `t = title.trimEnd()`.
2. `t == ""` → timeline "title cleared" (process exiting); no state change.
3. `t.startsWith("\u270B  Action Required")` (✋ + two spaces) → `NeedsYou{permission}`; merge with a Notification hook from the last 2 s.
4. `t.startsWith("\u25C7  Ready")` (◇) → if the session was `Working` or `NeedsYou`: `Done` (if no `AfterAgent` within 1500 ms, emit `Done` without `LastMessage`); otherwise (startup) `Idle`.
5. `t.startsWith("\u2726  ")` (✦) → `Working`; sub-status = `t.slice(3)` with one trailing ` (<ctx>)` group removed (holds the thought subject with `showStatusInTitle`).
6. `t.startsWith("\u23F2  Working")` (⏲) → `Working`, sub-status "shell running silently".
7. `t.startsWith("Gemini CLI (")` → `titleSignal = unavailable` (dynamic titles disabled); ignore later titles.
8. Match by prefix only; never parse `<ctx>` (folder names may contain parentheses). Never set `CLI_TITLE`. The ✋ title does not appear for auth consent, FS permission, extension update, loop detection or the trust dialog (OSC 9 and heuristic cover those).

#### 4.4.2 OSC 9 rules (normative)

`general.enableNotifications: true` + `notificationMethod: "osc9"` (set as defaults). Gemini writes `ESC]9;<title> | <subtitle> | <body>BEL` (parts sanitised and truncated to 48/64/180 chars with `...`), never while the pane is focused (Gemini enables focus reporting) and not twice for the same key within 20 s, so OSC 9 is never required for correctness.

1. Accept only payloads that start with `Gemini CLI ` and do not match `^4;` (progress). Split on the first two `" | "` → title, subtitle, body (the body may contain `" | "`).
2. Title `Gemini CLI needs your attention`: subtitle `Approval required` → `NeedsYou{permission}` (card text = body without a leading `Approve tool action: `); `Answer requested by agent` → `NeedsYou{question}`; any other subtitle (`Confirmation required`, `Authentication confirmation required`, `Filesystem permission required`, `Extension update confirmation required`, `Loop detection confirmation required`) → `NeedsYou{question}` labelled with the subtitle.
3. Title `Gemini CLI session complete` → `Done`.
4. Anything else starting with `Gemini CLI` → `NeedsYou{question}` at osc priority.
5. OSC 777 (only if the user forced `osc777`): payload `notify;<title>;<rest>`; split `rest` on the first `" | "` → subtitle, body; same rules (`;` arrives as `:`).

#### 4.4.3 On-screen dialogs (normative)

Gemini's folder-trust question, its auth choice and its daily usage-limit dialog send no hook and no OSC 9, and the title keeps saying `◇  Ready` (or `✦ …`). Whenever new output arrives, Switchbay matches the visible rows (box borders stripped, text at the start of a row, so a quoted phrase in an answer does not count):

| Row starts with | Claim (title channel, detail prefixed `On screen:`) |
|---|---|
| `Do you trust the files in this folder?` / `Do you trust this folder?` | `NeedsYou{permission}` |
| `How would you like to authenticate` | `NeedsYou{auth}`: "choose Use Gemini API Key" |
| `Usage limit reached for <model>` (+ optional `Access resets at <h:mm AM/PM> <zone>`) | `Error{rate_limit}` and the §4.7 quota row |

While a dialog is visible, title claims are ignored and a pending Ready → Done is dropped. When it closes, the claim the current title stands for is restated. Reset time: the shown clock is Gemini's local time, so it is the next occurrence of that clock; if no clock is shown, the next midnight US Pacific time (when Gemini API per-day quotas reset).

### 4.5 Injected files

`<ses>\gemini-system-defaults.json` (normative template; `<RELAY>` and `<CFG>` absolute; JSON escaping doubles each backslash; inside the PowerShell single-quoted literal each `'` is doubled):

```json
{
  "general": { "enableNotifications": true, "notificationMethod": "osc9" },
  "ui": { "dynamicWindowTitle": true, "showStatusInTitle": true },
  "experimental": { "worktrees": true },
  "hooks": {
    "SessionStart": [ { "hooks": [ { "type": "command", "name": "switchbay-session-start", "command": "& '<RELAY>' gemini SessionStart --cfg '<CFG>'", "timeout": 10000 } ] } ],
    "BeforeAgent":  [ { "hooks": [ { "type": "command", "name": "switchbay-before-agent",  "command": "& '<RELAY>' gemini BeforeAgent --cfg '<CFG>'",  "timeout": 10000 } ] } ],
    "AfterAgent":   [ { "hooks": [ { "type": "command", "name": "switchbay-after-agent",   "command": "& '<RELAY>' gemini AfterAgent --cfg '<CFG>'",   "timeout": 10000 } ] } ],
    "Notification": [ { "hooks": [ { "type": "command", "name": "switchbay-notification",  "command": "& '<RELAY>' gemini Notification --cfg '<CFG>'", "timeout": 10000 } ] } ],
    "PreCompress":  [ { "hooks": [ { "type": "command", "name": "switchbay-pre-compress",  "command": "& '<RELAY>' gemini PreCompress --cfg '<CFG>'",  "timeout": 10000 } ] } ],
    "SessionEnd":   [ { "hooks": [ { "type": "command", "name": "switchbay-session-end",   "command": "& '<RELAY>' gemini SessionEnd --cfg '<CFG>'",   "timeout": 10000 } ] } ]
  }
}
```

Example command value as written: `"& 'C:\\Users\\maya\\AppData\\Local\\Switchbay\\bin\\0.1.0\\switchbay-hook.exe' gemini SessionStart --cfg 'C:\\Users\\maya\\AppData\\Local\\Switchbay\\run\\sessions\\ses_01JF3ZA0M1N2P3Q4R5S6T7V8W9\\hook.json'"`.

Notes: no `matcher` on `Notification` (Notification events carry no matcher context; the relay forwards everything and the adapter filters on `notification_type`). Timeouts are 10000 ms because a cold pwsh start measured 2.8 s; the relay bounds its own work to 1000 ms. All `general.*`, `ui.*`, `experimental.*` values are defaults: a user's explicit value wins (SC-G03/SC-G04/SC-G05 detect the consequences). Path rules (SC-G01): no `$`, backtick, `"` or control character; spaces, `'` (doubled), `[ ]` and non-ASCII are safe in both pwsh 7 and powershell 5.1 (measured). A relay version directory is never deleted while a live defaults file references it (a missing relay would surface as a visible `systemMessage`).

### 4.6 Approval channel

Alert-only in native panes (FR-406): no Gemini hook can allow a tool (`Notification` is observe-only and awaited before the prompt; `BeforeTool` can only deny or force a prompt; policy checkers can only deny/ask). A "Deny from inbox" via a blocking `BeforeTool` hook is rejected (it would run on every tool call, cost a PowerShell start each, and duplicate the prompt). The card offers **Jump to pane**. Structured approvals via ACP are deferred to v0.6+ ([15 ADR-011](15-risks-open-questions.md#4-architecture-decision-records)).

### 4.7 Quota and cost source

Gemini CLI reports no usage below the limit, so the row is `unknown ("Gemini CLI shows usage only when its daily limit is reached")`. When the daily usage-limit dialog appears (§4.4.3), Switchbay records `QuotaSource::gemini_screen`: one `daily` window, `usedPercent` 100, `windowMinutes` 1440, `resetsAt` from the dialog. This is status `limit`, so the **Hand off…** offer appears (J3). Once `resetsAt` passes, the row goes back to `unknown`. Switchbay never calls the Gemini API and never sees the key.

### 4.8 Inventory commands

| Command | Notes |
|---|---|
| `gemini extensions list` | text |
| `gemini mcp list` | **spawns each stdio server and connects to each remote server**, sequentially, 5 s timeout each, only in a trusted cwd. Only on the explicit **Check MCP servers** click with the notice "Gemini will start each stdio MCP server and connect to each remote server." Time limit `10 s + 6 s × N` (N = configured servers), max 120 s. Capture stdout **and** stderr and parse each line with `^(\S+)\s+(.+?)(?: \(from (.+?)\))?: (.*) - (Connected\|Connecting\|Blocked\|Disabled\|Disconnected)$`; output containing `disabled because this folder is untrusted` → "not checked (folder untrusted)". Default inventory = file scan, status "not checked" |
| `gemini skills list --all` | text |
| File scan | `<GEMINI_CLI_HOME or %USERPROFILE%>\.gemini\{settings.json (hooks, hooksConfig, mcpServers, context, security.auth.selectedType keys only), GEMINI.md, skills\*\SKILL.md, extensions\*\gemini-extension.json}`, `%USERPROFILE%\.agents\skills`, `C:\ProgramData\gemini-cli\{settings.json, system-defaults.json}`, repo `{GEMINI.md, AGENTS.md if listed in context.fileName, .gemini/settings.json, .gemini/skills, .agents/skills}` |

All Gemini inventory commands run with `GEMINI_CLI_SYSTEM_DEFAULTS_PATH` **unset**, the profile env applied, and cwd = the repo.

### 4.9 Handoff support

- Initial-prompt argument: `-i <prompt>`.
- Last message: `AfterAgent.prompt_response`.
- Ask-agent-to-write: PTY bracketed paste.

### 4.10 Version compatibility matrix (Gemini)

| Capability | Mechanism | Status at 0.55.1 |
|---|---|---|
| Session id up front | `--session-id` | help |
| Resume by UUID | `--resume <uuid>` | source; per `GEMINI_CLI_HOME` |
| Worktree | `--worktree` + `experimental.worktrees` | source + bundle; Mode B fallback (SC-G05) |
| Hooks via system defaults | `GEMINI_CLI_SYSTEM_DEFAULTS_PATH` + CONCAT | source + bundle; trusted folders and `hooksConfig.enabled` only (SC-G02). On 0.73+ Gemini accepts the file only from an administrator-owned folder: the optional install in 11 §4.6 provides it, and the daemon then points the variable there |
| Window-title status | `ui.dynamicWindowTitle` | source + bundle (SC-G03) |
| OSC 9 notifications | `general.enableNotifications` | source + bundle; unfocused only (SC-G04) |
| Per-pane config dir | `GEMINI_CLI_HOME` (parent of `.gemini`) + profile env table | source; login file-isolated, keychain isolated via `GEMINI_FORCE_FILE_STORAGE` (SC-G06) |
| Notification hook | `ToolPermission` | source; observe-only |
| ACP | `--acp` | help; deferred |

## 4A. Antigravity CLI adapter (`agy`)

Crate module `sb-adapters/src/agy/`. `AgentId::Agy`, display name "Antigravity CLI". The **default Google agent** in presets and handoff targets ([15 ADR-023](15-risks-open-questions.md#4-architecture-decision-records)). Verified against `agy.exe --help` / `agy.exe help <sub>` of **agy 1.5.9** (2026-12-09), antigravity.google/docs and antigravity.google/terms §6 ("running the unmodified Antigravity harness through its supported interfaces" incl. "a third-party user interface" is allowed). agy is closed source; behaviour the docs leave open is covered by runtime self-checks SC-A01…SC-A09 ([16 §6](16-runtime-self-checks.md#6-antigravity-cli-agy)). Evidence: [antigravity.md](../research_notes/Unknowns%20resolution/antigravity.md).

### 4A.1 Detection and version check

- Executable: `agy.exe`, a native Go binary, `kind=exe`, launched directly (no `cmd.exe`). The handoff-prompt character rules of [08 §6](08-handoff.md#6-launching-the-target) still apply because the prompt is shared with other agents.
- Search order ([04 §2](04-session-host.md#2-agent-executable-detection)): PATH, then `%LOCALAPPDATA%\agy\bin\agy.exe` (official installer), then `%USERPROFILE%\.gemini\bin\agy.exe` (downloaded and auto-updated by the Antigravity IDE extension; labelled "managed by Antigravity IDE"). The source is shown in About → Agent capabilities.
- Version: `agy --version` → `1.5.9`; regex `^(\d+\.\d+\.\d+)`. Re-probed at every launch (agy self-updates; cached by exe mtime + size). Switchbay never sets `AGY_CLI_DISABLE_AUTO_UPDATE` (the user may, via `agents.agy.env`).
- Minimum supported: **1.5.9** (`--settings`, `--conversation`, `-i`, OSC 7501). Older: Degraded (OSC/heuristic only, no `--settings`). `agy usage` needs ≥ 1.5.22.
- Help-flag check SC-A01 once per version.
- agy processes started with `--hub` (the IDE's background server) are never sessions.

### 4A.2 Integration modes

| Mode (`agy.integration`) | How | Status | Approvals | Default |
|---|---|---|---|---|
| `tui` | Native TUI + per-launch `--settings <ses>\agy-settings.json` | `status_cmd` (title relay) > `osc7501` > `osc9`/`bell` > heuristic | alert-only | **yes** |
| `tui+hooks` | as `tui` + `--add-dir <ses>\agyws` carrying `.agents\hooks.json` | + `hook` | alert-only | opt-in; SC-A09 falls back to `tui` |
| `acp` | `agy acp` with Switchbay-rendered chat | ACP | answerable (`session/request_permission`) | deferred to v0.6+ with Gemini ACP ([15 ADR-024](15-risks-open-questions.md#4-architecture-decision-records)) |

### 4A.3 Injection mechanism

agy has no per-launch hooks location (hooks load only from `~/.gemini/config/hooks.json`, `<workspace>/.agents/hooks.json` or installed plugins; the CLI ignores a `hooks` key in settings). The MVP injects **settings only**, through the documented per-session flag `--settings <ses>\agy-settings.json` ("Settings for this session only, never saved"). The overlay sets only a `title` command (the Switchbay title relay), so the design does not depend on how agy merges other keys; SC-A02 proves the relay runs and SC-A04 proves nothing was saved. It never sets `agentMode`, `toolPermission`, `permissions`, `trustedWorkspaces`, `allowNonWorkspaceAccess`, `modelProvider`, `useG1Credits` or `notifications`.

### 4A.4 Launch argv templates

Direct `CreateProcessW` of `agy.exe`. `<S>` = `<ses>\agy-settings.json`.

| Case | argv (after `agy.exe`) |
|---|---|
| New | `--settings <S> [--model <m>] [--effort <e>] [-i <initialPrompt>]` |
| New in worktree | **not offered**: agy has no worktree flag (worktrees are an App project setting). The New-session dialog greys out "New worktree" for agy with the tooltip "Antigravity CLI has no worktree flag; pick an existing worktree" |
| Existing worktree | as New, cwd = worktree |
| Resume (id known) | `--conversation <id> --settings <S> [-i <prompt>]` (SC-A06 falls back to pasting the prompt after the first `idle`) |
| Resume (id unknown) | `--continue --settings <S>` with the card warning "may resume a different conversation in this folder" |
| Handoff target | `agy.exe --settings <S> -i "<fixed handoff prompt>"`, cwd = worktree |
| Profile | **only `prf_default`** (§4A.9) |

`--settings` is not remembered across resume and MUST be re-passed every time. Adapter env: none by default; `AGY_CLI_OSC7501=on` when SC-A03 set `agy.osc7501 = "force"`.

Allowed user `extraArgs`: `--model`, `--effort`, `--agent`, `--add-dir`, `--mode plan|accept-edits`, `--sandbox`, `--project`, `--new-project`, `--log-file`. Everything else is rejected (forbidden additions in §1). Without `--mode`, agy may start in its own `auto` mode where available; that is the user's default, and Switchbay never selects it.

### 4A.5 Status sources and mapping

Priority: `hook` (80, `tui+hooks` only) > **`status_cmd` (60)** > `osc7501` (50) > `osc9` (30) > `bell` (20) > `heuristic` (10) ([06 §3](06-state-machine.md#3-source-priority)).

**Title relay (`status_cmd`).** agy runs the configured `title` command "whenever agent state changes" and pipes the session-state JSON (statusline schema) to its stdin. The relay POSTs it to `<BASE>/agy/title` (`email` stripped first).

| Payload | Claim / effect |
|---|---|
| `tool_confirmation_pending: true` | `NeedsYou{permission}`, alert-only card; detail = tool from an OSC 7501 `msg` seen within 2 s, else "Antigravity is waiting for approval". Subagent requests bubble up to the main UI and count too |
| `agent_state = authenticating` | `NeedsYou{auth}` |
| `agent_state = working` / `tool_use` | `Working` (detail `tool_use`) |
| `agent_state = reviewing` | hint `NeedsYou{question}`, detail "review pending", expiring like `osc9` (SC-A07) |
| `agent_state = idle` after `working`/`tool_use` | `Done`, or `Working` with detail "background: N" when any `subagents[].status = running` or `task_count > 0` |
| `agent_state = idle` otherwise | `Idle` |
| `agent_state = initializing` | no claim (stays `Starting`) |
| `agent_state = error` | `Error{unknown}` |
| `conversation_id` non-empty and changed | Effect `AgentSessionId(conversation_id)` (latest wins, e.g. after `/resume` or `/fork`) |
| `workspace.current_dir` | Effect `Cwd` |
| `quota`, `context_window`, `cost` | Effect `Quota` (§4A.8) |
| `email` | stripped by the relay before POST; never stored ([12 §5](12-security-privacy.md#5-handling-the-users-data)) |

**OSC 7501.** agy sends the feature query `ESC]7501;?` and reports working / waiting for input / done / failed (details unless `AGY_CLI_OSC7501_MESSAGES=brief`). Mapped generically (root records only, as §2.4); the `app=` value is not relied on. On the inbox host the reply never reaches agy, so SC-A03 forces `AGY_CLI_OSC7501=on` (documented for "a terminal that supports it but doesn't answer the check").

**Bell / OSC 9.** Switchbay does not turn on agy's `notifications` setting (default off). If the user has, BEL/OSC 9 are hints at their normal priority; a native desktop toast from agy, if any, is the user's own setting.

**Heuristic**: generic §5. **Process exit**: `Exited`.

### 4A.6 Injected files

`<ses>\agy-settings.json` (normative; `<RELAY>` = `<data>\bin\<version>\switchbay-hook.exe`, `<CFG>` = `<ses>\hook.json`):

```json
{
  "title": {
    "type": "command",
    "command": "C:\\Users\\maya\\AppData\\Local\\Switchbay\\bin\\0.1.0\\switchbay-hook.exe agy title --cfg C:\\Users\\maya\\AppData\\Local\\Switchbay\\run\\sessions\\ses_01JF3ZA0M1N2P3Q4R5S6T7V8W9\\hook.json",
    "enabled": true
  }
}
```

Quoting rule: agy runs the command with `cmd /c` on Windows, and how it builds that command line is not documented, so the command is written **without quotes**. Both paths MUST contain no space and none of `& | < > ^ % "`; otherwise the 8.3 short forms are used; if short names are disabled, the title relay is disabled for agy (SC-A08) and status falls back to OSC 7501.

`<ses>\hook.json` additions for agy: `titleChain` = the user's own `title.command`, read read-only from `%USERPROFILE%\.gemini\antigravity-cli\settings.json` (`title` object with `enabled != false`), or null; `stripKeys: ["email"]`. Relay behaviour: [§2.6](#26-hook-relay-contract-switchbay-hookexe) (POST connect 200 ms / total 1 s; agy stops statusline scripts after 5 s; chained command via `cmd /c` with the original stdin; exit 0 always).

Env guard: the daemon accepts the POST only on the run's nonce path. A nested `agy` started by the agent inherits `SWITCHBAY_*` but not `--settings`, so it never invokes the relay.

**Opt-in `tui+hooks` mode.** The adapter writes `<ses>\agyws\.agents\hooks.json` and adds `--add-dir <ses>\agyws` (side effect: the agent can see that folder; shown in the launch dialog). `<CMD E>` = `<RELAY> agy <E> --cfg <CFG>` (same unquoted rule):

```json
{
  "switchbay-bridge": {
    "enabled": true,
    "SessionStart":   [ { "type": "command", "command": "<CMD SessionStart>",   "timeout": 5 } ],
    "PreInvocation":  [ { "type": "command", "command": "<CMD PreInvocation>",  "timeout": 5 } ],
    "PostToolUse":    [ { "matcher": "*", "hooks": [ { "type": "command", "command": "<CMD PostToolUse>", "timeout": 5 } ] } ],
    "Stop":           [ { "type": "command", "command": "<CMD Stop>",           "timeout": 5 } ]
  }
}
```

The relay prints `{}` for every agy event. `PreToolUse` is **never** registered (any output other than `allow` would change agy's permission policy, and holding it would put Switchbay in every tool call). Mapping: `SessionStart` → bind `conversationId`; `PreInvocation` → `Working`; `PostToolUse` → `Working` and clears an alert-only permission card as `answered_in_pane`; `Stop` with `fullyIdle: true` → `Done`, with `fullyIdle: false` → `Working` ("background"), with non-empty `error` → `Error{api}`. SC-A09: no `SessionStart` hook within 15 s of the first title POST → the session continues as `tui` and later launches use `tui` (cached per version).

### 4A.7 Approval channel

**Alert-only** ([15 ADR-024](15-risks-open-questions.md#4-architecture-decision-records)). agy's hook decision (`PreToolUse.decision`) is a policy decision taken before agy decides whether to prompt; no event fires when the native prompt is shown and no output answers it. The card offers **Jump to pane**; in the pane the user approves natively (subagents: Ctrl+K approves, Alt+J jumps). Answerable approvals are planned only through `agy acp` (`session/request_permission`, which the terms name as an allowed integration) in v0.6+.

### 4A.8 Quota and cost source

From the title relay `quota` map, one `QuotaSample` per bucket id: `used = 1 − remaining_fraction` (or the raw `remaining_amount` when only that is given), `resets_at = reset_time`, `disabled` → hidden. `context_window.used_percentage` → session context %. `cost.total_usd` is shown only labelled "list-price estimate" (not a billed amount). Label: `Antigravity title relay · <age>`.

On-demand refresh (button only, ≥ 1.5.22): `agy usage --json`, cwd = repo, `CREATE_NO_WINDOW`, 20 s timeout; parsed tolerantly (schema undocumented) and the raw output kept. Not available for Gemini-API-key sign-in → `unknown (Antigravity reports no quota for Gemini API key sign-in)`.

### 4A.9 Profiles

**Per-pane profiles for agy only through ADC.** No documented env var or flag relocates the interactive CLI's config, and the default sign-in lives in Windows Credential Manager (measured on 1.5.30: a throwaway `USERPROFILE`/`HOME` still reports the same account). A `USERPROFILE`/`HOME` override is rejected (it would redirect git, ssh and npm for every tool, and does not isolate the account anyway). A profile with an ADC credentials file (11 §4.5) launches agy with `AGY_ADC_AUTH=true` and `GOOGLE_APPLICATION_CREDENTIALS=<file>`, the documented per-process sign-in, so that profile is its own account. Any other non-default profile runs agy with no profile env and a card badge "Antigravity: default account". `GEMINI_CLI_HOME` profiles do not affect agy. Login: **Open Antigravity CLI to sign in** opens a pane running plain `agy` (browser OAuth, or URL + pasted code). Switchbay never reads the keyring or `~/.gemini/jetski-standalone-oauth-token`.

### 4A.10 Inventory, instruction files, watch set

| Command | Notes |
|---|---|
| `agy plugin list --json` | read-only |
| `agy mcp list` | text; on demand only (whether it starts servers is not documented, so it is treated like Gemini's: explicit click + notice) |
| `agy agents` | may need sign-in/network; on demand only |

File scan (read-only), relative to `%USERPROFILE%\.gemini`: `GEMINI.md`; `antigravity-cli\settings.json` (only keys `permissions`, `title`, `statusLine`, `agentMode`, `toolPermission`, `modelProvider`); `antigravity-cli\skills\*\SKILL.md`, `skills\*\SKILL.md`; `config\{hooks.json, mcp_config.json}`, `config\plugins\*\plugin.json`, `config\plugins\*\.antigravity-plugin\plugin.json`, `config\agents\**\*.md`; and in the repo: `GEMINI.md`, `AGENTS.md`, `.agents\{hooks.json, mcp_config.json}`, `.agents\skills\*\SKILL.md`, `.agents\plugins\*\plugin.json`, `.agents\agents\**`.

**Never open** `jetski-standalone-oauth-token`, `oauth_creds.json`, `google_accounts.json`, `antigravity*\` conversation databases, `conversations_precompact\`, `brain\`, `history\`, `tmp\` ([12 §7](12-security-privacy.md#7-vendor-terms-policy-normative)). Watch set: [11 §6.1](11-quota-inventory-profiles.md#61-watch-set-per-profile). The About page links to agy's own `agy plugin import gemini` migration helper; Switchbay never runs it.

### 4A.11 Handoff support

- Initial-prompt argument: `-i <prompt>`.
- Last message: none (`Stop` carries no text and transcripts are denylisted). `lastMessageUnavailableReason` = `the agent does not report messages to Switchbay`.
- Resume-back: `--conversation <id> --settings <S> -i "<prompt>"` (SC-A06 fallback), id from the title relay.
- Ask-agent-to-write: PTY bracketed paste.

### 4A.12 Version compatibility matrix (agy)

| Capability | Mechanism | Status at 1.5.9 |
|---|---|---|
| Per-session settings | `--settings` | help; never-saved checked by SC-A04 |
| State JSON on change | `title` command | docs; arrival SC-A02, quoting SC-A08 |
| Resume by id | `--conversation <id>` | help; id capture SC-A05 |
| Session id up front | — | not available; learned from the title JSON |
| Initial prompt | `-i` | help; with `--conversation` SC-A06 |
| Worktree | — | not available |
| OSC 7501 | built in (query first) | binary changelog; SC-A03 |
| Hooks | `.agents/hooks.json` via `--add-dir` | documented events; opt-in, SC-A09 |
| Hook decision on native prompt | — | not available |
| ACP | `agy acp` | help; deferred |
| Quota | title JSON `quota`; `agy usage --json` | docs; `usage` ≥ 1.5.22 |
| Per-pane profile | — | not available |

## 5. Generic adapter

For any CLI without a dedicated adapter. Presets live in `config.toml` (`[[generic.presets]]`, [10 §7](10-data-model.md#7-configtoml-schema)) with `id`, `display_name`, `command`, `args`, `resume_args` (may contain `{agentSessionId}`), `initial_prompt_args` (may contain `{prompt}`), `env`.

Status sources, in priority order:

1. **OSC 7501** (any `app`, root records only): mapped as in §2.4.
2. **OSC 9 / OSC 777 notify** → `NeedsYou{question}` hint (osc priority), cleared by the next output burst > 2 s. `OSC 9;4` is progress only.
3. **BEL** → same as OSC 9 at `bell` priority.
4. **Heuristic** (`sb-adapters::generic::heuristic`), always labelled `heuristic`:
   - Output activity: bytes written in the last 1.5 s → `Working(heuristic)`.
   - Quiet for 3 s and the bottom 6 screen rows match a preset's `prompt_patterns` → `NeedsYou{permission}(heuristic)`.
   - Quiet for 3 s without a match → `Unknown` (never `Idle` from heuristics alone).
   - Golden tests per preset with recorded screens (`tests/fixtures/screens/<preset>/*.txt`).
5. Process exit → `Exited`.

No approvals (alert-only via heuristic/OSC), no quota, inventory = instruction-file scan only, resume only if `resume_args` is set, handoff target allowed if `initial_prompt_args` is set (else the user pastes the prompt).

**Built-in presets** (disabled until the executable is found; [windows-conpty.md, generic preset commands](../research_notes/Unknowns%20resolution/windows-conpty.md#u-30-generic-preset-commands)): `opencode`, `aider`, `copilot`, `amp`, `qwen` — **command name only, no flags** (`args = []`, `resume_args = []`, `initial_prompt_args = []`). Detection excludes `\bin\copilot-shim\` (VS Code installer stub) and marks a failing `--version` as `installed_broken` (SC-P01). opencode (v2.4.1 verified) documents optional flags that a user MAY add as their own extra args or preset fields: `--continue`/`-c` (last session), `--session <id>`, `--prompt <text>`, positional `[directory]`; its `--auto` (auto-approve) is on the forbidden list. Switchbay itself never adds these flags; a user who sets `resume_args = ["--continue"]` in the preset gets a Resume action like any other preset.

## 6. Capability table (published)

Generated at runtime from `compat()` + the runtime self-checks ([16 §9](16-runtime-self-checks.md#9-how-the-capability-table-is-built)) and shown in **About → Agent capabilities** (FR-1105), and in the README at release time.

| | Claude Code ≥ 2.1.295 | Codex 0.177.1 (`app_server`, default) | Codex (`tui` fallback) | Antigravity CLI ≥ 1.5.9 | Gemini CLI ≥ 0.55 (API key / Code Assist) | Generic |
|---|---|---|---|---|---|---|
| Native TUI pane | yes (`claude.exe`) | yes (TUI `--remote`) | yes (`--no-daemon`) | yes (`agy.exe`, no shim) | yes | yes |
| Status: structured | hooks, `sessions/<pid>.json`, `agents --json` | app-server | — | title-command relay (`status_cmd`); hooks opt-in | hooks (trusted folders) + window title | — |
| Status: OSC 7501 | with OpenConsole host (SC-H03) | yes | yes | yes (forced on if needed, SC-A03) | no | if emitted |
| Status: OSC 9/777 | — | yes | yes | only if the user enabled `notifications` | yes (unfocused) | if emitted |
| Answer approvals | yes | **yes** | alert-only | alert-only (ACP later) | alert-only | alert-only |
| Quota | statusline | app-server | unknown | title relay `quota`; `agy usage --json` on demand | daily limit from the usage-limit dialog (§4.4.3) | unknown |
| Last message for handoff | Stop hook | app-server | none | none | AfterAgent hook | none |
| Native resume | `--resume <uuid>` | `resume <threadId>` | `resume <id>` (exit text / rollout) | `--conversation <id>`; fallback `--continue` | `--resume <uuid>` | preset |
| New worktree | `--worktree <name>` | Switchbay-created | `--worktree` (detached) | — (existing only) | `--worktree <name>` (Mode B fallback) | — |
| Per-pane profile | `CLAUDE_CONFIG_DIR` | `CODEX_HOME` | `CODEX_HOME` | — (default account only) | `GEMINI_CLI_HOME` + env table | preset env |
| Shift+Enter | LF (Ctrl+J) | ESC CR | ESC CR | Enter | Enter | Enter |
| Inventory | plugin/mcp/files | + app-server lists | mcp/plugin/files | plugin list / mcp / agents / files | extensions/mcp/skills/files | files |
