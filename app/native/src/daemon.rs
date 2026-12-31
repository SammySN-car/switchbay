//! The window's line to the daemon. Handlers send an [`Ask`]; what comes back is applied to the
//! [`App`] on the window's own thread.

use rune::Tx;
use serde_json::Value;

use crate::app::App;

/// A refused or failed call, in the daemon's own words.
#[derive(Clone, Debug)]
pub struct Failure {
    /// The JSON-RPC error code, or `None` when the call never got an answer.
    pub code: Option<i32>,
    pub message: String,
}

pub type Answer = Result<Value, Failure>;
pub type Reply = Box<dyn FnOnce(&mut App, Answer, &mut Tx) + Send>;

/// One terminal stream. It ends with the connection it was opened on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Stream {
    pub id: u32,
    pub generation: u64,
}

// Only Windows has a daemon to read these. Elsewhere the window draws samples and runs tests.
#[cfg_attr(not(windows), allow(dead_code))]
pub enum Ask {
    Call {
        method: &'static str,
        params: Value,
        reply: Reply,
    },
    /// Opens a stream. Its frames reach the pane that still holds `token`.
    Attach {
        session: String,
        token: u64,
        params: Value,
    },
    Detach(Stream),
    Input(Stream, Vec<u8>),
    Ack(Stream, u64),
    /// Applied once the window stops changing size.
    Resize {
        stream: Stream,
        session: String,
        cols: u16,
        rows: u16,
    },
}

/// Where asks go. The default goes nowhere, like a window with no daemon.
#[derive(Default)]
pub struct Link(Option<Box<dyn Fn(Ask)>>);

impl Link {
    pub fn new(send: impl Fn(Ask) + 'static) -> Link {
        Link(Some(Box::new(send)))
    }

    pub fn send(&self, ask: Ask) {
        if let Some(send) = &self.0 {
            send(ask);
        }
    }
}

#[cfg(windows)]
pub use live::connect;

#[cfg(windows)]
mod live {
    use std::collections::HashMap;
    use std::sync::Arc;
    use std::time::Duration;

    use rune::AppHandle;
    use sb_ipc::client::{DaemonBridge, DaemonUiConfig, UiClientError, resolve_default_data_dir};
    use sb_ipc::payload::{PayloadManifest, ensure_versioned_payload};
    use sb_protocol::{TermAttachResult, TermSize};
    use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
    use tokio::time::{Instant, MissedTickBehavior, interval, sleep, sleep_until};

    use super::{Ask, Failure, Link, Stream};
    use crate::app::App;

    const ACK_EVERY: Duration = Duration::from_millis(50);
    const RESIZE_AFTER: Duration = Duration::from_millis(100);
    const CHECK_EVERY: Duration = Duration::from_secs(1);
    const RETRY_AFTER: Duration = Duration::from_secs(5);
    /// The largest `TERM_INPUT` frame the daemon takes (docs/03 §2).
    const INPUT_CHUNK: usize = 64 * 1024;

    impl From<UiClientError> for Failure {
        fn from(error: UiClientError) -> Failure {
            match error {
                UiClientError::Rpc(error) => Failure {
                    code: Some(error.code),
                    message: error.message,
                },
                other => Failure {
                    code: None,
                    message: other.to_string(),
                },
            }
        }
    }

    /// The daemon's files as this build shipped them, or nothing in a developer's own build.
    const PAYLOAD: &str = include_str!(concat!(env!("OUT_DIR"), "/switchbay-payload.json"));

