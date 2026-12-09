use std::time::{Duration, Instant};

use sb_config::RetentionConfig;
use sb_protocol::TimelineEventKind;
use sb_store::{Store, StoreError, StoreWriter, WriteOp};

fn temp_db_path(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("sb-store-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir temp db dir");
    dir.join("switchbay.db")
}

async fn seed_session(writer: &StoreWriter, session_id: &str) {
    writer
        .send(WriteOp::UpsertSession {
            session_id: session_id.to_string(),
            name: "s1".to_string(),
            agent: "claude".to_string(),
            preset_id: None,
            profile_id: "prf_default".to_string(),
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
    let path = temp_db_path("migrate");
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
    let _ = std::fs::remove_dir_all(path.parent().expect("parent"));
}

#[tokio::test]
async fn writer_batches_within_budget_and_redacts() {
    let path = temp_db_path("writer-batch");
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
    let _ = std::fs::remove_dir_all(path.parent().expect("parent"));
}

#[tokio::test]
async fn retention_deletes_old_rows_and_preserves_latest_quota() {
    let path = temp_db_path("retention");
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
    let _ = std::fs::remove_dir_all(path.parent().expect("parent"));
}

#[test]
#[ignore = "NFR-020 timing benchmark; run explicitly with --ignored --nocapture"]
fn nfr020_batch_write_latency_under_5ms_p95() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    let path = temp_db_path("nfr020");
    let _ = std::fs::remove_dir_all(path.parent().expect("parent"));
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
    let _ = std::fs::remove_dir_all(path.parent().expect("parent"));
    assert!(
        p95_ms <= 5.0,
        "NFR-020 failed: p95 {p95_ms:.3}ms exceeded 5.0ms"
    );
}
