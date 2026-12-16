//! C-08 exercises the terminal protocol through a real named pipe and both `ConPTY` hosts.

use std::collections::{BTreeMap, VecDeque};
use std::io::{BufWriter, Read, Write};
use std::num::NonZeroU16;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use bytes::Bytes;
use sb_daemon::term::{TerminalService, TerminalSession};
use sb_ipc::frame::{FLOW_WINDOW_BYTES, Frame};
use sb_ipc::pipe::{DEFAULT_HELLO_TIMEOUT, IpcClient, NamedPipeServerListener, ServerConfig};
use sb_protocol::{ClientKind, JsonRpcResponse, TermAttachResult, TermSize};
use sb_pty::host::{HostSelection, OPENCONSOLE_VERSION, select_host};
use sb_pty::quote::quote_msvcrt;
use sb_pty::{
    ConsoleHost, JobHandle, OwnedHandle, PtySize, SpawnRequest, SpawnedPty, spawn_with_host,
};
use sb_vt::{HostKind, PipelineConfig, VtPipeline};
use serde_json::{Value, json};
use tempfile::{Builder, TempDir};

fn fixture_dir() -> TempDir {
    Builder::new()
        .prefix("sb-c08-")
        .tempdir()
        .expect("create C-08 fixture directory")
}
use tokio::sync::watch;
use tokio::time::timeout;

const SESSION: &str = "ses_c08";
const TOKEN: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
const DEADLINE: Duration = Duration::from_secs(40);

fn hosts() -> [HostSelection; 2] {
    let payload = std::env::var_os("SWITCHBAY_CONPTY_DIR").map_or_else(
        || {
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../.cache/conpty")
                .join(OPENCONSOLE_VERSION)
                .join("x64")
        },
        PathBuf::from,
    );
    let openconsole = select_host(&payload);
    assert!(
        openconsole.is_openconsole(),
        "{:?}",
        openconsole.fallback_reason()
    );
    [HostSelection::inbox(None), openconsole]
}

struct Fixture {
    pipe: String,
    shutdown: watch::Sender<bool>,
    listener: tokio::task::JoinHandle<Result<(), sb_ipc::pipe::IpcError>>,
    job: JobHandle,
    process: OwnedHandle,
    close: Option<Box<dyn FnOnce() + Send>>,
    reader: Option<JoinHandle<()>>,
    last_resize: Arc<Mutex<Option<TermSize>>>,
    mirror_ns: Arc<AtomicU64>,
}

fn spawn_fixture_pty(
    dir: &TempDir,
    host: &HostSelection,
    size: TermSize,
    steps: &[Value],
) -> SpawnedPty {
    let script = dir.path().join("script.json");
    std::fs::write(
        &script,
        serde_json::to_vec(&json!({ "steps": steps })).expect("test fixture value"),
    )
    .expect("test fixture value");
    let program = PathBuf::from(env!("CARGO_BIN_EXE_fake-agent"));
    let cmdline = format!(
        "{} --script {}",
        quote_msvcrt(program.to_str().expect("test fixture value")),
        quote_msvcrt(script.to_str().expect("test fixture value"))
    );
    let env: BTreeMap<_, _> = ["SystemRoot", "WINDIR"]
        .into_iter()
        .filter_map(|key| std::env::var_os(key).map(|value| (key.into(), value)))
        .collect();
    spawn_with_host(
        SpawnRequest {
            program,
            cmdline: cmdline.into(),
            cwd: dir.path().to_path_buf(),
            env,
            size: PtySize {
                cols: size.cols,
                rows: size.rows,
            },
        },
        host,
    )
    .expect("spawn fake agent in ConPTY")
}

