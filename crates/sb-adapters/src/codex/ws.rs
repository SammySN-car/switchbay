//! Bounded Codex app-server WebSocket transport. Frames have no jsonrpc field.

use std::io;
use std::net::SocketAddr;
use std::pin::Pin;

use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::{
    Message,
    client::IntoClientRequest as _,
    http::{HeaderValue, header::AUTHORIZATION},
    protocol::WebSocketConfig,
};

trait Wire: AsyncRead + AsyncWrite + Send {}
impl<T: AsyncRead + AsyncWrite + Send> Wire for T {}

pub struct Client {
    ws: WebSocketStream<Pin<Box<dyn Wire>>>,
    next_id: u64,
}

fn protocol() -> io::Error {
    io::Error::other("Codex WebSocket protocol error")
}

impl Client {
    /// Connects over the byte stream exposed by the official unix-socket proxy.
    ///
    /// # Errors
    /// Returns a generic transport error if the WebSocket handshake fails.
    pub async fn proxy<T: AsyncRead + AsyncWrite + Send + 'static>(stream: T) -> io::Result<Self> {
        Self::connect("ws://localhost/rpc", None, stream).await
    }

    /// Connects only to the authenticated IPv4 loopback fallback listener.
    ///
    /// # Errors
    /// Returns a generic transport error if the endpoint or handshake is invalid.
    pub async fn loopback(addr: SocketAddr, token: &str) -> io::Result<Self> {
        if !matches!(addr.ip(), std::net::IpAddr::V4(ip) if ip == std::net::Ipv4Addr::LOCALHOST)
            || token.len() != 64
            || !token.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return Err(protocol());
        }
        let tcp = TcpStream::connect(addr).await?;
        Self::connect(&format!("ws://{addr}/"), Some(token), tcp).await
    }

    async fn connect<T: AsyncRead + AsyncWrite + Send + 'static>(
        uri: &str,
        token: Option<&str>,
        stream: T,
    ) -> io::Result<Self> {
        let mut request = uri.into_client_request().map_err(|_| protocol())?;
        if let Some(token) = token {
            let mut auth =
                HeaderValue::from_str(&format!("Bearer {token}")).map_err(|_| protocol())?;
            auth.set_sensitive(true);
            request.headers_mut().insert(AUTHORIZATION, auth);
        }
        let limits = WebSocketConfig::default()
            .max_message_size(Some(1024 * 1024))
            .max_frame_size(Some(1024 * 1024));
        let wire: Pin<Box<dyn Wire>> = Box::pin(stream);
        let (ws, _) = tokio_tungstenite::client_async_with_config(request, wire, Some(limits))
            .await
            .map_err(|_| protocol())?;
        Ok(Self { ws, next_id: 1 })
    }

    /// Sends an app-server request and returns its connection-local identifier.
    ///
    /// # Errors
    /// Returns a generic transport error if the request cannot be sent.
    pub async fn request(&mut self, method: Request, params: Value) -> io::Result<u64> {
        let id = self.next_id;
        self.next_id = id.checked_add(1).ok_or_else(protocol)?;
        self.send(json!({"id":id, "method":method.name(), "params":params}))
            .await?;
        Ok(id)
    }

    /// Completes the initialization handshake.
    ///
    /// # Errors
    /// Returns a transport error if the socket closed.
    pub async fn initialized(&mut self) -> io::Result<()> {
        self.send(json!({"method":"initialized"})).await
    }

    /// Sends the result of a UI-answered, currently pending approval request.
    ///
    /// # Errors
    /// Returns a generic transport error if the socket closed.
    pub async fn approval_result(
        &mut self,
        id: i64,
        decision: super::approvals::Choice,
    ) -> io::Result<()> {
        self.send(json!({"id":id, "result":{"decision":decision.as_str()}}))
            .await
    }

    async fn send(&mut self, value: Value) -> io::Result<()> {
        self.ws
            .send(Message::Text(value.to_string().into()))
            .await
            .map_err(|_| protocol())
    }

    /// Reads a JSON object with a bounded frame and message size.
    ///
    /// # Errors
    /// Returns a generic transport error on protocol failure or disconnect.
    pub async fn receive(&mut self) -> io::Result<Value> {
        loop {
            match self.ws.next().await {
                Some(Ok(Message::Text(text))) => {
                    let value: Value =
                        serde_json::from_str(text.as_str()).map_err(|_| protocol())?;
                    return if value.is_object() {
                        Ok(value)
                    } else {
                        Err(protocol())
                    };
                }
                Some(Ok(Message::Ping(_))) => self.ws.flush().await.map_err(|_| protocol())?,
                Some(Ok(Message::Pong(_))) => {}
                _ => return Err(protocol()),
            }
        }
    }
}

#[derive(Clone, Copy)]
pub enum Request {
    Initialize,
    LoadedList,
    RateLimitsRead,
    Resume,
    Unsubscribe,
    Interrupt,
    StartTurn,
}

impl Request {
    const fn name(self) -> &'static str {
        match self {
            Self::Initialize => "initialize",
            Self::LoadedList => "thread/loaded/list",
            Self::RateLimitsRead => "account/rateLimits/read",
            Self::Resume => "thread/resume",
            Self::Unsubscribe => "thread/unsubscribe",
            Self::Interrupt => "turn/interrupt",
            Self::StartTurn => "turn/start",
        }
    }
}
