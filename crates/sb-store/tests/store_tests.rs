use std::time::{Duration, Instant};

use sb_config::RetentionConfig;
use sb_protocol::TimelineEventKind;
use sb_store::{Store, StoreError, StoreWriter, WriteOp};

#[path = "../../../tests/support/database_temp_dir.rs"]
mod database_temp_dir;

use database_temp_dir::DatabaseTempDir;

#[test]
fn database_fixture_is_removed_during_unwinding() {
    let fixture = DatabaseTempDir::new("sb-store-unwind-");
    let path = fixture.path().to_owned();
    let result = std::panic::catch_unwind(move || {
        let store = Store::open(&fixture.path().join("switchbay.db")).expect("open store");
        let _reader = store.read_conn().expect("open reader before unwinding");
        panic!("fixture unwind");
    });
    assert!(result.is_err());
    assert!(!path.exists(), "fixture directory survived unwind");
}

async fn seed_session(writer: &StoreWriter, session_id: &str) {
    seed_session_for(writer, session_id, "prf_default").await;
}

async fn seed_session_for(writer: &StoreWriter, session_id: &str, profile_id: &str) {
    writer
        .send(WriteOp::UpsertSession {
            session_id: session_id.to_string(),
            name: "s1".to_string(),
            agent: "claude".to_string(),
            preset_id: None,
            profile_id: profile_id.to_string(),
            cwd: "C:\\repo".to_string(),
            repo_root: Some("C:\\repo".to_string()),
            worktree_path: None,
            worktree_name: None,
            worktree_created_by_agent: false,
            agent_session_id: None,
            launch_options_json: "{}".to_string(),
            state: "starting".to_string(),
            state_json: "{}".to_string(),
            live: true,
            created_at: 1_000,
            updated_at: 1_000,
            last_activity_at: Some(1_000),
        })
        .await
        .expect("enqueue session");
}

#[test]
fn migration_applies_all_tables_and_refuses_newer_schema() {
    let dir = DatabaseTempDir::new("sb-store-migrate-");
    let path = dir.path().join("switchbay.db");
    let _ = std::fs::remove_file(&path);

    let store = Store::open(&path).expect("open store");
    {
        let ro = store.read_conn().expect("read conn");
        let default_name: String = ro
            .query_row(
                "SELECT name FROM profiles WHERE profile_id = 'prf_default'",
                [],
                |r| r.get(0),
            )
            .expect("default profile inserted");
        assert_eq!(default_name, "Default");

        let journal_mode: String = ro
            .query_row("PRAGMA journal_mode", [], |r| r.get(0))
            .expect("wal pragma");
        assert_eq!(journal_mode.to_ascii_lowercase(), "wal");
    }
    drop(store);

    {
        let conn = rusqlite::Connection::open(&path).expect("raw open");
        conn.pragma_update(None, "user_version", 99_i64)
            .expect("set future user_version");
    }
    let err = Store::open(&path).expect_err("must refuse newer schema");
    assert!(matches!(err, StoreError::NewerSchema { found: 99, .. }));
}

