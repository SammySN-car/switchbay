# UI audit, December 2026

> The UI parts of this page describe the web window of v0.1.0. The native window that replaced it is in [09](09-monitor-ui.md) (ADR-027).

How this was done: every screen was opened in the installed app (the real daemon, a live Claude Code session, real config) and in the dev preview (`npm run dev`, `/?fixtures`, three themes). Every Settings group was expanded and every field listed. Findings are ranked **A** (broken or hard to use), **B** (messy, hurts clarity) and **C** (polish). The design pass works from the top of this list down; each finding gets ticked off in the commit that fixes it.

## Cross-cutting findings

| # | Rank | Finding | Where |
|---|------|---------|-------|
| X1 | A | Fleet cards overflow their grid column when the session name is long (title and agent label clip at the card edge, page gets a horizontal scrollbar). | Fleet grid |
| X2 | A | The sidebar shows a horizontal scrollbar and cuts session names mid-word ("Gemini CLI (API key / Code Assist Sta"). Names need to truncate with an ellipsis and a tooltip; no scrolling. | Sidebar |
| X3 | A | The terminal pane is taller than the window, so Claude's input line sits behind the status bar until you scroll the page. The focus view must fill exactly the space between the header and the status bar and let only the terminal scroll. | Focus pane |
| X4 | A | The quota strip's empty state ("Quota: no data yet") has no padding and sits flush left against the window edge. | Usage row |
| X5 | B | The sidebar and the page background stop partway down; below the last session there is an unstyled gap. The sidebar should run the full height with its own scroll. | Shell |
| X6 | B | Labels and controls are separated by the full width of the page (label far left, control far right) in Settings, Diagnostics and others. The eye has to cross 1000 px to pair them. | Settings, About |
| X7 | B | Restore-sessions notice: the round icon is centred on the whole card, so when the session list is open it floats in the middle, away from the title. Pin it to the first line. | Notices |
| X8 | B | The "no update information on GitHub Releases" notice appears on every launch until dismissed, and dismissing it does not persist. Before the first release this is noise. It should be a small line in About, not a card on every screen. | Notices |
| X9 | B | Status bar says "0 sessions" while two exited sessions are listed in the sidebar, then "1 session" with one live. Say "N running" so it matches what the number counts. | Status bar |
| X10 | C | Profile colour dots are grey for all profiles in the real app (the colour is only set once a profile is edited). New profiles should get a distinct default colour. | Profiles, chips |
| X11 | C | Tab order and focus rings were not checked after the restyle; to verify with keyboard only. | All |

## Screen by screen

### Title bar and usage row
- Good: single row, gold primary, Inbox badge.
- C: "Commands", "Settings", "About" are three equal text buttons next to a primary button; "About" is rarely used and could live in Settings. Keep for now (the spec lists them).
- X4 above.

### Sidebar
- X2, X5 above.
- B: the "+" button duplicates "New session" in the title bar; keep but align.
- C: group headers (repository names) use uppercase tracking; the user's folder is shown as "SAMAR" for sessions run in the home folder. Fine.

### Fleet: Focus
- X3 above.
- B: header shows the title twice ("Claude Code · switchbay" and the agent version) plus the chip; fine, but the version should be a muted tag.
- C: the layout switch (Focus / Split / Grid) sits above a second bar with the session actions; they could share one row.

### Fleet: Split
- B: empty state is one grey sentence at the top; it should be a centred empty-state card with a "Choose sessions" hint.

### Fleet: Grid
- X1 above.
- B: five filters plus a "Group" sit in one wrapping row; when the window is narrow "Group" drops to a second line alone. Collapse Agent, Profile, Repository and State into one "Filters" popover, keep Sort and Group visible.
- B: card thumbnails are empty black boxes for exited sessions. Show the last line of output, or hide the thumbnail for exited sessions.
- C: card "Exited · process 10d 2h" repeats information from the sidebar.

