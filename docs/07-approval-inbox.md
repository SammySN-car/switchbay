# 07. Approval inbox

Related: [05 adapters](05-agent-adapters.md) (§2.7, §3.5, §4.6, §4A.7) · [06 state machine](06-state-machine.md) (locks) · [03 IPC](03-ipc-protocol.md) (`approval.*`, `Approval` type) · [12 security](12-security-privacy.md)

Crate: `sb-daemon::approvals` (broker), `sb-hookd` (held HTTP responses), `sb-adapters` (rendering decisions). UI: `approvals.rs`, `ui/inbox.rs` and `ui/approval.rs` in `app/native/src`.

## 1. Principles

1. **Only official channels.** An approval is answerable from Switchbay only when the agent offers a documented decision channel: Claude Code `PermissionRequest` hook output, Codex app-server `*/requestApproval` responses. Everything else is alert-only with **Jump to pane**. Switchbay never answers by typing keys into a pane (no screen-scraped `y`/`n`; brief wedge 2, D5).
2. **The native dialog is never lost.** When Switchbay does not decide (no UI attached, timeout, "answer in pane", daemon error), it returns *no decision* so the agent's own prompt takes over.
3. **Nothing persistent.** Switchbay never writes allow rules to a settings file and never changes permission modes. "Allow for session" uses session-scoped updates only (§3.4). Never `acceptWithExecpolicyAmendment`/`applyNetworkPolicyAmendment` (Codex); never destinations `localSettings|projectSettings|userSettings` (Claude); the only Claude `setMode` ever sent is the session-scoped `acceptEdits` of §3.4.
5. **A human decides.** Every answer comes from a click or key press in a focused Switchbay window ([12 §7](12-security-privacy.md#7-vendor-terms-policy-normative) rule 6). Agents whose prompts cannot be answered through an official channel (agy, Gemini CLI, Codex `tui` mode, generic) get alert-only cards.
4. **Every decision is audited** in `approvals` + `approval_events` ([10 §3](10-data-model.md#3-ddl-normative)) with who decided, how and when.

## 2. Approval lifecycle

```
           create (hook / app-server request)
                     │
                     ▼
                 pending ───────────────► withdrawn       (agent cancelled: Codex serverRequest/resolved by someone else
                 │  │  │                                    before we answered, or HTTP connection closed by Claude)
   user decides  │  │  └── timeout ─────► timeout_native  (inbox timeout reached → no decision)
                 │  └───── jump+answer ─► answered_in_pane (PostToolUse/PermissionDenied/serverRequest/resolved seen,
                 ▼                                          or user clicked "Answer in pane")
   allowed | allowed_session | denied | cancelled_turn
                     │
                     ▼ (channel write fails: connection gone)
                  expired
```

Statuses as in [03 §5](03-ipc-protocol.md#5-shared-types-normative-typescript-notation). Terminal statuses never change again; a second `approval.respond` gets `-32021 ApprovalAlreadyResolved`.

## 3. Claude Code flow

### 3.1 Sequence

```mermaid
sequenceDiagram
  participant C as claude.exe (pane)
  participant H as sb-hookd (127.0.0.1:port)
  participant B as Approval broker
  participant S as sb-state
  participant U as Switchbay UI
  C->>H: POST /v1/<nonce>/claude/PermissionRequest {tool_name, tool_input, permission_suggestions,...}
  H->>B: NewApproval(responder = held HTTP response)
  B->>S: Claim NeedsYou{permission} lock=apr_x
  B->>U: approval.created (+ toast if unfocused)
  Note over C: hold policy §3.5 (sequential-safe: ≤ 20 s, released on pane focus)
  U->>B: approval.respond {id, option: allow_once}
  B->>H: respond 200 {"hookSpecificOutput":{...,"decision":{"behavior":"allow"}}}
  H-->>C: HTTP 200
  B->>S: ApprovalResolved(allowed) → Working
  B->>U: approval.resolved
```

### 3.2 Card content

From the hook body: `tool_name`; a summary of `tool_input` (Bash: `command` and `description`; Edit/Write: `file_path` + diff stats from `old_string`/`new_string` or content length; WebFetch: `url`; MCP tools `mcp__<server>__<tool>`: server + tool + first 200 chars of JSON input); `cwd`; session name, agent, worktree, branch; `permission_suggestions` rendered as human text for the "Allow for session" button ("Allow `Bash(npm test:*)` for this session"). Full `tool_input` is expandable (max 64 KiB displayed; larger truncated with a note). Redaction ([12 §5](12-security-privacy.md#5-handling-the-users-data)) applies before display and storage.

### 3.3 Options

| Option | Offered when | Response body ([05 §2.7](05-agent-adapters.md#27-approval-channel)) |
|---|---|---|
| Allow once | always | `behavior: allow` |
| Allow for session | `permission_suggestions` contains at least one `addRules` entry | §3.4 |
| Deny | always | `behavior: deny` |
| Deny with message… | always | `behavior: deny`, `message` (≤ 1000 chars, plain text) |
| Cancel turn | always | `behavior: deny`, `message: "Cancelled from Switchbay"`, `interrupt: true` (hooks.md: "`interrupt` … If `true`, stops Claude") |
| Answer in pane | always | empty 200 now; focus the pane |

`AskUserQuestion` and `ExitPlanMode` never create an answerable card: the hook returns an empty 200 immediately and the card is alert-only `question` (they require `updatedInput` with the user's answers, which Switchbay does not collect; D7).

### 3.4 Allow for session

hooks.md "Permission update entries": `addRules` with `rules`, `behavior`, `destination`; destination `session` = "in-memory only, discarded when the session ends". `permission_suggestions` contains entries Claude would show as "always allow" options, typically with `destination: localSettings`.

Algorithm:

1. Take the suggestion at `suggestionIndex` if given, else the **first** suggestion with `type == "addRules"` and `behavior == "allow"`.
2. Copy it and set `destination = "session"`. Drop every other key we do not know.
3. Respond `{"behavior":"allow","updatedPermissions":[<copy>]}`.
4. Never forward `setMode`, `addDirectories`, `replaceRules`, `removeRules`, `removeDirectories` suggestions.

Example: suggestion `{"type":"addRules","rules":[{"toolName":"Bash","ruleContent":"npm test:*"}],"behavior":"allow","destination":"localSettings"}` becomes `{"type":"addRules","rules":[{"toolName":"Bash","ruleContent":"npm test:*"}],"behavior":"allow","destination":"session"}`.

Additional rules ([claude-code-notes.md, updatedPermissions](../research_notes/Unknowns%20resolution/claude-code-notes.md#u-12-updatedpermissions-shape-and-destinations)):

5. For MCP tools (`tool_name` starts with `mcp__`) delete `ruleContent` from each rule (the rule is the whole tool).
6. If the suggestions contain no `addRules`/`allow` entry and the tool is Edit-type (`Edit`, `Write`, `MultiEdit`, `NotebookEdit`), the button sends exactly `{"type":"setMode","mode":"acceptEdits","destination":"session"}` and is labelled "Accept edits for this session". No other `setMode` is ever sent.
7. Self-check SC-C05: if the next identical call in the session still produces a `PermissionRequest`, "Allow for session" is hidden for that Claude version.

### 3.5 Hold policy and timeouts

Whether Claude renders its native dialog while a `PermissionRequest` hook is still pending is not guaranteed by its docs ([claude-code-notes.md, PermissionRequest vs the native dialog](../research_notes/Unknowns%20resolution/claude-code-notes.md#u-11-s-05-permissionrequest-http-hook-vs-the-native-dialog)), so the broker uses a policy that is correct either way:

- **Sequential-safe hold (default, and whenever `permissionDialogConcurrent` is `false` or `null` for the version, SC-C04):** hold the request for at most `approvals.sequential_hold_s` (default **20**, range 5–60). Release it earlier with an **empty 200** (no decision) as soon as the user focuses that session's pane or types into it; the triggering keystroke is swallowed so it cannot answer the dialog that appears next. After release the card shows "Answer in pane" and stays visible for 10 min; status `timeout_native` (reason `released_focus` or `released_timeout`).
- **Concurrent hold** (only when SC-C04 has set `permissionDialogConcurrent = true` for the version): hold up to `approvals.timeout_s` while the native dialog is also live.
- Inbox timeout `approvals.timeout_s` (default 120, range 15 to 600). At expiry: empty 200 → `timeout_native`; card stays visible as "Answer in pane" for 10 min.
- **Answered in pane** while held is detected by any of: (a) Claude closes the HTTP connection; (b) `PostToolUse`/`PostToolUseFailure` with the same `tool_name` + input hash; (c) `PermissionDenied`, `UserPromptSubmit` or `Stop` for the session; (d) with the hold in effect, the dialog text (`Do you want to proceed?`) disappears from the screen for > 1 s. → respond empty 200, status `answered_in_pane`.
- Claude hook `timeout` = `approvals.timeout_s + 30` so Claude never times out first (a timed-out hook is "canceled, no decision", hooks.md, which is equivalent, but we want our own status recorded).
- If no Switchbay UI window is attached (`daemon.subscribe` to `approvals`) when the request arrives: empty 200 within 50 ms (no waiting on an invisible inbox), card recorded as `timeout_native` with reason `no_ui`. Configurable: `approvals.hold_without_ui = false`.

## 4. Codex flow

`app_server` mode only ([05 §3.5](05-agent-adapters.md#35-app-server-client)); answerable since v0.1 (DECISIONS M4). Evidence: [codex.md, second-client approvals and TUI dismissal](../research_notes/Unknowns%20resolution/codex.md#u-01-can-a-second-app-server-client-receive-and-answer-approvals-for-a-thread-the-tui-is-driving).

| Request | Card | Options → response `{"decision": …}` |
|---|---|---|
| `item/commandExecution/requestApproval` | `command`, `cwd`, `reason`, `networkApprovalContext`, `kind` | Allow once → `accept`; Allow for session → `acceptForSession` (not for `kind:"writeStdin"`); Deny → `decline`; Cancel turn → `cancel`; Answer in pane → no response, focus pane |
| `item/fileChange/requestApproval` | `reason`, `grantRoot`, file list from preceding `item/started` fileChange item | same mapping |
| `item/permissions/requestApproval`, `item/tool/requestUserInput`, `mcpServer/elicitation/request` | summary | alert-only (Jump to pane) |

"Deny with message" is not offered for Codex (decision enums have no message field).

Both clients (the pane's TUI and Switchbay) receive the request; **the first answer wins** and later answers are dropped by the server. Every subscriber then receives `serverRequest/resolved {threadId, requestId}`: if Switchbay answered, the card is already `allowed|…`; otherwise the card closes as `answered_in_pane`. The TUI dismisses its own overlay on `serverRequest/resolved` (SC-X08 checks this and shows "Codex still shows a prompt in the pane — press Esc there" if not).

Timeout: at expiry Switchbay simply does not respond; the TUI still shows its own prompt and the card becomes "Answer in pane". Routing and apply failures switch to alert-only automatically (SC-X06/SC-X07, [16 §4](16-runtime-self-checks.md#4-codex)).

## 5. Alert-only approvals (Codex tui, Antigravity CLI, Gemini CLI, generic)

Created from `NeedsYou{permission|question}` claims without a lock (OSC 7501 `blocked`, OSC 9, Gemini `Notification(ToolPermission)` with `message`/`details` or title `✋  Action Required`, agy title-relay `tool_confirmation_pending`, Claude folder-trust prediction, heuristic). Card shows source label, message text if any, and **Jump to pane** only. Resolved automatically when the session leaves `NeedsYou` (status `answered_in_pane`).

## 6. Races

| Race | Handling |
|---|---|
| User answers in the native dialog while the hook is pending (Claude) | Claude continues; the HTTP request may stay open until our timeout. Detection: next `PostToolUse`/`PostToolUseFailure`/`PermissionDenied`/`UserPromptSubmit`/`Stop` for the session while `apr` pending → respond empty 200 (ignored by Claude), status `answered_in_pane`. Also if OSC 7501 or the session registry reports `working` > 2 s after the request, or the connection closes (§3.5 (a)–(d)). |
| User clicks in Switchbay and in the pane at the same time | Claude takes whichever comes first; we record ours as decided; if the following hook stream contradicts (e.g. `PermissionDenied` after our allow) we append an `approval_events` row `conflict` and show a small warning on the card. |
| Two UI windows respond | Broker serialises: first `approval.respond` wins, second gets `-32021`. |
| Hook connection closed by Claude (session ended, Ctrl+C) | Responder detects closed socket → `withdrawn`. |
| Daemon restarts with pending approvals | Hook connections die with the daemon; Claude treats connection failure as a non-blocking error and shows its native dialog. Pending rows are marked `expired` at next start. |
| Parallel requests in one session (subagents) | Each gets its own card; ordering by `created_at`; lock set holds all. |
| Codex request answered by TUI first | `serverRequest/resolved` → `answered_in_pane`. |
| Codex request answered by Switchbay and the TUI at the same moment | The server keeps the first; the loser's answer is dropped; the card shows the result reported by `serverRequest/resolved` timing (ours if our response was sent first, else `answered_in_pane`). |

## 7. Inbox UI rules

Summary; the full screen is in [09 §5](09-monitor-ui.md#5-approval-inbox).

- Inbox panel lists pending cards across all sessions, oldest first; badge count in the title bar and tray icon.
- Keyboard: `A` allow once, `S` allow for session, `D` deny, `M` deny with message, `X` cancel turn, `J` jump to pane, `↑/↓` move. Single-key actions work only when the inbox has focus. A decision cannot be undone once sent, so there is no Undo; instead each new card has a 400 ms arming delay after it appears (clicks and keys ignored) so a card that pops up under the cursor is not approved by accident.
- History tab: `approval.history` with filters (session, agent, status, date).

## 8. Security rules

1. Approve actions require a focused Switchbay window and an explicit user gesture (click or key). No API, CLI or automation can approve; `approval.respond` is accepted only from a UI connection that has `clientKind: "ui"` in `daemon.hello` **and** carries `gestureAt` (epoch ms of the user's click or key press, [03 §6.18](03-ipc-protocol.md#618-approvalrespond)); the daemon rejects it if older than 5 s (defence against a compromised renderer script looping approvals is limited, but this blocks programmatic callers using the pipe token alone).
2. No auto-approve rules, no "approve all", no YOLO modes (DECISIONS out of scope). The forbidden-argument list ([05 §1](05-agent-adapters.md#1-the-agentadapter-trait)) prevents launching agents in bypass modes.
3. Decisions never persist outside the agent session (§1.3).
4. The hook receiver accepts only the current run's nonce path, `Host: 127.0.0.1:<port>`, no `Origin` header, body ≤ 1 MiB, from loopback ([12 §3.2](12-security-privacy.md#32-hook-receiver)).
5. Card text is rendered as plain text (no HTML/Markdown) to prevent injection from tool inputs.
6. Long-press or hold is not required, but "Allow for session" on Bash rules with wildcards (`*`) shows the rule text in bold before enabling the button.

## 9. Tests

- UT-APR-01 suggestion rewrite (§3.4) incl. ignoring setMode.
- IT-APR-02 fake Claude hook client (sb-testkit `fake-claude-hooks`) posts PermissionRequest; UI-less → empty 200 in < 50 ms.
- IT-APR-03 with test UI client: allow once / session / deny / message / cancel bodies match fixtures byte for byte.
- IT-APR-04 timeout → empty 200 at T; state returns per 06 V18. Sequential hold: empty 200 at 20 s, and immediately on pane focus with the keystroke swallowed.
- IT-APR-05 race: PostToolUse arrives while pending → answered_in_pane.
- IT-APR-06 fake Codex app-server (WebSocket over unix socket and ws) sends both approval methods; decisions mapped; `writeStdin` has no session option; `serverRequest/resolved` closes the card as ours or `answered_in_pane`; `item/permissions/requestApproval` is never answered.
- E2E-APR-07 (unit test in `app/native`) card keyboard arming delay.