#[tokio::test]
async fn writer_batches_within_budget_and_redacts() {
    let dir = DatabaseTempDir::new("sb-store-writer-batch-");
    let path = dir.path().join("switchbay.db");
    let _ = std::fs::remove_file(&path);
    let store = Store::open(&path).expect("open store");
    let writer = store.writer();

    seed_session(&writer, "ses_01").await;

    let start = Instant::now();
    for idx in 0..200 {
        writer
            .send(WriteOp::AppendTimeline {
                session_id: "ses_01".to_string(),
                run_id: None,
                at: 1_000 + idx,
                kind: TimelineEventKind::Note,
                source: "daemon".to_string(),
                summary: format!("note {idx} AKIAIOSFODNN7EXAMPLE"),
                data_json: None,
            })
            .await
            .expect("enqueue timeline");
    }
    writer.flush().await.expect("flush writer");
    let elapsed = start.elapsed();
    assert!(
        elapsed < Duration::from_millis(500),
        "NFR-020 batch flush took too long: {elapsed:?}"
    );

    {
        let ro = store.read_conn().expect("read conn");
        let count: i64 = ro
            .query_row("SELECT COUNT(*) FROM timeline_events", [], |r| r.get(0))
            .expect("count timeline");
        assert_eq!(count, 200);
        let summary: String = ro
            .query_row(
                "SELECT summary FROM timeline_events ORDER BY event_id ASC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .expect("first summary");
        assert!(summary.contains("«redacted:aws_key»"), "got {summary}");
    }

    writer.shutdown().await.expect("shutdown writer");
    drop(store);
}

#[tokio::test]
async fn retention_deletes_old_rows_and_preserves_latest_quota() {
    let dir = DatabaseTempDir::new("sb-store-retention-");
    let path = dir.path().join("switchbay.db");
    let _ = std::fs::remove_file(&path);
    let store = Store::open(&path).expect("open store");
    let writer = store.writer();

    seed_session(&writer, "ses_01").await;
    writer
        .send(WriteOp::AppendTimeline {
            session_id: "ses_01".to_string(),
            run_id: None,
            at: 1_000,
            kind: TimelineEventKind::Note,
            source: "daemon".to_string(),
            summary: "old note".to_string(),
            data_json: None,
        })
        .await
        .expect("enqueue timeline");
    for (at, used) in [(1_000, 10.0), (2_000, 25.0)] {
        writer
            .send(WriteOp::InsertQuotaSample {
                agent: "claude".to_string(),
                profile_id: "prf_default".to_string(),
                session_id: Some("ses_01".to_string()),
                at,
                source: "claude_statusline".to_string(),
                window_id: "five_hour".to_string(),
                used_percent: Some(used),
                resets_at: None,
                window_minutes: Some(300),
                cost_usd: None,
                tokens_json: None,
            })
            .await
            .expect("enqueue quota");
    }
    writer.flush().await.expect("flush");

    let retention = RetentionConfig {
        timeline_days: 1,
        quota_days: 1,
        ..RetentionConfig::default()
    };
    writer
        .run_retention(100 * 86_400_000, retention)
        .await
        .expect("retention");

    {
        let ro = store.read_conn().expect("read conn");
        let tl_count: i64 = ro
            .query_row("SELECT COUNT(*) FROM timeline_events", [], |r| r.get(0))
            .expect("tl count");
        assert_eq!(tl_count, 0);

        let quota_rows: Vec<(i64, f64)> = {
            let mut stmt = ro
                .prepare("SELECT at, used_percent FROM quota_samples")
                .expect("prep");
            stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .expect("query")
                .map(|r| r.expect("row"))
                .collect()
        };
        assert_eq!(quota_rows, vec![(2_000, 25.0)]);
    }

    writer.shutdown().await.expect("shutdown writer");
    drop(store);
}

#[test]
#[ignore = "NFR-020 timing benchmark; run explicitly with --ignored --nocapture"]
fn nfr020_batch_write_latency_under_5ms_p95() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    let dir = DatabaseTempDir::new("sb-store-nfr020-");
    let path = dir.path().join("switchbay.db");
    let store = Store::open(&path).expect("open store");
    let writer = store.writer();
    let mut latencies_us = Vec::with_capacity(100);

    rt.block_on(async {
        seed_session(&writer, "ses_nfr020").await;
        writer.flush().await.expect("flush seed");

        for batch in 0..110_usize {
            let start = Instant::now();
            for row in 0..200_usize {
                writer
                    .send(WriteOp::AppendTimeline {
                        session_id: "ses_nfr020".to_string(),
                        run_id: None,
                        at: i64::try_from(batch * 200 + row).unwrap_or(0),
                        kind: TimelineEventKind::Note,
                        source: "hook".to_string(),
                        summary: "nfr020 batch item".to_string(),
                        data_json: None,
                    })
                    .await
                    .expect("enqueue timeline");
            }
            writer.flush().await.expect("flush batch");
            if batch >= 10 {
                latencies_us.push(u64::try_from(start.elapsed().as_micros()).unwrap_or(u64::MAX));
            }
        }
        writer.shutdown().await.expect("shutdown writer");
    });

    latencies_us.sort_unstable();
    let p50_ms = f64::from(u32::try_from(latencies_us[49]).unwrap_or(u32::MAX)) / 1000.0;
    let p95_ms = f64::from(u32::try_from(latencies_us[94]).unwrap_or(u32::MAX)) / 1000.0;
    let max_ms = f64::from(u32::try_from(latencies_us[99]).unwrap_or(u32::MAX)) / 1000.0;
    println!("NFR-020 ignored test: p50={p50_ms:.3}ms p95={p95_ms:.3}ms max={max_ms:.3}ms");
    assert!(
        p95_ms <= 5.0,
        "NFR-020 failed: p95 {p95_ms:.3}ms exceeded 5.0ms"
    );
}

