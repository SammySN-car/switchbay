use std::time::Duration;

use rusqlite::{Connection, params};
use sb_config::RetentionConfig;
use sb_protocol::{Approval, ApprovalOption, TimelineEventKind};
use tokio::sync::{mpsc, oneshot};

use crate::StoreError;
use crate::redact::Redactor;
use crate::retention::{clear_history, run_retention};

const MAX_BATCH_ROWS: usize = 200;
const MAX_BATCH_DELAY: Duration = Duration::from_millis(50);

#[derive(Debug, Clone)]
pub enum WriteOp {
    /// Replaces a profile's footprint baseline (`11 §6.2`).
    ReplaceFootprintBaseline {
        profile_id: String,
        taken_at: i64,
        rows: Vec<crate::observe::BaselineRow>,
    },
    /// Stores one footprint check result (`11 §6.2`).
    InsertFootprintCheck {
        result: Box<sb_protocol::FootprintResult>,
        trigger: &'static str,
        run_id: Option<String>,
    },
    /// Stores one inventory snapshot (`11 §3`).
    InsertInventorySnapshot {
        snapshot: Box<sb_protocol::InventorySnapshot>,
    },
    SaveHandoff {
        handoff: Box<sb_protocol::Handoff>,
        meta_sha256: Option<String>,
        at: i64,
    },
    /// Redacted approval row and audit events, written in one transaction.
    SaveApproval {
        run_id: String,
        approval: Box<Approval>,
        option: Option<ApprovalOption>,
        reason: &'static str,
        events: &'static [&'static str],
    },
    /// Expire requests that lost their response channels in an earlier daemon.
    ExpireApprovals {
        at: i64,
    },

    /// Inserts or updates a profile row (`10 §3`). `keep_env_json` holds credential variable
    /// **names** only; values are never stored (`04 §4` step 6, `12 §7.1` rule 3).
    DeleteProfile {
        profile_id: String,
    },
    UpdateProfile {
        profile: sb_protocol::Profile,
        updated_at: i64,
    },
    UpsertProfile {
        profile_id: String,
        name: String,
        color: String,
        claude_config_dir: Option<String>,
        codex_home: Option<String>,
        gemini_cli_home: Option<String>,
        agy_adc_file: Option<String>,
        gemini_share_trust: bool,
        env_json: String,
        keep_env_json: String,
        created_at: i64,
        updated_at: i64,
    },
    UpsertSession {
        session_id: String,
        name: String,
        agent: String,
        preset_id: Option<String>,
        profile_id: String,
        cwd: String,
        repo_root: Option<String>,
        worktree_path: Option<String>,
        worktree_name: Option<String>,
        worktree_created_by_agent: bool,
        agent_session_id: Option<String>,
        launch_options_json: String,
        state: String,
        state_json: String,
        live: bool,
        created_at: i64,
        updated_at: i64,
        last_activity_at: Option<i64>,
    },
    AppendTimeline {
        session_id: String,
        run_id: Option<String>,
        at: i64,
        kind: TimelineEventKind,
        source: String,
        summary: String,
        data_json: Option<String>,
    },
    InsertStateClaim {
        session_id: String,
        run_id: String,
        at: i64,
        source: String,
        state: String,
        kind: Option<String>,
        detail: Option<String>,
        lock_id: Option<String>,
        expires_at: Option<i64>,
        accepted: bool,
    },
    InsertQuotaSample {
        agent: String,
        profile_id: String,
        session_id: Option<String>,
        at: i64,
        source: String,
        window_id: String,
        used_percent: Option<f64>,
        resets_at: Option<i64>,
        window_minutes: Option<u32>,
        cost_usd: Option<f64>,
        tokens_json: Option<String>,
    },
    SetUiState {
        key: String,
        value_json: String,
        updated_at: i64,
    },
    MarkLiveSessionsExited {
        at: i64,
        state_json: String,
    },
    UpsertRun {
        run_id: String,
        session_id: String,
        kind: String,
        agent_version: Option<String>,
        program: String,
        args_json: String,
        pid: Option<u32>,
        started_at: i64,
        ended_at: Option<i64>,
        exit_code: Option<i32>,
        end_reason: Option<String>,
        hook_port: Option<u16>,
        capabilities_json: String,
    },
    InsertStateTransition {
        session_id: String,
        run_id: String,
        at: i64,
        from_state: String,
        to_state: String,
        to_kind: Option<String>,
        source: String,
        reason: String,
    },
    /// `session.remove` (`03 §6.10`): marks the session `removed = 1` (rows kept until
    /// retention), or deletes it with every dependent row when `purge` is set.
    RemoveSession {
        session_id: String,
        at: i64,
        purge: bool,
    },
}

