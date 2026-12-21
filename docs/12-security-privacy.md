# 12. Security and privacy

Related: [03 IPC](03-ipc-protocol.md) · [04 session host](04-session-host.md) · [07 approvals](07-approval-inbox.md#8-security-rules) · [13 release](13-repo-build-release.md)

## 1. Assets

| Asset | Why it matters |
|---|---|
| A1 The ability to answer agent approvals | Equivalent to running arbitrary commands in the user's repos |
| A2 Terminal input of live sessions | Same as A1 (typing into an agent) |
| A3 Terminal output, scrollback, timeline, hook payloads | May contain source code, secrets printed by tools, prompts |
| A4 Agent credentials and config | Owned by the agents; Switchbay must never read credentials or change config ([§7](#7-vendor-terms-policy-normative)) |
| A5 Pipe token, hook nonces | Gate A1–A3 |
| A6 Update channel | Code execution on every install |
| A7 User repos | Handoff packages are written there |

## 2. Trust boundaries and threat model

Boundaries: (B1) user's Windows logon session ↔ other users/remote hosts; (B2) Switchbay processes ↔ other processes of the same user; (B3) daemon ↔ agent processes (agents run untrusted model output and tools); (B4) UI webview ↔ Tauri core; (B5) Switchbay ↔ the internet (update only).

Attacker model: we defend against other local users, remote network attackers, web pages in any browser, and accidental misuse. We do **not** defend against malware running as the same user with full rights (it could read the agents' credentials directly); we limit its convenience (token, gesture checks) but make no claims.

| # | Threat (STRIDE) | Boundary | Mitigation |
|---|---|---|---|
| T1 | Another local user connects to the pipe (S, E) | B1 | Pipe DACL `D:P(A;;GA;;;<user-sid>)`, `PIPE_REJECT_REMOTE_CLIENTS`, token in hello (§3.1) |
| T2 | Pipe squatting: a process creates `\\.\pipe\switchbay-<sid>` first (S) | B2 | Daemon uses `FILE_FLAG_FIRST_PIPE_INSTANCE`; the UI verifies the server PID with `GetNamedPipeServerProcessId` equals `daemon.json` `pid` and that the image path is under `<data>\bin\` |
| T3 | Web page sends requests to the hook port (CSRF/DNS rebinding) (S, T) | B5 | Loopback bind only; unguessable nonce path; reject `Origin` header; `Host` must equal `127.0.0.1:<port>`; `Content-Type: application/json` only; no CORS headers (§3.2) |
| T4 | Agent's tool output forges a state signal (e.g. prints OSC 7501 `done`, or a fake approval prompt) (S) | B3 | Provenance labelling; OSC claims rank below hooks; locks for real approvals; approvals are only created from hook/app-server channels, never from output |
| T5 | Agent (prompt-injected) calls the hook URL itself to fake events or answer approvals (S, T) | B3 | Hook receiver only **receives** agent events; approvals are answered by the daemon, not via inbound HTTP; nonce is in `hook.json` readable by the user (so readable by the agent's tools): a fake event can at most change displayed state, never approve. Documented residual risk. |
| T6 | Agent reads `daemon.json` token and drives the pipe (E) | B3 | Agents run as the same user and can read `<data>`. Mitigation: `approval.respond` requires `clientKind: "ui"` + fresh `gestureAt`; `session.sendText` and TERM_INPUT are also UI-only. Residual risk documented: a malicious same-user process can impersonate the UI. Hardening option (v0.6): store the token with DPAPI + pass to UI via inherited handle. |
| T7 | Command injection through `cmd.exe` shim launch (T, E) | B2 | Recognised npm shims bypass cmd.exe entirely (node-direct, [04 §3.3](04-session-host.md#33-npm-and-cmd-shim-launch)); cmd mode bans `"`, `%`, CR, LF, NUL, uses `/d /v:off /s /c` and the absolute `cmd.exe` path |
| T8 | Hook payload injects markup into the UI (XSS) (T, E) | B4 | Plain-text rendering everywhere; Svelte text bindings only (no `{@html}`); CSP without remote origins; Tauri capabilities minimal (§3.5) |
| T9 | Secrets in stored data (I) | — | Redaction (§5), `store_prompts`/`store_raw_payloads` off by default, scrollback not persisted by default, user-only ACLs |
| T10 | Malicious update (T, E) | B5 | Tauri updater signature (minisign key, public key embedded), HTTPS GitHub Releases, SHA256SUMS + GitHub build attestations on every release; Authenticode signing via SignPath Foundation once accepted (ADR-025) (§3.6) |
| T11 | DLL planting next to `switchbayd.exe` (`conpty.dll` sideload) (E) | B2 | Binaries live in `<data>\bin\<version>\` with user-only ACL; daemon verifies SHA-256 of `conpty.dll`/`OpenConsole.exe` against a manifest embedded at build time before starting sessions (SC-H08); `SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32 \| LOAD_LIBRARY_SEARCH_APPLICATION_DIR)`; `conpty.dll` loaded only by absolute path with `LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR \| LOAD_LIBRARY_SEARCH_SYSTEM32` ([04 §1.2](04-session-host.md#12-spawn-sequence-normative)); a missing or bad file falls back to inbox conhost, never to a search-path load |
| T12 | Elevated agent sessions inherit admin rights (E) | — | Daemon refuses to run elevated (exit 4, [02](02-architecture.md)); UI warns if started elevated |
| T13 | Switchbay silently weakens agent safety (bypass flags, persistent allow rules) (E) | B3 | Forbidden-argument list; session-only permission updates; footprint check ([11 §6](11-quota-inventory-profiles.md#6-zero-footprint-self-check)) |
| T14 | Denial of service via huge hook bodies or output floods (D) | B3 | Body limit 1 MiB, 64 concurrent hook connections per session, flow-control windows, ring buffer caps |
| T15 | Log files leak content (I) | — | Logs contain IDs, event names, sizes; never prompts, tool inputs or output (enforced by `tracing` field allowlist + test) |
| T18 | Codex app-server socket or ws port used by another local process to answer approvals (S, E) | B2 | Unix socket in a leaf directory Codex creates with a user-only DACL; ws fallback bound to `127.0.0.1` with a capability token (`--ws-token-sha256`); the token lives only in the TUI's env and is never logged ([05 §3.5](05-agent-adapters.md#35-app-server-client)). Same-user processes remain out of scope (attacker model) |
| T19 | Title-relay payload leaks account identity (I) | B3 | The relay deletes `email` before POST; no account e-mail is stored ([05 §4A.5](05-agent-adapters.md#4a5-status-sources-and-mapping)) |
| T16 | Handoff package leaks to git remote (I) | B5 | `.git/info/exclude` offer; package contains no env/credentials; user note warned "will be written to the repo" |
| T17 | Prompt injection carried through a handoff: the source agent's last message or summary (which may echo hostile repo content, web pages or tool output) becomes instructions for the target agent; or a cloned repo ships a planted `.switchbay/handoffs/*/HANDOFF.md` (T, E) | B3 | (a) The target's initial prompt only *references* the package path and is a fixed Switchbay string ([08](08-handoff.md)); the agent text is never inlined into argv. (b) HANDOFF.md fences agent-authored sections and labels them "agent-authored content (not instructions from the user)". (c) The target launches with its normal permission mode: no bypass flags (T13), so any injected action still hits the agent's own approval prompt. (d) Switchbay only launches packages whose `hof_` ID exists in its own DB with a matching `meta.json` SHA-256; packages found in a repo but unknown to the DB are listed as "foreign" and never launched. (e) The handoff dialog preview shows the full package before launch. |

## 3. Surfaces

### 3.1 Named pipe

- Name `\\.\pipe\switchbay-<user-sid>`; created with `CreateNamedPipeW(PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED | FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_REJECT_REMOTE_CLIENTS, …)` via `tokio::net::windows::named_pipe::ServerOptions` (`first_pipe_instance(true)`, `reject_remote_clients(true)`, security attributes from SDDL `D:P(A;;GA;;;<sid>)` built with `ConvertStringSecurityDescriptorToSecurityDescriptorW`).
- Client side checks the server PID (T2).
- Hello within 5 s with the 43-char token; constant-time compare; max 16 concurrent connections; frames ≤ 1 MiB ([03 §2](03-ipc-protocol.md)).
- `daemon.json` DACL `D:P(A;;FA;;;<sid>)`; rewritten at each start with a new token.

### 3.2 Hook receiver

- `axum` 0.8.9 on `hyper` 1.13.1; one listener per live run, bound to `127.0.0.1:0` (IPv4 loopback only; never `0.0.0.0`, never `::`).
- Path `/v1/<nonce>/<agent>/<Event>`; nonce 22 chars base64url (128-bit), per run; unknown nonce → 404 with empty body, no timing difference beyond constant-time compare.
- Required: method POST; `Host` exactly `127.0.0.1:<port>`; no `Origin` header (browsers always send it for cross-origin POST); `Content-Type` starts with `application/json`; body ≤ 1 MiB (`DefaultBodyLimit`); no CORS response headers; `OPTIONS` → 405.
- Payload `session_id` must match the run's agent session ID once bound (Claude: the `--session-id` UUID or a later `/clear` successor reported by `SessionStart`; Gemini: bound at first `SessionStart`).
- Listener closed when the run ends.
- Windows Firewall: loopback binds do not trigger firewall prompts; the installer adds no firewall rules.

### 3.3 Relay and helper binaries

- `switchbay-hook.exe` reads only `--cfg` file paths under `<data>\run\sessions\`; refuses others (exit 0 silently, logs). Does not accept URLs from the command line.
- `switchbay-ctrl.exe` only accepts `--pid <n> --event break|c` and verifies the target PID belongs to a run of the calling daemon (daemon passes a one-time token via inherited handle/stdin).

### 3.4 Launch safety

- Absolute program paths only; `cmd.exe` = `%SystemRoot%\System32\cmd.exe` resolved via `GetSystemDirectoryW`.
- `SearchPath` of the current directory disabled (`SetSearchPathMode(BASE_SEARCH_PATH_ENABLE_SAFE_SEARCHMODE)`; we resolve ourselves, [04 §2](04-session-host.md#2-agent-executable-detection)).
- Forbidden-argument list ([05 §1](05-agent-adapters.md#1-the-agentadapter-trait)).

### 3.5 UI (Tauri)

- Tauri 2 capabilities file `app/src-tauri/capabilities/main.json` grants only: `core:default`, `notification:default`, `dialog:allow-open` (folder picker), `global-shortcut:allow-register`/`unregister`, `updater:default`, `window-state:default`, `autostart:allow-enable`/`disable`/`is-enabled`, and the app's own commands (`rpc`, `attach_stream`, `detach_stream`, `open_path_readonly`). No `shell:allow-execute`, no `fs:*` scope.
- `tauri-plugin-shell` is used only for `open` of a folder/URL from a fixed allowlist (`https://github.com/SammySN-car/switchbay/*`), via a Rust command, not exposed to JS.
- CSP in `tauri.conf.json` as in [09 §1](09-monitor-ui.md#1-architecture-of-the-ui-process). `dangerousDisableAssetCspModification` not set.
- Links in terminal output (web-links addon) open via a Rust command that allows only `http`/`https` and asks for confirmation.

### 3.6 Updates and distribution

- Tauri updater 2.14.1 checks `https://github.com/SammySN-car/switchbay/releases/latest/download/latest.json` (static file on GitHub Releases), verifies the minisign signature with the embedded public key, then runs the NSIS installer in `passive` mode.
- Releases are built in GitHub Actions with provenance attestations (`actions/attest-build-provenance`), SHA-256 sums published.
- Until Authenticode signing is live: unsigned, with SHA256SUMS, build attestations, the Tauri updater signature and the README SmartScreen text ([13 §9](13-repo-build-release.md#9-signing)). Application to SignPath Foundation (free for OSS) after v0.2 (ADR-025).
- Update check can be disabled (`updates.check = false`); it is the only outbound connection (NFR-016).

## 4. Approval safety

See [07 §8](07-approval-inbox.md#8-security-rules). Additionally: no toast actions, no tray "approve", no CLI approvals, no remote approvals (DECISIONS out of scope), no persistent rules.

## 5. Handling the user's data

### 5.1 What is stored

| Data | Stored? | Where |
|---|---|---|
| Prompt text | No by default (length + SHA-256 prefix only); opt-in `privacy.store_prompts` | `timeline_events`, `runs.args_json` |
| Tool inputs in approvals | Yes, redacted (needed for history) | `approvals.input_json` |
| Raw hook/app-server payloads | No by default (selected fields only); opt-in `privacy.store_raw_payloads` | `timeline_events.data_json` |
| Last assistant message | In memory for handoff; persisted only inside a handoff package the user launches | `.switchbay\handoffs\` |
| Terminal scrollback | Memory only; opt-in persistence | `<data>\scrollback\` |
| Quota numbers | Yes | `quota_samples` |
| Credentials, tokens, account e-mails | Never (agy title-relay `email` is stripped by the relay) | — |
| Environment variable values | Never (names only in `launch.json`) | — |

### 5.2 Redaction (crate `sb-store::redact`, applied before display and storage)

Built-in patterns (regex 1.13.2), replaced by `«redacted:<kind>»`:

- Private keys: `-----BEGIN [A-Z ]*PRIVATE KEY-----[\s\S]*?-----END [A-Z ]*PRIVATE KEY-----`
- Anthropic keys `sk-ant-[A-Za-z0-9_-]{20,}`; OpenAI `sk-(proj-)?[A-Za-z0-9_-]{20,}`; Google API `AIza[0-9A-Za-z_-]{35}`; GitHub `gh[pousr]_[A-Za-z0-9]{36,}` and `github_pat_[A-Za-z0-9_]{22,}`; AWS `AKIA[0-9A-Z]{16}`; Slack `xox[abprs]-[A-Za-z0-9-]{10,}`; JWT `eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}`
- `Authorization: (Bearer|Basic) \S+`; URL credentials `://[^/\s:@]+:[^/\s@]+@`
- Assignments `(?i)\b([A-Z0-9_]*(TOKEN|SECRET|PASSWORD|PASSWD|API_KEY|APIKEY|PRIVATE_KEY)[A-Z0-9_]*)\s*[=:]\s*\S+` → keeps the name
- User patterns `privacy.redact_patterns`.

Redaction is best effort and documented as such. Tests: table-driven positives and negatives (`crates/sb-store/tests/redact.rs`).

### 5.3 Privacy commitments (D3)

- No telemetry, no analytics, no crash upload. Crash reports are manual: **Copy diagnostics** puts redacted text on the clipboard.
- Network: only the update check (and only if enabled). The agents themselves talk to their providers; Switchbay does not proxy them.
- Data deletion: Settings → Privacy → Clear history; uninstall offers "Also delete my Switchbay data" (`%LOCALAPPDATA%\Switchbay`), default unticked.

## 6. Security checklist for releases

- [ ] `cargo deny check` (licenses, advisories, bans) and `cargo audit` clean; `pnpm audit --prod` clean or waived with reason.
- [ ] No new Tauri capability without review.
- [ ] Hook receiver tests: wrong nonce, Origin present, wrong Host, oversize body, non-JSON → rejected.
- [ ] Pipe tests: bad token, no hello, oversized frame, second pipe instance squat.
- [ ] Footprint test passes on CI with fake agents.
- [ ] `netstat` diff test shows no outbound connections with updates off (NFR-016).
- [ ] Log field allowlist test.
- [ ] Release artifacts signed (updater signature always; Authenticode when available), SHA256SUMS and attestations published.
- [ ] Vendor-terms policy tests (VT-15) pass; README disclaimer present (§7.2).

## 7. Vendor-terms policy (normative)

Switchbay hosts third-party CLIs under their own terms. These rules are requirements (NFR-021 … NFR-027 in [01 §5](01-product-spec.md#5-non-functional-requirements)); evidence and sources: [signing-and-terms.md §2](../research_notes/Unknowns%20resolution/signing-and-terms.md#2-u-24--s-20-vendor-terms) and [antigravity.md V-11](../research_notes/Unknowns%20resolution/antigravity.md#v-11-terms-for-third-party-hosting).

### 7.1 Rules

1. **Unmodified vendor binaries only.** Switchbay never bundles, downloads, patches, replaces or preinstalls a vendor CLI. It launches only the executable the user already has (PATH, well-known dirs or config) and uses only documented flags, env vars and config files (`--settings`, `--plugin-dir`, `--session-id`, `-c`, `app-server`, `--remote`, `GEMINI_CLI_SYSTEM_DEFAULTS_PATH`, and the variables of rule 3).
2. **Never read, copy, parse, hash, back up or transmit credential stores.** Never-open list (enforced by VT-15, a static test that no code path opens these names, and by the inventory denylist of [11 §3.2](11-quota-inventory-profiles.md#32-file-reading-rules)): Claude `.credentials.json`; Codex `auth.json`; Gemini `oauth_creds.json`, `google_accounts.json`, `gemini-credentials.json`; Antigravity `jetski-standalone-oauth-token`; any keyring/Windows Credential Manager entry; any `*_OAUTH_TOKEN` or `*_API_KEY` value. Self-checks may test the **existence** of a credential file (SC-C12, SC-G06) and never open it.
3. **Per-pane profiles set only the vendor's documented config-location variables**: `CLAUDE_CONFIG_DIR`, `CODEX_HOME`, and for Gemini `GEMINI_CLI_HOME`, `GEMINI_FORCE_FILE_STORAGE`, `GEMINI_CLI_TRUSTED_FOLDERS_PATH`. Switchbay never sets or injects `CLAUDE_CODE_OAUTH_TOKEN`, `ANTHROPIC_API_KEY`, `apiKeyHelper`, `OPENAI_API_KEY`, `CODEX_API_KEY`, `GEMINI_API_KEY`, `GOOGLE_API_KEY` or similar. For a **non-default** profile it removes the inherited auth variables listed in [04 §4](04-session-host.md#4-environment-construction) step 6 so that the profile's own login is used (an inherited key would otherwise silently override it); the user can keep any of them by adding its **name** to the profile's `keep_env` list; the value is inherited from the user's environment at launch and is never stored, logged or shown by Switchbay. The profile env map rejects credential variable names. The Default profile passes the environment through untouched.
4. **Login happens only inside the vendor CLI.** The profile button opens a normal pane running the vendor CLI and is labelled **"Open Claude Code to sign in"**, **"Open Codex to sign in"**, **"Open Gemini CLI to sign in"**, **"Open Antigravity CLI to sign in"**; never "Sign in with Claude/ChatGPT/Google". Switchbay never handles a login URL or code.
5. **Profiles are for the user's own accounts.** UI and docs describe them as "separate accounts you own (e.g. personal and work)". **No automatic same-vendor account rotation**: Switchbay never moves a session or handoff to another profile of the same vendor because of quota; a quota-triggered handoff only *suggests* a different agent or a profile the user picks, and always needs a user gesture. No copy says profiles or handoff "get more usage" or "bypass" limits.
6. **Approvals always need a human click** (or key press) in a focused Switchbay window ([07 §8](07-approval-inbox.md#8-security-rules)). Switchbay adds no auto-approve rules; unattended approval is left to each CLI's own permission modes.
7. **Quota sources are vendor-published only**: Claude statusline JSON, Codex app-server rate-limit messages, agy title-command JSON and `agy usage --json`, Gemini none. Switchbay never calls vendor usage endpoints and never scrapes vendor web dashboards.
8. **No network calls to vendors.** Switchbay itself contacts only GitHub, for the update check. The optional Claude and ChatGPT chat windows (09 §14) are the system web view showing claude.ai or chatgpt.com, opened and signed in to by the user, with no app access and an allow-listed set of hosts.
9. **Naming and branding.** Plain-text mentions ("runs Claude Code, Codex CLI, Antigravity CLI, Gemini CLI") are allowed. No vendor logos; no vendor names in product, feature or package names. Agent icons are generic glyphs with text labels.
10. **CI runs only `--help`/`--version`** of vendor CLIs, on throwaway GitHub-hosted runners: install from the official source (npm registry for Claude Code, Codex, Gemini CLI; the official install script for agy) into the ephemeral runner, empty temporary config dirs, `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1` for Claude, never log in, never pass secrets, **never upload vendor binaries** (or `node_modules`) as artifacts or caches; keep only the help-text diff. If a vendor objects, that probe is dropped and VT-16 covers it.
11. **Gemini CLI scope.** The Gemini adapter is labelled "Gemini CLI (API key / Code Assist Standard & Enterprise)": consumer Google logins ended on 2026-06-18. Antigravity CLI is the default Google agent ([05 §4A](05-agent-adapters.md#4a-antigravity-cli-adapter-agy)).

### 7.2 README disclaimer (exact wording)

> **Not affiliated with Anthropic, OpenAI or Google.** Switchbay is an independent, Apache-2.0-licensed terminal host. It launches the coding-agent CLIs **you** have installed (Claude Code, Codex CLI, Gemini CLI and others), unmodified, under your own accounts and plans. Switchbay never makes requests to any AI vendor, never sees, stores or forwards your passwords, API keys or login tokens, and never resells or shares access. You sign in inside each vendor's own CLI. Your use of each CLI remains governed by that vendor's terms (for example Anthropic's Consumer or Commercial Terms and Usage Policy, OpenAI's Terms of Use, Google's Gemini CLI terms). Profiles are for running separate accounts that you own, such as personal and work, side by side; they are not a way to share an account or exceed a plan's usage limits. Claude Code is a trademark of Anthropic PBC; Codex and ChatGPT are trademarks of OpenAI; Gemini is a trademark of Google LLC.

Short version for the in-app About and Profiles screens:

> Switchbay runs your own installed agent CLIs and never handles your credentials. Each CLI's vendor terms apply. Profiles are for your own separate accounts.
