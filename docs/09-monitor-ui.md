# 09. Monitor UI

Related: [01 FR-2xx, FR-11xx](01-product-spec.md) · [03 IPC](03-ipc-protocol.md) · [06 states](06-state-machine.md) · [07 approvals](07-approval-inbox.md) · [08 handoff](08-handoff.md)

Stack: Tauri 2.13.0 + Svelte 5.60.2 + TypeScript 6.0.3 + Vite 8.4.2; terminals @xterm/xterm 6.0.0 with addons webgl 0.19.0, fit 0.11.0, unicode11 0.9.0, search 0.16.0, web-links 0.12.0, serialize 0.14.0 (diagnostics only). Code lives in `app/src/` (Svelte) and `app/src-tauri/` (Rust shell: pipe client, window/tray/toast/hotkey plugins).

## 1. Architecture of the UI process

- `app/src-tauri` owns the single named-pipe connection to `switchbayd` ([03](03-ipc-protocol.md)) and relays: JSON-RPC calls via a Tauri command `rpc(method, params)`; notifications via Tauri events `sb://notify`; terminal binary frames via a Tauri **Channel** per attached stream (`tauri::ipc::Channel<Vec<u8>>`, which carries raw bytes without JSON encoding).
- The webview never sees the pipe token. CSP: `default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src ipc: http://ipc.localhost` (Tauri 2 IPC), no remote origins.
- Svelte stores: `sessions` (Map<id, SessionSummary>), `approvals`, `quota`, `handoffs`, `ui` (layout, focus, theme). Updated only from notifications (single source of truth = daemon).
- Terminal manager `app/src/lib/term/manager.ts`: one `Terminal` per **visible** pane; panes scrolled out of view are detached (`term.detach`) after 30 s and re-attached on demand (keeps WebView RAM under NFR-003). WebGL addon on focused + up to 8 visible terminals; others use the DOM renderer (WebGL context limit ~16 per page in Chromium).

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

- Card fields per FR-201. Thumbnails use `term.attach{mode:"thumbnail"}` (daemon pushes `contents()` of the last 8 rows at most every 2 s; no xterm.js instance).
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
| Ctrl+Shift+J | Jump to next waiting (FR-205); optional global hotkey (off by default, `tauri-plugin-global-shortcut`) |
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

## 9. Windows toast notifications

- Via `tauri-plugin-notification` 2.8.1 (WinRT toasts through `tauri-winrt-notification`). AppUserModelID `dev.switchbay.app` registered by the installer's Start-menu shortcut (required for toasts from unpackaged apps).
- Fire on entering `NeedsYou` (any kind), `Error`, and `Done` (`notifications.on_done = true`), only when the session is not focused in a foreground Switchbay window.
- Content: title `checkout-fix needs you`; body `Claude · permission · Edit src/cart.ts` (no file contents, no command text beyond 80 chars, redacted). Click → bring window to front and focus the session.
- **No action buttons** (FR-206): never approve/deny from a toast.
- Rate limit: per session at most one toast per state entry and at most 1 per 10 s; global at most 5 per minute, then one summary toast "3 more sessions need you".
- Respect Windows Focus Assist / Do Not Disturb (the OS handles suppression); `notifications.enabled` master switch.
- Tray icon (Tauri tray): badge overlay with pending count; menu: Show, Jump to next waiting, Pause notifications 1 h, Quit UI (sessions keep running), Quit Switchbay (stops daemon after confirm listing live sessions).

## 10. Accessibility

- All controls are native HTML buttons/inputs with labels; state chips have `aria-label="Needs you: permission, from hook, 42 seconds"`; glyphs are `aria-hidden`.
- Live region (`aria-live="polite"`) announces state entries into NeedsYou/Error/Done (rate-limited like toasts); inbox count changes announced.
- xterm.js `screenReaderMode` toggle (Settings → Terminal) exposes terminal text to UIA via its accessibility tree.
- Focus order: title bar → quota strip → sidebar → main → inbox; visible focus ring 2 px `--sb-focus`.
- Contrast WCAG 2.2 AA in all themes; state is never conveyed by colour alone (glyph + text).
- Reduced motion: Working chip animation disabled when `prefers-reduced-motion`.
- Automated: `@axe-core/playwright`-equivalent axe run in WebdriverIO e2e on each screen (NFR-017).

## 11. Theming

