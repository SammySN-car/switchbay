CREATE TABLE profiles (
  profile_id        TEXT PRIMARY KEY,                 -- prf_default | prf_<ulid>
  name              TEXT NOT NULL UNIQUE,
  color             TEXT NOT NULL DEFAULT '#888888',
  claude_config_dir TEXT,                             -- NULL = agent default (no env set)
  codex_home        TEXT,
  gemini_cli_home   TEXT,                             -- parent of .gemini
  gemini_share_trust INTEGER NOT NULL DEFAULT 1 CHECK (gemini_share_trust IN (0,1)),
  env_json          TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(env_json)),
  keep_env_json     TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(keep_env_json)),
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
  agent_session_id  TEXT,
  launch_options    TEXT NOT NULL CHECK (json_valid(launch_options)),
  state             TEXT NOT NULL DEFAULT 'starting',
  state_json        TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(state_json)),
  live              INTEGER NOT NULL DEFAULT 0,
  removed           INTEGER NOT NULL DEFAULT 0,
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
  program           TEXT NOT NULL,
  args_json         TEXT NOT NULL CHECK (json_valid(args_json)),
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
  summary           TEXT NOT NULL,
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
  kind              TEXT,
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
  input_json        TEXT CHECK (input_json IS NULL OR json_valid(input_json)),
  suggestions_json  TEXT CHECK (suggestions_json IS NULL OR json_valid(suggestions_json)),
  cwd               TEXT,
  reason            TEXT,
  native_request_id TEXT,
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
  source            TEXT NOT NULL CHECK (source IN ('claude_statusline','codex_app_server','agy_title','agy_usage')),
  window_id         TEXT NOT NULL,
  used_percent      REAL,
  resets_at         INTEGER,
  window_minutes    INTEGER,
  cost_usd          REAL,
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
  items_json        TEXT NOT NULL CHECK (json_valid(items_json)),
  errors_json       TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(errors_json))
);
CREATE INDEX inventory_latest ON inventory_snapshots(agent, profile_id, repo_path, taken_at DESC);

CREATE TABLE footprint_baselines (
  profile_id        TEXT NOT NULL REFERENCES profiles(profile_id) ON DELETE CASCADE,
  path              TEXT NOT NULL,
  sha256            TEXT,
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
  changes_json      TEXT NOT NULL CHECK (json_valid(changes_json))
);

CREATE TABLE ui_state (
  key               TEXT PRIMARY KEY,
  value_json        TEXT NOT NULL CHECK (json_valid(value_json)),
  updated_at        INTEGER NOT NULL
);

CREATE TABLE repo_prefs (
  repo_common_dir   TEXT PRIMARY KEY,
  exclude_decision  TEXT CHECK (exclude_decision IN ('added','declined')),
  decided_at        INTEGER
);
