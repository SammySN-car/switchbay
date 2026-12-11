//! Daemon terminal streams over the connection-local named-pipe protocol.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use bytes::Bytes;
use sb_ipc::frame::{Frame, MAX_FRAME_LEN, TermFlowTracker};
use sb_ipc::pipe::{ConnectionHandle, RpcHandler, TerminalSender};
use sb_protocol::{
    JsonRpcError, RpcErrorKind, TermAttachMode, TermAttachParams, TermAttachResult, TermCursor,
    TermDetachParams, TermResizeParams, TermSize, TermSnapshotTextParams, TermSnapshotTextResult,
};
use sb_vt::{Snapshot, StampedEvent, VtPipeline};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use tokio::{
    sync::{Notify, watch},
    task::JoinHandle,
    time::Instant,
};

const MAX_STREAMS_PER_CONNECTION: usize = 32;
const OUTPUT_CHUNK_LEN: usize = 64 * 1024;
const SNAPSHOT_CHUNK_LEN: usize = MAX_FRAME_LEN - 1 - 4 - 8;
const THUMBNAIL_INTERVAL: Duration = Duration::from_secs(2);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn rpc_error(kind: RpcErrorKind, message: impl Into<String>) -> JsonRpcError {
    JsonRpcError {
        code: kind.code(),
        message: message.into(),
        data: Some(json!({ "kind": kind })),
    }
}

fn parse<T: DeserializeOwned>(params: Value) -> Result<T, JsonRpcError> {
    serde_json::from_value(params)
        .map_err(|err| rpc_error(RpcErrorKind::InvalidParams, err.to_string()))
}

fn serialize<T: Serialize>(result: T) -> Result<Value, JsonRpcError> {
    serde_json::to_value(result)
        .map_err(|err| rpc_error(RpcErrorKind::InternalError, err.to_string()))
}

/// Independently owned VT state and input/resize hooks for one session.
pub struct TerminalSession {
    state: Mutex<TerminalState>,
    replay_lines: u16,
    input: Box<dyn Fn(Bytes) -> Result<(), String> + Send + Sync>,
    resize_pty: Box<dyn Fn(TermSize) -> Result<(), String> + Send + Sync>,
    updates: watch::Sender<()>,
    /// Set once the run's output reached EOF; live streams then end with `term.closed`.
    ended: AtomicBool,
}

struct TerminalState {
    pipeline: VtPipeline,
    revision: u64,
    snapshot_cache: Option<(u64, Bytes)>,
}

struct TerminalImage {
    revision: u64,
    seq: u64,
    data: ImageData,
}

enum ImageData {
    Captured(Box<Snapshot>),
    Encoded(Bytes),
}

impl TerminalSession {
    /// Connects the VT mirror and raw ring to the session's input and resize paths.
    pub fn new(
        pipeline: VtPipeline,
        replay_lines: u16,
        input: impl Fn(Bytes) -> Result<(), String> + Send + Sync + 'static,
        resize: impl Fn(TermSize) -> Result<(), String> + Send + Sync + 'static,
    ) -> Self {
        Self {
            state: Mutex::new(TerminalState {
                pipeline,
                revision: 0,
                snapshot_cache: None,
            }),
            replay_lines,
            input: Box::new(input),
            resize_pty: Box::new(resize),
            updates: watch::channel(()).0,
            ended: AtomicBool::new(false),
        }
    }

    /// Writes bytes to the session's input (the `ConPTY` input pipe).
    ///
    /// # Errors
    /// Returns the write error text.
    pub fn write_input(&self, bytes: Bytes) -> Result<(), String> {
        (self.input)(bytes)
    }

    /// Marks the run's output as complete: every stream ends with `term.closed {reason:"exited"}`
    /// after its last output byte (`03 §7`).
    pub fn mark_ended(&self) {
        self.ended.store(true, Ordering::SeqCst);
        self.updates.send_replace(());
    }

    /// Whether [`Self::mark_ended`] was called.
    #[must_use]
    pub fn is_ended(&self) -> bool {
        self.ended.load(Ordering::SeqCst)
    }

    /// Runs `f` with the VT pipeline (screen, ring, OSC 7501 status) locked.
    pub fn with_pipeline<R>(&self, f: impl FnOnce(&VtPipeline) -> R) -> R {
        f(&lock(&self.state).pipeline)
    }

    /// Resizes the `ConPTY` and the mirror (`term.resize` rules, `03 §6.15`).
    ///
    /// # Errors
    /// `-32602` for an out-of-range size, `-32603` when the resize fails.
    pub fn resize_to(&self, size: TermSize) -> Result<TermSize, JsonRpcError> {
        self.resize(size)
    }