/// C-09: `query_sessions` returns non-removed sessions with their latest run; `RemoveSession`
/// hides (or purges) a session.
#[tokio::test]
async fn query_sessions_returns_latest_run_and_honours_remove() {
    let dir = DatabaseTempDir::new("sb-store-sessions-");
    let store = Store::open(&dir.path().join("switchbay.db")).expect("open store");
    let writer = store.writer();
    seed_session(&writer, "ses_a").await;
    seed_session(&writer, "ses_b").await;
    for (run_id, started_at, end) in [("run_1", 1_000, Some("exit")), ("run_2", 2_000, None)] {
        writer
            .send(WriteOp::UpsertRun {
                run_id: run_id.to_string(),
                session_id: "ses_a".to_string(),
                kind: "launch".to_string(),
                agent_version: None,
                program: "fake.exe".to_string(),
                args_json: "[]".to_string(),
                pid: Some(42),
                started_at,
                ended_at: end.map(|_| started_at + 5),
                exit_code: end.map(|_| 0),
                end_reason: end.map(str::to_string),
                hook_port: None,
                capabilities_json: "{\"approvals\":\"alert\"}".to_string(),
            })
            .await
            .expect("enqueue run");
    }
    writer.flush().await.expect("flush");
    {
        let conn = store.read_conn().expect("read conn");
        let rows = sb_store::queries::query_sessions(&conn).expect("query sessions");
        let ids: Vec<&str> = rows.iter().map(|r| r.session_id.as_str()).collect();
        assert_eq!(ids, ["ses_a", "ses_b"]);
        let run = rows[0].run.as_ref().expect("latest run");
        assert_eq!(run.run_id, "run_2");
        assert_eq!(run.pid, Some(42));
        assert!(rows[1].run.is_none());
    }
    writer
        .send(WriteOp::RemoveSession {
            session_id: "ses_a".to_string(),
            at: 3_000,
            purge: false,
        })
        .await
        .expect("remove");
    writer
        .send(WriteOp::RemoveSession {
            session_id: "ses_b".to_string(),
            at: 3_000,
            purge: true,
        })
        .await
        .expect("purge");
    writer.flush().await.expect("flush");
    let conn = store.read_conn().expect("read conn");
    let left = sb_store::queries::query_sessions(&conn).expect("query");
    assert_eq!(left.len(), 0, "removed sessions are not listed");
    let kept: i64 = conn
        .query_row("SELECT COUNT(*) FROM sessions", [], |r| r.get(0))
        .expect("count");
    assert_eq!(kept, 1, "soft-removed row stays; purged row is deleted");
}

/// Gemini's daily usage-limit dialog is stored as a `gemini_screen` quota sample (VT-16
/// follow-up); the 0001 CHECK constraint did not allow that source.
#[tokio::test]
async fn gemini_screen_quota_samples_are_stored() {
    let dir = DatabaseTempDir::new("sb-store-gemini-quota-");
    let path = dir.path().join("switchbay.db");
    let store = Store::open(&path).expect("open store");
    let writer = store.writer();
    seed_session(&writer, "ses_01").await;
    writer
        .send(WriteOp::InsertQuotaSample {
            agent: "gemini".to_string(),
            profile_id: "prf_default".to_string(),
            session_id: Some("ses_01".to_string()),
            at: 1_000,
            source: "gemini_screen".to_string(),
            window_id: "daily".to_string(),
            used_percent: Some(100.0),
            resets_at: Some(86_400_000),
            window_minutes: Some(1440),
            cost_usd: None,
            tokens_json: None,
        })
        .await
        .expect("enqueue quota");
    writer.flush().await.expect("flush");
    let ro = store.read_conn().expect("read conn");
    let row: (String, String, f64) = ro
        .query_row(
            "SELECT source, window_id, used_percent FROM quota_samples WHERE agent = 'gemini'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .expect("gemini sample stored");
    assert_eq!(row, ("gemini_screen".into(), "daily".into(), 100.0));
    let indexed: i64 = ro
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = 'quota_latest'",
            [],
            |r| r.get(0),
        )
        .expect("index lookup");
    assert_eq!(indexed, 1);
    writer.shutdown().await.expect("shutdown writer");
}

#[tokio::test]
async fn deleting_a_profile_purges_its_removed_sessions_but_not_live_ones() {
    let dir = DatabaseTempDir::new("sb-store-profile-delete-");
    let store = Store::open(&dir.path().join("switchbay.db")).expect("open store");
    let writer = store.writer();
    for id in ["prf_a", "prf_b"] {
        writer
            .send(WriteOp::UpsertProfile {
                profile_id: id.to_string(),
                name: id.to_string(),
                color: "#888888".to_string(),
                claude_config_dir: None,
                codex_home: None,
                gemini_cli_home: None,
                agy_adc_file: None,
                gemini_share_trust: true,
                env_json: "{}".to_string(),
                keep_env_json: "[]".to_string(),
                created_at: 1,
                updated_at: 1,
            })
            .await
            .expect("enqueue profile");
    }
    for (session, profile) in [("ses_old", "prf_a"), ("ses_live", "prf_b")] {
        seed_session_for(&writer, session, profile).await;
    }
    writer
        .send(WriteOp::RemoveSession {
            session_id: "ses_old".to_string(),
            at: 5,
            purge: false,
        })
        .await
        .expect("remove");
    writer.flush().await.expect("flush");
    let conn = store.read_conn().expect("read conn");
    assert!(!sb_store::queries::profile_referenced(&conn, "prf_a").expect("query"));
    assert!(sb_store::queries::profile_referenced(&conn, "prf_b").expect("query"));
    drop(conn);
    writer
        .send(WriteOp::DeleteProfile {
            profile_id: "prf_a".to_string(),
        })
        .await
        .expect("delete profile");
    writer.flush().await.expect("flush");
    let conn = store.read_conn().expect("read conn");
    let left: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM profiles WHERE profile_id = 'prf_a'",
            [],
            |r| r.get(0),
        )
        .expect("count");
    assert_eq!(left, 0, "the profile with only removed sessions is deleted");
    let old: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sessions WHERE session_id = 'ses_old'",
            [],
            |r| r.get(0),
        )
        .expect("count");
    assert_eq!(old, 0, "its removed session is purged");
}
