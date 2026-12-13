use serde_json::{Value, json};
use std::io::Write;
use std::process::{Child, Command, Stdio};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message;

fn temp_dir(prefix: &str) -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix(prefix)
        .tempdir()
        .expect("create temp dir")
}

#[test]
fn parses_and_executes_yaml_and_json_scripts_with_http_statusline_and_agy_title() {
    let yaml = r#"
steps:
  - print: "starting turn"
  - osc7501:
      state: working
      app: claude
  - osc9: "Approval requested: run cargo test"
  - bell
  - sleep: 5
  - exit: 0
"#;
    let parsed_yaml = sb_testkit::script::parse_script_str(yaml).expect("parse yaml script");
    assert_eq!(parsed_yaml.steps.len(), 6);

    let json = r#"{
  "steps": [
    { "type": "print", "text": "hello json" },
    { "type": "osc0", "title": "◇  Ready (repo)" },
    { "type": "bell" }
  ]
}"#;
    let parsed_json = sb_testkit::script::parse_script_str(json).expect("parse json script");
    assert_eq!(parsed_json.steps.len(), 3);

    let mut out = Vec::new();
    let mut input = std::io::Cursor::new(Vec::<u8>::new());
    let ctx = sb_testkit::script::ScriptContext::default();
    let exit_code =
        sb_testkit::script::execute_script_with_io(&parsed_yaml, &ctx, &mut input, &mut out)
            .expect("execute script");
    assert_eq!(exit_code, 0);

    let rendered = String::from_utf8(out).expect("utf8 output");
    assert!(rendered.contains("starting turn"));
    assert!(rendered.contains("\x1b]7501;"));
    assert!(rendered.contains("state=working"));
    assert!(rendered.contains("\x1b]9;Approval requested: run cargo test\x07"));
    assert!(rendered.contains('\x07'));
}

#[test]
fn http_hook_and_expect_input_work_against_local_plugin_and_listener() {
    let dir = temp_dir("sb-testkit-http-hook-");
    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");

    let (received_tx, received_rx) = std::sync::mpsc::channel::<(String, String)>();
    let addr = rt.block_on(async move {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind hook listener");
        let addr = listener.local_addr().expect("local addr");
        tokio::spawn(async move {
            if let Ok((mut stream, _)) = listener.accept().await {
                let mut acc = Vec::new();
                let mut buf = [0_u8; 4096];
                loop {
                    let n = stream.read(&mut buf).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    acc.extend_from_slice(&buf[..n]);
                    if let Some(pos) = acc.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&acc[..pos]).to_string();
                        let cl: usize = head
                            .lines()
                            .find_map(|l| {
                                let (k, v) = l.split_once(':')?;
                                if k.eq_ignore_ascii_case("content-length") {
                                    v.trim().parse().ok()
                                } else {
                                    None
                                }
                            })
                            .unwrap_or(0);
                        let body_start = pos + 4;
                        if acc.len() >= body_start + cl {
                            let body = String::from_utf8_lossy(&acc[body_start..body_start + cl])
                                .to_string();
                            let _ = received_tx.send((head, body));
                            break;
                        }
                    }
                }
                let _ = stream
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}")
                    .await;
            }
        });
        addr
    });

    let plugin_dir = dir.path().join("claude-plugin");
    std::fs::create_dir_all(plugin_dir.join("hooks")).expect("create hooks dir");
    let hook_url = format!("http://{addr}/v1/nonce123/claude/PreToolUse");
    let hooks_json = json!({
        "hooks": {
            "PreToolUse": [
                { "matcher": "*", "hooks": [ { "type": "http", "url": hook_url, "timeout": 5 } ] }
            ]
        }
    });
    std::fs::write(
        plugin_dir.join("hooks/hooks.json"),
        serde_json::to_string_pretty(&hooks_json).expect("serialize hooks"),
    )
    .expect("write hooks.json");

    let payload_path = dir.path().join("pre_tool_use.json");
    let payload = sb_testkit::relay::claude_hook_payload("PreToolUse", "ses-123");
    std::fs::write(
        &payload_path,
        serde_json::to_string(&payload).expect("json"),
    )
    .expect("write payload");

    let script = sb_testkit::script::Script {
        steps: vec![
            sb_testkit::script::ScriptStep::HttpHook {
                event: "PreToolUse".to_string(),
                json_file: payload_path.clone(),
            },
            sb_testkit::script::ScriptStep::ExpectInput {
                regex: "^allow:yes".to_string(),
                timeout_ms: Some(1000),
            },
            sb_testkit::script::ScriptStep::Exit { code: 7 },
        ],
    };

    let ctx = sb_testkit::script::ScriptContext {
        plugin_dir: Some(plugin_dir),
        settings_path: None,
        base_dir: Some(dir.path().to_path_buf()),
    };
    let mut input = std::io::Cursor::new(b"allow:yes\n".to_vec());
    let mut out = Vec::new();
    let code = sb_testkit::script::execute_script_with_io(&script, &ctx, &mut input, &mut out)
        .expect("run script");
    assert_eq!(code, 7);

    let (head, body) = received_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("hook request received");
    assert!(head.starts_with("POST /v1/nonce123/claude/PreToolUse HTTP/1.1"));
    let parsed_body: Value = serde_json::from_str(&body).expect("json body");
    assert_eq!(parsed_body["hook_event_name"], "PreToolUse");
    assert_eq!(parsed_body["session_id"], "ses-123");
}