    /// Processes bytes from `ConPTY` and wakes consumers without waiting on a client queue.
    #[must_use]
    pub fn ingest(&self, chunk: &[u8], at_ms: i64) -> Vec<StampedEvent> {
        if chunk.is_empty() {
            return Vec::new();
        }
        let mut state = lock(&self.state);
        let events = state.pipeline.process(chunk, at_ms);
        state.revision = state.revision.wrapping_add(1);
        drop(state);
        self.updates.send_replace(());
        events
    }

    fn resize(&self, size: TermSize) -> Result<TermSize, JsonRpcError> {
        if !(2..=1000).contains(&size.cols) || !(1..=500).contains(&size.rows) {
            return Err(rpc_error(
                RpcErrorKind::InvalidParams,
                "terminal size is out of range",
            ));
        }
        let mut state = lock(&self.state);
        (self.resize_pty)(size).map_err(|err| rpc_error(RpcErrorKind::InternalError, err))?;
        state.pipeline.resize(size.rows, size.cols);
        state.revision = state.revision.wrapping_add(1);
        drop(state);
        self.updates.send_replace(());
        Ok(size)
    }

    fn snapshot_text(&self, lines: Option<u16>) -> TermSnapshotTextResult {
        let state = lock(&self.state);
        let screen = state.pipeline.screen();
        let (rows, cols) = screen.size();
        let (rows, cols) = (rows.get(), cols.get());
        let lines = lines.unwrap_or(rows).min(rows);
        let text = if lines == rows {
            screen.contents()
        } else {
            screen
                .rows(0, cols)
                .skip(usize::from(rows - lines))
                .collect::<Vec<_>>()
                .join("\n")
        };
        let (row, col) = screen.cursor_position();
        TermSnapshotTextResult {
            text,
            cursor: TermCursor { row, col },
        }
    }

    fn capture(&self, state: &TerminalState) -> TerminalImage {
        let data = match &state.snapshot_cache {
            Some((revision, bytes)) if *revision == state.revision => {
                ImageData::Encoded(bytes.clone())
            }
            _ => ImageData::Captured(Box::new(state.pipeline.capture_snapshot(self.replay_lines))),
        };
        TerminalImage {
            revision: state.revision,
            seq: state.pipeline.ring().end_seq(),
            data,
        }
    }

    fn capture_thumbnail(state: &TerminalState) -> TerminalImage {
        let screen = state.pipeline.screen();
        let rows: Vec<_> = screen.rows(0, screen.size().1.get()).collect();
        let end = rows
            .iter()
            .rposition(|row| !row.is_empty())
            .map_or(0, |last| last + 1);
        let text = rows[end.saturating_sub(8)..end].join("\n");
        TerminalImage {
            revision: state.revision,
            seq: state.pipeline.ring().end_seq(),
            data: ImageData::Encoded(Bytes::from(text)),
        }
    }

    async fn encode(&self, image: TerminalImage) -> Option<Bytes> {
        match image.data {
            ImageData::Encoded(bytes) => Some(bytes),
            ImageData::Captured(snapshot) => {
                let data = tokio::task::spawn_blocking(move || snapshot.render())
                    .await
                    .ok()?;
                let data = Bytes::from(data);
                let mut state = lock(&self.state);
                if state.revision == image.revision {
                    state.snapshot_cache = Some((image.revision, data.clone()));
                }
                Some(data)
            }
        }
    }
}

struct Stream {
    id: u32,
    session: Arc<TerminalSession>,
    mode: TermAttachMode,
    tracker: Mutex<TermFlowTracker>,
    acked: Notify,
}

struct Attachment {
    conn: ConnectionHandle,
    stream: Arc<Stream>,
    initial: Option<TerminalImage>,
    updates: watch::Receiver<()>,
    queue: TerminalSender,
    sender: Option<JoinHandle<()>>,
}

impl Drop for Attachment {
    fn drop(&mut self) {
        self.queue.cancel();
        if let Some(sender) = &self.sender {
            sender.abort();
        }
    }
}

#[derive(Default)]
struct ClientStreams {
    last_id: u32,
    streams: HashMap<u32, Attachment>,
    detached: Option<u32>,
}

#[derive(Default)]
struct TermRegistry {
    sessions: HashMap<String, Arc<TerminalSession>>,
    clients: HashMap<u64, ClientStreams>,
}

/// Registry and RPC handler for session terminal streams.
#[derive(Default)]
pub struct TerminalService {
    registry: Mutex<TermRegistry>,
}