enum WriterCommand {
    Op(Box<WriteOp>),
    Commit(
        Vec<WriteOp>,
        std::sync::mpsc::Sender<Result<(), StoreError>>,
    ),
    Flush(oneshot::Sender<Result<(), StoreError>>),
    Retention {
        now_ms: i64,
        cfg: RetentionConfig,
        reply: oneshot::Sender<Result<usize, StoreError>>,
    },
    ClearHistory(oneshot::Sender<Result<(), StoreError>>),
    Shutdown(oneshot::Sender<Result<(), StoreError>>),
}

/// Async handle to the single SQLite writer thread (`200` rows or `50 ms` batching).
#[derive(Clone)]
pub struct StoreWriter {
    tx: mpsc::Sender<WriterCommand>,
}

impl StoreWriter {
    /// Commits an operation and all earlier enqueued operations before returning.
    ///
    /// # Errors
    /// Returns a writer or SQLite error if the commit fails.
    pub fn commit(&self, op: WriteOp) -> Result<(), StoreError> {
        self.commit_batch([op])
    }

    /// Commits related operations in one transaction, including any earlier enqueued writes.
    ///
    /// # Errors
    /// Returns a writer or SQLite error if the commit fails.
    pub fn commit_batch(&self, ops: impl IntoIterator<Item = WriteOp>) -> Result<(), StoreError> {
        let (reply, result) = std::sync::mpsc::channel();
        self.tx
            .try_send(WriterCommand::Commit(ops.into_iter().collect(), reply))
            .map_err(|_| StoreError::ChannelClosed)?;
        result.recv().map_err(|_| StoreError::ChannelClosed)?
    }
    pub(crate) fn spawn(mut conn: Connection, redactor: Redactor) -> Self {
        let (tx, rx) = mpsc::channel::<WriterCommand>(4096);
        std::thread::Builder::new()
            .name("sb-store-writer".to_string())
            .spawn(move || {
                let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                    .enable_time()
                    .build()
                else {
                    return;
                };
                rt.block_on(run_writer_loop(&mut conn, &redactor, rx));
            })
            .ok();
        Self { tx }
    }

    /// Enqueues a write operation without awaiting (`try_send`).
    ///
    /// # Errors
    /// Returns [`StoreError::ChannelClosed`] if the writer channel is full or closed.
    pub fn try_send(&self, op: WriteOp) -> Result<(), StoreError> {
        self.tx
            .try_send(WriterCommand::Op(Box::new(op)))
            .map_err(|_| StoreError::ChannelClosed)
    }

    /// Enqueues a write operation for batched persistence.
    ///
    /// # Errors
    /// Returns [`StoreError::ChannelClosed`] if the writer thread has stopped.
    pub async fn send(&self, op: WriteOp) -> Result<(), StoreError> {
        self.tx
            .send(WriterCommand::Op(Box::new(op)))
            .await
            .map_err(|_| StoreError::ChannelClosed)
    }

