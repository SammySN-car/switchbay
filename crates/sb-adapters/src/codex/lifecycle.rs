//! Secondary app-server handshake, thread subscription and status mapping (05 §3.5).

use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::time::Duration;

use sb_protocol::{ErrorKind, NeedsYouKind, Source, StateName};
use sb_state::ClaimInput;
use serde_json::{Value, json};

use super::{
    app_server,
    ws::{Client, Request},
};

pub const RETRY_INTERVAL: Duration = Duration::from_millis(100);
pub const START_TIMEOUT: Duration = Duration::from_secs(15);
pub const RECONNECT_INTERVAL: Duration = Duration::from_secs(2);
pub const RECONNECT_TIMEOUT: Duration = Duration::from_secs(30);

pub struct Event {
    pub thread: String,
    pub cwd: Option<String>,
    pub claim: Option<ClaimInput>,
    pub active: bool,
    pub turn: Option<String>,
    pub last_message: Option<String>,
}

#[derive(Default)]
pub struct Threads {
    active: HashMap<String, (bool, Option<String>)>,
    messages: HashMap<String, String>,
}

impl Threads {
    #[must_use]
    pub fn active(&self) -> Option<(&str, Option<&str>)> {
        self.active
            .iter()
            .find(|(_, (active, _))| *active)
            .map(|(thread, (_, turn))| (thread.as_str(), turn.as_deref()))
    }

    pub fn event(&mut self, v: &Value) -> Option<Event> {
        let method = v["method"].as_str()?;
        let p = &v["params"];
        if method == "thread/started" {
            return self.status(
                p["thread"]["id"].as_str()?,
                &p["thread"]["status"],
                p["thread"]["cwd"].as_str(),
            );
        }
        let thread = p["threadId"].as_str()?;
        match method {
            "thread/status/changed" => self.status(thread, &p["status"], None),
            "turn/started" => {
                let turn = p["turn"]["id"].as_str().map(str::to_owned);
                self.messages.remove(thread);
                let event = self.active.entry(thread.into()).or_default();
                event.0 = true;
                event.1.clone_from(&turn);
                Some(Event {
                    thread: thread.into(),
                    cwd: None,
                    active: true,
                    turn,
                    last_message: None,
                    claim: Some(claim(StateName::Working, None, None)),
                })
            }
            "turn/completed" => {
                self.active.insert(thread.into(), (false, None));
                Some(Event {
                    thread: thread.into(),
                    cwd: None,
                    active: false,
                    turn: None,
                    last_message: self.messages.remove(thread),
                    claim: Some(claim(StateName::Done, None, None)),
                })
            }
            "item/completed"
                if p["item"]["type"] == "agentMessage" && self.active.contains_key(thread) =>
            {
                self.messages
                    .insert(thread.into(), p["item"]["text"].as_str()?.to_owned());
                None
            }
            _ => None,
        }
    }

    pub fn status(&mut self, thread: &str, status: &Value, cwd: Option<&str>) -> Option<Event> {
        if !crate::claude::is_session_id(thread) {
            return None;
        }
        let entry = self.active.entry(thread.into()).or_default();
        let previous = entry.0;
        entry.0 = status["type"] == "active";
        if !entry.0 {
            entry.1 = None;
        }
        let flags = status["activeFlags"].as_array();
        let has = |name| {
            flags.is_some_and(|flags| flags.iter().any(|entry| entry.as_str() == Some(name)))
        };
        let state = match status["type"].as_str() {
            Some("active") if has("waitingOnApproval") => Some(claim(
                StateName::NeedsYou,
                Some(NeedsYouKind::Permission),
                None,
            )),
            Some("active") if has("waitingOnUserInput") => Some(claim(
                StateName::NeedsYou,
                Some(NeedsYouKind::Question),
                None,
            )),
            Some("active") => Some(claim(StateName::Working, None, None)),
            Some("idle") if previous => Some(claim(StateName::Done, None, None)),
            Some("idle") => Some(claim(StateName::Idle, None, None)),
            Some("systemError") => Some(claim(StateName::Error, None, Some(ErrorKind::Api))),
            _ => None,
        };
        Some(Event {
            last_message: None,
            thread: thread.into(),
            cwd: cwd.map(str::to_owned),
            claim: state,
            active: entry.0,
            turn: entry.1.clone(),
        })
    }
}

