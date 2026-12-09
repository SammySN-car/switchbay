//! Conformance tests IPC-01 .. IPC-05 (`docs/03-ipc-protocol.md §10`).

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bytes::{BufMut, Bytes, BytesMut};
use sb_ipc::frame::{
    FLOW_WINDOW_BYTES, Frame, FrameError, MAX_FRAME_LEN, MAX_TERM_INPUT_LEN, TermFlowTracker,
    decode_frame, encode_frame, read_frame,
};
use sb_ipc::pipe::{
    ConnectionHandle, IpcClient, IpcError, NamedPipeServerListener, RpcHandler, ServerConfig,
};
use sb_ipc::security::{current_user_sid, verify_pipe_server_identity};
use sb_protocol::{ClientKind, JsonRpcError, PROTOCOL_VERSION};
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use windows::Win32::Foundation::HANDLE;

fn unique_pipe_name(tag: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    format!(
        r"\\.\pipe\switchbay-test-{tag}-{}-{nanos}",
        std::process::id()
    )
}

struct EchoRpcHandler;

impl RpcHandler for EchoRpcHandler {
    fn handle_request(
        &self,
        _conn: &ConnectionHandle,
        method: &str,
        params: Value,
    ) -> Result<Value, JsonRpcError> {
        Ok(json!({ "echoMethod": method, "params": params }))
    }
}

