#![forbid(unsafe_code)]

//! Per-run loopback HTTP hook receiver.

use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{DefaultBodyLimit, FromRequest, Path, Request, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use base64::Engine as _;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::{TokioIo, TokioTimer};
use serde_json::Value;
use subtle::ConstantTimeEq;
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio::task::{JoinHandle, JoinSet};
use tower::ServiceExt as _;

const MAX_BODY: usize = 1024 * 1024;
const MAX_CONNECTIONS: usize = 64;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
const PERMISSION_HOLD: Duration = Duration::from_secs(20);

/// A validated agent hook. Payloads are intentionally excluded from logging.
pub struct HookEvent {
    pub name: String,
    pub payload: Value,
}

type Handler = dyn Fn(HookEvent, Option<tokio::time::Instant>) -> Option<oneshot::Receiver<Vec<u8>>>
    + Send
    + Sync;

struct Run {
    nonce: String,
    host: String,
    agent: &'static str,
    agent_session: Mutex<Option<String>>,
    on_event: Box<Handler>,
    permission_hold: Duration,
}

/// Owns the socket and in-flight requests for one run.
pub struct HookListener {
    addr: SocketAddr,
    endpoint: String,
    task: JoinHandle<()>,
}

impl HookListener {
    /// Binds an IPv4 loopback port and starts accepting hooks on the current Tokio runtime.
    ///
    /// The callback can supply a held response for a Claude permission request. An absent
    /// responder, cancelled response, or expired hold returns an empty HTTP 200.
    ///
    /// # Errors
    ///
    /// Returns an error if nonce generation or opening the listener fails.
    pub fn bind(
        agent: &'static str,
        agent_session: Option<String>,
        on_event: impl Fn(HookEvent) -> Option<oneshot::Receiver<Vec<u8>>> + Send + Sync + 'static,
    ) -> io::Result<Self> {
        Self::bind_with_hold(agent, agent_session, PERMISSION_HOLD, move |event, _| {
            on_event(event)
        })
    }

    /// Binds a listener with the run's approval hold policy and shares its absolute deadline
    /// with the response owner.
    ///
    /// # Errors
    /// Returns an error if nonce generation or opening the listener fails.
    pub fn bind_with_hold(
        agent: &'static str,
        agent_session: Option<String>,
        permission_hold: Duration,
        on_event: impl Fn(HookEvent, Option<tokio::time::Instant>) -> Option<oneshot::Receiver<Vec<u8>>>
        + Send
        + Sync
        + 'static,
    ) -> io::Result<Self> {
        let mut nonce = [0u8; 16];
        getrandom::fill(&mut nonce).map_err(|e| io::Error::other(e.to_string()))?;
        let nonce = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(nonce);
        let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let addr = listener.local_addr()?;
        let listener = TcpListener::from_std(listener)?;
        let endpoint = format!("http://{addr}/v1/{nonce}");
        let run = Arc::new(Run {
            nonce,
            host: addr.to_string(),
            agent,
            agent_session: Mutex::new(agent_session),
            on_event: Box::new(on_event),
            permission_hold,
        });
        let app = Router::new()
            .route("/v1/{nonce}/{agent}/{event}", post(receive))
            .layer(DefaultBodyLimit::max(MAX_BODY))
            .with_state(run);
        let task = tokio::spawn(serve(listener, app));
        Ok(Self {
            addr,
            endpoint,
            task,
        })
    }

    /// Returns the local bind address.
    #[must_use]
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Returns the base URL including the run nonce. Do not log it.
    #[must_use]
    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }
}

impl Drop for HookListener {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn is_local_peer(addr: SocketAddr) -> bool {
    addr.is_ipv4() && addr.ip().is_loopback()
}

async fn serve(listener: TcpListener, app: Router) {
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            _ = connections.join_next(), if !connections.is_empty() => {}
            peer = listener.accept(), if connections.len() < MAX_CONNECTIONS => {
                let Ok((stream, addr)) = peer else {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    continue;
                };
                if !is_local_peer(addr) {
                    continue;
                }
                let app = app.clone();
                connections.spawn(async move {
                    let service = service_fn(move |request: hyper::Request<hyper::body::Incoming>| {
                        app.clone().oneshot(request.map(Body::new))
                    });
                    let _ = http1::Builder::new()
                        .timer(TokioTimer::new())
                        .header_read_timeout(REQUEST_TIMEOUT)
                        .keep_alive(false)
                        .serve_connection(TokioIo::new(stream), service)
                        .await;
                });
            }
        }
    }
}

