#![forbid(unsafe_code)]

//! Switchbay IPC protocol types, JSON-RPC messages, and TS/JSON Schema generation.

pub mod error;
pub mod notify;
pub mod rpc;
pub mod schema;
pub mod types;

pub use error::*;
pub use notify::*;
pub use rpc::*;
pub use schema::*;
pub use types::*;

/// Current IPC protocol version (`MAJOR.MINOR`).
pub const PROTOCOL_VERSION: &str = "1.0";

/// Supported protocol major version for the daemon.
pub const PROTOCOL_MAJOR: u32 = 1;
