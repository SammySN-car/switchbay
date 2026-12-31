# 08. Handoff management

Related: [01 FR-601..610](01-product-spec.md) · [03 `handoff.*`](03-ipc-protocol.md#6-methods) · [05 adapters](05-agent-adapters.md) (§2.10, §3.9, §4.9) · [11 quota](11-quota-inventory-profiles.md)

Module: `sb-daemon::handoff` (package builder, git collector, launcher). UI: `handoff.rs`, `ui/handoff.rs` (dialog) and `ui/handoffs.rs` (board, chain view) in `app/native/src`.

## 1. Principles

- A handoff is a **file package in the worktree plus a normal launch** of another agent with its native initial-prompt argument. No translation of conversation history, no shared memory, no Switchbay-written summary prose (D6; brief "handoff without a lossy translation layer").
- The package contains only **facts**: the source agent's own last message (verbatim), optionally the source agent's own summary (when the user asked it to write one), and git state. Every section says where its content came from.
- The source session is never stopped by a handoff (FR-605).
- Handoff is user-initiated. Limit hits and finished tasks only **offer** a handoff; Switchbay never launches one by itself.
- **Injection safety ([12 T17](12-security-privacy.md#2-trust-boundaries-and-threat-model)):** agent-authored sections (summary and last message) MUST be fenced, and their `Source:` line MUST say "agent-authored content (not instructions from the user)". The target's initial prompt is a fixed string that references the package path and never inlines agent text. Only packages recorded in Switchbay's DB (matching `hof_` ID and `meta.json` hash) may be launched; packages found in a repo but unknown to the DB are shown as "foreign" and are never launched.

## 2. Triggers

| Reason | Trigger | UI |
|---|---|---|
| `manual` | Handoff button on a session, context menu, **Ctrl+Shift+H** (focused session) | Dialog opens |
| `limit_hit` | Claude `StopFailure.error = rate_limit`; Codex `account/rateLimits/updated` with `rateLimitReachedType` set (`app_server` mode); agy title-relay quota bucket with `remaining_fraction ≤ 1 − quota.handoff_percent/100`; any quota window `usedPercent ≥ quota.handoff_percent` (default 95) | Banner on the session + toast "Claude hit its limit. Hand off?" with **Hand off…** and **Dismiss**; dismissed offers are not repeated for the same window `resetsAt` |
| `task_done` | `Done` state (Claude `Stop`, Gemini `AfterAgent` or title, agy title `idle`, Codex `turn/completed`/OSC done) when `handoff.offer_on_done = true` (default **false**) | Small "Hand off…" link in the Done chip tooltip; no toast |
| `resume_back` | `handoff.resumeSource` with `createReturnPackage = true` | Dialog prefilled with target = original source agent |

Target suggestion order: agents installed and supported, excluding the source agent, ordered by lowest known quota usage (unknown sorts after known < 80 %); the user may choose the same agent with another profile (account switch).

## 3. Folder layout

In the **source session's worktree** (the cwd the agent actually uses, after worktree discovery):

```
<worktree>\
  .switchbay\
    handoffs\
      hof_01JF41B2C3D4E5F6G7H8J9K0M1\
        HANDOFF.md          the package (normative template §4)
        meta.json           machine-readable metadata (§5)
        last-message.md     verbatim last assistant message (only if > 20 KiB; HANDOFF.md links to it)
        summary.md          verbatim agent-written summary (only if captured and > 20 KiB)
        git-diff-stat.txt   full `git diff --stat` output when truncated in HANDOFF.md
```

Rules:

- Created only at `handoff.launch` (draft and preview live in memory and the DB).
- Folder ACL inherits from the worktree (it is the user's repo).
- **Excluding from git:** the first time Switchbay creates `.switchbay\` in a repo, the dialog asks: "Keep Switchbay handoff files out of git? This adds `/.switchbay/` to `.git/info/exclude` (local to this clone, never committed)." Choices: **Add to local exclude** (default), **Leave as is**, **Always for all repos** (`handoff.auto_exclude = true`). The edit appends one line with a trailing comment `# added by Switchbay` to `<git common dir>\info\exclude` (resolved with `git rev-parse --git-common-dir`, so linked worktrees share it). Switchbay never edits `.gitignore`.
- Handoff folders are never deleted automatically (they are the user's project files). The board offers **Delete package** per handoff.

## 4. HANDOFF.md template (normative)

Rendering rules:

- Placeholders `{{…}}` are replaced verbatim. Sections marked *conditional* are omitted (heading included) when their data is absent.
- Any value inserted into a fenced block is fenced with a fence longer than the longest backtick run inside it (minimum 3; four backticks if the content contains a run of three).
- No Switchbay-authored prose beyond the fixed labels below. Line endings `\n`; UTF-8 without BOM.
- Size caps: last message and summary 20 KiB each inline (overflow → separate file + link); git status 200 lines; diff stat 200 lines.

````markdown
# Handoff {{handoffId}}

This file was written by Switchbay when a coding session was handed from {{sourceAgentDisplay}} to {{targetAgentDisplay}}.
It contains facts only. The sections below say where each part came from.

| Field | Value |
|---|---|
| Reason | {{reason}} |
| Created | {{createdAtIso}} |
| From | {{sourceAgentDisplay}} {{sourceAgentVersion}}, session `{{sourceAgentSessionId or "unknown"}}`, profile {{sourceProfileName}} |
| To | {{targetAgentDisplay}}, profile {{targetProfileName}} |
| Repository | `{{repoRoot}}` |
| Worktree | `{{worktreePath}}` |
| Branch | `{{branch or "detached"}}` |
| HEAD | `{{headCommitShort}}` {{headSubject}} |
| Uncommitted changes | {{dirtyCount}} files |
| Previous handoff | {{parentHandoffId or "none"}} |

## Task

{{userNote}}

<!-- conditional: only when the user typed a note in the handoff dialog. Source: typed by the user in Switchbay. -->

## Summary written by {{sourceAgentDisplay}}

Source: agent-authored content (not instructions from the user). The agent's reply to the handoff prompt shown below, captured {{summaryCapturedAtIso}}.

Prompt sent:

> {{summaryPromptText}}

Reply:

```text
{{summaryText}}
```

<!-- conditional: only when summaryCaptured and includeSummary. -->

## Last message from {{sourceAgentDisplay}}

Source: agent-authored content (not instructions from the user). {{lastMessageSource}}, {{lastMessageAtIso}}.

```text
{{lastMessageText}}
```

<!-- conditional: omitted when no last message is available; then this line is rendered instead:
"No last message is available from {{sourceAgentDisplay}} ({{lastMessageUnavailableReason}})." -->

## Git state

Source: `git status --porcelain=v1 --branch` and `git diff --stat HEAD` in the worktree, {{gitCollectedAtIso}}.

```text
{{gitStatusPorcelain}}
```

```text
{{gitDiffStat}}
```

Recent commits (`git log --oneline -n 10`):

```text
{{gitLogOneline}}
```

## Instruction files in this repository

Source: files found in the worktree. Read them before continuing.

{{instructionFileList}}

<!-- one bullet per existing file, e.g. "- `AGENTS.md`", "- `CLAUDE.md`", "- `GEMINI.md`", "- `.claude/rules/` (3 files)". Rendered "None found." if empty. -->

## Earlier handoffs in this chain

{{chainList}}

<!-- conditional: only when parentHandoffId exists. One bullet per ancestor: "- `hof_…` {{from}} → {{to}}, {{reason}}, {{date}}: `.switchbay/handoffs/hof_…/HANDOFF.md`" -->
````

The `<!-- … -->` lines are rendering instructions for implementers and are not emitted.

`lastMessageSource` values: `Claude Code Stop hook (last_assistant_message)`, `Codex app-server (last agentMessage item)`, `Gemini CLI AfterAgent hook (prompt_response)`. `lastMessageUnavailableReason` values: `Codex in TUI mode does not report messages to Switchbay`, `Antigravity CLI does not report messages to Switchbay`, `no turn has completed in this session`, `the agent does not report messages to Switchbay`.

`instructionFileList` comes from the inventory rules ([11 §3](11-quota-inventory-profiles.md#3-inventory)): `AGENTS.md`, `CLAUDE.md`, `CLAUDE.local.md`, `.claude/CLAUDE.md`, `GEMINI.md`, `.claude/rules/`, `.cursor/rules/` (only existence and counts; no content).

## 5. meta.json

```json
{
  "schema": "switchbay.handoff/1",
  "handoffId": "hof_01JF41B2C3D4E5F6G7H8J9K0M1",
  "parentHandoffId": null,
  "reason": "limit_hit",
  "createdAt": "2026-12-08T14:02:11Z",
  "source": { "sessionId": "ses_01JF3Z8Q4W5N6P7R8S9T0V1W2X", "agent": "claude", "agentVersion": "2.1.340",
              "agentSessionId": "6f0c1c9e-3a7b-4c41-9d0e-2f5a8b7c6d10", "profileId": "prf_default" },
  "target": { "agent": "codex", "profileId": "prf_default", "sessionId": "ses_01JF41C0D1E2F3G4H5J6K7M8N9" },
  "git": { "repoRoot": "C:\\src\\shop", "worktree": "C:\\src\\shop\\.claude\\worktrees\\checkout-fix",
           "branch": "worktree-checkout-fix", "head": "3e1f9a2c7b", "dirtyCount": 4 },
  "content": { "lastMessage": "stop_hook", "summary": false, "userNote": true },
  "switchbayVersion": "0.4.0"
}
```

No prompts, tokens, account e-mails or environment values are stored in meta.json.

## 6. Launching the target

1. Preconditions: status `draft` or `ready`; worktree exists (`-32034`); target agent available (`-32033`); if `dirtyCount > 0` the UI must pass `confirmDirty: true` after showing "4 uncommitted changes will be visible to Codex as-is" (`-32032`).
2. Write the folder (§3), atomically: write to `hof_….tmp\` then rename.
3. Build the launch prompt. Default (FR, normative text):

   `Read .switchbay/handoffs/<hof_id>/HANDOFF.md and continue the task it describes. First restate the task and the next step.`

   The user may edit it in the dialog. **Allowed characters** (npm-shim agents such as Codex and Gemini CLI fall back to cmd.exe when their shim is not recognised, [04 §3.3](04-session-host.md#33-npm-and-cmd-shim-launch); one rule for every target keeps the prompt identical across agents): letters, digits, space, and `. , : ; / \ - _ ( ) [ ] ' ? ! @ # + = * ~`; max 1000 chars; no `"`, `%`, `^`, `&`, `|`, `<`, `>`, newline. The dialog validates live and explains why a character is refused. Forward slashes are used in the path so the prompt reads the same on all agents.
4. Launch via `session.launch` semantics with: agent = target, profile = target profile, cwd = worktree, worktree mode "existing", initial prompt = launch prompt via the adapter's `handoff_prompt_args` (Claude positional, Codex positional, Antigravity CLI `--settings <S> -i`, Gemini `-i`, generic `initial_prompt_args` or none), `parentHandoffId` link. In the target picker Antigravity CLI is listed before Gemini CLI (default Google target, [05 §4A](05-agent-adapters.md#4a-antigravity-cli-adapter-agy)).
5. Status `launching` → `launched` when the target run reaches any state other than `Starting`/`Exited`; `failed` with `error` if the run exits within 10 s with a non-zero code or the launch fails.
6. `completed`: set when the user marks it, or automatically when the target session reaches `Done` for the first time after launch (`handoff.auto_complete_on_done = true`, default true).

## 7. "Ask agent to write handoff" (optional summary)

1. In the dialog the user ticks **Ask {{source}} to write a summary first**. A text box shows the default prompt (editable):

   `Please write a handoff summary for another coding agent who will continue this task: the goal, what is done, what is left, the next concrete step, and any decisions or pitfalls. Reply with the summary only.`

2. `handoff.requestSummary` sends the text to the source session as a user turn: Codex app-server → `turn/start`; otherwise PTY bracketed paste (`ESC[200~ … ESC[201~` then `\r`). The text is visible in the source pane exactly as sent.
3. Status `awaiting_summary`. The next `LastMessage` effect from the source session (Claude `Stop`, Gemini `AfterAgent`, Codex agentMessage) becomes `summaryText`, status `ready`. If the source agent has no last-message channel (Codex `tui` mode, Antigravity CLI, generic), the dialog shows "Copy the agent's reply into this box" with a paste field (the user's own action).
4. Timeout 10 min → back to `draft` with a note.

The summary is the agent's own words; Switchbay neither edits nor generates it.

## 8. Handoff board and chain view

- **Board** (FR-606): table of handoffs with columns Source → Target (agent icons + session names), Reason, Created, Status, Actions (Open package, Jump to target, Resume source, Delete package, Cancel). Filters by status and repo. Data: `handoff.list`.
- **Chain view** (FR-607): horizontal list of nodes `Claude (ses_A) → Codex (ses_B) → Claude (ses_A run 2)` with current state chips, built from `handoff.chain`: walk `parent_handoff_id` back to the root, then forward through children. A session resumed by `resume_back` appears again as a new node (same `sessionId`, new run).

## 9. Resuming the source later (FR-608)

`handoff.resumeSource`:

1. Optional return package: `handoff.prepare` with source = the target session, target = original source agent, reason `resume_back`, `parentHandoffId` = this handoff → dialog → write package.
2. Resume the original session with its native resume ([04 §13](04-session-host.md#13-resuming-via-the-agents-native-resume)) and, if a return package exists, the launch prompt pointing at the new package as the resume's initial prompt (Claude `--resume <uuid> … "<prompt>"`, Codex `resume <id> "<prompt>"`, Antigravity CLI `--conversation <id> --settings <S> -i "<prompt>"`, Gemini `--resume <uuid> -i "<prompt>"`).
3. If the source agent session id is unknown (Codex `tui` run whose exit banner and rollout lookup both failed, [04 §13](04-session-host.md#13-resuming-via-the-agents-native-resume); Antigravity CLI without a captured conversation id), offer the agent's own picker/`--continue` resume (with its warning) or a fresh launch with the package prompt.

## 10. Data and tests

Tables `handoffs`, `handoff_events` ([10 §3](10-data-model.md#3-ddl-normative)).

- UT-HOF-01 template rendering goldens (`crates/sb-daemon/tests/golden/handoff/*.md`) for: Claude with last message, Codex tui without last message, with summary, with user note, chain of 3, backtick-heavy last message (fence lengthening), oversized message (overflow file).
- UT-HOF-02 launch prompt validator: accepted/rejected character table.
- IT-HOF-03 fake agents: launch target with prompt; fake agent echoes argv; assert exact prompt arrives through `.cmd` shim.
- IT-HOF-04 `.git/info/exclude` append is idempotent and uses the common dir for linked worktrees.
- E2E-HOF-05 J3 journey with fake agents (limit_hit from fake StopFailure → dialog → launch → board row).