impl TerminalService {
    pub(crate) fn has_attachment(&self, terminal: &Arc<TerminalSession>) -> bool {
        lock(&self.registry).clients.values().any(|client| {
            client
                .streams
                .values()
                .any(|attachment| Arc::ptr_eq(&attachment.stream.session, terminal))
        })
    }

    /// Makes one session available to any authenticated connection.
    pub fn insert_session(&self, session_id: String, session: Arc<TerminalSession>) {
        let mut registry = lock(&self.registry);
        if let Some(previous) = registry.sessions.insert(session_id, session) {
            Self::detach_session(&mut registry, &previous);
        }
    }

    /// Removes a session, cancels all of its terminal sender tasks and sends
    /// `term.closed {reason:"removed"}` for each of its streams (`03 §7`).
    pub fn remove_session(&self, session_id: &str) {
        let mut registry = lock(&self.registry);
        if let Some(session) = registry.sessions.remove(session_id) {
            for (conn, stream_id) in Self::detach_session(&mut registry, &session) {
                conn.send_notification(
                    "term.closed",
                    json!({ "streamId": stream_id, "reason": "removed" }),
                );
            }
        }
    }

    /// Sends `term.titleChanged` to every stream of `session_id` (`03 §7`, `04 §10`).
    pub fn broadcast_title(&self, session_id: &str, title: &str) {
        let registry = lock(&self.registry);
        let Some(session) = registry.sessions.get(session_id) else {
            return;
        };
        for attachment in registry.clients.values().flat_map(|c| c.streams.values()) {
            if Arc::ptr_eq(&attachment.stream.session, session) {
                attachment.conn.send_notification(
                    "term.titleChanged",
                    json!({ "streamId": attachment.stream.id, "title": title }),
                );
            }
        }
    }

    /// The terminal of `session_id`, if registered.
    #[must_use]
    pub fn get(&self, session_id: &str) -> Option<Arc<TerminalSession>> {
        lock(&self.registry).sessions.get(session_id).cloned()
    }

    fn detach_session(
        registry: &mut TermRegistry,
        session: &Arc<TerminalSession>,
    ) -> Vec<(ConnectionHandle, u32)> {
        let mut closed = Vec::new();
        for client in registry.clients.values_mut() {
            client.streams.retain(|id, attachment| {
                let keep = !Arc::ptr_eq(&attachment.stream.session, session);
                if !keep {
                    closed.push((attachment.conn.clone(), *id));
                }
                keep
            });
        }
        closed
    }

    fn session(&self, id: &str) -> Result<Arc<TerminalSession>, JsonRpcError> {
        lock(&self.registry)
            .sessions
            .get(id)
            .cloned()
            .ok_or_else(|| rpc_error(RpcErrorKind::SessionNotFound, "session not found"))
    }

    fn stream(&self, conn: &ConnectionHandle, id: u32) -> Result<Arc<Stream>, JsonRpcError> {
        lock(&self.registry)
            .clients
            .get(&conn.id())
            .and_then(|client| client.streams.get(&id))
            .map(|attachment| Arc::clone(&attachment.stream))
            .ok_or_else(|| rpc_error(RpcErrorKind::StreamNotFound, "terminal stream not found"))
    }

    fn attach(
        &self,
        conn: &ConnectionHandle,
        params: &TermAttachParams,
    ) -> Result<TermAttachResult, JsonRpcError> {
        let mode = params.mode.unwrap_or(TermAttachMode::Live);
        let mut registry = lock(&self.registry);
        let session = registry
            .sessions
            .get(&params.session_id)
            .cloned()
            .ok_or_else(|| rpc_error(RpcErrorKind::SessionNotFound, "session not found"))?;
        let client = registry.clients.entry(conn.id()).or_default();
        if client.streams.len() >= MAX_STREAMS_PER_CONNECTION {
            return Err(rpc_error(
                RpcErrorKind::AttachLimit,
                "32 terminal streams allowed per connection",
            ));
        }
        if mode == TermAttachMode::Live && params.resize.unwrap_or(false) {
            let size = params
                .size
                .ok_or_else(|| rpc_error(RpcErrorKind::InvalidParams, "resize requires a size"))?;
            session.resize(size)?;
        }

        let updates = session.updates.subscribe();
        let state = lock(&session.state);
        let pipeline = &state.pipeline;
        let ring = pipeline.ring();
        let output_seq = ring.end_seq();
        let retained = params.from_seq.filter(|seq| {
            mode == TermAttachMode::Live && (ring.start_seq()..=output_seq).contains(seq)
        });
        let snapshot_seq = retained.unwrap_or(output_seq);
        let initial = retained.is_none().then(|| match mode {
            TermAttachMode::Live => session.capture(&state),
            TermAttachMode::Thumbnail => TerminalSession::capture_thumbnail(&state),
        });
        let (rows, cols) = pipeline.screen().size();
        let title = pipeline.title().map(str::to_owned);
        drop(state);

        let stream_id = client
            .last_id
            .checked_add(1)
            .ok_or_else(|| rpc_error(RpcErrorKind::AttachLimit, "terminal stream IDs exhausted"))?;
        client.last_id = stream_id;
        client.streams.insert(
            stream_id,
            Attachment {
                conn: conn.clone(),
                stream: Arc::new(Stream {
                    id: stream_id,
                    session,
                    mode,
                    tracker: Mutex::new(TermFlowTracker::new(stream_id, snapshot_seq)),
                    acked: Notify::new(),
                }),
                initial,
                updates,
                queue: conn.terminal_sender(),
                sender: None,
            },
        );
        Ok(TermAttachResult {
            stream_id,
            snapshot_seq,
            output_seq,
            cols: cols.get(),
            rows: rows.get(),
            title,
        })
    }