    /// Flushes all pending batched writes and awaits commit completion.
    ///
    /// # Errors
    /// Returns [`StoreError`] if the writer fails or is closed.
    pub async fn flush(&self) -> Result<(), StoreError> {
        let (reply_tx, reply_rx) = oneshot::channel();
        self.tx
            .send(WriterCommand::Flush(reply_tx))
            .await
            .map_err(|_| StoreError::ChannelClosed)?;
        reply_rx.await.map_err(|_| StoreError::ChannelClosed)?
    }

    /// Runs the retention policy synchronously inside the writer transaction queue.
    ///
    /// # Errors
    /// Returns [`StoreError`] on SQL or channel error.
    pub async fn run_retention(
        &self,
        now_ms: i64,
        cfg: RetentionConfig,
    ) -> Result<usize, StoreError> {
        let (reply_tx, reply_rx) = oneshot::channel();
        self.tx
            .send(WriterCommand::Retention {
                now_ms,
                cfg,
                reply: reply_tx,
            })
            .await
            .map_err(|_| StoreError::ChannelClosed)?;
        reply_rx.await.map_err(|_| StoreError::ChannelClosed)?
    }

    /// Clears history tables and runs `VACUUM`.
    ///
    /// # Errors
    /// Returns [`StoreError`] on SQL or channel error.
    pub async fn clear_history(&self) -> Result<(), StoreError> {
        let (reply_tx, reply_rx) = oneshot::channel();
        self.tx
            .send(WriterCommand::ClearHistory(reply_tx))
            .await
            .map_err(|_| StoreError::ChannelClosed)?;
        reply_rx.await.map_err(|_| StoreError::ChannelClosed)?
    }

    /// Flushes pending writes and stops the writer thread.
    ///
    /// # Errors
    /// Returns [`StoreError`] on flush failure.
    pub async fn shutdown(&self) -> Result<(), StoreError> {
        let (reply_tx, reply_rx) = oneshot::channel();
        if self
            .tx
            .send(WriterCommand::Shutdown(reply_tx))
            .await
            .is_err()
        {
            return Ok(());
        }
        reply_rx.await.map_err(|_| StoreError::ChannelClosed)?
    }
}

async fn run_writer_loop(
    conn: &mut Connection,
    redactor: &Redactor,
    mut rx: mpsc::Receiver<WriterCommand>,
) {
    let mut batch: Vec<WriteOp> = Vec::with_capacity(MAX_BATCH_ROWS);
    let mut deadline: Option<tokio::time::Instant> = None;

    loop {
        let next = match deadline {
            Some(dl) => {
                tokio::select! {
                    biased;
                    cmd = rx.recv() => cmd.map(Some),
                    () = tokio::time::sleep_until(dl) => Some(None),
                }
            }
            None => rx.recv().await.map(Some),
        };

        let Some(ev) = next else {
            break;
        };
        if !handle_writer_event(conn, redactor, &mut rx, &mut batch, &mut deadline, ev) {
            return;
        }
    }
    if !batch.is_empty() {
        let _ = flush_batch(conn, redactor, &mut batch);
    }
}