fn run_fake_cli_record(
    bin: &str,
    args: &[&str],
    record_path: &std::path::Path,
) -> sb_testkit::record::InvocationRecord {
    let out = Command::new(bin)
        .args(args)
        .env("SWITCHBAY_RECORD_FILE", record_path)
        .env("SWITCHBAY_SESSION_ID", "ses_01TEST")
        .output()
        .expect("run fake cli");
    assert!(out.status.success());
    serde_json::from_slice(&std::fs::read(record_path).expect("read record")).expect("parse record")
}

#[test]
fn fake_persona_binaries_accept_adapter_flags_and_record_argv_env() {
    let dir = temp_dir("sb-testkit-personas-");

    let fake_claude = env!("CARGO_BIN_EXE_fake-claude");
    let claude_ver = Command::new(fake_claude)
        .arg("--version")
        .output()
        .expect("run fake-claude --version");
    assert!(claude_ver.status.success());
    assert!(String::from_utf8_lossy(&claude_ver.stdout).contains("2.1.340"));
    let rec = run_fake_cli_record(
        fake_claude,
        &[
            "--session-id",
            "11111111-1111-4111-8111-111111111111",
            "--worktree",
            "wt-alpha",
            "--plugin-dir",
            dir.path().join("plugin").to_str().expect("utf8"),
            "--settings",
            dir.path().join("settings.json").to_str().expect("utf8"),
            "hello world",
        ],
        &dir.path().join("claude-record.json"),
    );
    assert_eq!(rec.binary, "fake-claude");
    assert!(rec.argv.contains(&"--session-id".to_string()));
    assert_eq!(
        rec.env.get("SWITCHBAY_SESSION_ID").map(String::as_str),
        Some("ses_01TEST")
    );

    let fake_codex = env!("CARGO_BIN_EXE_fake-codex");
    let codex_ver = Command::new(fake_codex)
        .arg("--version")
        .output()
        .expect("run fake-codex --version");
    assert!(String::from_utf8_lossy(&codex_ver.stdout).contains("0.177.1"));
    let codex_rec = run_fake_cli_record(
        fake_codex,
        &[
            "--remote",
            "unix://C:\\temp\\s.sock",
            "-C",
            dir.path().to_str().expect("utf8"),
            "-c",
            "tui.notification_method=osc9",
            "resume",
            "thr_abc",
        ],
        &dir.path().join("codex-record.json"),
    );
    assert_eq!(codex_rec.binary, "fake-codex");
    assert!(codex_rec.argv.contains(&"--remote".to_string()));

    let fake_gemini = env!("CARGO_BIN_EXE_fake-gemini");
    let gemini_ver = Command::new(fake_gemini)
        .arg("--version")
        .output()
        .expect("run fake-gemini --version");
    assert!(String::from_utf8_lossy(&gemini_ver.stdout).contains("0.55.1"));
    let gemini_rec = run_fake_cli_record(
        fake_gemini,
        &[
            "--session-id",
            "22222222-2222-4222-8222-222222222222",
            "--worktree",
            "wt-gem",
            "-m",
            "gemini-2.5-pro",
            "-i",
            "hi gemini",
        ],
        &dir.path().join("gemini-record.json"),
    );
    assert_eq!(gemini_rec.binary, "fake-gemini");

    let fake_agy = env!("CARGO_BIN_EXE_fake-agy");
    let agy_ver = Command::new(fake_agy)
        .arg("--version")
        .output()
        .expect("run fake-agy --version");
    assert!(String::from_utf8_lossy(&agy_ver.stdout).contains("1.5.9"));
    let agy_rec = run_fake_cli_record(
        fake_agy,
        &[
            "--settings",
            dir.path().join("agy-settings.json").to_str().expect("utf8"),
            "--conversation",
            "conv_123",
            "-i",
            "hi agy",
        ],
        &dir.path().join("agy-record.json"),
    );
    assert_eq!(agy_rec.binary, "fake-agy");
}