    fn detach(&self, conn: &ConnectionHandle, stream_id: u32) -> Result<Value, JsonRpcError> {
        let not_found = || rpc_error(RpcErrorKind::StreamNotFound, "terminal stream not found");
        let mut registry = lock(&self.registry);
        let client = registry.clients.get_mut(&conn.id()).ok_or_else(not_found)?;
        client.streams.remove(&stream_id).ok_or_else(not_found)?;
        client.detached = Some(stream_id);
        Ok(json!({}))
    }
}

impl RpcHandler for TerminalService {
    fn handle_request(
        &self,
        conn: &ConnectionHandle,
        method: &str,
        params: Value,
    ) -> Result<Value, JsonRpcError> {
        match method {
            "term.attach" => serialize(self.attach(conn, &parse(params)?)?),
            "term.detach" => self.detach(conn, parse::<TermDetachParams>(params)?.stream_id),
            "term.resize" => {
                let p = parse::<TermResizeParams>(params)?;
                let stream = self.stream(conn, p.stream_id)?;
                if stream.mode == TermAttachMode::Thumbnail {
                    return Err(rpc_error(
                        RpcErrorKind::InvalidParams,
                        "thumbnails cannot resize the terminal",
                    ));
                }
                serialize(stream.session.resize(TermSize {
                    cols: p.cols,
                    rows: p.rows,
                })?)
            }
            "term.snapshotText" => {
                let p = parse::<TermSnapshotTextParams>(params)?;
                serialize(self.session(&p.session_id)?.snapshot_text(p.lines))
            }
            _ => Err(rpc_error(
                RpcErrorKind::MethodNotFound,
                "unknown terminal method",
            )),
        }
    }

    fn after_response(&self, conn: &ConnectionHandle, method: &str, result: &Value) {
        if method == "term.detach" {
            let mut registry = lock(&self.registry);
            if let Some(id) = registry
                .clients
                .get_mut(&conn.id())
                .and_then(|c| c.detached.take())
            {
                conn.send_notification(
                    "term.closed",
                    json!({ "streamId": id, "reason": "detached" }),
                );
            }
            return;
        }
        if method != "term.attach" {
            return;
        }
        let Some(id) = result["streamId"]
            .as_u64()
            .and_then(|id| u32::try_from(id).ok())
        else {
            return;
        };
        let mut registry = lock(&self.registry);
        if let Some(attachment) = registry
            .clients
            .get_mut(&conn.id())
            .and_then(|client| client.streams.get_mut(&id))
        {
            let task = send_stream(
                attachment.queue.clone(),
                Arc::clone(&attachment.stream),
                attachment.initial.take(),
                attachment.updates.clone(),
            );
            attachment.sender = Some(tokio::spawn(task));
        }
    }

    fn on_term_input(&self, conn: &ConnectionHandle, stream_id: u32, bytes: Bytes) {
        if let Ok(stream) = self.stream(conn, stream_id)
            && stream.mode == TermAttachMode::Live
            && (stream.session.input)(bytes).is_err()
        {
            tracing::debug!(
                event = "term_input_failed",
                stream_id,
                "terminal input could not be written"
            );
        }
    }

    fn on_term_ack(&self, conn: &ConnectionHandle, stream_id: u32, acked_seq: u64) {
        if let Ok(stream) = self.stream(conn, stream_id) {
            lock(&stream.tracker).on_ack(acked_seq);
            stream.acked.notify_one();
        }
    }

