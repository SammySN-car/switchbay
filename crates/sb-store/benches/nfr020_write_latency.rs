#![forbid(unsafe_code)]
//! NFR-020 benchmark: SQLite batch write latency (`<= 5 ms` p95 per 200-row event batch, WAL mode).

use std::time::{Duration, Instant};

use sb_protocol::TimelineEventKind;
use sb_store::{Store, StoreWriter, WriteOp};

async fn seed_session(writer: &StoreWriter, session_id: &str) {
    writer
        .send(WriteOp::UpsertSession {
            session_id: session_id.to_string(),
            name: "bench-session".to_string(),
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
            state: "working".to_string(),
            state_json: "{}".to_string(),
            live: true,
            created_at: 1_000,
            updated_at: 1_000,
            last_activity_at: Some(1_000),
        })
        .await
        .expect("enqueue session");
}

async fn run_batch(writer: &StoreWriter, batch_idx: usize, rows_per_batch: usize) -> Duration {
    let start = Instant::now();
    for row in 0..rows_per_batch {
        writer
            .send(WriteOp::AppendTimeline {
                session_id: "ses_bench".to_string(),
                run_id: None,
                at: i64::try_from(batch_idx * rows_per_batch + row).unwrap_or(0),
                kind: TimelineEventKind::Note,
                source: "hook".to_string(),
                summary: "benchmark event batch item".to_string(),
                data_json: Some("{\"tool\":\"Bash\"}".to_string()),
            })
            .await
            .expect("enqueue timeline event");
    }
    writer.flush().await.expect("flush batch");
    start.elapsed()
}

fn main() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");

    let dir = std::env::temp_dir().join(format!("sb-store-bench-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir bench dir");
    let db_path = dir.join("bench.db");

    let store = Store::open(&db_path).expect("open store");
    let journal_mode: String = store
        .read_conn()
        .expect("read conn")
        .query_row("PRAGMA journal_mode", [], |r| r.get(0))
        .expect("query journal_mode");
    assert_eq!(journal_mode.to_ascii_lowercase(), "wal");

    let writer = store.writer();
    let mut latencies_us = Vec::with_capacity(100);

    rt.block_on(async {
        seed_session(&writer, "ses_bench").await;
        writer.flush().await.expect("flush seed");

        // Warmup 10 batches.
        for b in 0..10 {
            let _ = run_batch(&writer, b, 200).await;
        }
        // Measured 100 batches of 200 rows.
        for b in 10..110 {
            let elapsed = run_batch(&writer, b, 200).await;
            latencies_us.push(u64::try_from(elapsed.as_micros()).unwrap_or(u64::MAX));
        }
        writer.shutdown().await.expect("shutdown store writer");
    });

    latencies_us.sort_unstable();
    let min_ms = f64::from(u32::try_from(latencies_us[0]).unwrap_or(u32::MAX)) / 1000.0;
    let p50_ms = f64::from(u32::try_from(latencies_us[49]).unwrap_or(u32::MAX)) / 1000.0;
    let p95_ms = f64::from(u32::try_from(latencies_us[94]).unwrap_or(u32::MAX)) / 1000.0;
    let p99_ms = f64::from(u32::try_from(latencies_us[98]).unwrap_or(u32::MAX)) / 1000.0;
    let max_ms = f64::from(u32::try_from(latencies_us[99]).unwrap_or(u32::MAX)) / 1000.0;

    println!(
        "NFR-020 (100 batches x 200 rows, WAL mode): min={min_ms:.3}ms p50={p50_ms:.3}ms p95={p95_ms:.3}ms p99={p99_ms:.3}ms max={max_ms:.3}ms (target <= 5.000ms p95)"
    );
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        p95_ms <= 5.0,
        "NFR-020 failed: p95 batch latency {p95_ms:.3}ms exceeded 5.000ms"
    );
}