#[test]
fn fake_codex_app_server_ws_replays_approvals_and_first_answer_wins() {
    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    let token = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    let token_sha = sb_ipc::security::sha256_hex(token.as_bytes());

    let (ready_tx, ready_rx) = tokio::sync::oneshot::channel();
    let cfg = sb_testkit::app_server::AppServerConfig {
        transport: sb_testkit::app_server::AppServerTransport::Ws {
            bind_addr: "127.0.0.1:0".parse().expect("socket addr"),
            token_sha256: Some(token_sha),
        },
        threads: vec![sb_testkit::app_server::FakeThread {
            id: "thr_01".to_string(),
            cwd: "C:\\repo".to_string(),
        }],
        emit_approval_on_resume: true,
        emit_rate_limits_on_read: true,
        rollout_after_turn: false,
    };

    rt.spawn(async move {
        let _ = sb_testkit::app_server::serve(cfg, Some(ready_tx)).await;
    });

    let bound_addr = rt
        .block_on(ready_rx)
        .expect("ws server bound")
        .expect("socket addr returned");

    rt.block_on(verify_ws_auth_and_approval_race(bound_addr, token));
}

#[allow(clippy::too_many_lines)]
async fn verify_ws_auth_and_approval_race(bound_addr: std::net::SocketAddr, token: &str) {
    use futures_util::{SinkExt, StreamExt};

    // Wrong token rejected.
    let bad_tcp = tokio::net::TcpStream::connect(bound_addr)
        .await
        .expect("connect");
    let bad_req = tokio_tungstenite::tungstenite::http::Request::builder()
        .uri(format!("ws://{bound_addr}/"))
        .header("Host", bound_addr.to_string())
        .header("Connection", "Upgrade")
        .header("Upgrade", "websocket")
        .header("Sec-WebSocket-Version", "13")
        .header("Sec-WebSocket-Key", "dGhlIHNhbXBsZSBub25jZQ==")
        .header("Authorization", "Bearer wrongtoken")
        .body(())
        .expect("build request");
    assert!(
        tokio_tungstenite::client_async(bad_req, bad_tcp)
            .await
            .is_err()
    );

    let mut c1 = connect_ws_client(bound_addr, token).await;
    let mut c2 = connect_ws_client(bound_addr, token).await;

    let init_msg = json!({
        "id": 1,
        "method": "initialize",
        "params": {
            "clientInfo": { "name": "switchbay", "title": "Switchbay", "version": "0.1.0" },
            "capabilities": { "experimentalApi": false, "requestAttestation": false }
        }
    });
    c1.send(Message::Text(init_msg.to_string().into()))
        .await
        .expect("send init c1");
    let r1 = c1.next().await.expect("init resp").expect("msg");
    let r1_json: Value = serde_json::from_str(r1.to_text().expect("text")).expect("json");
    assert!(r1_json.get("jsonrpc").is_none());
    assert_eq!(r1_json["id"], 1);
    assert_eq!(r1_json["result"]["platformOs"], "windows");

    c2.send(Message::Text(init_msg.to_string().into()))
        .await
        .expect("send init c2");
    let _ = c2.next().await.expect("init resp c2").expect("msg");

    c1.send(Message::Text(
        json!({"method": "initialized"}).to_string().into(),
    ))
    .await
    .expect("initialized");
    c2.send(Message::Text(
        json!({"method": "initialized"}).to_string().into(),
    ))
    .await
    .expect("initialized c2");

    c1.send(Message::Text(
        json!({"id": 2, "method": "thread/loaded/list", "params": {}})
            .to_string()
            .into(),
    ))
    .await
    .expect("loaded list");
    let list_resp: Value = serde_json::from_str(
        c1.next()
            .await
            .expect("list resp")
            .expect("msg")
            .to_text()
            .expect("text"),
    )
    .expect("json");
    assert_eq!(list_resp["result"]["data"], json!(["thr_01"]));

    let resume_msg = json!({"id": 3, "method": "thread/resume", "params": {"threadId": "thr_01", "excludeTurns": true}});
    c2.send(Message::Text(resume_msg.to_string().into()))
        .await
        .expect("c2 resume");
    let _ = c2.next().await.expect("c2 resume resp").expect("msg");

    c1.send(Message::Text(resume_msg.to_string().into()))
        .await
        .expect("c1 resume");
    let mut saw_approval = false;
    for _ in 0..5 {
        let msg = c1.next().await.expect("msg").expect("ws");
        let v: Value = serde_json::from_str(msg.to_text().expect("text")).expect("json");
        if v.get("method").and_then(Value::as_str) == Some("item/commandExecution/requestApproval")
        {
            saw_approval = true;
            let req_id = v["id"].as_i64().expect("integer request id");
            c1.send(Message::Text(
                json!({"id": req_id, "result": {"decision": "accept"}})
                    .to_string()
                    .into(),
            ))
            .await
            .expect("send accept");
            break;
        }
    }
    assert!(saw_approval, "expected commandExecution requestApproval");

    let mut saw_resolved = false;
    for _ in 0..6 {
        let msg = tokio::time::timeout(Duration::from_secs(2), c2.next())
            .await
            .expect("timeout")
            .expect("frame")
            .expect("ws");
        let v: Value = serde_json::from_str(msg.to_text().expect("text")).expect("json");
        if v.get("method").and_then(Value::as_str) == Some("serverRequest/resolved") {
            saw_resolved = true;
            break;
        }
    }
    assert!(saw_resolved, "expected serverRequest/resolved broadcast");
}

