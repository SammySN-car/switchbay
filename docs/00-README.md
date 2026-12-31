# Switchbay engineering specification: index

Status: **v1.1 of the spec**, written 2026-12-08, updated 2026-12-09 with the resolved unknowns ([15 §3](15-risks-open-questions.md#3-resolved-unknowns)). Binding inputs: [`../DECISIONS.md`](../DECISIONS.md) (D1 to D8) and [`../reports/Multi agent connector final brief.md`](../reports/Multi%20agent%20connector%20final%20brief.md). Where this spec and DECISIONS.md disagree, DECISIONS.md wins and the spec is a bug.

Switchbay is a free (Apache-2.0), telemetry-free, Windows-11-first **monitor and connector** for coding-agent CLIs (Claude Code, Codex, Antigravity CLI, Gemini CLI and others). It runs each agent's real TUI in a ConPTY pane hosted by a background Rust daemon, learns state only through each agent's official mechanisms, answers approvals through the agent's own approval API, shows vendor quota numbers, and manages file-based handoffs between agents. It adds no agent features of its own.

## 1. Documents and reading order

Read in this order. An implementing agent MUST read 00, 01, 02 and the doc(s) for its task before writing code.

| # | File | What it defines | Read when |
|---|---|---|---|
| 00 | `00-README.md` | This index, glossary, conventions | Always first |
| 01 | [`01-product-spec.md`](01-product-spec.md) | Vision, personas, journeys, FR-xxx, NFR-xxx, zero-footprint guarantee, out of scope | Always |
| 02 | [`02-architecture.md`](02-architecture.md) | Containers, components, process model, lifecycle, threading, data flows, failure modes | Always |
| 03 | [`03-ipc-protocol.md`](03-ipc-protocol.md) | UI to daemon named-pipe protocol: framing, every JSON-RPC method and notification, terminal stream | Any UI or daemon API work |
| 04 | [`04-session-host.md`](04-session-host.md) | DirectConptyBackend, console host (OpenConsole / inbox), executable resolution, shim launch, env, Job Objects, Ctrl+C/Break, query answering, scrollback, reattach, resume | PTY / process work |
| 05 | [`05-agent-adapters.md`](05-agent-adapters.md) | `AgentAdapter` trait; Claude, Codex, Gemini CLI, Antigravity CLI (§4A), generic adapters; exact hook files and argv | Any agent integration |
| 06 | [`06-state-machine.md`](06-state-machine.md) | Session states, transitions, source priority, timeouts, test vectors | Status / monitor work |
| 07 | [`07-approval-inbox.md`](07-approval-inbox.md) | Approval flows per agent, fallback, races, security rules | Inbox work |
| 08 | [`08-handoff.md`](08-handoff.md) | Handoff triggers, HANDOFF.md template, folder layout, flows, board, chain, resume-back | Handoff work |
| 09 | [`09-monitor-ui.md`](09-monitor-ui.md) | Every screen, wireframes, shortcuts, toasts, accessibility, theming | UI work |
| 10 | [`10-data-model.md`](10-data-model.md) | SQLite DDL, migrations, retention, file locations, `config.toml` schema | Storage / config work |
| 11 | [`11-quota-inventory-profiles.md`](11-quota-inventory-profiles.md) | Quota strip, statusline chaining, inventory, profiles, worktrees, zero-footprint self-check | Those features |
| 12 | [`12-security-privacy.md`](12-security-privacy.md) | Threat model, mitigations, privacy rules | Always skim; mandatory for IPC/hook work |
| 13 | [`13-repo-build-release.md`](13-repo-build-release.md) | Monorepo layout, crates, standards, CI, tests, packaging, signing, update, versioning | Setting up repo, CI, release |
| 14 | [`14-implementation-plan.md`](14-implementation-plan.md) | Verification & regression tests (VT-xx) and v0.1 to v0.5 task breakdown with acceptance criteria | Picking a task |
| 15 | [`15-risks-open-questions.md`](15-risks-open-questions.md) | Risks, open product questions, resolved unknowns (with evidence), ADRs | Before changing a design decision |
| 16 | [`16-runtime-self-checks.md`](16-runtime-self-checks.md) | Every runtime self-check: probe, pass condition, automatic fallback, capability-table text | Any agent or host behaviour that can differ per machine or version |

## 2. How an implementing agent uses these docs

1. Pick a task from [14-implementation-plan.md](14-implementation-plan.md). Each task names its dependencies, the crates and files it touches, its acceptance criteria and the test to write.
2. Check its dependencies are merged. Every design question is already decided; the evidence for each is linked from [15 §3](15-risks-open-questions.md#3-resolved-unknowns). Do not invent a new mechanism.
3. Read the referenced sections. Names in code MUST match the names in these docs (method names, table names, enum variants, config keys, file names).
4. Write the test named in the task first where practical, then the code.
5. Never add an agent feature (see [01 §8](01-product-spec.md#8-out-of-scope)). If you cannot name the official agent mechanism a change uses, stop and open a question instead.
6. Behaviour that can differ per machine, agent version or policy is guarded by a **runtime self-check** ([16](16-runtime-self-checks.md)). Implement the check, its exact pass condition and its automatic fallback together with the feature; the capability table text comes from 16.
7. Update the docs in the same PR when behaviour changes (the spec is versioned with the code; see [13 §10](13-repo-build-release.md)).

## 3. Conventions

- **MUST / MUST NOT / SHOULD / SHOULD NOT / MAY** are used as in RFC 2119 and RFC 8174, only when capitalised.
- **IDs.** Functional requirements `FR-xxx`, non-functional `NFR-xxx` (doc 01). Tasks use a letter prefix per area (`F-xx` foundation, `C-xx` core, `X-xx` Codex app-server, `U-xx` UI, `P-xx` packaging, and the milestone prefixes in doc 14); verification tests `VT-xx` (doc 14 §2). Risks `R-xx`, open questions `Q-xx`, resolved unknowns `U-xx` (doc 15 §3; the same prefix as UI tasks, always qualified by "15 §3" when cited), decision records `ADR-xxx` (doc 15). Runtime self-checks `SC-<area><nn>` (doc 16: `H` host, `C` Claude, `X` Codex, `G` Gemini, `A` agy, `P` presets, `R` release). Test vectors `Vnn` (doc 06 §8).
- **Entity IDs** are prefixed ULIDs (Crockford base32, 26 chars): `ses_…` session, `run_…` session run (one process lifetime), `apr_…` approval, `hof_…` handoff, `prf_…` profile, `evt` events use integer row IDs, `inv_…` inventory snapshot, `fpc_…` footprint check. Example: `ses_01JF3Z8Q4W5N6P7R8S9T0V1W2X`.
- **Agent IDs** (lowercase, stable): `claude`, `codex`, `gemini`, `agy`, `generic`. A generic agent instance has a user-chosen `preset_id` (e.g. `opencode`).
- **Paths.** `%LOCALAPPDATA%` means the user's `FOLDERID_LocalAppData`; `<data>` means `%LOCALAPPDATA%\Switchbay`. Paths in JSON use backslashes unless stated. `<run>` means `<data>\run`. `<ses>` means `<run>\sessions\<session_id>`.
- **Times** are Unix epoch milliseconds (`i64`) in IPC and SQLite unless a field name ends in `_s` (seconds) or `_at` with ISO-8601 stated.
- **JSON field casing.** Switchbay's own IPC uses `camelCase`. Agent payloads are passed through verbatim (Claude and Gemini use `snake_case`; Codex app-server uses `camelCase`).
- **Code snippets** are illustrative unless labelled "normative". Schemas, DDL, argv templates and manifests are normative.
- **Citations.** Agent facts cite a URL, a local `--help` run against Claude Code 2.1.340, codex-cli 0.174.0, gemini 0.55.1 and agy 1.5.9 (run 2026-12-09), or a research note in `../research_notes/Unknowns resolution/`. Source-code citations name the file and the tag (Codex `rust-v0.174.0`, Gemini `v0.55.1`).

## 4. Glossary

| Term | Meaning |
|---|---|
| **Agent** | A coding-agent CLI the user installed: `claude`, `codex`, `agy` (Antigravity CLI), `gemini` (Gemini CLI), or another CLI run through the generic adapter. |
| **Adapter** | The Rust module that knows one agent: detection, argv, injected hooks, status mapping, approvals, quota, inventory ([05](05-agent-adapters.md)). |
| **Session** | One Switchbay pane bound to one agent conversation. Has a stable `ses_` ID across resumes. |
| **Run** | One OS process lifetime of a session (launch or resume). A session has 1..n runs. |
| **Agent session ID** | The agent's own conversation ID: Claude session UUID, Codex thread ID, Antigravity conversation ID, Gemini session UUID. Used for native resume. |
| **Daemon** | `switchbayd.exe`, the per-user background process that owns all ConPTYs, the hook receivers and SQLite. |
| **UI** | `Switchbay.exe`, the desktop window, written in Rust with Rune. Stateless with respect to sessions; it attaches to the daemon. |
| **Hook relay** | `switchbay-hook.exe`, a tiny CLI an agent spawns as a hook, statusline or (agy) `title` command; it forwards JSON to the daemon and prints the agent-required output. |
| **Ctrl helper** | `switchbay-ctrl.exe`, a console-less helper that attaches to a session's console and sends Ctrl+Break / Ctrl+C to process group 0 ([04 §6](04-session-host.md#6-ctrlc-and-ctrlbreak)). |
| **Hook receiver** | The per-session HTTP listener on `127.0.0.1:<port>` inside the daemon. |
| **Injection** | The per-launch, per-session files and flags Switchbay passes to an agent (`--plugin-dir`, `--settings`, `-c`, env). Never written to the agent's own config dirs. |
| **Profile** | A Switchbay *account profile*: a named set of per-agent config-dir env vars (`CLAUDE_CONFIG_DIR`, `CODEX_HOME`, `GEMINI_CLI_HOME`); Antigravity CLI has none. Not the same as a Codex `-p` config profile, which Switchbay calls a **Codex config profile**. |
| **State** | One of `Starting`, `Working`, `NeedsYou{permission|question|auth}`, `Idle`, `Done`, `Error`, `Unknown`, `Exited` ([06](06-state-machine.md)). |
| **Source / provenance** | Which mechanism produced a state claim: `hook`, `app_server`, `status_cmd` (agy title command), `agents_json` (Claude session registry / `claude agents --json`), `title` (Gemini window title), `osc7501`, `osc9`, `osc777`, `bell`, `heuristic`, `process`, `user`, `daemon`. Always shown in the UI. |
| **Approval** | A pending permission request that Switchbay can answer through an official channel ([07](07-approval-inbox.md)). |
| **Alert-only approval** | A permission prompt Switchbay can see but not answer (Antigravity CLI, Gemini CLI, Codex in `tui` fallback mode, generic). The UI offers only "Jump to pane". |
| **Codex app-server mode** | Default Codex integration: Switchbay owns one `codex app-server` per pane; the pane runs `codex --remote`; Switchbay attaches as a second client and can answer approvals ([05 §3.5](05-agent-adapters.md#35-app-server-client)). |
| **Handoff** | A file-based transfer of a task from a source session to a target agent in the same worktree ([08](08-handoff.md)). |
| **Handoff package** | `.switchbay/handoffs/<hof_id>/HANDOFF.md` plus `meta.json` in the worktree. |
| **Quota strip** | The top bar showing vendor-reported usage numbers, each labelled with its source ([11](11-quota-inventory-profiles.md)). |
| **Inventory** | Read-only listing of skills, plugins, MCP servers, hooks and instruction files each agent sees. |
| **Footprint check** | The zero-footprint self-check that hashes agent config surfaces before and after sessions ([11 §6](11-quota-inventory-profiles.md#6-zero-footprint-self-check)). |
| **Watch set** | The list of agent config files the footprint check hashes. |
| **ConPTY** | The Windows pseudoconsole API. Switchbay uses its own `DirectConptyBackend` with the bundled **OpenConsole** host (`conpty.dll` + `OpenConsole.exe`, passthrough mode) as primary and the inbox conhost as automatic fallback ([04 §1](04-session-host.md#1-dependencies-pinned)). |
| **OpenConsole** | Microsoft's open-source console host shipped in the NuGet package Microsoft.Windows.Console.ConPTY (MIT); forwards terminal queries to Switchbay in passthrough mode. |
| **node-direct launch** | Launching a recognised npm `.cmd` shim as `node.exe <script>` (or its target `.exe`) without cmd.exe ([04 §3.3](04-session-host.md#33-npm-and-cmd-shim-launch)). |
| **VT mirror** | The daemon-side terminal emulator (`vt100` crate) that tracks each session's screen for reattach and query answers. |
| **OSC 7501** | The Program Status Protocol (rev 0.4): programs report `idle|working|blocked|done|error` to the terminal. Only **root records** (no `id=`) change state; child records describe background work. |
| **Verification test (VT)** | A permanent CI or release test, ported from the research harnesses in `spikes/`, that guards an already-made decision ([14 §2](14-implementation-plan.md#2-verification-and-regression-tests)). |
| **Runtime self-check (SC)** | A check Switchbay runs on the user's machine, with an exact pass condition and an automatic fallback ([16](16-runtime-self-checks.md)). |

## 5. Non-negotiables (summary; details in the referenced docs)

1. No writes to `~/.claude`, `~/.claude.json`, `~/.codex`, `~/.gemini` (incl. Antigravity CLI's files), `C:\ProgramData\gemini-cli` or any agent config, ever, by default ([01 §7](01-product-spec.md#7-the-zero-footprint-guarantee)).
2. No auto-approve, no `--dangerously-skip-permissions`, `--dangerously-bypass-approvals-and-sandbox`, `--dangerously-bypass-hook-trust`, `--yolo`, `--approval-mode yolo`, `--approve-for-me`, `--permission-mode bypassPermissions|auto|dontAsk` injected by Switchbay ([07 §8](07-approval-inbox.md#8-security-rules)).
3. No telemetry, no network calls of Switchbay's own except the update check (which the user can turn off) ([12](12-security-privacy.md)).
4. No AI-generated text by Switchbay; handoff summaries come from the source agent only ([08](08-handoff.md)).
5. Status always names its source; when Switchbay does not know, it says `Unknown` ([06](06-state-machine.md)).
6. Sessions survive UI restarts and UI updates ([02 §5](02-architecture.md#5-lifecycle)).
7. Vendor-terms policy: unmodified vendor binaries, no credential access, profiles only via documented env vars, no account rotation, a human behind every approval ([12 §7](12-security-privacy.md#7-vendor-terms-policy-normative)).