- Themes: Light, Dark, High contrast (follows Windows `prefers-contrast: more` / forced colours), default "Follow Windows".
- CSS custom properties in `app/src/styles/tokens.css`: `--sb-bg`, `--sb-fg`, `--sb-muted`, `--sb-accent`, `--sb-focus`, `--sb-state-starting|working|needs|idle|done|error|unknown|exited`, `--sb-profile-<n>`.
- **Design system (U-11).** The Dark theme is onyx and champagne: a near-neutral black canvas (`--sb-bg`), quiet graphite surfaces (`--sb-surface`, `-2`, `-3`), neutral hairline borders (`--sb-border`, `--sb-border-strong`) and one restrained champagne-gold accent; the Light theme is pearl and gold: white surfaces on a faint warm-white canvas with a deep gold. The quota strip is one slim row of chips (the busiest window per account) that opens to the full cards, and the Restore, update and other notices share one card style (`.notice`: icon, message, actions) and sit in one spaced stack at the top of the content column, not across the sidebar, with one primary action and the long lists folded away. State colours stay distinct from the accent so "needs you" never blends in with a selection. Shape, spacing and type tokens (`--sb-radius*`, `--sb-space-1..5`, `--sb-text*`, `--sb-font`, `--sb-mono`) live in the same file, together with the base element styles (buttons, fields, tables, dialogs) and the shell layout, so a screen only styles what is special about it. Every theme keeps the 4.5:1 text contrast floor tested in `theme.test.ts`. State is never carried by colour alone: each state has a glyph and a text label, and cards add an edge colour on top of those.
- **Design preview.** `npm run dev`, then open `http://localhost:1420/?fixtures` in a normal browser. It fills the stores and answers daemon calls with sample data (`app/src/dev/fixtures.ts`), so each screen can be designed without the daemon. Options: `&open=launch|palette|timeline|handoff` (opens that dialog), `&theme=dark|light|contrast`, `&screen=inbox|handoffs|profiles|inventory|settings|diagnostics`, `&focus=<sessionId>`. The code runs only under `vite dev` and is not part of release builds.
- **Panes and dialogs (U-11).** A session pane is a header (title, state chip, account and worktree tags, then Timeline / New in another profile / Hand off at the right) above a framed terminal. The New session dialog shows only agent, folder, profile, name and prompt; worktree, model and extra arguments sit under Advanced, which opens by itself when one of them is set or invalid. The handoff dialog and timeline drawer use the same header, field and footer layout.
- **Settings and About (U-11).** Settings is generated from `config.get`, then presented through `settings/fields.ts`: each key has a plain title, a hint, a unit and the right control (switch, number with unit, choice, text, JSON), and the raw key stays visible under it. Sections run General, Terminal, Notifications, Approvals, Quota, Handoff, Updates, Agents, Keyboard, Generic presets, then a folded Advanced section. A sticky bar shows unsaved changes with Save and Discard. A key missing from `fields.ts` still appears with a generated title. The audit and its status are in [ui-audit.md](ui-audit.md).
- Terminal theme: xterm.js `ITheme` derived from the app theme or a user-chosen preset (Campbell, One Half Dark/Light, Solarized); pushed to the daemon (`config.set terminal.theme`) so OSC 10/11 replies match ([04 §8](04-session-host.md#8-terminal-query-answering)).
- Font: `terminal.font_family` default `"Cascadia Mono", Consolas, monospace`, size 13; ligatures off.

## 12. Performance rules

- Output frames are written to xterm.js in `requestAnimationFrame` batches; ACK (`TERM_ACK`) after `write` callback ([03 §8](03-ipc-protocol.md#8-terminal-byte-stream-channel)).
- Fleet re-render driven by fine-grained Svelte 5 runes; chip timers update once per second via one shared ticker.
- Max 8 live xterm instances (`terminal.max_live_terminals`, default 8); others shown as thumbnails.

## 13. Tests

- Component tests (vitest 5.1.2 + @testing-library/svelte 5.4.2): chips, cards, inbox keyboard arming, handoff prompt validator.
- E2E (WebdriverIO 10.2.0 + tauri-driver 2.2.0 on Windows, with `sb-testkit` fake agents): E2E-01 launch fake agent, see Working→Done; E2E-03 approval via inbox; E2E-05 jump to next waiting; E2E-07 UI restart keeps sessions; E2E-09 daemon kill → restore banner; E2E-11 toast click focus (toast stubbed); screenshots for golden theme tests.

## 14. Claude and ChatGPT chat windows

A second window of the same kind, **Open ChatGPT chat**, opens `https://chatgpt.com/` with its own storage folder and its own allow-list (chatgpt.com, openai.com, and the Google, Apple and Microsoft sign-in hosts). Everything below applies to both.

A third action, **Copy project context for chat**, gives either chat access to a project's files without letting the page near them: it copies one block of text for the focused session's git project (branch, last commit, tracked file list, the uncommitted diff, and the contents of tracked text files, changed files first). It comes in three sizes, small (about 4 000 tokens), standard (about 15 000) and large (about 60 000). A project of up to 300 files lists every path; a larger one lists folders with file counts, then the files of the session's own folder, and those files are also copied before the rest. It reads only git-tracked files, skips names that may hold secrets (`.env*`, keys, credential or token files, lock files, binaries), runs the same redactor as the rest of Switchbay, and reports how many files and tokens it copied. The user pastes it into the chat; nothing is sent by Switchbay.

A palette action, **Open Claude chat**, opens `https://claude.ai/new` in its own window next to the main window, so the chat is one keystroke away from the panes. A second action, **Copy focused screen for chat**, copies the focused pane's visible text (`term.snapshotText`, trailing blanks removed) to the clipboard for the user to paste.

- **The window is a normal website session.** The user signs in on the page. Switchbay does not read its content, type into it, click in it or automate it, and it gives the chat no access to the machine: what the chat can see is only what the user pastes. This is deliberately not a replacement for an agent CLI; the chat has no tools here.
- **Isolation.** The window label `claude-chat` appears in no capability (`capabilities/main.json` lists only `main`), so the page cannot call any app command. It keeps its own web storage under `%LOCALAPPDATA%\Switchbay\webview\claude-chat`, separate from the app's.
- **Navigation allow-list.** HTTPS only, hosts `claude.ai`, `anthropic.com`, `accounts.google.com`, `appleid.apple.com` and `idmsa.apple.com` (and subdomains); any other navigation is refused. Test: `claude_chat::tests::only_https_pages_of_the_site_and_its_sign_in_providers_load`.
- **Network.** Switchbay's own network use is unchanged (the update check). The window is the system web view loading a page the user opened; nothing is sent to it by Switchbay. See DEVIATIONS U-08.
- Focus changes of this window do not count as the main window's focus for toast suppression.