    /// Puts the daemon that came with this window where it runs from (SC-H08).
    fn install_daemon() -> Result<(), String> {
        if PAYLOAD.is_empty() {
            return Ok(());
        }
        let shipped = std::env::current_exe().map_err(|error| error.to_string())?;
        let shipped = shipped.with_file_name("payload");
        let installed = resolve_default_data_dir().join("bin");
        PayloadManifest::from_json_str(PAYLOAD)
            .and_then(|manifest| ensure_versioned_payload(&shipped, &installed, &manifest))
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    /// Starts the daemon if needed, keeps the connection up, and answers the window's asks.
    pub fn connect(window: AppHandle<App>) -> Link {
        let (asks, inbox) = unbounded_channel();
        std::thread::spawn(move || {
            if let Err(why) = install_daemon() {
                window.update(move |app, _| app.disconnected(why));
                return;
            }
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build();
            match runtime {
                Ok(runtime) => runtime.block_on(serve(window, inbox)),
                Err(error) => {
                    window.update(move |app, _| app.disconnected(error.to_string()));
                }
            }
        });
        Link::new(move |ask| {
            // The receiver only goes away with the process.
            let _ = asks.send(ask);
        })
    }

    async fn serve(window: AppHandle<App>, mut inbox: UnboundedReceiver<Ask>) {
        let mut config = DaemonUiConfig::default();
        config.subscribe_topics.push("agents".into());
        config.subscribe_topics.push("timeline:*".into());
        let bridge = Arc::new(DaemonBridge::new(config));
        let notified = window.clone();
        bridge
            .set_notification_callback(Arc::new(move |method, params| {
                let method = method.to_owned();
                notified.update(move |app, tx| app.notified(&method, params, tx));
            }))
            .await;
        tokio::spawn(keep_connected(bridge.clone(), window.clone()));

        let mut acks: HashMap<Stream, u64> = HashMap::new();
        let mut sizes: HashMap<Stream, (String, TermSize)> = HashMap::new();
        let mut settled = Instant::now();
        let mut flush = interval(ACK_EVERY);
        flush.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                ask = inbox.recv() => match ask {
                    None => return,
                    Some(Ask::Call { method, params, reply }) => {
                        let (bridge, window) = (bridge.clone(), window.clone());
                        tokio::spawn(async move {
                            let answer = bridge.rpc(method, params).await.map_err(Failure::from);
                            window.update(move |app, tx| reply(app, answer, tx));
                        });
                    }
                    Some(Ask::Attach { session, token, params }) => {
                        tokio::spawn(attach(bridge.clone(), window.clone(), session, token, params));
                    }
                    Some(Ask::Detach(stream)) => {
                        acks.remove(&stream);
                        sizes.remove(&stream);
                        let bridge = bridge.clone();
                        // A stream that is already gone needs no detaching.
                        tokio::spawn(async move {
                            let _ = bridge.terminal_control(stream.id, stream.generation, None).await;
                        });
                    }
                    Some(Ask::Input(stream, bytes)) => {
                        // Typing into a stream that just closed is lost with it. The pane says so.
                        for chunk in bytes.chunks(INPUT_CHUNK) {
                            let _ = bridge
                                .send_term_input(stream.id, chunk.to_vec(), stream.generation)
                                .await;
                        }
                    }
                    Some(Ask::Ack(stream, seq)) => {
                        acks.insert(stream, seq);
                    }
                    Some(Ask::Resize { stream, session, cols, rows }) => {
                        sizes.insert(stream, (session, TermSize { cols, rows }));
                        settled = Instant::now() + RESIZE_AFTER;
                    }
                },
                _ = flush.tick(), if !acks.is_empty() => {
                    for (stream, seq) in acks.drain() {
                        let _ = bridge.send_term_ack(stream.id, seq, stream.generation).await;
                    }
                }
                () = sleep_until(settled), if !sizes.is_empty() => {
                    for (stream, (session, size)) in sizes.drain() {
                        let (bridge, window) = (bridge.clone(), window.clone());
                        tokio::spawn(async move {
                            let (cols, rows) = (size.cols, size.rows);
                            let done = bridge
                                .terminal_control(stream.id, stream.generation, Some(size))
                                .await;
                            if done.is_ok() {
                                window.update(move |app, _| app.resized(&session, stream, cols, rows));
                            }
                        });
                    }
                }
            }
        }
    }

    /// Hands over to the daemon that came with this window when an older one is running. One with
    /// live sessions stays: it takes over the next time nothing runs.
    async fn upgrade(bridge: &DaemonBridge) {
        let Ok(running) = bridge.rpc("daemon.ping", serde_json::json!({})).await else {
            return;
        };
        let older = running["version"]
            .as_str()
            .is_some_and(|version| crate::model::older(version, env!("CARGO_PKG_VERSION")));
        if older && !PAYLOAD.is_empty() {
            let params = serde_json::json!({ "force": false, "reason": "upgrade" });
            let _ = bridge.rpc("daemon.shutdown", params).await;
            sleep(CHECK_EVERY).await;
        }
    }

    async fn keep_connected(bridge: Arc<DaemonBridge>, window: AppHandle<App>) {
        let mut known = None;
        if bridge.ensure_connected().await.is_ok() {
            upgrade(&bridge).await;
        }
        loop {
            let wait = match bridge.ensure_connected().await {
                Ok(()) => {
                    let generation = bridge.generation().await;
                    if let Some(new) = generation.filter(|_| generation != known) {
                        window.update(move |app, _| app.connected(new));
                    }
                    known = generation;
                    CHECK_EVERY
                }
                Err(error) => {
                    known = None;
                    let message = Failure::from(error).message;
                    window.update(move |app, _| app.disconnected(message));
                    RETRY_AFTER
                }
            };
            sleep(wait).await;
        }
    }

    async fn attach(
        bridge: Arc<DaemonBridge>,
        window: AppHandle<App>,
        session: String,
        token: u64,
        params: serde_json::Value,
    ) {
        let (frames, to) = (window.clone(), session.clone());
        let sink = Arc::new(move |packet: Vec<u8>| {
            let session = to.clone();
            frames.update(move |app, _| app.frame(&session, token, &packet));
        });
        let answer = bridge.attach_terminal(params, sink).await;
        let opened = answer.map_err(Failure::from).and_then(|value| {
            let generation = value["connectionGeneration"].as_u64();
            let result = serde_json::from_value::<TermAttachResult>(value);
            match (generation, result) {
                (Some(generation), Ok(result)) => Ok(Stream {
                    id: result.stream_id,
                    generation,
                }),
                _ => Err(Failure {
                    code: None,
                    message: "The daemon sent an answer this version does not understand.".into(),
                }),
            }
        });
        window.update(move |app, _| app.attached(&session, token, opened));
    }
}