fn handle_writer_event(
    conn: &mut Connection,
    redactor: &Redactor,
    rx: &mut mpsc::Receiver<WriterCommand>,
    batch: &mut Vec<WriteOp>,
    deadline: &mut Option<tokio::time::Instant>,
    ev: Option<WriterCommand>,
) -> bool {
    match ev {
        Some(WriterCommand::Op(op)) => {
            if batch.is_empty() {
                *deadline = Some(tokio::time::Instant::now() + MAX_BATCH_DELAY);
            }
            batch.push(*op);
            while batch.len() < MAX_BATCH_ROWS {
                match rx.try_recv() {
                    Ok(WriterCommand::Op(more)) => batch.push(*more),
                    Ok(other) => {
                        return handle_writer_event(
                            conn,
                            redactor,
                            rx,
                            batch,
                            deadline,
                            Some(other),
                        );
                    }
                    Err(_) => break,
                }
            }
            if batch.len() >= MAX_BATCH_ROWS {
                let _ = flush_batch(conn, redactor, batch);
                *deadline = None;
            }
        }
        Some(WriterCommand::Commit(ops, reply)) => {
            batch.extend(ops);
            let result = flush_batch(conn, redactor, batch);
            *deadline = None;
            let _ = reply.send(result);
        }
        Some(WriterCommand::Flush(reply)) => {
            let res = flush_batch(conn, redactor, batch);
            *deadline = None;
            let _ = reply.send(res);
        }
        Some(WriterCommand::Retention { now_ms, cfg, reply }) => {
            let res =
                flush_batch(conn, redactor, batch).and_then(|()| run_retention(conn, now_ms, &cfg));
            *deadline = None;
            let _ = reply.send(res);
        }
        Some(WriterCommand::ClearHistory(reply)) => {
            let res = flush_batch(conn, redactor, batch).and_then(|()| clear_history(conn));
            *deadline = None;
            let _ = reply.send(res);
        }
        Some(WriterCommand::Shutdown(reply)) => {
            let res = flush_batch(conn, redactor, batch);
            let _ = reply.send(res);
            return false;
        }
        None => {
            if !batch.is_empty() {
                let _ = flush_batch(conn, redactor, batch);
            }
            *deadline = None;
        }
    }
    true
}

fn flush_batch(
    conn: &mut Connection,
    redactor: &Redactor,
    batch: &mut Vec<WriteOp>,
) -> Result<(), StoreError> {
    if batch.is_empty() {
        return Ok(());
    }
    let tx = conn.transaction()?;
    for op in batch.drain(..) {
        if let Err(err) = apply_op(&tx, redactor, op) {
            tracing::error!(error = %err, "sqlite batch write failed");
            return Err(err);
        }
    }
    tx.commit()?;
    Ok(())
}