#[tokio::test]
async fn ipc_01_oversize_frame_errors_and_split_reads_reassemble() {
    // 1. Oversized frame header (> 1 MiB) fails decode immediately.
    let mut bad_buf = BytesMut::new();
    bad_buf.put_u32_le(u32::try_from(MAX_FRAME_LEN + 1).expect("u32"));
    bad_buf.put_u8(0x01);
    let err = decode_frame(&mut bad_buf).expect_err("must reject > 1 MiB");
    assert!(matches!(err, FrameError::OversizedFrame(_)));

    // 2. Oversized TERM_INPUT (> 64 KiB) rejected on encode and decode.
    let too_big_in = Frame::TermInput {
        stream_id: 7,
        bytes: Bytes::from(vec![b'a'; MAX_TERM_INPUT_LEN + 1]),
    };
    let mut scratch = BytesMut::new();
    assert!(matches!(
        encode_frame(&too_big_in, &mut scratch),
        Err(FrameError::TermInputTooLarge(_))
    ));

    // 3. Split arbitrary byte chunks across an async duplex reassemble all 5 frame types cleanly.
    let frames = vec![
        Frame::Json(Bytes::from_static(br#"{"jsonrpc":"2.0","id":1}"#)),
        Frame::TermOutput {
            stream_id: 42,
            seq: 1024,
            bytes: Bytes::from_static(b"hello conpty"),
        },
        Frame::TermInput {
            stream_id: 42,
            bytes: Bytes::from_static(b"\x03"),
        },
        Frame::TermAck {
            stream_id: 42,
            acked_seq: 1036,
        },
        Frame::TermSnapshot {
            stream_id: 42,
            seq: 2048,
            bytes: Bytes::from_static(b"\x1bcscreen"),
        },
    ];

    let mut wire = BytesMut::new();
    for f in &frames {
        encode_frame(f, &mut wire).expect("encode");
    }

    let (mut writer, mut reader) = tokio::io::duplex(256);
    tokio::spawn(async move {
        // Drip 3 bytes at a time to stress partial header & payload boundaries.
        for chunk in wire.chunks(3) {
            writer.write_all(chunk).await.expect("write chunk");
            tokio::task::yield_now().await;
        }
    });

    let mut rx_buf = BytesMut::new();
    for expected in frames {
        let got = read_frame(&mut reader, &mut rx_buf)
            .await
            .expect("decode")
            .expect("frame");
        assert_eq!(got, expected);
    }
    assert!(
        read_frame(&mut reader, &mut rx_buf)
            .await
            .expect("eof")
            .is_none()
    );
}

#[tokio::test]
async fn ipc_02_hello_auth_timeout_sddl_and_different_sid_rejection() {
    let pipe = unique_pipe_name("ipc02");
    let listener = NamedPipeServerListener::bind(&pipe).expect("bind pipe");

    // Verify configured SDDL matches `03 §1` (`D:P(A;;GA;;;<user-sid>)`), and Win32 NPFS
    // materializes `GA` as `D:P(A;;FA;;;<user-sid>)` (`FILE_ALL_ACCESS`) with zero other ACEs.
    let sid = current_user_sid().expect("sid");
    let expected_sddl = format!("D:P(A;;GA;;;{sid})");
    assert_eq!(listener.expected_sddl(), expected_sddl);
    let live_sddl = listener
        .inspect_dacl_sddl()
        .expect("inspect live pipe sddl");
    assert_eq!(
        live_sddl,
        format!("D:P(A;;FA;;;{sid})"),
        "live pipe SDDL must be user-only protected DACL: {live_sddl}"
    );
    assert!(
        !live_sddl.contains(";;;SY)")
            && !live_sddl.contains(";;;BA)")
            && !live_sddl.contains(";;;WD)"),
        "live pipe SDDL must exclude SYSTEM/Admins/Everyone: {live_sddl}"
    );

    // Anti-squat server side: second bind on same active pipe must fail (`first_pipe_instance`).
    assert!(NamedPipeServerListener::bind(&pipe).is_err());

    let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
    let cfg = Arc::new(ServerConfig {
        token: "valid-43-char-token-0123456789abcdefghijklm".to_string(),
        hello_timeout: Duration::from_millis(120),
        daemon_version: "0.1.0".to_string(),
        features: vec!["conpty".to_string()],
    });
    tokio::spawn(listener.run(cfg, Arc::new(EchoRpcHandler), stop_rx));

    // A) Different-user SID fails `verify_pipe_server_identity`.
    {
        use std::os::windows::io::AsRawHandle;
        let raw_client = loop {
            match tokio::net::windows::named_pipe::ClientOptions::new().open(&pipe) {
                Ok(c) => break c,
                Err(e) if e.raw_os_error() == Some(231) => {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                Err(e) => panic!("open pipe failed: {e}"),
            }
        };
        let err = verify_pipe_server_identity(HANDLE(raw_client.as_raw_handle()), None, "S-1-5-18")
            .expect_err("must reject mismatched user SID");
        assert!(err.to_string().contains("Win32 error code 5"));
    }

    // B) Wrong token -> JSON-RPC -32001 Unauthorized, then closed.
    let mut bad_tok = IpcClient::connect_with_retry(&pipe, None, Duration::from_secs(2))
        .await
        .expect("connect");
    let err = bad_tok
        .hello("wrong-token", ClientKind::Test)
        .await
        .expect_err("wrong token must fail");
    assert!(matches!(err, IpcError::Rpc(ref e) if e.code == -32001));

    // C) Wrong first frame (non-hello) -> rejected then closed.
    let mut wrong_first = IpcClient::connect_with_retry(&pipe, None, Duration::from_secs(2))
        .await
        .expect("connect");
    let err2 = wrong_first
        .call_raw("daemon.info", json!({}))
        .await
        .expect_err("non-hello first frame must fail");
    assert!(matches!(err2, IpcError::Rpc(ref e) if e.code == -32001));

    // D) No hello within timeout -> server closes pipe.
    let mut idle_conn = IpcClient::connect_with_retry(&pipe, None, Duration::from_secs(2))
        .await
        .expect("connect");
    let eof = idle_conn.recv_frame().await;
    assert!(
        matches!(eof, Ok(None) | Err(_)),
        "expected server close on hello timeout, got {eof:?}"
    );

    let _ = stop_tx.send(true);
}

#[tokio::test]
async fn ipc_03_doc03_methods_extract_and_roundtrip_over_named_pipe() {
    let doc_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates")
        .parent()
        .expect("repo")
        .join("docs/03-ipc-protocol.md");
    let doc = std::fs::read_to_string(&doc_path).expect("read doc 03");

    // Extract documented method headings (`### 6.x <method>`).
    let mut methods: Vec<String> = Vec::new();
    for line in doc.lines() {
        if let Some(rest) = line.strip_prefix("### 6.")
            && let Some((_, name)) = rest.split_once(' ')
        {
            methods.push(name.trim().to_string());
        }
    }
    assert!(
        methods.len() >= 20,
        "expected >= 20 methods in doc 03 §6, got {}",
        methods.len()
    );

    let pipe = unique_pipe_name("ipc03");
    let listener = NamedPipeServerListener::bind(&pipe).expect("bind pipe");
    let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
    let token = "token-for-ipc03-roundtrip-0123456789abcdefgh".to_string();
    let cfg = Arc::new(ServerConfig {
        token: token.clone(),
        hello_timeout: Duration::from_secs(5),
        daemon_version: "0.1.0".to_string(),
        features: vec!["conpty".to_string()],
    });
    tokio::spawn(listener.run(cfg, Arc::new(EchoRpcHandler), stop_rx));

    let mut client = IpcClient::connect_with_retry(&pipe, None, Duration::from_secs(2))
        .await
        .expect("connect");
    let hello = client.hello(&token, ClientKind::Test).await.expect("hello");
    assert_eq!(hello.protocol_version, PROTOCOL_VERSION);

    for m in &methods {
        if m == "daemon.hello" {
            continue;
        }
        let params = if m == "daemon.subscribe" {
            json!({ "topics": ["sessions", "approvals"] })
        } else {
            json!({})
        };
        let res = client.call_raw(m, params).await.expect("rpc roundtrip");
        if m == "daemon.subscribe" {
            assert_eq!(res["topics"], json!(["sessions", "approvals"]));
        } else {
            assert_eq!(res["echoMethod"], json!(m.as_str()));
        }
    }

    let _ = stop_tx.send(true);
}

#[tokio::test]
async fn ipc_04_flow_control_2mib_window_and_snapshot_resync() {
    assert_eq!(FLOW_WINDOW_BYTES, 2 * 1024 * 1024);

    let mut tracker = TermFlowTracker::new(1, 0);
    // Send 2 MiB + 1 byte -> enters paused state after exceeding 2 MiB unacked.
    let one_mib = Bytes::from(vec![b'x'; 1024 * 1024]);
    assert!(tracker.try_prepare_output(one_mib.clone()).is_some());
    assert!(tracker.try_prepare_output(one_mib).is_some());
    assert!(
        tracker
            .try_prepare_output(Bytes::from_static(b"!"))
            .is_some()
    );
    assert!(!tracker.can_send(), "window > 2 MiB must pause output");
    assert!(
        tracker
            .try_prepare_output(Bytes::from_static(b"blocked"))
            .is_none()
    );

    // Ack catches up -> output resumes.
    tracker.on_ack(2 * 1024 * 1024 + 1);
    assert!(tracker.can_send());
    let resumed = tracker
        .try_prepare_output(Bytes::from_static(b"resumed"))
        .expect("resumed after ack");
    assert!(matches!(resumed, Frame::TermOutput { stream_id: 1, .. }));

    // When ring buffer overwrote our cursor, emit TERM_SNAPSHOT (0x13) resync.
    let snap = tracker
        .prepare_resync_if_behind(10_000_000, 10_005_000, Bytes::from_static(b"\x1bcSNAPSHOT"))
        .expect("resync snapshot");
    assert!(matches!(
        snap,
        Frame::TermSnapshot {
            stream_id: 1,
            seq: 10_005_000,
            ..
        }
    ));
}

#[tokio::test]
async fn ipc_05_client_rejects_squatter_outside_expected_bin_dir() {
    let pipe = unique_pipe_name("ipc05");
    let listener = NamedPipeServerListener::bind(&pipe).expect("bind pipe");
    let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
    let cfg = Arc::new(ServerConfig {
        token: "token-ipc05".to_string(),
        hello_timeout: Duration::from_secs(5),
        daemon_version: "0.1.0".to_string(),
        features: vec![],
    });
    tokio::spawn(listener.run(cfg, Arc::new(EchoRpcHandler), stop_rx));

    // A) Fake bin directory does NOT contain our test exe -> must reject before sending anything!
    let fake_bin = std::env::temp_dir().join(format!("sb-fake-bin-{}", std::process::id()));
    std::fs::create_dir_all(&fake_bin).expect("mkdir");
    let err = IpcClient::connect_with_retry(&pipe, Some(&fake_bin), Duration::from_secs(1))
        .await
        .err()
        .expect("must reject server outside <data>/bin");
    assert!(
        err.to_string().contains("squatter_outside_bin_dir"),
        "unexpected error: {err}"
    );
    let _ = std::fs::remove_dir_all(&fake_bin);

    // B) Parent directory of current test exe -> allowed!
    let exe_dir = std::env::current_exe()
        .expect("current exe")
        .parent()
        .expect("dir")
        .to_path_buf();
    let mut client = IpcClient::connect_with_retry(&pipe, Some(&exe_dir), Duration::from_secs(2))
        .await
        .expect("must accept server inside expected bin dir");
    let hello = client
        .hello("token-ipc05", ClientKind::Ui)
        .await
        .expect("hello");
    assert_eq!(hello.daemon_pid, std::process::id());

    let _ = stop_tx.send(true);
}
