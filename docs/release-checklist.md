# Release checklist

The manual release checklist named by [13 §11](13-repo-build-release.md#11-release-process), VT-16 ([14 §2](14-implementation-plan.md)) and D-02. Copy sections 1–8 into the release issue for each `vX.Y.Z`, tick each box, and paste real numbers, not "ok". Any unticked **Release blocker** stops the release.

| Field | Value |
|---|---|
| Version / tag | |
| Commit | |
| Date | |
| Tester | |
| Machine (Windows build, x64/arm64, VM or physical) | |
| Agent versions (`--version`) | Claude Code: · Codex CLI: · Antigravity CLI: · Gemini CLI: |

## 1. Automated gates (release blocker)

Run on the tagged commit. Paste the totals.

- [ ] `cargo fmt --check`
- [ ] `cargo clippy --workspace --all-targets --offline -- -D warnings`: 0 warnings
- [ ] `cargo deny --offline check`: advisories, bans, licenses, sources ok
- [ ] `cargo test --workspace --offline --no-fail-fast -- --test-threads=1` from **PowerShell**: ___ passed / ___ failed / ___ ignored
- [ ] The same from **Git Bash**: ___ / ___ / ___
- [ ] `pnpm -C app test` (vitest): ___ passed; `pnpm -C app check`: 0 errors; `pnpm -C app lint`: clean
- [ ] `pnpm -C app e2e` (E2E-01 … E2E-12 and the NFR-017 keyboard test, including the axe audit): ___ / ___
- [ ] `./scripts/policy-lint.ps1`: `policy-lint: ok` (VT-15)
- [ ] `cargo test -p sb-daemon policy`: 6 passed (VT-15)
- [ ] CI run on the tag is green, including `pnpm audit --prod` (or each finding waived below with a reason)
- [ ] `release.yml` dry run (VT-14) produced the NSIS installer, `SHA256SUMS` and attestations; `python scripts/test-release-workflow.py` passes
- [ ] Performance suite `tests/perf` meets NFR-001 … NFR-012 (V-01); paste the report path
- [ ] Fuzzing (V-03): `fuzz/run-all.ps1 -Seconds 3600` (or the Fuzz workflow dispatched with `seconds=3600`): no crashes in one hour per target
- [ ] No new temp folders (`sb-*`, `switchbay-*`) and no stray `switchbayd`, `OpenConsole` or fake-agent processes after the runs

Waivers (`pnpm audit`, advisories): ___

## 2. Security checklist ([12 §6](12-security-privacy.md#6-security-checklist-for-releases))

| Check | Where it is proven | ✔ |
|---|---|---|
| `cargo deny` clean; RustSec advisories (`cargo deny check advisories` covers `cargo audit`); `pnpm audit --prod` clean or waived | section 1 | [ ] |
| No new Tauri capability without review | `app/src/lib/security/capabilities.test.ts` pins the permission list, CSP and plugin list. A change there needs a reviewer's note here: ___ | [ ] |
| Hook receiver: wrong nonce, Origin present, wrong Host, oversize body, non-JSON → rejected | `crates/sb-hookd/src/tests.rs` | [ ] |
| Pipe: bad token, no hello, oversized frame, second-instance squat | `crates/sb-ipc/tests/ipc_conformance.rs` IPC-01, IPC-02, IPC-05 | [ ] |
| Footprint test with fake agents | `crates/sb-testkit/tests/z01_footprint.rs` (VT-12) | [ ] |
| No outbound connections with updates off (NFR-016) | `crates/sb-testkit/tests/v03_network.rs`, plus the manual check in section 4.8 | [ ] |
| Parsers fuzzed: frame codec, OSC/VT, hook bodies, title JSON | `fuzz/` (V-03), section 1 | [ ] |
| Log field allowlist | `sb-daemon/src/logging.rs` `allowlist_drops_forbidden_fields_and_keeps_allowed_ids` | [ ] |
| Release artifacts signed: updater signature always, Authenticode when available; `SHA256SUMS` and attestations published | section 3 | [ ] |
| Vendor-terms policy (VT-15) passes; README disclaimer present (12 §7.2) | section 1 and `policy_ui_login_wording_and_readme_disclaimer` | [ ] |

## 3. Artifacts and signing ([13 §9](13-repo-build-release.md#9-signing))

- [x] (2026-12-13, key id C3158315A8A9DE7C; both Actions secrets set by the maintainer) `plugins.updater.pubkey` in `app/src-tauri/tauri.conf.json` is the real release key, not `SWITCHBAY_RELEASE_PUBLIC_KEY_PLACEHOLDER`. The private key and its password live only in the `TAURI_SIGNING_PRIVATE_KEY` / `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` Actions secrets, never in the repo or on a shared drive.
- [ ] The release ran on GitHub-hosted runners with no cache.
- [ ] The draft release has: NSIS `.exe`, MSI (once P-04 lands), `latest.json`, the `.sig`, `SHA256SUMS`, provenance attestation.
- [ ] `Get-FileHash <installer> -Algorithm SHA256` matches the `SHA256SUMS` line.
- [ ] `gh attestation verify <installer> --repo SammySN-car/switchbay` succeeds.
- [ ] The updater accepts the new `latest.json` from the previous release, and an altered signature is refused (SC-R02).
- [ ] Authenticode: not yet (README SmartScreen text present) / signed by SignPath (V-04). Microsoft's `conpty.dll` and `OpenConsole.exe` keep Microsoft's signatures.
- [ ] NSIS installer ≤ 25 MB (NFR-015): ___ MB.

## 4. VT-16: real-agent matrix (release blocker)

### 4.1 Safety rules (read before starting)

These come from AGENTS.md and [12 §7.1](12-security-privacy.md#71-rules) and are not optional.

- Use a **clean Windows 11 VM** with test accounts where possible ([13 §11](13-repo-build-release.md#11-release-process) step 3). On a developer's own machine, Claude Code and Codex run **only** with throwaway `CLAUDE_CONFIG_DIR` and `CODEX_HOME` folders created for this run, and Gemini CLI with a throwaway `GEMINI_CLI_HOME` and an API key; agy cannot be pointed at another folder, so agy uses the tester's own account. Write down the throwaway folders here: ___
- **The tester signs in** inside each vendor CLI. Switchbay, scripts and any assisting agent never type, read, copy or store passwords, API keys, tokens or login codes, and never open credential files.
- **The tester clicks every Allow / Deny.** Nothing is auto-approved and no bypass flag (`--dangerously-skip-permissions`, `--yolo`, `--full-auto`, approval policy `never`, …) is passed.
- Point the throwaway folders at Switchbay through a **profile** (`claudeConfigDir`, `codexHome`, `geminiCliHome`), not through environment variables on the Switchbay or daemon process. Sessions get a fresh user environment block (04 §4 step 1), so variables set on the launcher never reach the agent: in the 2026-12-13 run one Claude session started against the real `~/.claude` this way (idle, no prompt sent, stopped after about 4 minutes; footprint check: 0 Switchbay changes).
- Take a footprint baseline of the default profile **before** the first agent launch (J6 step 1) and keep it until the end.
- Use a scratch git repository (for example `C:\vt16\shop` with a few commits), never a real project.
- Afterwards: delete the throwaway folders, the scratch repo and the test worktrees; the agy session history stays with the tester's account.

### 4.2 Matrix

Tick a cell when the expected behaviour is seen; write the deviation otherwise. `n/a` cells are not part of that agent's design. "Partial" is allowed only where marked, with the reason written down.

| Journey ([01 §3](01-product-spec.md#3-user-journeys)) | Claude Code | Codex CLI | Antigravity CLI | Gemini CLI (API key) |
|---|---|---|---|---|
| **J1.1** Fleet shows sessions with chip, source, cwd, branch, agent, profile | [ ] | [ ] | [ ] | [ ] |
| **J1.2** New session in a new worktree: `Starting · process` → `Idle` from the agent's own source | [ ] `Idle · hook` | [ ] app-server | [ ] `status_cmd` | [ ] hook / title |
| **J1.3** Typing a prompt moves the chip to `Working` | [ ] | [ ] | [ ] | [ ] |
| **J1.4** A permission prompt turns the chip amber (`Needs you · permission`), toast and inbox badge appear | [ ] | [ ] | [ ] | [ ] |
| **J1.5** Ctrl+Shift+J jumps to the oldest waiting session | [ ] | [ ] | [ ] | [ ] |
| **J1.6** Finished turn shows `Done` (bold, unseen), then `Idle` after focus and typing | [ ] | [ ] | [ ] | [ ] |
| **J1.7** Close and reopen the window: agents keep running, panes reattach with scrollback | [ ] | [ ] | [ ] | [ ] |
| **J2** Inbox card with tool, full command, cwd, age | [ ] | [ ] | [ ] alert-only | [ ] alert-only |
| **J2** Allow once from the inbox; the agent proceeds; History says "Allowed once by you" | [ ] | [ ] | n/a | n/a |
| **J2** Deny from the inbox; the agent's own prompt closes | [ ] | [ ] TUI prompt dismissed | n/a | n/a |
| **J2** Alert-only card says "can only be answered in its pane" and **Jump to pane** works | n/a | [ ] (TUI mode only) | [ ] | [ ] |
| **J2** Ignored card turns into "Answer in pane" after 20 s or on pane focus; the native dialog answers | [ ] | n/a | n/a | n/a |
| **J3** Limit hit → `Error · rate limit`, quota strip at 100 %, **Hand off…** banner. *Partial allowed*: a real rate limit cannot be forced; if none occurs, start the handoff from the session menu with reason `manual` and note "J3 partial: no real limit" | [ ] / partial | [ ] / partial | [ ] / partial | n/a |
| **J3** Handoff dialog: target picker, preview of `HANDOFF.md` (last message, git status, diff stat, branch, HEAD), dirty-tree notice | [ ] Claude→Codex | | [ ] Claude→agy | |
| **J3** Launch writes `.switchbay/handoffs/hof_…/HANDOFF.md` + `meta.json`; the target starts in the same worktree with the fixed prompt; board and chain view update | [ ] Claude→Codex | | [ ] Claude→agy | |
| **J4** Resume source creates a return package (`resume_back`) and resumes the original conversation; chain `Claude → Codex → Claude` | [ ] | [ ] | | |
| **J5** Second profile: launching creates the empty folder after confirmation; the CLI asks to sign in inside the pane; the button says "Open <CLI> to sign in" | [ ] | [ ] | n/a (one account) | [ ] |
| **J5** Quota strip shows one row per profile from that profile's sessions | [ ] statusline | [ ] app-server | [ ] title / `agy usage` | n/a (no quota source) |
| **J6** Footprint **Check now** after all runs: "0 changes attributable to Switchbay" | [ ] | [ ] | [ ] (SC-A04) | [ ] |
| **J6** Inventory lists MCP servers, plugins, skills, hooks and instruction files from the agent's own list commands | [ ] | [ ] | [ ] | [ ] |

### 4.2.1 Run record: 2026-12-13 (v0.1.0, developer machine)

Tester: the maintainer did sign-ins, trust prompts and every Allow/Deny click on Claude cards. An assisting agent drove launches, prompts and checks over the pipe protocol and answered Codex/agy pane prompts in the scratch repo only. Throwaway homes: `C:\vt16\claude-home`, `C:\vt16\codex-home` via profile `vt16`; scratch repo `C:\vt16\shop`. agy on the maintainer's account (default profile).

Versions: Claude Code 2.1.346; Codex 0.177.1 (not the pinned 0.174.0, so **TUI-only**); agy 1.5.9; Gemini CLI 0.55.1 (**not tested**: Google sign-in for individuals now redirects to Antigravity, and the maintainer chose agy instead; API-key and Vertex users are still supported by the adapter).

| Journey | Claude Code | Codex (TUI-only) | Antigravity CLI |
|---|---|---|---|
| J1.1 fleet row | ✓ | ✓ | ✓ |
| J1.2 new worktree | ✓ `--worktree` (after folder trust; see finding 3) | ✓ (Codex's own worktree) | n/a in this run |
| J1.3 Working | ✓ hook | ✓ OSC 7501 | ✓ OSC 7501 |
| J1.4 Needs you · permission | ✓ hook | ✓ chip; **no inbox card** (finding 1, fixed) | ✓ chip; card only for the first prompt of a run (finding 1, fixed) |
| J1.6 Done → Idle | ✓ (Idle via agents list about 17 s after Done) | ✓ | ✓ |
| J1.7 UI killed and relaunched | ✓ sessions kept, panes reattached, same daemon pid | ✓ | ✓ |
| J2 Allow once from inbox | ✓ resolved by inbox, edit applied | n/a (TUI-only) | n/a |
| J2 Deny from inbox | ✓ resolved by inbox, Claude reported the denial | n/a (TUI-only) | n/a |
| J2 card → pane after 20 s / on pane focus | ✓ both | n/a | n/a |
| J2 alert-only card | n/a | ✓ startup trust card | ✓ setup and trust cards |
| J3 handoff (partial: reason `manual`, no real limit) | source | ✓ Claude→Codex, read HANDOFF.md, restated task | ✓ Claude→agy (worktree), read HANDOFF.md |
| J4 resume_back | ✓ same conversation, return package, chain Claude→Codex→Claude, manual mode kept | | |
| J5 quota | ✓ statusline (5 h 46 %, 7 d 83 %) | none (TUI mode has no quota source) | refresh says "requires Antigravity CLI 1.5.22 or newer" ✓ |
| J6 footprint | pass, 0 Switchbay changes (vt16 and default) | pass | pass |

Findings (details in DEVIATIONS.md, "VT-16 run 2026-12-13"):
1. **Fixed (C-18):** an alert-only card was created only for the first prompt of a run, because resolved cards matched the duplicate check.
2. **Fixed (C-26):** `quota.refresh` on a non-agy session returned the Antigravity version message.
3. **Fixed (C-13):** Claude `--worktree` before the folder is trusted exited with "Workspace trust not yet accepted" and Switchbay showed only `Exited`. The launch is now refused with a clear message, and any early exit keeps its last screen line.
4. **Fixed (C-16):** Gemini's folder-trust question showed as `Done · title`; Gemini's on-screen dialogs (trust, auth, daily usage limit) now set the chip.
5. **Fixed (C-04):** the 1.5 s vendor version probe timed out for Gemini (about 1.55 s); now 10 s.
6. **Re-pinned (X-01):** Codex is pinned to 0.177.1 now; app-server mode (inbox Allow/Deny, quota) still needs a real-agent pass.
7. **Fixed earlier (P-01, C-04):** installer output path; vendor detection.

### 4.2.2 Run record: 2026-12-13, second pass (Codex app-server, Gemini API key)

Versions: Codex 0.177.1 (pinned, app-server over loopback ws), Gemini CLI 0.73.0 (API key). Throwaway profile `VT-16b throwaway`: `CODEX_HOME=C:\vt16\codex-home`, `GEMINI_CLI_HOME=C:\vt16\gemini-home`, scratch repo `C:\vt16\shop`. The tester signed in and clicked every approval. Footprint: `~/.gemini` unchanged; `~/.codex` changed only through the tester's own Codex processes (CLI since 11 Dec, app-server daemons 0.177.4), not through Switchbay's sessions.

Seen working on the real CLIs (after the fixes below):
- **Codex:** `Idle`, `Working`, `Done` and `Needs you · permission` from `app_server`. Codex's update offer showed as `Needs you · question` ("Codex update prompt"). Quota row `codex:primary` 0 % of 43 200 min, plan `free`, the same as Codex's `/status`. `approvals: answer` with SC-X05 and SC-X09 passing. A command approval answered **Allow** from the inbox (resolved by `inbox`, channel `codex_app_server`), and Codex ran the command. After the fixes, a rerun with the new daemon: a command approval answered **Deny** from the inbox (resolved `denied` by `inbox`, channel `codex_app_server`). Codex reported that the command was rejected, and there was no alert-only twin. Two earlier cards had expired after the 120 s window before the click reached them; the pane fallback worked both times.
- **Gemini:** the sign-in screen showed as `Needs you` ("choose Use Gemini API Key"). Idle → Working → Needs you · permission → Done, all from the title. The real daily limit showed as `Error · rate limit` ("… for all Pro models; resets at 13:30"), with a Daily quota row at 100 %, resetting at midnight Pacific.

Findings, all fixed the same day with tests:
1. Codex was listed as `degraded` at the pinned version (X-01).
2. `session.sendText` submit left the text unsent in Codex and Gemini; handoffs were affected too (C-09).
3. Gemini 0.73 ignores the injected system defaults file, so its hooks are off. Now named as the SC-G02 reason, and `handoffLastMessage` is `none` (C-16).
4. Codex 0.177 cannot resume a thread before its first turn, so there was no subscription, no quota and no inbox answering. Fixed with a retry on `thread/status/changed`; an empty second thread no longer undoes it (C-15).
5. Parsing for Codex 0.177's `individualLimit` was added (C-15). It turned out not to be the cause of finding 4.
6. Each Codex inbox card came with an alert-only twin, built from the `waitingOnApproval` status, that closed at once as answered in the pane. Alerts are now held back for 2 s in app-server mode (C-15).
7. Codex 0.177 may default eligible sessions to `auto_review`. Switchbay now always passes `approvals_reviewer=user` (C-15).

Open:
- Gemini 0.73+ runs without Switchbay's hooks, so its handoff last message is `none` (the same degraded state 05 defines for agy and Codex TUI mode). State still comes from the title. Measured in the Gemini bundle: Gemini loads system settings files only when the file and every ancestor folder are owned by an administrator or SYSTEM and not writable by ordinary users. No per-user location passes, and the user settings file is the user's own config (zero footprint). Restoring hooks is opt-in: `scripts\gemini-hooks.ps1 install` (11 §4.6, one UAC prompt, copy under `%ProgramFiles%\Switchbay`). `C:\ProgramData` cannot be used (ordinary users can write there). **Still to do:** run `install` on a real Gemini 0.73+ and confirm `SC-G02` reports hooks active and `handoffLastMessage` is no longer `none`.

### 4.3 Capability table texts ([16](16-runtime-self-checks.md))

Open **About** (title bar; the *About / Diagnostics* screen, section *Detected agents*) and copy the capability text shown for each agent, after at least one run of it. A fallback text is not a failure by itself; write the reason and check that the fallback behaviour matches 16.

| Check | Expected pass text | Seen |
|---|---|---|
| SC-H01 | `Console host: OpenConsole <version> (bundled, passthrough)` | |
| SC-H02 | `Passthrough mode: on` | |
| SC-H03 | `OSC 7501: active` / `not used by this agent run` | |
| SC-H04 | `Launch: node-direct (<script>)` or `native exe via npm shim` | |
| SC-H06 | `Ctrl+Break: available` | |
| SC-H08 | `Payload: verified` | |
| SC-C01 / C02 | `Hooks: http (127.0.0.1)` | |
| SC-C03 | `Injection: --plugin-dir + --settings` | |
| SC-C04 | `Approvals: answer from inbox (native dialog stays live)` or the 20 s text | |
| SC-C05 | `Allow for session: available` | |
| SC-C06 / C07 | `Session registry: sessions/<pid>.json`; `Agent list: …` | |
| SC-C08 | `Folder trust: trusted` / `Claude will ask in the pane` | |
| SC-C09 / C10 | `Quota: Claude statusline`; `Statusline chain: …` | |
| SC-C11 | `Shift+Enter: newline (Ctrl+J)` | |
| SC-C12 | `Login storage: in this profile (file)` / `OS credential store` | |
| SC-X01 | `Codex mode: app-server (pinned 0.177.1)` or `TUI only (version <v> not pinned)` | |
| SC-X02 / X03 | `Codex transport: unix socket` / `ws loopback (token)` | |
| SC-X06 | `Codex approvals: answer from inbox` | |
| SC-X11 | `Codex status: OSC 7501 + OSC 9` | |
| SC-X12 | `Shift+Enter: newline (ESC CR)` | |
| SC-G01 | `Gemini hooks: injected` | |
| SC-G02 / G03 | `Gemini status: hooks + title`; `Window-title status: on` | |
| SC-G04 | `Gemini OSC 9: on` | |
| SC-G06 | `Login storage: in this profile` / `env-based` | |
| SC-A01 | `agy flags: complete` | |
| SC-A02 | `agy status: title relay` | |
| SC-A03 | `agy OSC 7501: auto` / `forced on` | |
| SC-A04 | `agy injection: --settings` | |
| SC-A05 | `agy resume: by id` | |
| SC-P01 | `<preset>: <version>` for each enabled preset | |
| SC-R01 | `Footprint: ok (<time>)` | |

### 4.4 Codex pin

- [ ] `codex --version` equals the pinned app-server version, or the release notes say which Codex versions run in TUI-only mode. (2026-12-13: the run used 0.177.1 against the 0.174.0 pin, so TUI-only. Re-pinned to 0.177.1 the same day (X-01); app-server mode still needs a real-agent pass.)

### 4.5 Keyboard and screen reader (NFR-017, V-02)

- [ ] The tester completes J1 steps 2–5 and J2 Allow/Deny with the keyboard only.
- [ ] With Narrator (or NVDA), the fleet chips, inbox cards and dialogs announce their state and controls; new waiting sessions are announced once.
- [ ] With a terminal focused, Ctrl+K, Ctrl+Shift+I and Ctrl+Tab still work, so focus can leave the pane with the keyboard.
- [ ] The Inbox count is announced when an approval arrives while another screen is open.
- [ ] Windows contrast themes (forced colours) and 200 % display scaling: every control stays visible and usable, and the focus ring stays visible.

### 4.6 Install and uninstall (VT-14, P-05)

- [ ] Interactive install to `%LOCALAPPDATA%\Programs\Switchbay` without admin; Start-menu shortcut; toasts show the app name.
- [ ] "Start Switchbay daemon at login" stays off unless ticked.
- [ ] Update from the previous release through the updater.
- [ ] Interactive uninstall asks before stopping live sessions and offers "Also delete my Switchbay data" unticked by default.
- [ ] Silent install never starts the app; silent uninstall `/S` shows no dialog, exits 0 and keeps `%LOCALAPPDATA%\Switchbay` (removed only with `/PURGE`).
- [ ] After uninstall, the HKCU Run value is gone and no Switchbay process remains.

### 4.7 Vendor terms and naming (NFR-026)

- [ ] No vendor logos; agent icons are generic glyphs with text labels.
- [ ] No vendor name in the product, feature or package names (`policy-lint` covers manifests; review screens and release notes by eye).
- [ ] README carries the 12 §7.2 disclaimer and the SmartScreen text of 13 §9; About and Profiles carry the short disclaimer.
- [ ] Login buttons read "Open <CLI> to sign in".

### 4.8 Network (NFR-016)

- [ ] With `updates.check` off (Settings, section *updates*), run J1 for a few minutes and list Switchbay's sockets: `Get-NetTCPConnection -OwningProcess (Get-Process switchbayd, Switchbay).Id | Where-Object RemoteAddress -notin '127.0.0.1','::1','0.0.0.0','::'` returns nothing. The agents' own connections are not Switchbay's and are not counted.

## 5. D-02: names and trademark (before the first public announcement)

### 5.1 Trademark check (manual)

Search "Switchbay" (and "Switch bay") in classes 9 and 42. The automated search of 2026-12-09 ([signing-and-terms.md §3](../research_notes/Unknowns%20resolution/signing-and-terms.md#3-name-availability-switchbay-checked-2026-12-09)) was inconclusive: it found no "Switchbay" mark; the nearest were SWITCHBASE, SwitchBee and SwitchBot.

| Register | URL | Date | Checked by | Result (marks found, classes, status) |
|---|---|---|---|---|
| USPTO Trademark Search | https://tmsearch.uspto.gov/ | 2026-12-13 | Claude (browser, typed into the site's search box) | `switchbay`: no results. `switch bay`: the site matches each word on its own (10,645 SWITCH… hits), no SWITCH BAY mark seen. Control `switchbase`: 2 hits, so the search works. **SWITCHBASE is now LIVE/REGISTERED** (serials 99231710 and 99231717, reg. 8535364 and 8535365 on 2026-11-03, classes 9 and 42, Switchbase, Inc.). |
| WIPO Global Brand Database | https://branddb.wipo.int/ | 2026-12-13 | Claude (browser) | Brand name `switchbay`: no results. `switch bay`: matches each word on its own (31,557 hits); the top relevance-sorted results have no SWITCH BAY. Control `switchbase`: 3 hits (the two US registrations and an expired UK mark from 2010). |
| EUIPO eSearch plus | https://euipo.europa.eu/eSearch/ | 2026-12-13 | Claude (browser) | `switchbay` and `switch bay`: 0 trade marks, 0 owners. Control `switchbot`: 11 trade marks, so the search works. |

Automated re-check, 2026-12-13 (web search; the three registers above need JavaScript and must still be searched by hand):
- No "Switchbay" filing found in USPTO, UKIPO, WIPO or EUIPO results. Nearest marks in classes 9/42: **SWITCHBASE** (USPTO serials 99231710 and 99231717, Switchbase, Inc., filed June 2025, published for opposition 2025-12-09), SwitchBee, SwitchBot, SmartSwitch and SwitchGenius (UK).
- **Unregistered prior use:** SwitchBay B.V. (Amsterdam, KvK 66586836; "SecondPlayer, dba SwitchBay") runs switchbay.com, a marketplace for second-hand electronics. It is a different field (retail, class 35), but it is the same name, and the company holds the `.com` domain and the `@SwitchBay` X handle. Mention this to counsel if the decision is not clear-cut.
- "Switchbay" is also a generic switchgear term (for example in ABB REF542plus manuals).

Summary of the hand search (2026-12-13; not legal advice): no "Switchbay" or "Switch bay" mark in any of the three registers. The closest live mark in classes 9/42 is SWITCHBASE (US, registered 2026-11-03). Two other things to weigh: the unregistered prior use by SwitchBay B.V. (switchbay.com), and the generic switchgear meaning.

Decision (go / rename / ask counsel): **go** (2026-12-31, maintainer). The name stays Switchbay. Known risks accepted: SWITCHBASE (Switchbase, Inc., classes 9/42, one letter off) and unregistered prior use by SwitchBay B.V. (switchbay.com, retail). If either party objects, the fallback is a rename; see §5.2 for the names still to reserve.

### 5.2 Name reservation

| Name | Registry | Placeholder | Owner account | Done |
|---|---|---|---|---|
| `switchbay` | crates.io | 0.0.0 | | [ ] |
| `switchbay-daemon` | crates.io | 0.0.0 | | [ ] |
| `switchbay-hook` | crates.io | 0.0.0 | | [ ] |
| `switchbay` | npm | 0.0.0 | | [ ] |
| `switchbay-app` | GitHub organisation | — | SammySN-car (owner) | [x] 2026-12-31 |

The workspace crates are `publish = false`; the placeholders are separate, empty packages published by a maintainer by hand.

Availability re-checked 2026-12-13: crates.io `switchbay`, `switchbay-daemon`, `switchbay-hook` → 404 (free); npm `switchbay` → 404 (free); GitHub organisation `switchbay-app` → free; GitHub `switchbay` → an organisation created 2026-11-30 with no public repositories, not owned by this project's account. Note: the crates.io usage policy prohibits reserving names with empty placeholders, so publish a crate under a name only when it has real content (for example `switchbay-hook` once it is useful on its own). Until then this row stays open. A published crate can be yanked but never deleted.

## 6. Distribution (from v0.2, D-01)

- [ ] winget manifest PR (`Switchbay.Switchbay`, nullsoft, user scope, `InstallerUrl` = the GitHub asset URL) opened by the release automation.
- [ ] Scoop bucket `switchbay-app/scoop-bucket` manifest updated (silent `/S` install, autoupdate block).

## 7. Publish

- [ ] Release notes: changes, agent compatibility matrix ([05 §6](05-agent-adapters.md#6-capability-table-published)), the VT-16 results summary, known fallbacks, docs changelog.
- [ ] Publish the draft; `latest.json` is live; the previous release's updater sees the update.

## 8. Sign-off

| Role | Name | Date |
|---|---|---|
| Tester (VT-16) | | |
| Approver | | |