impl Fixture {
    fn new(
        dir: &TempDir,
        host: &HostSelection,
        size: TermSize,
        replay_lines: u16,
        steps: &[Value],
        raw_observer: impl FnMut(&[u8]) + Send + 'static,
    ) -> Self {
        let pipe = format!(
            r"\\.\pipe\switchbay-c08-{}-{}",
            std::process::id(),
            dir.path()
                .file_name()
                .expect("test fixture value")
                .to_string_lossy()
        );
        let listener = NamedPipeServerListener::bind(&pipe).expect("bind test pipe");
        let pty = spawn_fixture_pty(dir, host, size, steps);
        let kind = if matches!(pty.host, ConsoleHost::OpenConsole { .. }) {
            HostKind::OpenConsole
        } else {
            HostKind::Inbox
        };
        eprintln!("C-08 host {}", pty.host.kind_str());
        let writer = Mutex::new(pty.writer);
        let resizer = pty.resizer;
        let last_resize = Arc::new(Mutex::new(None));
        let report_resize = Arc::clone(&last_resize);
        let session = Arc::new(TerminalSession::new(
            VtPipeline::new(PipelineConfig::new(size.rows, size.cols, kind)),
            replay_lines,
            move |bytes: Bytes| {
                let mut writer = writer.lock().map_err(|err| err.to_string())?;
                writer
                    .write_all(&bytes)
                    .and_then(|()| writer.flush())
                    .map_err(|err| err.to_string())
            },
            move |size: TermSize| {
                resizer(PtySize {
                    cols: size.cols,
                    rows: size.rows,
                })
                .map_err(|err| err.to_string())?;
                *report_resize.lock().expect("resize observer") = Some(size);
                Ok(())
            },
        ));
        let service = Arc::new(TerminalService::default());
        service.insert_session(SESSION.to_owned(), Arc::clone(&session));
        let (shutdown, stop) = watch::channel(false);
        let listener = tokio::spawn(listener.run(
            Arc::new(ServerConfig {
                token: TOKEN.to_owned(),
                hello_timeout: DEFAULT_HELLO_TIMEOUT,
                daemon_version: env!("CARGO_PKG_VERSION").into(),
                features: Vec::new(),
            }),
            service,
            stop,
        ));
        let mut raw_observer = raw_observer;
        let mut output = pty.reader;
        let mirror_ns = Arc::new(AtomicU64::new(0));
        let reader_ns = Arc::clone(&mirror_ns);
        let reader = std::thread::spawn(move || {
            let mut bytes = vec![0; 64 * 1024];
            loop {
                let count = output.read(&mut bytes).expect("read ConPTY");
                if count == 0 {
                    break;
                }
                raw_observer(&bytes[..count]);
                let start = Instant::now();
                let _ = session.ingest(&bytes[..count], 0);
                reader_ns.fetch_add(
                    u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX),
                    Ordering::Relaxed,
                );
            }
        });
        Self {
            pipe,
            shutdown,
            listener,
            job: pty.job,
            process: pty.process,
            close: Some(pty.closer),
            reader: Some(reader),
            last_resize,
            mirror_ns,
        }
    }

    async fn client(&self) -> Wire {
        let mut client = IpcClient::connect_with_retry(&self.pipe, None, DEFAULT_HELLO_TIMEOUT)
            .await
            .expect("connect named pipe");
        client
            .hello(TOKEN, ClientKind::Ui)
            .await
            .expect("authenticate fixture");
        Wire {
            client,
            next_id: 100,
            pending: VecDeque::new(),
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.shutdown.send(true);
        self.listener.abort();
        let _ = self.job.terminate();
        let _ = self.process.wait(Duration::from_secs(5));
        if let Some(close) = self.close.take() {
            close();
        }
        if let Some(reader) = self.reader.take() {
            let result = reader.join();
            if !std::thread::panicking() {
                result.expect("ConPTY output pump");
            }
        }
    }
}

struct Wire {
    client: IpcClient,
    next_id: i64,
    pending: VecDeque<Frame>,
}

impl Wire {
    async fn wire_frame(&mut self) -> Frame {
        timeout(DEADLINE, self.client.recv_frame())
            .await
            .expect("terminal frame deadline")
            .expect("read frame")
            .expect("pipe still open")
    }

    async fn frame(&mut self) -> Frame {
        if let Some(frame) = self.pending.pop_front() {
            frame
        } else {
            self.wire_frame().await
        }
    }

    async fn request(&mut self, method: &str, params: Value) -> JsonRpcResponse {
        let id = self.next_id;
        self.next_id += 1;
        let body = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        self.client
            .send_raw_frame(&Frame::Json(
                serde_json::to_vec(&body)
                    .expect("test fixture value")
                    .into(),
            ))
            .await
            .expect("write JSON-RPC request");
        loop {
            let frame = self.wire_frame().await;
            if let Frame::Json(bytes) = &frame
                && let Ok(reply) = serde_json::from_slice::<JsonRpcResponse>(bytes)
                && reply.id == id
            {
                return reply;
            }
            self.pending.push_back(frame);
        }
    }

