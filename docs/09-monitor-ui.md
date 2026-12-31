# 09. Monitor UI

Related: [01 FR-2xx, FR-11xx](01-product-spec.md) · [03 IPC](03-ipc-protocol.md) · [06 states](06-state-machine.md) · [07 approvals](07-approval-inbox.md) · [08 handoff](08-handoff.md)

Stack: Rust with [Rune](https://github.com/anomalyco/rune), pinned to one commit in `Cargo.toml` (ADR-027 in [15](15-risks-open-questions.md)). The window is one binary, built from `app/native`, that draws itself on the GPU. Terminals are parsed by `sb-vt`, the same crate the daemon uses. There is no web view and no script, except for the two chat windows of §14.

## 1. Architecture of the UI process

- `daemon.rs` owns the single named-pipe connection to `switchbayd` ([03](03-ipc-protocol.md)) through `sb_ipc::client::DaemonBridge`. It runs on its own threads. A handler in the window sends it an `Ask`, and the answer comes back as an update of `App`, so drawing never waits for the daemon. The pipe token never leaves this module.
- `model.rs` holds what the daemon said last: sessions, approvals, quota, handoffs, profiles and settings. Only answers and notifications change it, so the daemon stays the single source of truth. `app.rs` holds what a person is doing: the open screen, the split, dialogs and the search.
- `ui/` builds each screen from those two. It holds no state of its own.
- `pane.rs` holds one terminal for each session on screen. Sessions in the split are attached live; tiles on the Fleet are attached as thumbnails; anything else is detached.
- `shell.rs`, `alerts.rs`, `updates.rs`, `chat.rs` and `uninstall.rs` are the parts that touch Windows itself: tray, notifications, updates, chat windows and the clean-up before an uninstall.

## 2. Main window layout

```
┌──────────────────────────────────────────────────────────────────────────────────────────┐
│ Switchbay   [Fleet] [Inbox 3] [Handoffs] [Inventory] [Profiles]      ⌕ Ctrl+K   ⚙  ─ □ ✕ │
├──────────────────────────────────────────────────────────────────────────────────────────┤
│ Quota: Claude(work) 5h ███████░░ 78% ↺14:30 · 7d 41%   Codex 5h 22%   Antigravity 64%    │
├───────────────┬──────────────────────────────────────────────────────────────────────────┤
│ SESSIONS   +  │  ┌─ checkout-fix · Claude 2.1.340 · work ─────── ● Needs you (hook) 0:42 ┐│
│ ▾ shop        │  │ > Edit src/cart.ts                                                    ││
│  ● checkout.. │  │                                                                       ││
│  ◐ api-tests  │  │  Do you want to make this edit to cart.ts?                            ││
│  ✓ docs       │  │  ❯ 1. Yes                                                             ││
│ ▾ infra       │  │    2. Yes, allow all edits during this session                        ││
│  ○ terraform  │  │    3. No, and tell Claude what to do differently                      ││
│  ? aider-1    │  │                                                                       ││
│               │  └───────────────────────────────────────────────────────────────────────┘│
│               │  ┌─ Approval ────────────────────────────────────────────────────────────┐│
│               │  │ Edit  src/cart.ts  (+12 −3)   cwd …\worktrees\checkout-fix            ││
│               │  │ [A Allow once] [S Allow edits this session] [D Deny] [M Deny…] [X]    ││
│               │  └───────────────────────────────────────────────────────────────────────┘│
├───────────────┴──────────────────────────────────────────────────────────────────────────┤
│ daemon ok · 5 sessions · 1 needs you · footprint ok (14:01)                 v0.3.0       │
└──────────────────────────────────────────────────────────────────────────────────────────┘
```

Glyph legend (also colour-coded and labelled in text for screen readers): `●` NeedsYou, `◐` Working, `✓` Done, `○` Idle, `?` Unknown, `!` Error, `·` Starting, `×` Exited.

## 3. Fleet grid

```
┌ Fleet ── Sort: [State ▾]  Filter: [All agents ▾] [All profiles ▾] [repo…]  Group: [Repo ▾] ─┐
│ ▾ shop (C:\src\shop)                                                                      │
│ ┌──────────────────────────┐ ┌──────────────────────────┐ ┌──────────────────────────┐   │
│ │ checkout-fix   Claude    │ │ api-tests      Codex     │ │ docs        Antigravity  │   │
│ │ ● Needs you: permission  │ │ ◐ Working · osc7501      │ │ ✓ Done · hook   3m       │   │
│ │   hook · 0:42            │ │   2:10                   │ │   "Updated README …"     │   │
│ │ Edit src/cart.ts         │ │ running tests            │ │                          │   │
│ │ ⎇ worktree-checkout-fix *4│ │ ⎇ main *1                │ │ ⎇ docs-pass              │   │
│ │ work · 5h ███████░ 78%   │ │ default · 5h ██░░ 22%    │ │ default · quota unknown  │   │
│ │ [thumbnail: last 8 rows] │ │ [thumbnail]              │ │ [thumbnail]              │   │
│ └──────────────────────────┘ └──────────────────────────┘ └──────────────────────────┘   │
└───────────────────────────────────────────────────────────────────────────────────────────┘
```

- Card fields per FR-201. Thumbnails use `term.attach{mode:"thumbnail"}` (daemon pushes `contents()` of the last 8 rows at most every 2 s).
- Default sort: state priority (`NeedsYou` > `Error` > `Done` > `Working` > `Unknown` > `Idle` > `Starting` > `Exited`), then time in state descending.
- Double-click or Enter opens the session in the focus layout; Space toggles multi-select for split view (up to 4 panes in a 2×2 grid; more via tabs).
- Layouts: **Focus** (one terminal + sidebar), **Split** (2 to 4), **Grid** (cards only). Stored via `ui.state.set`.

## 4. Session view details

- Header: name (editable), agent + version, profile colour dot, state chip with source and timer, branch/worktree, buttons: Interrupt (Ctrl+C), Stop, Kill, Resume (if exited), Hand off, New in another profile (opens the new-session dialog with this session's agent and folder; not shown for Antigravity CLI or presets, which have no profiles), Mark seen, ⋯ (rename, remove, open folder, copy session id, timeline).
- **State chip tooltip** (FR-204): last 5 claims `14:02:11 hook PermissionRequest → Needs you (permission)`.
- **Timeline drawer** (FR-301): `session.timeline` paged list; filter by kind.
- Footer when exited: `Exited (code 0) 14:20 · [Resume] [Remove]`; background processes line ([04 §5.4](04-session-host.md#54-natural-exit)).
- Quota mini-bar ([11 §1](11-quota-inventory-profiles.md#1-quota-display)).

## 5. Approval inbox

```
┌ Inbox (3 pending) ─────────────────────────────────── [Pending] [History] ┐
│ ● checkout-fix · Claude · work · 0:42                                      │
│   Bash   npm test -- --watch=false                                         │
│   "Run unit tests"                       cwd …\worktrees\checkout-fix      │
│   [A Allow once] [S Allow `Bash(npm test:*)` this session] [D Deny]        │
│   [M Deny with message…] [X Cancel turn] [J Jump to pane]                  │
├────────────────────────────────────────────────────────────────────────────┤
│ ● api-tests · Codex · default · 0:10                       (app_server)    │
│   Shell   New-Item foo.txt      cwd C:\src\api                           │
│   [A Allow once] [S Allow for session] [D Deny] [X Cancel turn] [J Jump]   │
├────────────────────────────────────────────────────────────────────────────┤
│ ● docs · Antigravity · default · 0:05         alert only (status_cmd)      │
│   Antigravity is waiting for approval in its pane.     [J Jump to pane]    │
└────────────────────────────────────────────────────────────────────────────┘
```

Rules from [07 §7](07-approval-inbox.md#7-inbox-ui-rules): oldest first; 400 ms arming; plain-text rendering; expanded JSON view toggle (`E`); countdown bar for the inbox timeout; after timeout the card shows "Switchbay timed out; answer in the pane" with **Jump**.

## 6. Handoff dialog and board

```
┌ Hand off "checkout-fix" (Claude, work) ─────────────────────────────── ✕ ┐
│ Reason: limit hit (rate_limit at 14:02)                                    │
│ Target agent: (•) Codex 0.174  5h 22%   ( ) Antigravity 1.5  64%           │
│               ( ) Claude 2.1 on profile [personal ▾]  5h 3%                │
│ Worktree: C:\src\shop\.claude\worktrees\checkout-fix  ⎇ worktree-checkout… │
│ ⚠ 4 uncommitted changes will be visible as-is.  [x] I understand           │
│ [ ] Ask Claude to write a summary first   [edit prompt]                    │
│ Note for the next agent (optional): [_______________________________]      │
│ Launch prompt: [Read .switchbay/handoffs/hof_…/HANDOFF.md and continue…]   │
│ ┌ Preview HANDOFF.md ─────────────────────────────────────────────────────┐│
│ │ # Handoff hof_01JF41…                                                    ││
│ │ | Reason | limit_hit | …                                                 ││
│ └──────────────────────────────────────────────────────────────────────────┘│
│                                         [Cancel]  [Launch Codex ↵]         │
└────────────────────────────────────────────────────────────────────────────┘
```

Board and chain view: [08 §8](08-handoff.md#8-handoff-board-and-chain-view).

## 7. Other screens

- **New session dialog** (Ctrl+Shift+N): agent (detected list with version/support badge; order Claude Code, Codex, Antigravity CLI, Gemini CLI (API key / Code Assist), presets), folder picker (recent repos), worktree mode (none / new `<name>` / existing ▾ from `worktree.list`; "new" is greyed out for Antigravity CLI with the tooltip "Antigravity CLI has no worktree flag; pick an existing worktree"), profile, name, model, initial prompt (validated like [08 §6](08-handoff.md#6-launching-the-target) for shim agents), extra args (validated live against allowlist).
- **Inventory**: tabs per agent; table Item · Type · Scope (user/project/plugin/managed) · Source (command or file path) · Visible to (Claude/Codex/Gemini/Antigravity check marks) ; "Scan" button; "Check MCP servers (starts servers)" button with notice (FR-902). Read-only.
- **Profiles**: list with colour, per-agent dir, "Open folder", "Open <CLI> to sign in" (e.g. "Open Claude Code to sign in"; launches the agent in a pane under the profile so the user logs in natively; [12 §7.1](12-security-privacy.md#71-rules) rule 4), Antigravity CLI shown as "default account" unless the profile has a credentials file (then "its own account"; editor field with the ADC explanation, 11 §4.5), and offered in the launcher only for profiles that have one, the short vendor-terms notice of [12 §7.2](12-security-privacy.md#72-readme-disclaimer-exact-wording), delete with separate "also delete folders" confirmation (FR-704), and a "Check sign-in status" button per profile ([11 §4.4](11-quota-inventory-profiles.md#44-sign-in-status)). The inbox (pending and history) and the handoff board each have a profile filter, shown when more than one profile exists; a handoff matches a profile through its source session or its target profile.
- **Settings**: generated from the config schema ([10 §7](10-data-model.md#7-configtoml-schema)); sections General, Terminal, Agents, Approvals, Quota, Handoff, Notifications, Privacy, Updates, Advanced.
- **About / Diagnostics**: versions, console host (OpenConsole version or inbox fallback), the agent capability table built from [05 §6](05-agent-adapters.md#6-capability-table-published) and the runtime self-check results with their exact texts ([16](16-runtime-self-checks.md); each row links to its SC ID), agy executable source, the short vendor-terms notice, daemon pid/uptime/pipe, log folder link, footprint status, **Copy diagnostics** (`diag.collect`, redacted).
- **Restore banner** after daemon restart: "5 sessions were running when Switchbay stopped. [Resume all] [Choose…] [Dismiss]" (FR-108).

## 8. Keyboard shortcuts

App-level (configurable in Settings → Keyboard; conflicts with terminal input are avoided by using Ctrl+Shift chords, which the terminal does not need):

| Shortcut | Action |
|---|---|
| Ctrl+Shift+J | Jump to next waiting (FR-205); optional global hotkey, `notifications.global_jump_hotkey` (off by default) |
| Ctrl+Shift+H | Hand off focused session |
| Ctrl+Shift+N | New session |
| Ctrl+Shift+I | Open inbox |
| Ctrl+K | Command palette (all commands, sessions by name) |
| Ctrl+Shift+F | Fleet grid |
| Ctrl+Tab / Ctrl+Shift+Tab | Next / previous session (MRU) |
| Ctrl+Shift+1..9 | Focus session 1..9 in sidebar order |
| Ctrl+Shift+W | Stop focused session (with confirm) |
| Ctrl+Shift+M | Mark seen |
| Ctrl+Shift+C / Ctrl+Shift+V | Copy / paste in terminal |
| Ctrl+C | Copy if selection, else send `0x03` ([04 §6](04-session-host.md#6-ctrlc-and-ctrlbreak)) |
| Ctrl+V | Paste (bracketed) |
| Ctrl+Shift+E | Toggle timeline drawer |
| Ctrl+F (in terminal) | Find in scrollback (search addon) |
| Ctrl+= / Ctrl+- / Ctrl+0 | Terminal font size |
| F11 | Full screen |
| Inbox focused: A S D M X J E ↑ ↓ | [07 §7](07-approval-inbox.md#7-inbox-ui-rules) |

Every shortcut is also a palette command (FR-1102). Ctrl+Shift chords collide with some agents' bindings rarely; `terminal.passthrough_chords` lists chords sent to the agent instead.

## 9. Windows toast notifications and tray

- Notifications are Windows toasts through `rune-notify`. AppUserModelID `dev.switchbay.app` is registered by the installer's Start-menu shortcut (required for toasts from unpackaged apps).
- Fire on entering `NeedsYou` (any kind), `Error`, and `Done` (`notifications.on_done = true`), only when the session is not focused in a foreground Switchbay window.
- Content: title `checkout-fix needs you`; body `Claude · permission · Edit src/cart.ts` (no file contents, no command text beyond 80 chars, redacted). Click → bring window to front and focus the session.
- **No action buttons** (FR-206): never approve/deny from a toast.
- Rate limit: per session at most one toast per state entry and at most 1 per 10 s; global at most 5 per minute, then one summary toast "3 more sessions need you".
- Respect Windows Focus Assist / Do Not Disturb (the OS handles suppression); `notifications.enabled` master switch.
- Tray icon: its tooltip says how many sessions wait. Menu: **Show Switchbay**, **Go to the next session that waits**, **Pause notifications for 1 hour**, **Close the window, keep sessions running** and **Quit Switchbay** (stops the daemon after a confirmation that lists live sessions). It never offers an answer to a request.

## 10. Accessibility

- The window describes every control to screen readers through UI Automation, always, without a setting. A state is announced in words, such as "Needs you", and its icon is hidden from the reader.
- States that need a person, inbox changes and results of an action are announced politely.
- Focus order: sidebar, then the page, then what floats above it. A dialog keeps focus until it closes and gives it back. The focus ring is always visible for keyboard use.
- Contrast WCAG 2.2 AA in all themes; state is never conveyed by color alone (icon + text). The unit tests of `theme.rs` compute the ratios.
- Every control is at least 32 px high.

## 11. Theming

- Themes: Light, Dark, High contrast, default "Follow Windows", which includes Windows contrast themes. The choice is kept in `<data>\ui.json` with the shortcuts, because no other client needs them.
- The tokens for color, type, spacing and radius live in `app/native/src/theme.rs`. [DESIGN.md](../DESIGN.md) gives each value and its reason. The look is onyx and champagne: a near-neutral canvas, quiet surfaces and one champagne gold that means "needs you" or the main action.
- **Design preview.** `cargo run -p switchbay-native -- --scene fleet-dark` opens the window on sample data, without a daemon, on Linux too. `--size WxH`, `--scale N` and `--snap out.png` write a picture instead. Scene names are listed in `app/native/src/main.rs`. CI renders every scene at 1440 × 900 and 375 × 812 and keeps the pictures.
- **Settings.** `app/native/src/settings.rs` gives each key a plain title, a hint, a unit and the right control. A test fails when the daemon has a key without a place on the page. Keys that nothing reads yet are named in that test and are not shown.
- Terminal colors come from the app theme. `terminal.theme` decides only what a program hears when it asks through OSC 10/11 ([04 §8](04-session-host.md#8-terminal-query-answering)): a value containing `light` answers with the light colors, anything else with the dark ones.
- Terminal font: the fixed-width font of the system at `terminal.font_size`, 13 px by default.

## 12. Performance rules

- The window draws only when something changed. Output that arrives between two frames is drawn once.
- `TERM_ACK` is sent after the terminal has taken the bytes, collected over a short time ([03 §8](03-ipc-protocol.md#8-terminal-byte-stream-channel)).
- A terminal row that reads the same as in the last frame is not shaped again.
- Only sessions in the split are live, so at most four are. Tiles are thumbnails.

## 13. Tests

- Unit tests in `app/native` drive the real screens without a display: they press controls by their name, type, and check what the window asks of the daemon.
- Every scene is rendered in CI on Linux and Windows.
- On Windows, CI installs the built installer over version 0.1.0, starts the window, waits for the daemon, presses with a real mouse message, types into a live terminal, measures memory and uninstalls again (`.github/workflows/native-ui.yml`).
- `crates/sb-ipc/tests/ui_daemon_tests.rs` runs the window's line to the daemon against a real `switchbayd.exe`.

## 14. Claude and ChatGPT chat windows

A second window of the same kind, **Open ChatGPT chat**, opens `https://chatgpt.com/` with its own storage folder and its own allow-list (chatgpt.com, openai.com, and the Google, Apple and Microsoft sign-in hosts). Everything below applies to both.

A third action, **Copy project context for chat**, gives either chat access to a project's files without letting the page near them: it copies one block of text for the focused session's git project (branch, last commit, tracked file list, the uncommitted diff, and the contents of tracked text files, changed files first). It comes in three sizes, small (about 4 000 tokens), standard (about 15 000) and large (about 60 000). A project of up to 300 files lists every path; a larger one lists folders with file counts, then the files of the session's own folder, and those files are also copied before the rest. It reads only git-tracked files, skips names that may hold secrets (`.env*`, keys, credential or token files, lock files, binaries), runs the same redactor as the rest of Switchbay, and reports how many files and tokens it copied. The user pastes it into the chat; nothing is sent by Switchbay.

A palette action, **Open Claude chat**, opens `https://claude.ai/new` in its own window next to the main window, so the chat is one keystroke away from the panes. A second action, **Copy focused screen for chat**, copies the focused pane's visible text (`term.snapshotText`, trailing blanks removed) to the clipboard for the user to paste.

- **The window is a normal website session.** The user signs in on the page. Switchbay does not read its content, type into it, click in it or automate it, and it gives the chat no access to the machine: what the chat can see is only what the user pastes. This is deliberately not a replacement for an agent CLI; the chat has no tools here.
- **Isolation.** Each site opens in a process and a window of its own (`chat.rs`), which holds no connection to the daemon and gives the page no way to call into Switchbay. It keeps its web storage under `%LOCALAPPDATA%\Switchbay\webview\claude-chat` or `chatgpt-chat`, so a sign-in made in version 0.1.0 still holds.
- **Navigation allow-list.** HTTPS only, hosts `claude.ai`, `anthropic.com`, `accounts.google.com`, `appleid.apple.com` and `idmsa.apple.com` (and subdomains); any other navigation is refused. Test: `chat::tests::a_chat_window_stays_on_its_site_and_its_sign_in`.
- **Network.** Switchbay's own network use is unchanged (the update check). The window is the system web view (WebView2) loading a page the user opened; nothing is sent to it by Switchbay. See DEVIATIONS U-08.
- Focus changes of this window do not count as the main window's focus for toast suppression.
