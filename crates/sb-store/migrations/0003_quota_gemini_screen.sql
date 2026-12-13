-- Allow the Gemini usage-limit dialog as a quota source (VT-16 follow-up).
-- SQLite cannot change a CHECK constraint in place, so the table is rebuilt.
CREATE TABLE quota_samples_new (
  id                INTEGER PRIMARY KEY,
  agent             TEXT NOT NULL,
  profile_id        TEXT NOT NULL REFERENCES profiles(profile_id) ON DELETE CASCADE,
  session_id        TEXT REFERENCES sessions(session_id) ON DELETE SET NULL,
  at                INTEGER NOT NULL,
  source            TEXT NOT NULL CHECK (source IN ('claude_statusline','codex_app_server','agy_title','agy_usage','gemini_screen')),
  window_id         TEXT NOT NULL,
  used_percent      REAL,
  resets_at         INTEGER,
  window_minutes    INTEGER,
  cost_usd          REAL,
  tokens_json       TEXT CHECK (tokens_json IS NULL OR json_valid(tokens_json))
);
INSERT INTO quota_samples_new
  (id, agent, profile_id, session_id, at, source, window_id, used_percent, resets_at, window_minutes, cost_usd, tokens_json)
  SELECT id, agent, profile_id, session_id, at, source, window_id, used_percent, resets_at, window_minutes, cost_usd, tokens_json
  FROM quota_samples;
DROP TABLE quota_samples;
ALTER TABLE quota_samples_new RENAME TO quota_samples;
CREATE INDEX quota_latest ON quota_samples(agent, profile_id, window_id, at DESC);