### Inbox (pending)
- Good in the preview: command in a code block, gold primary.
- B: a long approval summary is not clamped; very long commands will push the actions down. Clamp to six lines with "Show all".

### Inbox (history)
- A: the Session column shows raw ids (`ses_01MAE9VZ8S4J8N79B9P26PZ14X`) instead of the session name. Use the name, with the id in a tooltip.
- B: five filters stacked in two rows (profile alone on the first row, full width). One row, equal widths, date field last.
- C: "0 pending" next to the title reads like part of the heading.

### Handoffs
- B: the filters (Status, Folder, Profile) have labels above the controls while the Inbox filters have labels beside them. One style: label above, small.
- B: four action buttons per row wrap to two lines ("Delete package" alone on the second line). Move "Open package", "Chain" and "Delete" into a "…" menu; keep "Jump to target" as the one visible action.
- C: the date is in local long format; use "31 Dec, 12:08".

### Inventory
- B: the page is a heading, a sentence, two selects, two buttons, and an error line ("Could not load the stored inventory") that sits right under the controls with no styling. Turn it into a proper empty state with one "Scan" primary.
- B: results (when present) are tables; checked in the preview only. Needs a check with real data after the empty state is done.

### Profiles
- A: the New and Edit profile form has labels of different widths, so every input starts at a different x position and the form looks ragged. Use a fixed-width label column (or labels above).
- B: every profile card lists the same five "Open … to sign in" buttons, so the list is mostly button rows. Show one "Sign in" menu per profile and a status line per agent ("Signed in", "Not signed in", "Not checked").
- B: the "Working folder for sign-in panes" field sits loose under the "New profile" button, unexplained. Move it into the sign-in menu as "Folder" with its default.
- C: explanation text ("Claude shares its Anthropic app data. Gemini shares …") is a paragraph on every profile; show once at the top, as a note.

### Settings (A: the worst screen)
- A: 14 groups, about 80 fields, all shown as raw dotted keys (`agents.claude.agents_json_interval_s`). Nothing explains what a field does, what unit it is in, or whether changing it is safe.
- A: checkboxes sit at the far right edge, away from their label (X6). Text inputs are 55% of the row width and cut off long values (the handoff prompts), with no way to see the rest.
- A: "Appearance" and "Screen reader mode" are above the groups with no heading, the checkbox is detached from its label, and the config file path floats unlabelled between them.
- B: groups are in alphabetical order, so "Agents" (the most technical, 23 fields) comes first and "Terminal" (the most used) is last. Order by how often people change them.
- B: JSON objects (`env`, `shift_enter`, `passthrough_chords`) are edited as raw JSON in a tiny textarea.
- B: one "Save settings" button at the bottom of a very long page; unsaved changes are not indicated, and the button is out of view while editing the top.
- B: Keyboard: shows internal action names ("waiting", "handoff", "session 3") with the chord input at the far right.
- B: "Generic presets" has a long technical paragraph before the table and a full add/edit form inline.
- Plan: see "Settings plan" below.

### About / Diagnostics
- B: left-aligned stack of plain lines (version, console host, PID, pipe name with the full SID, start time, log folder). Make it a two-column facts list; hide the pipe name behind "Copy".
- B: the two checkboxes are detached from their labels (X6); "Collect diagnostics" crowds the "Detected agents" heading (no spacing).
- B: the runtime self-check table has 4 long, uppercase column rows ("SC-H01 CONSOLE HOST SELECTION (04 §1)") that are hard to scan; show the result as a status pill first, ID and description second, capability text collapsed.
- C: "Pending check" for every row until checks run; say "Not run yet".

### Command palette
- B: the list is a stack of full-width bordered buttons; it reads like a form. Use a flat list with a highlighted row, group headings ("Go to", "Sessions", "Actions") and the shortcut on the right.
- C: there is a "Close" button in the footer; Escape is enough.