    async fn rpc(&mut self, method: &str, params: Value) -> Value {
        let reply = self.request(method, params).await;
        assert!(reply.error.is_none(), "{method} failed: {:?}", reply.error);
        reply.result.expect("RPC result")
    }

    async fn attach(
        &mut self,
        size: Option<TermSize>,
        resize: bool,
        from: Option<u64>,
    ) -> TermAttachResult {
        let reply = self
            .rpc(
                "term.attach",
                json!({
                    "sessionId": SESSION, "size": size, "resize": resize, "fromSeq": from,
                }),
            )
            .await;
        assert!(
            self.pending.is_empty(),
            "attach reply must precede initial data"
        );
        serde_json::from_value(reply).expect("term.attach result")
    }

    async fn snapshot(&mut self, stream: u32, first: Frame) -> (u64, Vec<u8>) {
        let Frame::TermSnapshot {
            stream_id,
            seq,
            bytes,
        } = first
        else {
            panic!("expected snapshot, got {first:?}");
        };
        assert_eq!(stream_id, stream);
        let mut snapshot = bytes.to_vec();
        loop {
            match self.frame().await {
                Frame::TermSnapshot {
                    stream_id,
                    seq: chunk_seq,
                    bytes,
                } => {
                    assert_eq!((stream_id, chunk_seq), (stream, seq));
                    snapshot.extend_from_slice(&bytes);
                }
                Frame::Json(body) => {
                    let notice: Value = serde_json::from_slice(&body).expect("test fixture value");
                    assert_eq!(notice["method"], "term.snapshotDone");
                    assert_eq!(notice["params"], json!({ "streamId": stream, "seq": seq }));
                    return (seq, snapshot);
                }
                frame => panic!("expected snapshotDone before {frame:?}"),
            }
        }
    }

    async fn initial_snapshot(&mut self, info: &TermAttachResult) -> Vec<u8> {
        let first = self.frame().await;
        let (seq, snapshot) = self.snapshot(info.stream_id, first).await;
        assert_eq!(seq, info.snapshot_seq);
        snapshot
    }

    async fn input(&mut self, stream: u32, command: &[u8]) {
        let mut line = command.to_vec();
        line.push(b'\n');
        self.client
            .send_term_input(stream, line.into())
            .await
            .expect("term input");
    }

    async fn ack(&mut self, stream: u32, next: u64) {
        self.client
            .send_term_ack(stream, next)
            .await
            .expect("term ack");
    }

    async fn output(&mut self, stream: u32, next: &mut u64) -> Bytes {
        let frame = self.frame().await;
        parse_output(frame, stream, next)
    }

    async fn detach(&mut self, stream: u32) {
        assert_eq!(
            self.rpc("term.detach", json!({ "streamId": stream })).await,
            json!({})
        );
        // The reply can follow an already-started frame. The wire reader recorded those
        // frames before the reply. Once the reply arrives, queued output must stay cancelled.
        for frame in self.pending.drain(..) {
            assert!(matches!(frame, Frame::TermOutput { stream_id, .. } if stream_id == stream));
        }
        let Frame::Json(body) = self.wire_frame().await else {
            panic!("expected term.closed")
        };
        let notice: Value = serde_json::from_slice(&body).expect("test fixture value");
        assert_eq!(notice["method"], "term.closed");
        assert_eq!(
            notice["params"],
            json!({ "streamId": stream, "reason": "detached" })
        );
    }
}

fn parse_output(frame: Frame, stream: u32, next: &mut u64) -> Bytes {
    let Frame::TermOutput {
        stream_id,
        seq,
        bytes,
    } = frame
    else {
        panic!("expected live output, got {frame:?}");
    };
    assert_eq!((stream_id, seq), (stream, *next), "contiguous live output");
    *next += u64::try_from(bytes.len()).expect("test fixture value");
    bytes
}

fn gate(command: &str) -> Value {
    json!({ "type": "expect_input", "regex": command, "timeout_ms": 60_000 })
}

fn print(text: &str) -> Value {
    json!({ "type": "print", "text": text })
}

fn file(name: &str) -> Value {
    json!({ "type": "print_file", "path": name })
}

fn raw_input() -> Value {
    json!({ "type": "raw_mode", "on": true })
}