fn claim(
    state: StateName,
    attention: Option<NeedsYouKind>,
    error: Option<ErrorKind>,
) -> ClaimInput {
    ClaimInput {
        source: Source::AppServer,
        state,
        needs_you_kind: attention,
        error_kind: error,
        detail: None,
        lock: None,
        exit_code: None,
    }
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum AttachError {
    #[error("Codex app-server transport closed")]
    Transport,
    #[error("Codex app-server reported a different OS or account directory")]
    Identity,
}

/// Sends initialize, checking Windows and the profile directory before subscribing.
///
/// # Errors
/// Returns an identity error when the server does not match the selected profile.
pub async fn handshake(client: &mut Client, home: &Path, version: &str) -> Result<(), AttachError> {
    let id = client
        .request(Request::Initialize, app_server::initialize(version))
        .await
        .map_err(|_| AttachError::Transport)?;
    let reply = read_reply(client, id, |_| {})
        .await
        .map_err(|_| AttachError::Transport)?;
    if !app_server::validate_initialize(&reply, home) {
        return Err(AttachError::Identity);
    }
    client
        .initialized()
        .await
        .map_err(|_| AttachError::Transport)
}

/// Reads the paginated loaded-list without consuming unrelated notifications.
///
/// # Errors
/// Returns an error on connection loss or an invalid cursor sequence.
pub async fn loaded(
    client: &mut Client,
    mut on_event: impl FnMut(&Value),
) -> io::Result<Vec<String>> {
    let mut threads = Vec::new();
    let mut cursor = None;
    for _ in 0..32 {
        let params = cursor
            .as_ref()
            .map_or_else(|| json!({}), |cursor| json!({"cursor":cursor}));
        let id = client.request(Request::LoadedList, params).await?;
        let reply = read_reply(client, id, &mut on_event).await?;
        let data = reply["data"]
            .as_array()
            .ok_or_else(|| io::Error::other("missing loaded list"))?;
        threads.extend(
            data.iter()
                .filter_map(Value::as_str)
                .filter(|id| crate::claude::is_session_id(id))
                .map(str::to_owned),
        );
        let Some(next) = reply["nextCursor"].as_str() else {
            threads.sort_unstable();
            threads.dedup();
            return Ok(threads);
        };
        if cursor.as_deref() == Some(next) {
            break;
        }
        cursor = Some(next.to_owned());
    }
    Err(io::Error::other("invalid Codex loaded-list cursor"))
}

/// Rejoins an existing thread without fetching its turns or replaying user input.
///
/// # Errors
/// Returns an error if both subscription attempts fail.
pub async fn subscribe(
    client: &mut Client,
    thread: &str,
    mut on_event: impl FnMut(&Value),
) -> io::Result<Value> {
    for attempt in 0..2 {
        let id = client
            .request(
                Request::Resume,
                json!({"threadId":thread,"excludeTurns":true}),
            )
            .await?;
        if let Ok(Ok(result)) = tokio::time::timeout(
            Duration::from_secs(3),
            read_reply(client, id, &mut on_event),
        )
        .await
        {
            return Ok(result);
        }
        if attempt == 0 {
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }
    Err(io::Error::other("Codex thread subscription failed"))
}

async fn read_reply(
    client: &mut Client,
    id: u64,
    mut event: impl FnMut(&Value),
) -> io::Result<Value> {
    loop {
        let v = client.receive().await?;
        if v["id"].as_u64() == Some(id) && v.get("method").is_none() {
            return v
                .get("result")
                .cloned()
                .ok_or_else(|| io::Error::other("Codex rejected request"));
        }
        event(&v);
    }
}
