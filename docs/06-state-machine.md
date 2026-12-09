# 06. Session state machine

Related: [05 adapters](05-agent-adapters.md) (which signals produce which claims) · [03 IPC](03-ipc-protocol.md) (`StateInfo`) · [09 UI](09-monitor-ui.md) (chips)

Crate: `sb-state` (pure, no I/O, no clock reads: time is an input). The engine is deterministic so that golden tests ([§9](#9-golden-test-format)) fully specify it.

## 1. States

| State | Meaning (user-facing) | Chip colour token | Attention? |
|---|---|---|---|
| `Starting` | Process launched; no status signal yet | `--sb-state-starting` (grey) | no |
| `Working` | The agent is running a turn or tool on its own | `--sb-state-working` (blue, animated) | no |
| `NeedsYou{permission}` | An approval is waiting | `--sb-state-needs` (amber) | **yes** |
| `NeedsYou{question}` | The agent asked something, a dialog or elicitation is open, or it waits for Enter | amber | **yes** |
| `NeedsYou{auth}` | Login or credential problem only you can fix | amber | **yes** |
| `Idle` | At rest, waiting for your next instruction, and you have seen the result | `--sb-state-idle` (neutral) | no |
| `Done` | Finished a turn **while you were not looking**; result unseen | `--sb-state-done` (green, bold) | soft |
| `Error{kind}` | The turn ended with an error (rate limit, API, billing, …) | `--sb-state-error` (red) | **yes** until seen |
| `Unknown` | Switchbay has no trustworthy signal | `--sb-state-unknown` (striped grey) | no |
| `Exited` | The agent process ended (exit code shown) | `--sb-state-exited` (dim) | no |

`NeedsYou` and `Error` drive "Jump to next waiting" (FR-205) and toasts (FR-206).

## 2. Inputs

### 2.1 Claims

Adapters ([05](05-agent-adapters.md)) convert signals into claims:

```rust
pub struct StateClaim {
    pub session: SessionId,
    pub run: RunId,
    pub state: ClaimedState,      // Starting | Working | NeedsYou(kind) | Idle | Done | Error(kind) | Unknown | Exited(code)
    pub source: Source,           // hook | app_server | status_cmd | agents_json | title | osc7501 | osc9 | osc777 | bell | heuristic | process | user | daemon
    pub at: Millis,               // receive time (daemon monotonic clock mapped to epoch)
    pub detail: Option<String>,   // ≤ 200 chars, plain text
    pub lock: Option<LockId>,     // Some(apr_…) when the claim is backed by a pending approval
    pub expires_at: Option<Millis>, // hints (osc9, bell, heuristic) carry an expiry
}
```

### 2.2 Other engine inputs

| Input | From | Effect |
|---|---|---|
| `RunStarted{run, at}` | session manager | reset claims; state `Starting(process)` |
| `ApprovalResolved{lock, outcome, at}` | approval broker | release lock; see §4.4 |
| `Activity{at}` | VT pipeline (any output byte, throttled to 1/s) | refreshes freshness (§6) |
| `UserInput{at}` | IPC (TERM_INPUT on a focused stream) | `Done → Idle`; `Error.seen = true` |
| `Focus{session|None, at}` | IPC `ui.focus` | marks `seen` for `Done` claims arriving while focused (§4.5) |
| `MarkSeen{at}` | IPC `session.markSeen` | `Done → Idle(user)`; `Error.seen = true` |
| `Tick{now}` | 1 s timer | timeouts (§6) |

## 3. Source priority

| Source | Priority | Can be overridden by a newer lower-priority claim? (§4.2) |
|---|---|---|
| `process` (exit) | 100 | never (terminal for the run) |
| `user` | 90 | only affects Done/Error seen-ness (§4.5) |
| `hook` | 80 | yes, unless locked |
| `app_server` | 80 | yes, unless locked |
| `status_cmd` | 60 | yes (agy title-command relay, [05 §4A.5](05-agent-adapters.md#4a5-status-sources-and-mapping)) |
| `agents_json` | 60 | yes (Claude `sessions/<pid>.json` registry, else `claude agents --json`) |
| `title` | 55 | yes (Gemini window-title prefixes, [05 §4.4.1](05-agent-adapters.md#441-window-title-rules-normative)) |
| `osc7501` | 50 | yes (root records only; child records with `id=` never produce claims) |
| `osc9`, `osc777` | 30 | — (hints; expire) |
| `bell` | 20 | — (hint; expires) |
| `heuristic` | 10 | — (expires) |
| `daemon` | 5 | `Starting→Unknown` timeouts and the Claude folder-trust claim (SC-C08) |

Rationale: structured channels first; OSC 7501 is a real program report but carries less detail; notifications are one-shot events, not state (OSC 7501 spec "Relationship to other sequences"); heuristics last and always labelled (brief, wedge 1).

## 4. Resolution algorithm (normative)

The engine keeps, per session, `claims: Map<Source, StateClaim>` (latest claim per source), `locks: Set<LockId>`, `seen: bool`, `focused: bool`, `last_activity: Millis`, `effective: StateInfo`.

On every input, it updates its fields and recomputes `effective` with `resolve(now)`:

```
resolve(now):
  if claims[process] exists → return Exited(claims[process])            # 4.1
  live = { c in claims.values() : not expired(c, now) }
  if live is empty → return (Starting if now - run_start < starting_timeout else Unknown(daemon))
  best = max(live, by (priority(c.source), c.at))
  # 4.2 newer-lower override
  for c in live sorted by c.at desc:
      if priority(c.source) >= 50 and priority(c.source) < priority(best.source)
         and c.at > best.at + override_grace_ms
         and best.lock is None:
            best = c; break
  # 4.3 locks
  if locks non-empty and best.state is not NeedsYou:
      best = the newest live claim with lock in locks   # pending approval keeps NeedsYou
  state = map(best)
  # 4.5 seen handling
  if state == Done and (focused at best.at or seen_after(best.at)) → state = Idle (source = best.source, seen = true)
  # 6 staleness
  if state == Working and now - max(best.at, last_activity) > working_unknown_after_ms → Unknown(daemon, detail="no signal for N min")
  return state
```

### 4.1 Exited is terminal for a run

A `process` claim ends the run. All later claims for the same `run` are ignored (late `SessionEnd` hooks, trailing OSC). A new run (resume) starts again at `Starting`.

### 4.2 Newer lower-priority override

A claim from a source with priority ≥ 50 (`status_cmd`, `agents_json`, `title`, `osc7501`) that is newer than the best claim by more than `override_grace_ms` (default **2000 ms**) wins, unless the best claim is locked. This covers real cases where the structured channel is silent:

- Claude interrupt (Esc / Ctrl+C): no `Stop` hook ("Does not run if the stoppage occurred due to a user interrupt", hooks.md), but OSC 7501 reports `idle` (the spec says programs report `idle` when the user interrupts) and `agents_json` reports `idle`.
- Codex in `tui` mode has no structured channel at all, so OSC 7501 is the best source anyway.
- Gemini cancel: `AfterAgent` does not fire, but the title turns to `◇  Ready` (source `title`), which overrides the hook's `Working` after the grace period.
- agy: an OSC 7501 `working` that arrives > 2 s after a `status_cmd` `NeedsYou{permission}` means the user answered in the pane.

Hints (`osc9`, `osc777`, `bell`, `heuristic`, priority < 50) never override a higher source; they only matter when nothing better exists.

### 4.3 Locks (pending approvals)

A `NeedsYou{permission}` claim created together with an answerable approval (Claude `PermissionRequest`, Codex `requestApproval`) carries `lock = apr_id`. While any lock is held, the effective state is `NeedsYou` regardless of other claims. Rationale: IT #1466 / Herdr #3871 show "permission shown as idle"; an open approval is a fact, not an inference.

### 4.4 Releasing a lock

On `ApprovalResolved{lock, outcome}`:

| Outcome | Synthetic claim added (source = the approval's channel, `at` = resolve time) |
|---|---|
| allowed / allowed_session | `Working` |
| denied (no interrupt) | `Working` (the agent continues the turn) |
| cancelled_turn (deny + interrupt) | `Idle` |
| timeout_native / answered_in_pane / withdrawn | no synthetic claim (the native dialog or the agent now decides; the next real signal wins). If no claim arrives within 1 s, the previous `NeedsYou` claim **from the same source without lock** remains, which is correct: the native dialog is still open. |
| expired (agent connection closed) | none |

### 4.5 Done vs Idle (seen-ness)

- `Done` means "finished while you were not looking" (Herdr's and Claude agent view's taxonomy, brief strength #1).
- If the session is focused in a foreground Switchbay window when the `Done` claim arrives, it is shown as `Idle` immediately (`seen = true`).
- Otherwise `Done` stays until `UserInput` on that session, `MarkSeen`, or a new `Working` claim.
- `Error` stays `Error` after it is seen (`seen = true` removes it from the attention set but not the chip colour) until a new `Working` or `Idle` claim arrives.

### 4.6 NeedsYou kinds

When several live claims are `NeedsYou` with different kinds, precedence is `auth > permission > question`.

## 5. Transition table

`*` = any non-Exited state. Sources in brackets are typical, not exclusive.

| From | Event (claim / input) | To | Notes |
|---|---|---|---|
| (none) | `RunStarted` | Starting | source `process` |
| Starting | `SessionStart` hook / OSC `idle` / agents.json idle / app-server `idle` | Idle | first prompt not yet sent |
| Starting | any `Working` claim | Working | e.g. launched with an initial prompt |
| Starting | OSC `blocked` (Codex child records `startup/trust`/`startup/hooks` before any root record, [05 §3.4](05-agent-adapters.md#34-status-mapping)) | NeedsYou{permission} | |
| Starting | Claude folder predicted untrusted (SC-C08) and no hook for 2 s, or OSC root `blocked` | NeedsYou{question} | source `daemon`; alert-only card; cleared by the first hook |
| Starting | Gemini trust relaunch: `SessionEnd{exit}` then `SessionStart` with the same `session_id`, no PTY exit | Idle | `SessionEnd` is timeline only |
| Starting | `Tick` with no claim for `starting_timeout_s` (20 s) | Unknown | source `daemon`, detail "no status signal yet" |
| Unknown | any claim with priority ≥ 10 | per claim | |
| Idle / Done / Error | `UserPromptSubmit` / `BeforeAgent` / OSC `working` / app-server active / heuristic activity | Working | heuristic only if no better source exists |
| Working | `PermissionRequest` hook / app-server `item/commandExecution/requestApproval` or `item/fileChange/requestApproval` | NeedsYou{permission} (locked) | |
| Working | `PermissionRequest` with AskUserQuestion/ExitPlanMode; `Notification` elicitation/agent_needs_input; OSC `blocked:kind=question`; app-server `waitingOnUserInput` | NeedsYou{question} | not locked (alert-only) |
| Working | Gemini `Notification(ToolPermission)` or title `✋  Action Required`; agy `tool_confirmation_pending`; OSC `blocked:kind=permission` without hook approval | NeedsYou{permission} | not locked |
| * | `StopFailure(authentication_failed|oauth_org_not_allowed)`; OSC `blocked:kind=auth` | NeedsYou{auth} | |
| NeedsYou{auth} | `Notification(auth_success)` | Idle | |
| NeedsYou (locked) | `ApprovalResolved` (Switchbay answer, or Codex `serverRequest/resolved` for a request answered in the TUI → `answered_in_pane`) | per §4.4 | |
| NeedsYou (unlocked) | `PostToolUse` / `AfterTool` / OSC `working` / app-server active without flags | Working | |
| Working | `Stop` hook (no background tasks) / `AfterAgent` / Gemini title `◇  Ready` / agy title `idle` / OSC `done` / app-server `turn/completed` or `idle` after active | Done (or Idle if focused) | |
| Working | `Stop` with `background_tasks` non-empty | Working | detail "background tasks: N" |
| Working | OSC `idle` newer than hook `Working` by > 2 s | Idle | interrupt case (§4.2) |
| Working | `StopFailure(rate_limit)` | Error{rate_limit} | handoff trigger ([08 §2](08-handoff.md#2-triggers)) |
| Working | `StopFailure(other)` / OSC `error` / app-server `systemError` | Error{kind} | |
| Error{rate_limit} | `Notification(quota_auto_resume_fired)` | Working | Claude continued after the reset |
| Working | `Tick`: no claim and no output activity for `working_unknown_after_s` (600 s) | Unknown | detail "no signal for 10 min" |
| Done | `UserInput` / `MarkSeen` | Idle | source `user` |
| * | process exit | Exited | terminal for the run |
| Exited | `session.resume` → `RunStarted` | Starting | |

## 6. Timeouts and freshness (defaults, all in `config.toml [state]`)

| Key | Default | Meaning |
|---|---|---|
| `starting_timeout_s` | 20 | Starting → Unknown if nothing arrives |
| `override_grace_ms` | 2000 | §4.2 |
| `hint_ttl_s` | 30 | `osc9`/`osc777`/`bell` claims expire |
| `heuristic_working_ttl_ms` | 1500 | heuristic `Working` expires without new output |
| `heuristic_quiet_ms` | 3000 | quiet time before heuristic prompt matching |
| `working_unknown_after_s` | 600 | Working with no claim and no output → Unknown |
| `stale_badge_after_s` | 120 | UI shows "stale" (no new claim, but still trusted) |
| `approval_unlock_settle_ms` | 1000 | §4.4 |

## 7. Provenance recording

- Every claim is appended to `state_claims` ([10 §3](10-data-model.md#3-ddl-normative)) with `accepted` = whether it changed or confirmed the effective state.
- Every effective change is appended to `state_transitions` with `from`, `to`, `source`, `claim_id`, `reason` (`claim`, `override`, `lock`, `unlock`, `timeout`, `seen`, `exit`).
- `session.get` returns the last 20 claims (`stateHistory`); the chip tooltip shows the last 5.
- Retention follows [10 §5](10-data-model.md#5-retention).

## 8. Test vectors

Times in ms from run start. `H`=hook, `A`=app_server, `S`=status_cmd, `J`=agents_json, `T`=title, `O`=osc7501, `N`=osc9, `B`=bell, `X`=heuristic, `P`=process, `U`=user, `D`=daemon.

| # | Agent | Inputs (t: source claim) | Expected effective after last input |
|---|---|---|---|
| V01 | claude | 0 RunStarted | Starting(P) |
| V02 | claude | 0 RunStarted; 900 H Idle(SessionStart) | Idle(H) |
| V03 | claude | 0 RunStarted; 20000 Tick | Unknown(D) |
| V04 | claude | V02; 5000 H Working(UserPromptSubmit); 5040 O Working | Working(H) |
| V05 | claude | V04; 9000 H NeedsYou{permission} lock=apr1; 9030 O NeedsYou{permission} | NeedsYou{permission}(H) locked |
| V06 | claude | V05; 9500 O Working | NeedsYou{permission}(H) (locked; override blocked) |
| V07 | claude | V05; 12000 ApprovalResolved(apr1, allowed) | Working(H synthetic) |
| V08 | claude | V07; 15000 H Done(Stop, bg=[]) ; unfocused | Done(H), seen=false |
| V09 | claude | V08; 16000 UserInput | Idle(U) |
| V10 | claude | V08 but focused at 15000 | Idle(H), seen=true |
| V11 | claude | V04; 8000 user presses Esc (no hook); 8100 O Idle | Idle(O) via override (8100 > 5000+2000) |
| V12 | claude | V04; 5500 O Idle | Working(H) (not newer by grace) |
| V13 | claude | V04; 9000 H Working(Stop, bg=[shell]) | Working(H) detail "background tasks: 1" |
| V14 | claude | V04; 9000 H Error{rate_limit}(StopFailure) | Error{rate_limit}(H) |
| V15 | claude | V14; 40000 H Working(quota_auto_resume_fired) | Working(H) |
| V16 | claude | V04; 9000 H NeedsYou{auth}(StopFailure authentication_failed); 30000 H Idle(auth_success) | Idle(H) |
| V17 | claude | V04; 9000 H NeedsYou{question}(PermissionRequest AskUserQuestion, no lock); 9200 O NeedsYou{question} | NeedsYou{question}(H) |
| V18 | claude | V05; 10000 ApprovalResolved(apr1, timeout_native) | NeedsYou{permission}(O) (native dialog still open) |
| V19 | claude | V05; 9800 H Working(PostToolUse) ; ApprovalResolved(apr1, answered_in_pane) at 9800 | Working(H) |
| V20 | claude | V04; 9000 J NeedsYou{permission} | NeedsYou{permission}(J) (J newer than H by > 2 s) |
| V21 | claude | V04; 6000 J Idle | Working(H) (not newer by grace: 6000 < 7000) |
| V22 | codex(tui) | 0 RunStarted; 700 O NeedsYou{permission} (startup/trust) | NeedsYou{permission}(O) |
| V23 | codex(tui) | V22; 4000 O Idle; 6000 O Working; 9000 N NeedsYou{permission}; 9010 O NeedsYou{permission} | NeedsYou{permission}(O) |
| V24 | codex(tui) | 6000 O Working; 20000 O Done (unfocused) | Done(O) |
| V25 | codex(app) | 1000 A Idle; 3000 A Working; 5000 A NeedsYou{permission} lock=apr2 | NeedsYou{permission}(A) locked |
| V26 | codex(app) | V25; 7000 ApprovalResolved(apr2, cancelled_turn) | Idle(A synthetic) |
| V27 | gemini | 800 H Idle(SessionStart); 3000 H Working(BeforeAgent); 6000 H NeedsYou{permission}(Notification) | NeedsYou{permission}(H) unlocked |
| V28 | gemini | V27; 9000 H Done(AfterAgent) unfocused | Done(H) |
| V29 | gemini | V27 with tool_hooks; 7000 H Working(AfterTool) | Working(H) |
| V30 | generic | 0 RunStarted; 1000 X Working (expires 2500); 4000 Tick | Starting(P): no live claim and 4000 < starting timeout |
| V31 | generic | 1000 X Working; 25000 Tick (no output since 1000) | Unknown(D) |
| V32 | generic | 1000 X Working; 3000 X NeedsYou{permission} (prompt pattern); 4000 B NeedsYou{question} | NeedsYou{question}(B): bell (20) outranks heuristic (10) |
| V33 | any | Working(H) at 1000; no claims, output activity every 30 s until 900000 | Working(H) stale badge after 120 s, never Unknown |
| V34 | any | Working(H) at 1000; no claims and no output until 601001 | Unknown(D) |
| V35 | any | Working(H) at 1000; 2000 P Exited(0); 2500 H Idle(SessionEnd) | Exited(P) |
| V36 | claude | NeedsYou{permission}(H, lock apr1) at 9000; NeedsYou{auth}(O) at 9500 | NeedsYou{auth}(O): the lock forces NeedsYou, kind precedence auth > permission picks the kind; the approval card stays pending |
| V37 | claude | V08 (Done unfocused); 17000 MarkSeen | Idle(U) |
| V38 | claude | Error{api}(H) at 9000 unfocused; 10000 UserInput | Error{api}(H), seen=true |
| V39 | claude | 0 RunStarted; 2000 D NeedsYou{question} (folder trust predicted, no hook yet) | NeedsYou{question}(D) |
| V40 | claude | V39; 9000 H Idle(SessionStart) | Idle(H) |
| V41 | codex(app) | V25; 6500 ApprovalResolved(apr2, answered_in_pane) (TUI answered; `serverRequest/resolved`); 6600 A Working | Working(A) |
| V42 | codex(app) | V25; 6000 ApprovalResolved(apr2, allowed) | Working(A synthetic) |
| V43 | agy | 0 RunStarted; 1500 S Idle | Idle(S) |
| V44 | agy | V43; 4000 S Working; 4050 O Working; 7000 S NeedsYou{permission} (tool_confirmation_pending) | NeedsYou{permission}(S) unlocked |
| V45 | agy | V44; 9500 O Working | Working(O) via override (9500 > 7000+2000; not locked) |
| V46 | agy | V44; 12000 S Done (idle after working) unfocused | Done(S) |
| V47 | gemini | 800 H Idle(SessionStart); 3000 T Working; 6000 T NeedsYou{permission}; 6300 H NeedsYou{permission}(Notification) | NeedsYou{permission}(H) |
| V48 | gemini | 800 H Idle; 3000 H Working(BeforeAgent); 3300 T Working; 8000 T Done (`◇  Ready` after cancel, no AfterAgent) unfocused | Done(T) via override |
| V49 | gemini | 3000 H Working(BeforeAgent); 4000 T Done | Working(H) (not newer by grace) |
| V50 | codex(tui) | 6000 O Working; 9000 N NeedsYou{permission} | Working(O): hints never override a source ≥ 50 |

V30, V32 and V36 state their reason because they are the subtle cases; the golden files contain only the final values.

### 8.1 Adapter-level vectors (raw signal → claims)

These run through adapter + engine (`crates/sb-adapters/tests/vectors/`) and pin the parsing rules of the new sources.

| # | Agent | Raw input | Expected adapter output |
|---|---|---|---|
| V51 | claude | `ESC]7501;state=working:id=bg1:app=claude-code ESC\` after a root `working` | no claim; detail "background tasks: 1" |
| V52 | claude | `ESC]7501;state=blocked:kind=permission:msg=QmFzaDogbHM:app=claude-code ESC\` (root, unpadded base64) | NeedsYou{permission}(O) detail "Bash: ls" |
| V53 | claude | `sessions/<pid>.json` with `pid` ≠ our child PID | no claim; capability `sessionsFile=false` (SC-C06) |
| V54 | claude | `sessions/<pid>.json` `{"pid":<ours>,"sessionId":"<ours>","status":"waiting","waitingFor":"permission prompt"}` | NeedsYou{permission}(J) |
| V55 | any | `ESC]9;4;1;50 BEL` | Effect `Progress(50)`; no claim |
| V56 | gemini | title `"✋  Action Required (repo)"` + spaces to 80 columns | NeedsYou{permission}(T) |
| V57 | gemini | title `"Gemini CLI (repo)"` | no claim; capability `titleSignal=unavailable` |
| V58 | gemini | title `"⏲  Working… (repo)"` | Working(T) detail "shell running silently" |
| V59 | agy | title JSON `{"agent_state":"idle","subagents":[{"status":"running"}]}` after `working` | Working(S) detail "background: 1" |
| V60 | agy | title JSON containing `"email":"…"` | forwarded payload has no `email` key; stored nothing |
| V61 | codex(app) | `serverRequest/resolved {threadId, requestId:0}` for a pending request Switchbay did not answer | `ResolveApprovalExternally(answered_in_pane)` |
| V62 | codex | `ESC]7501;state=blocked:kind=permission:id=startup/trust:app=codex BEL` before any root record | NeedsYou{permission}(O) detail "Codex startup dialog: trust/hooks"; the same record after a root record → no claim |

## 9. Golden test format

`crates/sb-state/tests/golden/<vector>.yaml`, run by `cargo test -p sb-state golden`:

```yaml
name: V11 claude interrupt resolved by osc7501 idle
agent: claude
config: { override_grace_ms: 2000, starting_timeout_s: 20 }
steps:
  - { t: 0,    input: run_started }
  - { t: 900,  input: claim, source: hook,    state: idle,    detail: SessionStart }
  - { t: 5000, input: claim, source: hook,    state: working, detail: UserPromptSubmit }
  - { t: 5040, input: claim, source: osc7501, state: working }
  - { t: 8100, input: claim, source: osc7501, state: idle }
expect:
  state: idle
  source: osc7501
  seen: true
  transitions: [starting, idle, working, idle]
```

Additionally, adapter-level golden tests feed recorded raw inputs (hook JSON bodies, OSC byte streams, app-server JSON lines) from `crates/sb-adapters/tests/fixtures/<agent>/<scenario>/` through adapter + engine and compare the transition list. Fixtures are built from the payloads recorded in the research notes ([claude-code-notes.md](../research_notes/Unknowns%20resolution/claude-code-notes.md), [codex.md](../research_notes/Unknowns%20resolution/codex.md), [gemini.md](../research_notes/Unknowns%20resolution/gemini.md), [antigravity.md](../research_notes/Unknowns%20resolution/antigravity.md)) and refreshed per agent release during VT-16.