fn find(bytes: &[u8], needle: &[u8]) -> bool {
    bytes.windows(needle.len()).any(|window| window == needle)
}

async fn collect_through(wire: &mut Wire, stream: u32, next: &mut u64, marker: &[u8]) -> Vec<u8> {
    let mut output = Vec::new();
    loop {
        let search = output.len().saturating_sub(marker.len() - 1);
        let bytes = wire.output(stream, next).await;
        output.extend_from_slice(&bytes);
        if let Some(found) = memchr::memmem::find(&output[search..], marker) {
            let end = search + found + marker.len();
            let suffix = output.len() - end;
            if suffix != 0 {
                // Clients may see the same marker split across different frame boundaries.
                // Keep the real suffix for the next read and compare at the marker's byte offset.
                *next -= u64::try_from(suffix).expect("suffix length");
                wire.pending.push_front(Frame::TermOutput {
                    stream_id: stream,
                    seq: *next,
                    bytes: bytes.slice(bytes.len() - suffix..),
                });
                output.truncate(end);
            }
            wire.ack(stream, *next).await;
            return output;
        }
        wire.ack(stream, *next).await;
    }
}

const RECORD_BYTES: usize = 500;

fn write_records(path: &Path, records: usize) -> u32 {
    let mut out = BufWriter::new(std::fs::File::create(path).expect("create PTY input fixture"));
    let mut checksum = crc32fast::Hasher::new();
    let mut line = [b'X'; RECORD_BYTES];
    line[0] = b'~';
    line[RECORD_BYTES - 3..].copy_from_slice(b"|\r\n");
    for index in 0..records {
        line[1..8].copy_from_slice(format!("{index:07}").as_bytes());
        for (offset, value) in line[8..RECORD_BYTES - 3].iter_mut().enumerate() {
            *value = b'A' + u8::try_from((offset + index) % 26).expect("test fixture value");
        }
        out.write_all(&line).expect("write input fixture line");
        checksum.update(&line[..RECORD_BYTES - 2]);
    }
    out.flush().expect("flush input fixture");
    checksum.finalize()
}

