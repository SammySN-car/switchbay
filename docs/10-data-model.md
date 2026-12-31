# 10. Data model

Related: [03 IPC types](03-ipc-protocol.md#5-shared-types-normative-typescript-notation) · [06 provenance](06-state-machine.md#7-provenance-recording) · [12 privacy](12-security-privacy.md#5-handling-the-users-data)

Crate: `sb-store` (rusqlite 0.43.0 with feature `bundled`, rusqlite_migration 2.9.0). Single writer task in the daemon; readers use a small pool of read-only connections. The UI never opens the database.

## 1. Conventions

- IDs: ULID strings with prefixes `ses_`, `run_`, `apr_`, `hof_`, `prf_`, `inv_`, `fpc_` (crate `ulid` 3.0.0); `prf_default` is fixed. Timeline/claim rows use `INTEGER PRIMARY KEY` (rowid).
- Times: `INTEGER` epoch milliseconds UTC.
- JSON columns: `TEXT` containing JSON, checked with `json_valid()`.
- Enums: `TEXT` with `CHECK (… IN (…))` using the exact string values of [03 §5](03-ipc-protocol.md#5-shared-types-normative-typescript-notation).
- Booleans: `INTEGER` 0/1.
- Everything stored passes the redactor first ([12 §5](12-security-privacy.md#5-handling-the-users-data)).

## 2. Connection settings

```sql
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;
PRAGMA foreign_keys = ON;
PRAGMA busy_timeout = 2000;
PRAGMA temp_store = MEMORY;
PRAGMA wal_autocheckpoint = 1000;
```

Writer batching: up to 200 rows or 50 ms per transaction (NFR-020). `PRAGMA user_version` is managed by rusqlite_migration. Weekly `PRAGMA optimize` and `VACUUM` only when the free-list exceeds 25 % (during idle).

## 3. DDL (normative)

Migration `0001_init.sql`:

```sql
CREATE TABLE profiles (
  profile_id        TEXT PRIMARY KEY,                 -- prf_default | prf_<ulid>
  name              TEXT NOT NULL UNIQUE,
  color             TEXT NOT NULL DEFAULT '#888888',
  claude_config_dir TEXT,                             -- NULL = agent default (no env set)
  codex_home        TEXT,
  gemini_cli_home   TEXT,                             -- parent of .gemini
  agy_adc_file      TEXT,                             -- migration 0004: Antigravity ADC credentials file path (never opened)
  gemini_share_trust INTEGER NOT NULL DEFAULT 1 CHECK (gemini_share_trust IN (0,1)), -- GEMINI_CLI_TRUSTED_FOLDERS_PATH → Default profile's trust file (05 §4.3)
  env_json          TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(env_json)), -- per-profile env map; credential var names are REJECTED here (04 §4 step 6)
  keep_env_json     TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(keep_env_json)), -- names of inherited credential vars NOT to strip; names only, never values
  is_default        INTEGER NOT NULL DEFAULT 0 CHECK (is_default IN (0,1)),
  created_at        INTEGER NOT NULL,
  updated_at        INTEGER NOT NULL
);
INSERT INTO profiles (profile_id, name, is_default, created_at, updated_at)
  VALUES ('prf_default', 'Default', 1, 0, 0);

CREATE TABLE sessions (
  session_id        TEXT PRIMARY KEY,                 -- ses_<ulid>
  name              TEXT NOT NULL,
  agent             TEXT NOT NULL CHECK (agent IN ('claude','codex','gemini','agy','generic')),
  preset_id         TEXT,
  profile_id        TEXT NOT NULL REFERENCES profiles(profile_id),
  cwd               TEXT NOT NULL,
  repo_root         TEXT,
  worktree_path     TEXT,
  worktree_name     TEXT,
  worktree_created_by_agent INTEGER NOT NULL DEFAULT 0,
  agent_session_id  TEXT,                             -- Claude/Gemini UUID, Codex thread id, agy conversation id
  launch_options    TEXT NOT NULL CHECK (json_valid(launch_options)), -- model, extraArgs, codex mode (app_server|tui) and transport, launch mode, console host; never the prompt unless privacy.store_prompts
  state             TEXT NOT NULL DEFAULT 'starting',
  state_json        TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(state_json)), -- last StateInfo
  live              INTEGER NOT NULL DEFAULT 0,       -- 1 while a run is active; used for crash recovery (FR-108)
  removed           INTEGER NOT NULL DEFAULT 0,       -- forgotten by the user (kept until retention)
  created_at        INTEGER NOT NULL,
  updated_at        INTEGER NOT NULL,
  last_activity_at  INTEGER
);
CREATE INDEX sessions_live ON sessions(live) WHERE live = 1;
CREATE INDEX sessions_repo ON sessions(repo_root);

CREATE TABLE runs (
  run_id            TEXT PRIMARY KEY,                 -- run_<ulid>
  session_id        TEXT NOT NULL REFERENCES sessions(session_id) ON DELETE CASCADE,
  kind              TEXT NOT NULL CHECK (kind IN ('launch','resume','handoff_target')),
  agent_version     TEXT,
  program           TEXT NOT NULL,                    -- resolved path (claude.exe or cmd.exe)
  args_json         TEXT NOT NULL CHECK (json_valid(args_json)),  -- argv with the prompt replaced by '<prompt:N chars>' unless privacy.store_prompts
  pid               INTEGER,
  started_at        INTEGER NOT NULL,
  ended_at          INTEGER,
  exit_code         INTEGER,
  end_reason        TEXT CHECK (end_reason IN ('exit','killed','stopped','daemon_exit','launch_failed')),
  hook_port         INTEGER,
  capabilities_json TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(capabilities_json))
);
CREATE INDEX runs_session ON runs(session_id, started_at);

CREATE TABLE timeline_events (
  event_id          INTEGER PRIMARY KEY,
  session_id        TEXT NOT NULL REFERENCES sessions(session_id) ON DELETE CASCADE,
  run_id            TEXT REFERENCES runs(run_id) ON DELETE CASCADE,
  at                INTEGER NOT NULL,
  kind              TEXT NOT NULL CHECK (kind IN ('session_start','session_end','prompt','tool_request','tool_done',
                     'tool_failed','approval_requested','approval_resolved','stop','stop_failure','notification',
                     'state','quota','handoff','osc','process','note')),
  source            TEXT NOT NULL,
  summary           TEXT NOT NULL,                    -- ≤ 300 chars, redacted
  data_json         TEXT CHECK (data_json IS NULL OR json_valid(data_json))
);
CREATE INDEX timeline_session_at ON timeline_events(session_id, event_id DESC);

CREATE TABLE state_claims (
  claim_id          INTEGER PRIMARY KEY,
  session_id        TEXT NOT NULL REFERENCES sessions(session_id) ON DELETE CASCADE,
  run_id            TEXT NOT NULL REFERENCES runs(run_id) ON DELETE CASCADE,
  at                INTEGER NOT NULL,
  source            TEXT NOT NULL CHECK (source IN ('hook','app_server','status_cmd','agents_json','title','osc7501','osc9','osc777',
                     'bell','heuristic','process','user','daemon')),
  state             TEXT NOT NULL,
  kind              TEXT,                              -- needsYou kind or error kind
  detail            TEXT,
  lock_id           TEXT,
  expires_at        INTEGER,
  accepted          INTEGER NOT NULL CHECK (accepted IN (0,1))
);
CREATE INDEX claims_session ON state_claims(session_id, claim_id DESC);

CREATE TABLE state_transitions (
  transition_id     INTEGER PRIMARY KEY,
  session_id        TEXT NOT NULL REFERENCES sessions(session_id) ON DELETE CASCADE,
  run_id            TEXT NOT NULL REFERENCES runs(run_id) ON DELETE CASCADE,
  at                INTEGER NOT NULL,
  from_state        TEXT NOT NULL,
  to_state          TEXT NOT NULL,
  to_kind           TEXT,
  source            TEXT NOT NULL,
  claim_id          INTEGER REFERENCES state_claims(claim_id) ON DELETE SET NULL,
  reason            TEXT NOT NULL CHECK (reason IN ('claim','override','lock','unlock','timeout','seen','exit'))
);
CREATE INDEX transitions_session ON state_transitions(session_id, transition_id DESC);

CREATE TABLE approvals (
  approval_id       TEXT PRIMARY KEY,                 -- apr_<ulid>
  session_id        TEXT NOT NULL REFERENCES sessions(session_id) ON DELETE CASCADE,
  run_id            TEXT NOT NULL REFERENCES runs(run_id) ON DELETE CASCADE,
  agent             TEXT NOT NULL,
  channel           TEXT NOT NULL CHECK (channel IN ('claude_hook','codex_app_server','alert_only')),
  kind              TEXT NOT NULL CHECK (kind IN ('command','file_change','permissions','mcp_tool','tool','question','auth')),
  tool_name         TEXT,
  input_json        TEXT CHECK (input_json IS NULL OR json_valid(input_json)),   -- redacted
  suggestions_json  TEXT CHECK (suggestions_json IS NULL OR json_valid(suggestions_json)),
  cwd               TEXT,
  reason            TEXT,
  native_request_id TEXT,                             -- Codex JSON-RPC id / itemId
  status            TEXT NOT NULL CHECK (status IN ('pending','allowed','allowed_session','denied','cancelled_turn',
                     'timeout_native','answered_in_pane','expired','withdrawn')),
  option_chosen     TEXT,
  message           TEXT,
  resolved_by       TEXT CHECK (resolved_by IN ('inbox','pane','timeout','agent','daemon')),
  created_at        INTEGER NOT NULL,
  expires_at        INTEGER,
  resolved_at       INTEGER
);
CREATE INDEX approvals_pending ON approvals(status) WHERE status = 'pending';
CREATE INDEX approvals_session ON approvals(session_id, created_at DESC);

CREATE TABLE approval_events (
  id                INTEGER PRIMARY KEY,
  approval_id       TEXT NOT NULL REFERENCES approvals(approval_id) ON DELETE CASCADE,
  at                INTEGER NOT NULL,
  event             TEXT NOT NULL CHECK (event IN ('created','shown','responded','channel_written','channel_failed',
                     'resolved_externally','timeout','conflict','expired')),
  data_json         TEXT CHECK (data_json IS NULL OR json_valid(data_json))
);

CREATE TABLE quota_samples (
  id                INTEGER PRIMARY KEY,
  agent             TEXT NOT NULL,
  profile_id        TEXT NOT NULL REFERENCES profiles(profile_id) ON DELETE CASCADE,
  session_id        TEXT REFERENCES sessions(session_id) ON DELETE SET NULL,
  at                INTEGER NOT NULL,
  source            TEXT NOT NULL CHECK (source IN ('claude_statusline','codex_app_server','agy_title','agy_usage','gemini_screen')),  -- gemini_screen added in 0003
  window_id         TEXT NOT NULL,                    -- five_hour | seven_day | spend_limit | codex:<limitId>:primary|secondary | agy:<bucket id>
  used_percent      REAL,
  resets_at         INTEGER,
  window_minutes    INTEGER,
  cost_usd          REAL,                             -- Claude cost.total_cost_usd for the session
  tokens_json       TEXT CHECK (tokens_json IS NULL OR json_valid(tokens_json))
);
CREATE INDEX quota_latest ON quota_samples(agent, profile_id, window_id, at DESC);

CREATE TABLE handoffs (
  handoff_id        TEXT PRIMARY KEY,                 -- hof_<ulid>
  parent_handoff_id TEXT REFERENCES handoffs(handoff_id) ON DELETE SET NULL,
  source_session_id TEXT NOT NULL REFERENCES sessions(session_id),
  source_agent      TEXT NOT NULL,
  source_agent_session_id TEXT,
  target_agent      TEXT NOT NULL,
  target_preset_id  TEXT,
  target_profile_id TEXT NOT NULL REFERENCES profiles(profile_id),
  target_session_id TEXT REFERENCES sessions(session_id),
  reason            TEXT NOT NULL CHECK (reason IN ('manual','limit_hit','task_done','resume_back')),
  status            TEXT NOT NULL CHECK (status IN ('draft','awaiting_summary','ready','launching','launched',
                     'completed','failed','cancelled')),
  worktree_path     TEXT NOT NULL,
  branch            TEXT,
  head_commit       TEXT,
  dirty_count       INTEGER NOT NULL DEFAULT 0,
  package_dir       TEXT NOT NULL,
  launch_prompt     TEXT NOT NULL,
  user_note         TEXT,
  summary_requested INTEGER NOT NULL DEFAULT 0,
  summary_captured  INTEGER NOT NULL DEFAULT 0,
  created_at        INTEGER NOT NULL,
  launched_at       INTEGER,
  completed_at      INTEGER,
  error             TEXT
);
CREATE INDEX handoffs_status ON handoffs(status, created_at DESC);
CREATE INDEX handoffs_source ON handoffs(source_session_id);
CREATE INDEX handoffs_target ON handoffs(target_session_id);

CREATE TABLE handoff_events (
  id                INTEGER PRIMARY KEY,
  handoff_id        TEXT NOT NULL REFERENCES handoffs(handoff_id) ON DELETE CASCADE,
  at                INTEGER NOT NULL,
  from_status       TEXT,
  to_status         TEXT NOT NULL,
  note              TEXT
);

CREATE TABLE inventory_snapshots (
  snapshot_id       TEXT PRIMARY KEY,                 -- inv_<ulid>
  agent             TEXT NOT NULL,
  profile_id        TEXT NOT NULL REFERENCES profiles(profile_id) ON DELETE CASCADE,
  repo_path         TEXT,
  taken_at          INTEGER NOT NULL,
  items_json        TEXT NOT NULL CHECK (json_valid(items_json)),   -- InventoryItem[]
  errors_json       TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(errors_json))
);
CREATE INDEX inventory_latest ON inventory_snapshots(agent, profile_id, repo_path, taken_at DESC);

CREATE TABLE footprint_baselines (
  profile_id        TEXT NOT NULL REFERENCES profiles(profile_id) ON DELETE CASCADE,
  path              TEXT NOT NULL,                    -- absolute, normalised lower-case drive letter
  sha256            TEXT,                             -- NULL = file absent at baseline
  size              INTEGER,
  mtime             INTEGER,
  taken_at          INTEGER NOT NULL,
  PRIMARY KEY (profile_id, path)
);

CREATE TABLE footprint_checks (
  check_id          TEXT PRIMARY KEY,                 -- fpc_<ulid>
  profile_id        TEXT NOT NULL REFERENCES profiles(profile_id) ON DELETE CASCADE,
  trigger           TEXT NOT NULL CHECK (trigger IN ('manual','run_exit','startup')),
  run_id            TEXT REFERENCES runs(run_id) ON DELETE SET NULL,
  at                INTEGER NOT NULL,
  baseline_at       INTEGER,
  verdict           TEXT NOT NULL CHECK (verdict IN ('pass','fail','no_baseline')),
  files_checked     INTEGER NOT NULL,
  changes_json      TEXT NOT NULL CHECK (json_valid(changes_json))  -- FootprintChange[]
);

CREATE TABLE ui_state (
  key               TEXT PRIMARY KEY,
  value_json        TEXT NOT NULL CHECK (json_valid(value_json)),
  updated_at        INTEGER NOT NULL
);

CREATE TABLE repo_prefs (
  repo_common_dir   TEXT PRIMARY KEY,                 -- git common dir
  exclude_decision  TEXT CHECK (exclude_decision IN ('added','declined')),
  decided_at        INTEGER
);
```

## 4. Migrations

- Files `crates/sb-store/migrations/NNNN_name.sql`, embedded with `include_str!`, applied by `rusqlite_migration::Migrations::to_latest` at daemon start inside one transaction.
- Forward-only. A daemon that finds `user_version` greater than it knows refuses to start with exit code 5 and the message "database is from a newer Switchbay"; the UI shows it (relevant when a user downgrades).
- Before migrating, copy `switchbay.db` to `switchbay.db.bak-<oldversion>` (keep the last 2).
- Each migration has a test that applies all migrations to an empty DB and to a fixture DB from the previous release (`tests/fixtures/db/v0.N.db`).

## 5. Retention

Runs daily at 03:00 local or at daemon start if missed; batch deletes of 5,000 rows.

| Data | Default | Config key |
|---|---|---|
| `timeline_events` | 30 days | `retention.timeline_days` |
| `state_claims` | 7 days | `retention.claims_days` |
| `state_transitions` | 30 days | `retention.transitions_days` |
| `approvals`, `approval_events` | 90 days | `retention.approvals_days` |
| `quota_samples` | 14 days, but keep the latest sample per (agent, profile, window) forever | `retention.quota_days` |
| `inventory_snapshots` | last 10 per (agent, profile, repo) | `retention.inventory_keep` |
| `footprint_checks` | 90 days | `retention.footprint_days` |
| `sessions` with `removed = 1` | 7 days after removal, then delete cascade | `retention.removed_sessions_days` |
| Exited, not removed sessions | kept until removed by the user | — |
| `handoffs` | forever (small; the user deletes) | — |
| `<run>\sessions\<id>\` runtime dirs | 24 h after the run ends | — |
| Persisted scrollback files (opt-in) | 7 days | `retention.scrollback_days` |
| Logs | 10 files × 10 MiB rolling | `logging.max_files` |

**Clear history** (Settings → Privacy) deletes timeline, claims, transitions, approvals, quota samples and scrollback files, then `VACUUM`.

## 6. File locations

| Path | Content | ACL |
|---|---|---|
| `%LOCALAPPDATA%\Programs\Switchbay\` | Installed UI (`Switchbay.exe`), resources, bundled daemon payload | installer default |
| `%LOCALAPPDATA%\Switchbay\` (`<data>`) | Root of all data | user-only (`D:P(A;OICI;FA;;;<sid>)`) set on creation |
| `<data>\config.toml` | Configuration (§7) | user-only |
| `<data>\switchbay.db` (+ `-wal`, `-shm`) | SQLite database | user-only |
| `<data>\bin\<version>\` | `switchbayd.exe`, `switchbay-hook.exe`, `switchbay-ctrl.exe`, `conpty.dll`, `OpenConsole.exe`, `payload-manifest.json` (≤ 3 versions kept; never one referenced by a live session's injected files) | user-only |
| `<data>\run\daemon.json` | `{pid, version, protocolVersion, pipe, token, startedAt}` | user-only |
| `<data>\run\sessions\<ses_id>\` | Per-session injection files ([04 §9](04-session-host.md#9-per-session-runtime-directory)) | user-only |
| `<data>\cache\` | Runtime self-check results `host-caps.json`, `claude-caps.json`, `codex-caps.json`, `gemini-caps.json`, `agy-caps.json`; `claude-statusline-shell.json` ([16 §1](16-runtime-self-checks.md#1-rules-for-all-checks)) | user-only |
| `%LOCALAPPDATA%\Switchbay\cx\<8 hex>\s.sock` | Codex app-server unix sockets (leaf dir created by Codex, [05 §3.5](05-agent-adapters.md#35-app-server-client)) | Codex-set, user-only |
| `<data>\logs\` | `switchbayd.log.*`, `ui.log.*`, `hook-relay.log` | user-only |
| `<data>\scrollback\<ses_id>\` | Opt-in persisted scrollback | user-only |
| `<data>\profiles\<name>\{claude,codex,gemini}\` | Default location for new profile dirs (user may choose elsewhere) | user-only |
| `<worktree>\.switchbay\handoffs\<hof_id>\` | Handoff packages ([08 §3](08-handoff.md#3-folder-layout)) | inherits |
| `<repo>\.switchbay\worktrees\<name>\` | Switchbay-created git worktrees for Codex `app_server` sessions ([11 §5](11-quota-inventory-profiles.md#5-worktrees)) | inherits |

`%LOCALAPPDATA%` (not roaming) because the data is machine-specific and the database must not sync. Resolved via `SHGetKnownFolderPath(FOLDERID_LocalAppData)` (crate `directories` 6.0.0 `BaseDirs::data_local_dir`). Env override for tests: `SWITCHBAY_DATA_DIR`.

## 7. `config.toml` schema

Other docs write `<agent>.<key>` (e.g. `codex.integration`) as shorthand for `agents.<agent>.<key>`. Parsed with `toml` 1.2.3 into a `serde` struct with `#[serde(deny_unknown_fields)]` per table (unknown keys → `ConfigInvalid` with key name, but the daemon starts with defaults for that table and shows a banner). Defaults are shown; every key is optional.

```toml
schema = 1

[general]
start_daemon_at_login = false      # HKCU Run "SwitchbayDaemon"
daemon_idle_exit_s = 300           # exit when no UI connected and no live sessions
language = "en"

[terminal]
scrollback_lines = 10000           # 1000..100000
raw_ring_bytes = 4194304           # 1 MiB..64 MiB
persist_scrollback = false         # not implemented; scrollback stays in memory
font_family = "\"Cascadia Mono\", Consolas, monospace"  # not read (09 §11)
font_size = 13
theme = "follow-app"               # a value with "light" answers programs with light colors (09 §11)
shift_enter = { claude = "lf", codex = "esc_cr", gemini = "cr", agy = "cr", generic = "cr" }  # per agent: lf | esc_cr | cr | backslash_cr (04 §7)
confirm_paste_chars = 5000
passthrough_chords = []            # e.g. ["ctrl+shift+k"]
max_live_terminals = 8             # not read (09 §12)

[launcher]
npm_shim_mode = "auto"             # auto (node-direct for recognised npm shims, else cmd) | cmd (04 §3.3)
extra_search_dirs = []

[state]
starting_timeout_s = 20
override_grace_ms = 2000
hint_ttl_s = 30
heuristic_working_ttl_ms = 1500
heuristic_quiet_ms = 3000
working_unknown_after_s = 600
stale_badge_after_s = 120

[approvals]
timeout_s = 120                    # 15..600
sequential_hold_s = 20             # 5..60; Claude hold while the native dialog may be waiting (07 §3.5)
hold_without_ui = false

[quota]
warn_percent = 80
handoff_percent = 95

[handoff]
offer_on_done = false
auto_exclude = false               # add /.switchbay/ to .git/info/exclude without asking
auto_complete_on_done = true
launch_prompt = "Read .switchbay/handoffs/{handoffId}/HANDOFF.md and continue the task it describes. First restate the task and the next step."
summary_prompt = "Please write a handoff summary for another coding agent who will continue this task: the goal, what is done, what is left, the next concrete step, and any decisions or pitfalls. Reply with the summary only."

[notifications]
enabled = true
on_done = true
global_jump_hotkey = ""            # e.g. "ctrl+alt+j"; empty = off

[privacy]
store_prompts = false              # store prompt text in timeline/runs
store_raw_payloads = false         # store full hook/app-server payloads
redact_patterns = []               # extra regexes, added to built-ins (12 §5)

[footprint]
auto_check = true
extra_watch_paths = []

[updates]
check = true
channel = "stable"                 # stable | beta

[logging]
level = "info"                     # error | warn | info | debug | trace
max_files = 10

[retention]
timeline_days = 30
claims_days = 7
transitions_days = 30
approvals_days = 90
quota_days = 14
inventory_keep = 10
footprint_days = 90
removed_sessions_days = 7
scrollback_days = 7

[agents.claude]
enabled = true
path = ""                          # override detection
env = {}                           # extra env vars
hooks_transport = "auto"           # auto | http | command
agents_json = true                 # registry file + agents --json fallback (05 §2.4)
agents_json_interval_s = 15
keep_node_options = false

[agents.codex]
enabled = true
path = ""
env = {}
integration = "app_server"         # app_server (default; automatic fallback to tui) | tui (05 §3.2)
allow_unpinned_app_server = false
keep_node_options = false

[agents.agy]
enabled = true
path = ""
env = {}
integration = "tui"                # tui | tui+hooks (opt-in, 05 §4A.2)
osc7501 = "auto"                   # auto | force (set by SC-A03)

[agents.gemini]
enabled = true
path = ""
env = {}
tool_hooks = false
keep_node_options = false

[[generic.presets]]
id = "aider"
display_name = "Aider"
command = "aider"
args = []
resume_args = []
initial_prompt_args = []
env = {}
prompt_patterns = []               # user-supplied regexes; built-in presets ship none until recorded in golden tests
enabled = true
```

`config.set` validates ranges and enums (`-32060 {key, reason}`); `agents.*.env` keys are checked so they cannot set `SWITCHBAY_*`, `CLAUDE_CONFIG_DIR`, `CODEX_HOME`, `GEMINI_CLI_HOME`, `GEMINI_CLI_SYSTEM_DEFAULTS_PATH`, `GEMINI_CLI_SYSTEM_SETTINGS_PATH`, `GEMINI_CLI_WORKTREE_HANDLED`, `GEMINI_CLI_TRUSTED_FOLDERS_PATH`, `GEMINI_FORCE_FILE_STORAGE`, `SWITCHBAY_CODEX_WS_TOKEN` (profiles and adapters own those). `generic.presets[].args` are checked against the forbidden list.
