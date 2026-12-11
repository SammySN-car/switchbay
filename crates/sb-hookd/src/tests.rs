use std::net::{Ipv4Addr, SocketAddr};
use std::time::{Duration, Instant};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::oneshot;

use super::{HookEvent, HookListener, MAX_BODY, PERMISSION_HOLD, is_local_peer};

async fn post(listener: &HookListener, route: &str, headers: &str, body: &[u8]) -> (u16, String) {
    let addr = listener.addr();
    let mut stream = TcpStream::connect(addr)
        .await
        .expect("connect to the hook listener");
    let prefix = listener.endpoint();
    let (_, base) = prefix
        .split_once(&addr.to_string())
        .expect("endpoint contains its bind address");
    let path = if route.starts_with("/v1/") {
        route.to_owned()
    } else {
        format!("{base}{route}")
    };
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: {addr}\r\n\
         Content-Type: application/json\r\nConnection: close\r\n\
         Content-Length: {}\r\n{headers}\r\n",
        body.len()
    );
    http_exchange(&mut stream, &request, body).await
}

async fn http_exchange(stream: &mut TcpStream, request: &str, body: &[u8]) -> (u16, String) {
    stream
        .write_all(request.as_bytes())
        .await
        .expect("write HTTP request");
    let _ = stream.write_all(body).await;
    let mut response = String::new();
    stream
        .read_to_string(&mut response)
        .await
        .expect("read HTTP reply");
    let (head, body) = response
        .split_once("\r\n\r\n")
        .expect("split HTTP headers and body");
    let status = head
        .split_whitespace()
        .nth(1)
        .expect("HTTP response status")
        .parse()
        .expect("numeric HTTP status");
    (status, body.to_owned())
}

#[tokio::test]
async fn request_requires_post_exact_host_and_json() {
    let listener = HookListener::bind("claude", None, |_| None).expect("bind Claude listener");
    let addr = listener.addr();
    let path = listener
        .endpoint()
        .split_once("/v1/")
        .expect("endpoint nonce path")
        .1;
    for (method, host, media_type, expected) in [
        ("OPTIONS", addr.to_string(), "application/json", 405),
        (
            "POST",
            format!("localhost:{}", addr.port()),
            "application/json",
            403,
        ),
        ("POST", addr.to_string(), "text/plain", 415),
    ] {
        let mut stream = TcpStream::connect(addr)
            .await
            .expect("connect to the hook listener");
        let request = format!(
            "{method} /v1/{path}/claude/statusline HTTP/1.1\r\nHost: {host}\r\n\
             Content-Type: {media_type}\r\nConnection: close\r\nContent-Length: 2\r\n\r\n"
        );
        assert_eq!(
            http_exchange(&mut stream, &request, b"{}").await.0,
            expected
        );
    }
}

#[tokio::test]
async fn security_rejections_and_run_binding() {
    let listener = HookListener::bind("gemini", None, |_| None).expect("bind Gemini listener");
    let start = "/gemini/SessionStart";
    let stop = "/gemini/AfterAgent";
    let good = br#"{"session_id":"our-run"}"#;
    assert_eq!(
        post(
            &listener,
            "/v1/AAAAAAAAAAAAAAAAAAAAAA/gemini/SessionStart",
            "",
            good
        )
        .await,
        (404, String::new())
    );
    assert_eq!(
        post(
            &listener,
            start,
            "Origin: https://example.invalid\r\n",
            good
        )
        .await
        .0,
        403
    );
    assert_eq!(post(&listener, start, "", b"{").await.0, 400);
    assert_eq!(
        post(&listener, start, "", &vec![b' '; MAX_BODY + 1])
            .await
            .0,
        413
    );
    assert_eq!(post(&listener, "/gemini/Unknown", "", good).await.0, 404);
    assert_eq!(post(&listener, "/agy/title", "", good).await.0, 404);
    assert_eq!(post(&listener, start, "", good).await.0, 200);
    assert_eq!(
        post(&listener, stop, "", br#"{"session_id":"other-run"}"#)
            .await
            .0,
        403
    );
    assert_eq!(post(&listener, stop, "", b"{}").await.0, 403);
    assert_eq!(post(&listener, stop, "", good).await.0, 200);
}

#[tokio::test]
async fn title_route_dispatches_and_listener_closes_on_drop() {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<HookEvent>();
    let listener = HookListener::bind("agy", None, move |event| {
        tx.send(event).expect("send validated title");
        None
    })
    .expect("bind agy listener");
    let addr = listener.addr();
    assert_eq!(addr.ip(), Ipv4Addr::LOCALHOST);
    assert!(is_local_peer(addr));
    assert!(!is_local_peer(SocketAddr::from(([192, 0, 2, 1], 1234))));
    assert!(!is_local_peer(SocketAddr::from(([0, 0, 0, 0], 1234))));
    assert_eq!(
        post(&listener, "/agy/title", "", br#"{"agent_state":"idle"}"#)
            .await
            .0,
        200
    );
    assert_eq!(rx.recv().await.expect("receive title event").name, "title");
    let listener_task = listener.task.abort_handle();
    drop(listener);
    tokio::time::timeout(Duration::from_secs(2), async {
        while !listener_task.is_finished() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("listener task shuts down");
    assert!(
        tokio::time::timeout(Duration::from_secs(5), TcpStream::connect(addr))
            .await
            .expect("closed port refuses the connection")
            .is_err()
    );
}

#[tokio::test]
async fn permission_releases_with_empty_response_at_hold_limit() {
    let (pending_tx, mut pending_rx) = tokio::sync::mpsc::unbounded_channel();
    let listener = HookListener::bind("claude", Some("our-run".into()), move |event| {
        assert_eq!(event.name, "PermissionRequest");
        let (tx, rx) = oneshot::channel();
        pending_tx.send(tx).expect("send permission responder");
        Some(rx)
    })
    .expect("bind held-response listener");
    let request = async {
        let started = Instant::now();
        let response = post(
            &listener,
            "/claude/PermissionRequest",
            "",
            br#"{"session_id":"our-run"}"#,
        )
        .await;
        (response, started.elapsed())
    };
    let check = async {
        let sender = pending_rx
            .recv()
            .await
            .expect("receive permission responder");
        tokio::time::sleep(PERMISSION_HOLD + Duration::from_millis(100)).await;
        assert!(sender.is_closed());
    };
    let ((reply, elapsed), ()) =
        tokio::time::timeout(PERMISSION_HOLD + Duration::from_secs(3), async {
            tokio::join!(request, check)
        })
        .await
        .expect("hold ends within the deadline");
    assert_eq!(reply, (200, String::new()));
    assert!(elapsed >= Duration::from_secs(20));
}