async fn verify_flow_window(
    fast: &mut Wire,
    slow: &mut Wire,
    fast_info: &TermAttachResult,
    slow_info: &TermAttachResult,
) -> (u64, u64) {
    let fast_id = fast_info.stream_id;
    let slow_id = slow_info.stream_id;
    let mut fast_next = fast_info.output_seq;
    let mut slow_next = slow_info.output_seq;

    fast.input(fast_id, b"first-burst").await;
    let (_, ()) = tokio::join!(
        collect_through(fast, fast_id, &mut fast_next, b"FIRST BURST COMPLETE"),
        async {
            while slow_next - slow_info.output_seq < FLOW_WINDOW_BYTES {
                slow.output(slow_id, &mut slow_next).await;
                assert!(slow_next - slow_info.output_seq <= FLOW_WINDOW_BYTES);
            }
        },
    );
    assert!(
        timeout(Duration::from_millis(100), slow.client.recv_frame())
            .await
            .is_err(),
        "a paused stream emitted output before an ACK"
    );
    slow.ack(slow_id, slow_next).await;
    collect_through(slow, slow_id, &mut slow_next, b"FIRST BURST COMPLETE").await;
    assert_eq!(slow_next, fast_next);

    (fast_next, slow_next)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ipc_04_flow_control_overflow_resync_and_detach() {
    for host in hosts() {
        let dir = fixture_dir();
        write_records(&dir.path().join("first.txt"), 5_600);
        write_records(&dir.path().join("overflow.txt"), 14_000);
        let app = Fixture::new(
            &dir,
            &host,
            TermSize {
                cols: 512,
                rows: 10,
            },
            10,
            &[
                raw_input(),
                gate("first-burst"),
                file("first.txt"),
                print("FIRST BURST COMPLETE"),
                gate("overflow-burst"),
                file("overflow.txt"),
                print("OVERFLOW BURST COMPLETE"),
                gate("resync-tail"),
                print("LIVE RESYNC TAIL"),
                gate("detached-tail"),
                print("STILL LIVE AFTER DETACH"),
                gate("finished"),
            ],
            |_| {},
        );
        let mut fast = app.client().await;
        let mut slow = app.client().await;
        let fast_info = fast.attach(None, false, None).await;
        fast.initial_snapshot(&fast_info).await;
        let slow_info = slow.attach(None, false, None).await;
        slow.initial_snapshot(&slow_info).await;
        let fast_id = fast_info.stream_id;
        let slow_id = slow_info.stream_id;
        let (mut fast_next, mut slow_next) =
            verify_flow_window(&mut fast, &mut slow, &fast_info, &slow_info).await;

        fast.input(fast_id, b"overflow-burst").await;
        let (_, (resync_seq, replay)) = tokio::join!(
            collect_through(
                &mut fast,
                fast_id,
                &mut fast_next,
                b"OVERFLOW BURST COMPLETE"
            ),
            async {
                let held_at = slow_next;
                loop {
                    let frame = slow.frame().await;
                    if matches!(frame, Frame::TermSnapshot { .. }) {
                        break slow.snapshot(slow_id, frame).await;
                    }
                    parse_output(frame, slow_id, &mut slow_next);
                    assert!(
                        slow_next - held_at <= FLOW_WINDOW_BYTES,
                        "overflow phase exceeded flow window"
                    );
                }
            },
        );
        assert!(
            resync_seq > slow_next,
            "overflow must skip unavailable raw output"
        );
        assert!(replay.starts_with(b"\x1bc"));
        slow_next = resync_seq;

        fast.input(fast_id, b"resync-tail").await;
        tokio::join!(
            collect_through(&mut fast, fast_id, &mut fast_next, b"LIVE RESYNC TAIL"),
            collect_through(&mut slow, slow_id, &mut slow_next, b"LIVE RESYNC TAIL"),
        );
        assert_eq!(slow_next, fast_next);
        slow.detach(slow_id).await;
        fast.input(fast_id, b"detached-tail").await;
        collect_through(
            &mut fast,
            fast_id,
            &mut fast_next,
            b"STILL LIVE AFTER DETACH",
        )
        .await;
        assert!(
            timeout(Duration::from_millis(100), slow.client.recv_frame())
                .await
                .is_err()
        );
    }
}

fn parser(size: TermSize) -> vt100::Parser {
    vt100::Parser::new(
        NonZeroU16::new(size.rows).expect("test fixture value"),
        NonZeroU16::new(size.cols).expect("test fixture value"),
        10_000,
    )
}

fn same_screen(actual: &vt100::Screen, expected: &vt100::Screen) {
    assert_eq!(actual.contents(), expected.contents());
    assert_eq!(actual.cursor_position(), expected.cursor_position());
    assert_eq!(
        actual.attributes_formatted(),
        expected.attributes_formatted()
    );
    assert_eq!(
        actual.input_mode_formatted(),
        expected.input_mode_formatted()
    );
    assert_eq!(actual.alternate_screen(), expected.alternate_screen());
}

async fn verify_resize(
    app: &Fixture,
    control: &mut Wire,
    initial: TermSize,
    focused: TermSize,
    resized: TermSize,
) -> TermAttachResult {
    let control_info = control.attach(Some(focused), false, None).await;
    control.initial_snapshot(&control_info).await;
    assert_eq!(
        (control_info.cols, control_info.rows),
        (initial.cols, initial.rows)
    );
    assert_eq!(*app.last_resize.lock().expect("test fixture value"), None);

    let mut panel = app.client().await;
    let focused_info = panel.attach(Some(focused), true, None).await;
    panel.initial_snapshot(&focused_info).await;
    assert_eq!(
        (focused_info.cols, focused_info.rows),
        (focused.cols, focused.rows)
    );
    assert_eq!(
        *app.last_resize.lock().expect("test fixture value"),
        Some(focused)
    );
    assert_eq!(
        panel
            .rpc(
                "term.resize",
                json!({
                    "streamId": focused_info.stream_id, "cols": resized.cols, "rows": resized.rows,
                })
            )
            .await,
        json!(resized),
    );
    assert_eq!(
        *app.last_resize.lock().expect("test fixture value"),
        Some(resized)
    );
    drop(panel);
    control_info
}

async fn verify_fast_reattach(
    pane: &mut Wire,
    control: &mut Wire,
    pane_stream: u32,
    control_stream: u32,
    mut pane_next: u64,
    mut control_next: u64,
) {
    pane.detach(pane_stream).await;
    control.input(control_stream, b"live-after-detach").await;
    let detached_output = collect_through(
        control,
        control_stream,
        &mut control_next,
        b"REPLAY FROM SEQ",
    )
    .await;
    let fast = pane.attach(None, false, Some(pane_next)).await;
    let raw_replay =
        collect_through(pane, fast.stream_id, &mut pane_next, b"REPLAY FROM SEQ").await;
    assert_eq!(
        raw_replay, detached_output,
        "reattach replays the retained raw bytes"
    );
    assert_eq!(pane_next, control_next);
}

async fn replay_and_verify_snapshot(
    pane: &mut Wire,
    pane_info: &TermAttachResult,
    pty_bytes: &Mutex<Vec<u8>>,
    resized: TermSize,
) -> (vt100::Parser, vt100::Parser) {
    let snapshot = pane.initial_snapshot(pane_info).await;
    assert_eq!(pane_info.snapshot_seq, pane_info.output_seq);
    assert!(snapshot.starts_with(b"\x1bc\x1b[?1049l"));
    let mut replay = parser(resized);
    replay.process(&snapshot);
    let mut ground_truth = parser(resized);
    {
        let source = pty_bytes.lock().expect("test fixture value");
        ground_truth.process(
            &source[..usize::try_from(pane_info.snapshot_seq).expect("test fixture value")],
        );
    }
    same_screen(replay.screen(), ground_truth.screen());

    (replay, ground_truth)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn it_pty_07_snapshot_live_seam_fast_reattach_and_resize() {
    for host in hosts() {
        let dir = fixture_dir();
        let transcript = include_bytes!("../../../spikes/results/s01-same.bin");
        std::fs::write(dir.path().join("recorded.vt"), transcript).expect("test fixture value");
        let pty_bytes = Arc::new(Mutex::new(Vec::new()));
        let record = Arc::clone(&pty_bytes);
        let initial = TermSize {
            cols: 100,
            rows: 24,
        };
        let focused = TermSize {
            cols: 108,
            rows: 30,
        };
        let resized = TermSize {
            cols: 112,
            rows: 32,
        };
        let app = Fixture::new(
            &dir,
            &host,
            initial,
            10_000,
            &[
                raw_input(),
                gate("begin-replay"),
                file("recorded.vt"),
                print("\x1b[?1h\x1b[?2004h\x1b[32mSNAPSHOT ANCHOR\x1b[0m"),
                gate("live-after-attach"),
                print("LIVE AFTER ATTACH"),
                gate("live-after-detach"),
                print("REPLAY FROM SEQ"),
                gate("finished"),
            ],
            move |bytes| {
                record
                    .lock()
                    .expect("test fixture value")
                    .extend_from_slice(bytes);
            },
        );
        let mut control = app.client().await;
        let control_info = verify_resize(&app, &mut control, initial, focused, resized).await;

        control.input(control_info.stream_id, b"begin-replay").await;
        let mut control_next = control_info.output_seq;
        collect_through(
            &mut control,
            control_info.stream_id,
            &mut control_next,
            b"SNAPSHOT ANCHOR",
        )
        .await;
        let mut pane = app.client().await;
        let pane_info = pane.attach(None, false, None).await;
        assert_eq!(
            (pane_info.cols, pane_info.rows),
            (resized.cols, resized.rows)
        );
        // Produce live bytes after the attach reply, before consuming the queued snapshot.
        control
            .input(control_info.stream_id, b"live-after-attach")
            .await;
        let (mut replay, mut ground_truth) =
            replay_and_verify_snapshot(&mut pane, &pane_info, &pty_bytes, resized).await;

        let mut pane_next = pane_info.output_seq;
        let (_, live) = tokio::join!(
            collect_through(
                &mut control,
                control_info.stream_id,
                &mut control_next,
                b"LIVE AFTER ATTACH"
            ),
            collect_through(
                &mut pane,
                pane_info.stream_id,
                &mut pane_next,
                b"LIVE AFTER ATTACH"
            ),
        );
        replay.process(&live);
        ground_truth.process(&live);
        same_screen(replay.screen(), ground_truth.screen());
        assert_eq!(pane_next, control_next);

        verify_fast_reattach(
            &mut pane,
            &mut control,
            pane_info.stream_id,
            control_info.stream_id,
            pane_next,
            control_next,
        )
        .await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn it_pty_07_ten_thousand_line_reattach_p95() {
    const SAMPLES: usize = 20;
    const LINES: usize = 10_000;
    for host in hosts() {
        let dir = fixture_dir();
        let mut data = String::new();
        for line in 0..LINES + 24 {
            use std::fmt::Write as _;
            write!(data, "SCROLLBACK ROW {line:05}\r\n").expect("test fixture value");
        }
        std::fs::write(dir.path().join("scrollback.txt"), data).expect("test fixture value");
        let size = TermSize {
            cols: 100,
            rows: 24,
        };
        let mut steps = vec![
            raw_input(),
            gate("make-history"),
            file("scrollback.txt"),
            print("HISTORY LOADED"),
        ];
        for sample in 0..SAMPLES {
            steps.push(gate("next-sample"));
            steps.push(print(&format!("REATTACH SAMPLE {sample:02}")));
        }
        steps.push(gate("finished"));
        let app = Fixture::new(&dir, &host, size, 10_000, &steps, |_| {});
        let mut control = app.client().await;
        let control_info = control.attach(None, false, None).await;
        control.initial_snapshot(&control_info).await;
        control.input(control_info.stream_id, b"make-history").await;
        let mut next = control_info.output_seq;
        collect_through(
            &mut control,
            control_info.stream_id,
            &mut next,
            b"HISTORY LOADED",
        )
        .await;
        let mut client = app.client().await;
        let mut timings = Vec::with_capacity(SAMPLES);
        for sample in 0..SAMPLES {
            // Measure a fresh capture and encode for each sample, with distinct live output.
            let marker = format!("REATTACH SAMPLE {sample:02}");
            control.input(control_info.stream_id, b"next-sample").await;
            collect_through(
                &mut control,
                control_info.stream_id,
                &mut next,
                marker.as_bytes(),
            )
            .await;
            let start = Instant::now();
            let info = client.attach(None, false, None).await;
            let bytes = client.initial_snapshot(&info).await;
            let mut terminal = parser(size);
            terminal.process(&bytes);
            timings.push(start.elapsed());
            assert_eq!(terminal.screen().scrollback_len(), LINES);
            assert!(terminal.screen().contents().contains(&marker));
            client.detach(info.stream_id).await;
        }
        timings.sort_unstable();
        let p95 = timings[(SAMPLES * 95).div_ceil(100) - 1];
        eprintln!("10k-line reattach through terminal-byte replay p95 {p95:?} ({SAMPLES} samples)");
        // U-03/E2E-02 also times the xterm.js write and final paint (NFR-012).
        assert!(
            p95 <= Duration::from_millis(400),
            "reattach p95 {p95:?} exceeds 400 ms"
        );
    }
}

#[derive(Default)]
struct RecordCheck {
    incomplete: Vec<u8>,
    records: usize,
    checksum: crc32fast::Hasher,
    escape: HostEscape,
}

#[derive(Default)]
enum HostEscape {
    #[default]
    Text,
    Introducer,
    Csi,
    Osc,
    OscTerminator,
}

impl RecordCheck {
    fn feed(&mut self, mut bytes: &[u8]) {
        // Inbox conhost can insert its title and cursor report inside a source record.
        // Keep the exact source character checksum while skipping those VT envelopes.
        use HostEscape::{Csi, Introducer, Osc, OscTerminator, Text};
        while let Some((&byte, tail)) = bytes.split_first() {
            if matches!(self.escape, Text) {
                let Some(index) = memchr::memchr(0x1b, bytes) else {
                    self.feed_text(bytes);
                    return;
                };
                self.feed_text(&bytes[..index]);
                bytes = &bytes[index + 1..];
                self.escape = Introducer;
                continue;
            }
            self.escape = match (&self.escape, byte) {
                (Csi, 0x40..=0x7e) | (Osc, 0x07) | (OscTerminator, b'\\') => Text,
                (Introducer, b'[') | (Csi, _) => Csi,
                (Osc, 0x1b) => OscTerminator,
                (Introducer, b']') | (Osc | OscTerminator, _) => Osc,
                (Introducer | Text, _) => panic!("unexpected host escape byte {byte:#x}"),
            };
            bytes = tail;
        }
    }

    fn feed_text(&mut self, mut bytes: &[u8]) {
        const PRINTED_BYTES: usize = RECORD_BYTES - 2;
        while !bytes.is_empty() {
            if self.incomplete.is_empty() {
                let Some(start) = memchr::memchr(b'~', bytes) else {
                    break;
                };
                bytes = &bytes[start..];
                if let Some((record, rest)) = bytes.split_at_checked(PRINTED_BYTES) {
                    self.accept(record);
                    bytes = rest;
                    continue;
                }
            }
            let remaining = PRINTED_BYTES - self.incomplete.len();
            let (slice, rest) = bytes.split_at(remaining.min(bytes.len()));
            self.incomplete.extend_from_slice(slice);
            bytes = rest;
            if self.incomplete.len() == PRINTED_BYTES {
                let mut record = std::mem::take(&mut self.incomplete);
                self.accept(&record);
                record.clear();
                self.incomplete = record;
            }
        }
    }

    fn accept(&mut self, record: &[u8]) {
        assert_eq!(
            record.last(),
            Some(&b'|'),
            "PTY record {} did not contain its full payload",
            self.records
        );
        self.checksum.update(record);
        self.records += 1;
    }

    fn assert_payload(&self, records: usize, checksum: u32) {
        assert_eq!(self.records, records, "whole test records");
        assert_eq!(self.incomplete, [] as [u8; 0]);
        assert_eq!(
            self.checksum.clone().finalize(),
            checksum,
            "record checksum"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn it_pty_08_two_hundred_mb_sustained_throughput() {
    const PAYLOAD_BYTES: usize = 200_000_000;
    const RECORDS: usize = PAYLOAD_BYTES / RECORD_BYTES;
    const END: &[u8] = b"THROUGHPUT COMPLETE";
    // 20 MB/s is the budget on the reference machine (NFR-002). GitHub's shared runners are
    // about 1.3x slower (12.6 s measured), so CI allows three times as long; local runs and
    // the release checklist keep the strict figure.
    let limit = if std::env::var_os("GITHUB_ACTIONS").is_some() {
        Duration::from_secs(30)
    } else {
        Duration::from_secs(10)
    };
    let mut worst = Duration::ZERO;
    // This process plays the daemon, which opts out of efficiency mode at startup (`04 §10.1`).
    // Without it, a test runner that starts processes in EcoQoS measures 15 s, not 5–8 s.
    sb_pty::power::opt_out_of_power_throttling().expect("opt out of EcoQoS like the daemon");
    for host in hosts() {
        let dir = fixture_dir();
        let expected_crc = write_records(&dir.path().join("large.txt"), RECORDS);
        let before_ipc = Arc::new(Mutex::new(RecordCheck::default()));
        let observer = Arc::clone(&before_ipc);
        let app = Fixture::new(
            &dir,
            &host,
            TermSize {
                cols: 512,
                rows: 10,
            },
            10,
            &[
                raw_input(),
                gate("run-throughput"),
                file("large.txt"),
                print("THROUGHPUT COMPLETE"),
                gate("finished"),
            ],
            move |bytes| observer.lock().expect("test fixture value").feed(bytes),
        );
        let mut client = app.client().await;
        let info = client.attach(None, false, None).await;
        client.initial_snapshot(&info).await;
        let mut next = info.output_seq;
        let mut acked = next;
        let mut received = RecordCheck::default();
        let mut end_search = Vec::new();
        let start = Instant::now();
        client.input(info.stream_id, b"run-throughput").await;
        loop {
            let bytes = client.output(info.stream_id, &mut next).await;
            if next - acked >= 128 * 1024 {
                client.ack(info.stream_id, next).await;
                acked = next;
            }
            received.feed(&bytes);
            if received.records >= RECORDS {
                end_search.extend_from_slice(&bytes);
                if find(&end_search, END) {
                    break;
                }
                end_search.drain(..end_search.len().saturating_sub(END.len() - 1));
            }
        }
        let elapsed = start.elapsed();
        received.assert_payload(RECORDS, expected_crc);
        before_ipc
            .lock()
            .expect("test fixture value")
            .assert_payload(RECORDS, expected_crc);
        let mirror_time = Duration::from_nanos(app.mirror_ns.load(Ordering::Relaxed));
        eprintln!("200 MB completed in {elapsed:?}, including {mirror_time:?} in VT ingestion");
        worst = worst.max(elapsed);
    }
    assert!(worst <= limit, "200 MB in {worst:?} is below 20 MB/s");
}