### New session dialog (done in U-11, re-checked live)
- Good. C: the Folder field starts empty even though recent folders exist; pre-fill the most recent.

### Handoff dialog (re-checked live)
- Good. C: "Ask the source agent to write a summary first" checkbox row has extra left padding.

### Timeline drawer (re-checked live)
- Good. C: "▶ daemon" source disclosure shows only the source name when opened (repeats itself); show it as a plain tag.

## Settings plan (the largest piece)

Order and wording. Each field gets a plain title, a one-line hint, a unit where it has one, and the right control (switch, number with unit, choice, text, list). Technical groups go under an "Advanced" fold. The raw key stays visible as small monospace text under the title so people can match it to `config.toml`, and unknown keys still appear with a generated title, so new daemon settings never disappear.

1. **Appearance**: Theme (Follow Windows, Light, Dark, High contrast), Screen reader mode, plus the config file location and "Open folder".
2. **General**: start at login, close the background service when idle (minutes), language.
3. **Terminal**: font family, font size, scrollback lines, keep scrollback after exit, confirm large pastes (characters), most live terminals, keys that go to the terminal instead of Switchbay, Shift+Enter behaviour per agent.
4. **Notifications**: show notifications, notify when done, global shortcut.
5. **Approvals**: wait time before an approval times out (seconds), hold time between approvals, hold approvals when the window is closed.
6. **Quota**: warn at (%), offer a handoff at (%).
7. **Handoff**: offer when done, hide the source session, complete automatically when done, launch prompt, summary prompt (multi-line).
8. **Updates**: check for updates, channel.
9. **Agents**: one row per agent (Claude Code, Codex, Antigravity, Gemini): on/off switch, executable path; the rest in that row's "More" fold.
10. **Keyboard**: readable action names, shortcut next to the name, reset button.
11. **Generic presets**: existing table, with the explanation shortened and the form in a dialog.
12. **Advanced** (folded): State detection timings, Privacy (store prompts, store raw payloads, redaction patterns), Retention (days), Logging, Launcher, Footprint.

Behaviour: one sticky bar at the top with "Unsaved changes", Save and Discard; Save stays as is (the same `config.set` patch), only the layout changes. Number fields keep the "needs a number" error. All current labels stay reachable by accessible name (tests are updated to the new titles).

## Design order

1. Shell: X1, X2, X3, X4, X5, X7, X8, X9 (no behaviour change).
2. Settings and About.
3. Profiles forms and cards; Handoffs and Inbox history tables.
4. Command palette; Inventory; empty states.
5. Colour pass on the real app in all three themes; keyboard and focus check (X11).

## Status (first design pass)

Fixed: X1 (fleet cards fit their column), X2 and X5 (sidebar runs full height, scrolls on its own, truncates names), X3 (the window no longer scrolls as a whole: the title bar and status bar stay put and the focus pane fills the space between them), X4, X7, X8 (the "no update information" line moved into About). Settings (rewritten per the plan above, with titles, hints, units, switches, a sticky save bar), About, Profiles (form and cards), Handoffs (action buttons, status pill, date), Inbox history ("Removed session" instead of an id, one filter row), command palette, Inventory empty state, Split and Focus empty states.

Not changed on purpose: X9 (the status bar counts live sessions and the wording is quoted in docs/09 §2 and its test), X10 (profile colour comes from the profile's own setting), the Grid filter popover (the filters wrap on narrow windows, which is acceptable for now).

Verified afterwards: X11. A scripted Tab walk through all seven screens (36 to 91 stops each) found a visible focus change on every stop, nothing off-screen and no trap; the launch, palette and handoff dialogs keep focus inside. One real finding, fixed: Tab went through the whole sidebar before the page, so a "Skip to content" link now appears on focus. Light and high-contrast themes were checked on Settings, Profiles, About and Handoffs. The focus pane height was confirmed in the installed app (terminal bottom 788 px, status bar 812 px).