async fn connect_ws_client(
    addr: std::net::SocketAddr,
    token: &str,
) -> tokio_tungstenite::WebSocketStream<tokio::net::TcpStream> {
    let tcp = tokio::net::TcpStream::connect(addr).await.expect("connect");
    let req = tokio_tungstenite::tungstenite::http::Request::builder()
        .uri(format!("ws://{addr}/"))
        .header("Host", addr.to_string())
        .header("Connection", "Upgrade")
        .header("Upgrade", "websocket")
        .header("Sec-WebSocket-Version", "13")
        .header("Sec-WebSocket-Key", "dGhlIHNhbXBsZSBub25jZQ==")
        .header("Authorization", format!("Bearer {token}"))
        .body(())
        .expect("build request");
    let (ws, _) = tokio_tungstenite::client_async(req, tcp)
        .await
        .expect("ws handshake");
    ws
}

struct ProxyChild(Child);

impl Drop for ProxyChild {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn fake_codex_app_server_unix_and_proxy_stdio_bridge() {
    let sock_dir = temp_dir("sb-testkit-unix-app-srv-");
    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    let sock_path = sock_dir.path().join("s.sock");
    let (u_ready_tx, u_ready_rx) = tokio::sync::oneshot::channel();
    let sock_path_srv = sock_path.clone();
    rt.spawn(async move {
        let cfg = sb_testkit::app_server::AppServerConfig {
            transport: sb_testkit::app_server::AppServerTransport::Unix(sock_path_srv),
            threads: vec![sb_testkit::app_server::FakeThread {
                id: "thr_unix".to_string(),
                cwd: "C:\\repo".to_string(),
            }],
            emit_approval_on_resume: false,
            emit_rate_limits_on_read: true,
            rollout_after_turn: false,
        };
        let _ = sb_testkit::app_server::serve(cfg, Some(u_ready_tx)).await;
    });
    rt.block_on(u_ready_rx).expect("unix server ready");

    let proxy_bin = env!("CARGO_BIN_EXE_fake-codex-app-server");
    let mut proxy = ProxyChild(
        Command::new(proxy_bin)
            .args(["proxy", "--sock", sock_path.to_str().expect("utf8")])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("spawn proxy"),
    );

    let mut stdin_pipe = proxy.0.stdin.take().expect("stdin");
    let mut stdout_pipe = proxy.0.stdout.take().expect("stdout");

    stdin_pipe
        .write_all(
            b"GET /rpc HTTP/1.1\r\nHost: localhost\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n",
        )
        .expect("write upgrade");
    stdin_pipe.flush().expect("flush");

    let mut resp_buf = [0_u8; 512];
    let n = std::io::Read::read(&mut stdout_pipe, &mut resp_buf).expect("read proxy upgrade");
    let resp_str = String::from_utf8_lossy(&resp_buf[..n]);
    assert!(
        resp_str.contains("101 Switching Protocols"),
        "unexpected proxy response: {resp_str}"
    );
}

#[test]
fn json_script_accepts_spawn_children() {
    use sb_testkit::script::{ScriptStep, parse_script_str};
    let parsed = parse_script_str(
        r#"{"steps":[{"spawn_children":3},{"spawn_children":{"count":"2","hold_ms":500}}]}"#,
    )
    .expect("parse spawn_children");
    assert_eq!(
        parsed.steps,
        vec![
            ScriptStep::SpawnChildren {
                count: 3,
                hold_ms: None
            },
            ScriptStep::SpawnChildren {
                count: 2,
                hold_ms: Some(500)
            },
        ]
    );
    assert!(parse_script_str(r#"{"steps":[{"spawn_children":"x"}]}"#).is_err());
}