async fn receive(
    State(run): State<Arc<Run>>,
    Path((nonce, agent, event)): Path<(String, String, String)>,
    request: Request,
) -> Response {
    if !bool::from(nonce.as_bytes().ct_eq(run.nonce.as_bytes()))
        || agent != run.agent
        || !known_event(&agent, &event)
    {
        return StatusCode::NOT_FOUND.into_response();
    }

    let headers = request.headers();
    let mut hosts = headers.get_all(header::HOST).iter();
    if hosts
        .next()
        .is_none_or(|host| host.as_bytes() != run.host.as_bytes())
        || hosts.next().is_some()
        || headers.contains_key(header::ORIGIN)
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    if !headers.get(header::CONTENT_TYPE).is_some_and(|value| {
        value.to_str().is_ok_and(|typ| {
            typ.split(';')
                .next()
                .is_some_and(|mime| mime.trim().eq_ignore_ascii_case("application/json"))
        })
    }) {
        return StatusCode::UNSUPPORTED_MEDIA_TYPE.into_response();
    }

    let body = match tokio::time::timeout(REQUEST_TIMEOUT, Bytes::from_request(request, &())).await
    {
        Ok(Ok(bytes)) => bytes,
        Ok(Err(error)) => return error.status().into_response(),
        Err(_) => return StatusCode::REQUEST_TIMEOUT.into_response(),
    };
    let Ok(payload) = serde_json::from_slice::<Value>(&body) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    if !payload.is_object() {
        return StatusCode::BAD_REQUEST.into_response();
    }
    if !matches_run(&run, &event, &payload) {
        return StatusCode::FORBIDDEN.into_response();
    }

    let deadline = (agent == "claude" && event == "PermissionRequest")
        .then(|| tokio::time::Instant::now() + run.permission_hold);
    let reply = (run.on_event)(
        HookEvent {
            name: event,
            payload,
        },
        deadline,
    );
    if let (Some(deadline), Some(reply)) = (deadline, reply) {
        tokio::select! {
            biased;
            () = tokio::time::sleep_until(deadline) => {}
            result = reply => {
                if let Ok(body) = result && tokio::time::Instant::now() < deadline {
                    return ([(header::CONTENT_TYPE, "application/json")], body).into_response();
                }
            }
        }
    }
    StatusCode::OK.into_response()
}

fn matches_run(run: &Run, event: &str, payload: &Value) -> bool {
    // The agy title command reports the latest conversation, including after /resume or /fork.
    if run.agent == "agy" && event == "title" {
        return true;
    }
    let key = if run.agent == "agy" {
        "conversationId"
    } else {
        "session_id"
    };
    let provided = payload
        .get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty());
    let mut bound = run
        .agent_session
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if event == "SessionStart" {
        let Some(id) = provided else { return false };
        let claude_clear =
            run.agent == "claude" && payload.get("source").and_then(Value::as_str) == Some("clear");
        if bound.is_none() || claude_clear {
            *bound = Some(id.to_owned());
        }
    }
    bound
        .as_deref()
        .is_none_or(|expected| provided == Some(expected))
}

fn known_event(agent: &str, event: &str) -> bool {
    match agent {
        "claude" => matches!(
            event,
            "SessionStart"
                | "SessionEnd"
                | "CwdChanged"
                | "UserPromptSubmit"
                | "PreToolUse"
                | "PostToolUse"
                | "PostToolUseFailure"
                | "PermissionRequest"
                | "PermissionDenied"
                | "Notification"
                | "Stop"
                | "StopFailure"
                | "statusline"
        ),
        "gemini" => matches!(
            event,
            "SessionStart"
                | "SessionEnd"
                | "BeforeAgent"
                | "AfterAgent"
                | "Notification"
                | "PreCompress"
                | "BeforeTool"
                | "AfterTool"
        ),
        "agy" => matches!(
            event,
            "title" | "SessionStart" | "PreInvocation" | "PostToolUse" | "Stop"
        ),
        _ => false,
    }
}

#[cfg(test)]
mod tests;
