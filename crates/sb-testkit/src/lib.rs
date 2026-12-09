#![forbid(unsafe_code)]
//! Test kit: fake agent CLIs, YAML/JSON script runner, argv/env recorder, hook/title relay payloads, and fake Codex app-server.

pub mod app_server;
pub mod record;
pub mod relay;
pub mod script;

use thiserror::Error;

/// Errors raised by `sb-testkit` script parsing, recording, or server harnesses.
#[derive(Debug, Error)]
pub enum TestkitError {
    /// Underlying filesystem or process I/O failure.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    /// Invalid JSON or script payload.
    #[error("parse error: {0}")]
    Parse(String),
    /// HTTP relay POST failed or timed out.
    #[error("HTTP relay error: {0}")]
    Http(String),
    /// Expected terminal input did not match before EOF or timeout.
    #[error("input expectation failed: {0}")]
    Expect(String),
    /// Regular expression compilation failure.
    #[error("invalid regex: {0}")]
    Regex(#[from] regex::Error),
    /// WebSocket or app-server error.
    #[error("app-server error: {0}")]
    AppServer(String),
}