#[allow(clippy::too_many_lines)]
fn apply_op(conn: &Connection, redactor: &Redactor, op: WriteOp) -> Result<(), StoreError> {
    match op {
        WriteOp::ReplaceFootprintBaseline {
            profile_id,
            taken_at,
            rows,
        } => crate::observe::replace_baseline(conn, &profile_id, taken_at, &rows)?,
        WriteOp::InsertFootprintCheck {
            result,
            trigger,
            run_id,
        } => crate::observe::insert_check(conn, &result, trigger, run_id.as_deref())?,
        WriteOp::InsertInventorySnapshot { snapshot } => {
            crate::observe::insert_snapshot(conn, &snapshot)?;
        }
        WriteOp::SaveHandoff {
            handoff,
            meta_sha256,
            at,
        } => {
            crate::handoffs::save(conn, &handoff, meta_sha256.as_deref(), at)?;
        }
        WriteOp::SaveApproval {
            run_id,
            approval,
            option,
            reason,
            events,
        } => {
            let card = serde_json::to_value(&approval).unwrap_or_default();
            let field = |key: &str| card[key].as_str();
            let input = approval.input.as_ref().map(serde_json::Value::to_string);
            let suggestions = card.get("suggestions").map(serde_json::Value::to_string);
            let chosen = option.and_then(|opt| serde_json::to_value(opt).ok());
            conn.execute(
                "INSERT INTO approvals (approval_id,session_id,run_id,agent,channel,kind,tool_name,
                   input_json,suggestions_json,cwd,reason,status,option_chosen,message,resolved_by,
                   created_at,expires_at,resolved_at)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18)
                 ON CONFLICT(approval_id) DO UPDATE SET status=excluded.status,
                   option_chosen=COALESCE(excluded.option_chosen,approvals.option_chosen),message=excluded.message,
                   resolved_by=excluded.resolved_by,resolved_at=excluded.resolved_at",
                params![approval.approval_id, approval.session_id, run_id, field("agent"),
                    field("channel"), field("kind"), approval.tool_name, input, suggestions,
                    approval.cwd, approval.reason, field("status"),
                    chosen.as_ref().and_then(serde_json::Value::as_str), approval.message,
                    field("resolvedBy"), approval.created_at, approval.expires_at, approval.resolved_at],
            )?;
            for event in events {
                let data = if *event == "created" {
                    serde_json::json!({"options": approval.options})
                } else {
                    serde_json::json!({"reason": reason})
                };
                conn.execute(
                    "INSERT INTO approval_events (approval_id,at,event,data_json) VALUES (?1,?2,?3,?4)",
                    params![approval.approval_id, approval.resolved_at.unwrap_or(approval.created_at),
                        event, data.to_string()],
                )?;
            }
        }
        WriteOp::ExpireApprovals { at } => {
            conn.execute(
                "INSERT INTO approval_events (approval_id,at,event)
                 SELECT approval_id,?1,'expired' FROM approvals WHERE status='pending'",
                [at],
            )?;
            conn.execute(
                "UPDATE approvals SET status='expired',resolved_at=?1,resolved_by='daemon'
                 WHERE status='pending'",
                [at],
            )?;
        }
        WriteOp::DeleteProfile { profile_id } => {
            // Sessions already removed from the fleet still hold a foreign key to the profile.
            // Purge them (runs, events and approvals cascade) and any handoff sourced from them,
            // so a profile with only history can be deleted. Live sessions and handoffs aimed at
            // the profile were refused earlier by `profile_referenced`.
            conn.execute(
                "DELETE FROM handoffs WHERE source_session_id IN
                   (SELECT session_id FROM sessions WHERE profile_id = ?1 AND removed = 1)",
                [&profile_id],
            )?;
            conn.execute(
                "DELETE FROM sessions WHERE profile_id = ?1 AND removed = 1
                 AND EXISTS (SELECT 1 FROM profiles WHERE profile_id = ?1 AND is_default = 0)",
                [&profile_id],
            )?;
            conn.execute(
                "DELETE FROM profiles WHERE profile_id = ?1 AND is_default = 0",
                [profile_id],
            )?;
        }
        WriteOp::UpdateProfile {
            profile,
            updated_at,
        } => {
            let keep_env_json =
                serde_json::json!(profile.keep_env.as_deref().unwrap_or_default()).to_string();
            conn.execute(
                "UPDATE profiles SET name = ?1, color = ?2, claude_config_dir = ?3,
                 codex_home = ?4, gemini_cli_home = ?5, keep_env_json = ?6, updated_at = ?7,
                 agy_adc_file = ?9
                 WHERE profile_id = ?8 AND is_default = 0",
                params![
                    profile.name,
                    profile.color,
                    profile.claude_config_dir,
                    profile.codex_home,
                    profile.gemini_cli_home,
                    keep_env_json,
                    updated_at,
                    profile.profile_id,
                    profile.agy_adc_file
                ],
            )?;
        }
        WriteOp::UpsertProfile {
            profile_id,
            name,
            color,
            claude_config_dir,
            codex_home,
            gemini_cli_home,
            agy_adc_file,
            gemini_share_trust,
            env_json,
            keep_env_json,
            created_at,
            updated_at,
        } => {
            let mut stmt = conn.prepare_cached(
                "INSERT INTO profiles (
                   profile_id, name, color, claude_config_dir, codex_home, gemini_cli_home,
                   gemini_share_trust, env_json, keep_env_json, is_default, created_at, updated_at,
                   agy_adc_file
                 ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,0,?10,?11,?12)
                 ON CONFLICT(profile_id) DO UPDATE SET
                   name = excluded.name,
                   color = excluded.color,
                   claude_config_dir = excluded.claude_config_dir,
                   codex_home = excluded.codex_home,
                   gemini_cli_home = excluded.gemini_cli_home,
                   gemini_share_trust = excluded.gemini_share_trust,
                   env_json = excluded.env_json,
                   keep_env_json = excluded.keep_env_json,
                   agy_adc_file = excluded.agy_adc_file,
                   updated_at = excluded.updated_at",
            )?;
            stmt.execute(params![
                profile_id,
                name,
                color,
                claude_config_dir,
                codex_home,
                gemini_cli_home,
                i64::from(gemini_share_trust),
                env_json,
                keep_env_json,
                created_at,
                updated_at,
                agy_adc_file
            ])?;
        }
        WriteOp::UpsertSession {
            session_id,
            name,
            agent,
            preset_id,
            profile_id,
            cwd,
            repo_root,
            worktree_path,
            worktree_name,
            worktree_created_by_agent,
            agent_session_id,
            launch_options_json,
            state,
            state_json,
            live,
            created_at,
            updated_at,
            last_activity_at,
        } => {
            let mut stmt = conn.prepare_cached(
                "INSERT INTO sessions (
                   session_id, name, agent, preset_id, profile_id, cwd, repo_root,
                   worktree_path, worktree_name, worktree_created_by_agent, agent_session_id,
                   launch_options, state, state_json, live, created_at, updated_at, last_activity_at
                 ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18)
                 ON CONFLICT(session_id) DO UPDATE SET
                   name = excluded.name,
                   cwd = excluded.cwd,
                   repo_root = excluded.repo_root,
                   worktree_path = excluded.worktree_path,
                   worktree_name = excluded.worktree_name,
                   agent_session_id = excluded.agent_session_id,
                   launch_options = excluded.launch_options,
                   state = excluded.state,
                   state_json = excluded.state_json,
                   live = excluded.live,
                   updated_at = excluded.updated_at,
                   last_activity_at = excluded.last_activity_at",
            )?;
            stmt.execute(params![
                session_id,
                name,
                agent,
                preset_id,
                profile_id,
                cwd,
                repo_root,
                worktree_path,
                worktree_name,
                i32::from(worktree_created_by_agent),
                agent_session_id,
                launch_options_json,
                state,
                state_json,
                i32::from(live),
                created_at,
                updated_at,
                last_activity_at,
            ])?;
        }
        WriteOp::AppendTimeline {
            session_id,
            run_id,
            at,
            kind,
            source,
            summary,
            data_json,
        } => {
            let clean_summary = redactor.redact_truncated(&summary, 300);
            let clean_data = data_json.map(|d| redactor.redact(&d));
            let kind_str = timeline_kind_str(kind);
            let mut stmt = conn.prepare_cached(
                "INSERT INTO timeline_events (session_id, run_id, at, kind, source, summary, data_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
            stmt.execute(params![
                session_id,
                run_id,
                at,
                kind_str,
                source,
                clean_summary,
                clean_data
            ])?;
        }
        WriteOp::InsertStateClaim {
            session_id,
            run_id,
            at,
            source,
            state,
            kind,
            detail,
            lock_id,
            expires_at,
            accepted,
        } => {
            let clean_detail = detail.map(|d| redactor.redact_truncated(&d, 200));
            let mut stmt = conn.prepare_cached(
                "INSERT INTO state_claims (session_id, run_id, at, source, state, kind, detail, lock_id, expires_at, accepted)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            )?;
            stmt.execute(params![
                session_id,
                run_id,
                at,
                source,
                state,
                kind,
                clean_detail,
                lock_id,
                expires_at,
                i32::from(accepted),
            ])?;
        }
        WriteOp::InsertQuotaSample {
            agent,
            profile_id,
            session_id,
            at,
            source,
            window_id,
            used_percent,
            resets_at,
            window_minutes,
            cost_usd,
            tokens_json,
        } => {
            let mut stmt = conn.prepare_cached(
                "INSERT INTO quota_samples (agent, profile_id, session_id, at, source, window_id, used_percent, resets_at, window_minutes, cost_usd, tokens_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            )?;
            stmt.execute(params![
                agent,
                profile_id,
                session_id,
                at,
                source,
                window_id,
                used_percent,
                resets_at,
                window_minutes,
                cost_usd,
                tokens_json,
            ])?;
        }
        WriteOp::SetUiState {
            key,
            value_json,
            updated_at,
        } => {
            let mut stmt = conn.prepare_cached(
                "INSERT INTO ui_state (key, value_json, updated_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json, updated_at = excluded.updated_at",
            )?;
            stmt.execute(params![key, value_json, updated_at])?;
        }
        WriteOp::MarkLiveSessionsExited { at, state_json } => {
            conn.execute(
                "UPDATE runs SET ended_at = ?1, end_reason = 'daemon_exit'
                 WHERE ended_at IS NULL AND session_id IN (SELECT session_id FROM sessions WHERE live = 1)",
                [at],
            )?;
            let mut stmt = conn.prepare_cached(
                "UPDATE sessions SET live = 0, state = 'exited', state_json = ?2, updated_at = ?1 WHERE live = 1",
            )?;
            stmt.execute(params![at, state_json])?;
        }
        WriteOp::UpsertRun {
            run_id,
            session_id,
            kind,
            agent_version,
            program,
            args_json,
            pid,
            started_at,
            ended_at,
            exit_code,
            end_reason,
            hook_port,
            capabilities_json,
        } => {
            let mut stmt = conn.prepare_cached(
                "INSERT INTO runs (
                    run_id, session_id, kind, agent_version, program, args_json, pid,
                    started_at, ended_at, exit_code, end_reason, hook_port, capabilities_json
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
                 ON CONFLICT(run_id) DO UPDATE SET
                    pid = excluded.pid,
                    ended_at = excluded.ended_at,
                    exit_code = excluded.exit_code,
                    end_reason = excluded.end_reason,
                    hook_port = excluded.hook_port,
                    capabilities_json = excluded.capabilities_json",
            )?;
            stmt.execute(params![
                run_id,
                session_id,
                kind,
                agent_version,
                program,
                args_json,
                pid.map(i64::from),
                started_at,
                ended_at,
                exit_code,
                end_reason,
                hook_port.map(i64::from),
                capabilities_json,
            ])?;
        }
        WriteOp::InsertStateTransition {
            session_id,
            run_id,
            at,
            from_state,
            to_state,
            to_kind,
            source,
            reason,
        } => {
            let mut stmt = conn.prepare_cached(
                "INSERT INTO state_transitions (
                    session_id, run_id, at, from_state, to_state, to_kind, source, reason
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )?;
            stmt.execute(params![
                session_id, run_id, at, from_state, to_state, to_kind, source, reason,
            ])?;
        }
        WriteOp::RemoveSession {
            session_id,
            at,
            purge,
        } => {
            if purge {
                let mut stmt = conn.prepare_cached("DELETE FROM sessions WHERE session_id = ?1")?;
                stmt.execute(params![session_id])?;
            } else {
                let mut stmt = conn.prepare_cached(
                    "UPDATE sessions SET removed = 1, live = 0, updated_at = ?2 WHERE session_id = ?1",
                )?;
                stmt.execute(params![session_id, at])?;
            }
        }
    }
    Ok(())
}

fn timeline_kind_str(kind: TimelineEventKind) -> &'static str {
    match kind {
        TimelineEventKind::SessionStart => "session_start",
        TimelineEventKind::SessionEnd => "session_end",
        TimelineEventKind::Prompt => "prompt",
        TimelineEventKind::ToolRequest => "tool_request",
        TimelineEventKind::ToolDone => "tool_done",
        TimelineEventKind::ToolFailed => "tool_failed",
        TimelineEventKind::ApprovalRequested => "approval_requested",
        TimelineEventKind::ApprovalResolved => "approval_resolved",
        TimelineEventKind::Stop => "stop",
        TimelineEventKind::StopFailure => "stop_failure",
        TimelineEventKind::Notification => "notification",
        TimelineEventKind::State => "state",
        TimelineEventKind::Quota => "quota",
        TimelineEventKind::Handoff => "handoff",
        TimelineEventKind::Osc => "osc",
        TimelineEventKind::Process => "process",
        TimelineEventKind::Note => "note",
    }
}