    fn on_disconnect(&self, conn: &ConnectionHandle) {
        lock(&self.registry).clients.remove(&conn.id());
    }
}

async fn send_stream(
    queue: TerminalSender,
    stream: Arc<Stream>,
    initial: Option<TerminalImage>,
    mut updates: watch::Receiver<()>,
) {
    if let Some(initial) = initial
        && !send_snapshot(&queue, &stream, initial).await
    {
        return;
    }
    if stream.mode == TermAttachMode::Thumbnail {
        send_thumbnails(&queue, &stream, &mut updates).await;
        return;
    }

    loop {
        match next_live_action(&stream) {
            LiveAction::Output(frame) => {
                if !queue.send_frame(frame).await {
                    return;
                }
            }
            LiveAction::Resync(snapshot) => {
                if !send_snapshot(&queue, &stream, snapshot).await {
                    return;
                }
            }
            LiveAction::Wait { drained } => {
                if drained && stream.session.is_ended() {
                    send_closed(&queue, stream.id).await;
                    return;
                }
                tokio::select! {
                    result = updates.changed() => if result.is_err() { return; },
                    () = stream.acked.notified() => {}
                }
            }
        }
    }
}

async fn send_thumbnails(
    queue: &TerminalSender,
    stream: &Stream,
    updates: &mut watch::Receiver<()>,
) {
    if stream.session.is_ended() {
        send_closed(queue, stream.id).await;
        return;
    }
    let mut next_snapshot = Instant::now() + THUMBNAIL_INTERVAL;
    while updates.changed().await.is_ok() {
        tokio::time::sleep_until(next_snapshot).await;
        updates.borrow_and_update();
        let snapshot = TerminalSession::capture_thumbnail(&lock(&stream.session.state));
        if !send_snapshot(queue, stream, snapshot).await {
            return;
        }
        if stream.session.is_ended() {
            send_closed(queue, stream.id).await;
            return;
        }
        next_snapshot = Instant::now() + THUMBNAIL_INTERVAL;
    }
}

/// `term.closed {reason:"exited"}`, queued behind the stream's last frame.
async fn send_closed(queue: &TerminalSender, stream_id: u32) {
    let _ = queue
        .send_notification(
            "term.closed",
            json!({ "streamId": stream_id, "reason": "exited" }),
        )
        .await;
}

enum LiveAction {
    Output(Frame),
    Resync(TerminalImage),
    /// Nothing to send now; `drained` when every ring byte was sent.
    Wait {
        drained: bool,
    },
}

fn next_live_action(stream: &Stream) -> LiveAction {
    let mut tracker = lock(&stream.tracker);
    let state = lock(&stream.session.state);
    let ring = state.pipeline.ring();
    let (sent, _) = tracker.cursors();
    if sent < ring.start_seq() {
        let snapshot = stream.session.capture(&state);
        *tracker = TermFlowTracker::new(stream.id, snapshot.seq);
        return LiveAction::Resync(snapshot);
    }
    let credit = usize::try_from(tracker.available_credit()).unwrap_or(OUTPUT_CHUNK_LEN);
    let len = credit.min(OUTPUT_CHUNK_LEN);
    let drained = sent == ring.end_seq();
    if len == 0 || drained {
        return LiveAction::Wait { drained };
    }
    ring.read_chunk(sent, len)
        .ok()
        .and_then(|bytes| tracker.try_prepare_output(Bytes::from(bytes)))
        .map_or(LiveAction::Wait { drained: false }, LiveAction::Output)
}

async fn send_snapshot(queue: &TerminalSender, stream: &Stream, snapshot: TerminalImage) -> bool {
    let stream_id = stream.id;
    let seq = snapshot.seq;
    let Some(bytes) = stream.session.encode(snapshot).await else {
        return false;
    };
    if bytes.is_empty()
        && stream.mode == TermAttachMode::Thumbnail
        && !queue
            .send_frame(Frame::TermSnapshot {
                stream_id,
                seq,
                bytes: Bytes::new(),
            })
            .await
    {
        return false;
    }
    for offset in (0..bytes.len()).step_by(SNAPSHOT_CHUNK_LEN) {
        let frame = Frame::TermSnapshot {
            stream_id,
            seq,
            bytes: bytes.slice(offset..(offset + SNAPSHOT_CHUNK_LEN).min(bytes.len())),
        };
        if !queue.send_frame(frame).await {
            return false;
        }
    }
    queue
        .send_notification(
            "term.snapshotDone",
            json!({ "streamId": stream_id, "seq": seq }),
        )
        .await
}
