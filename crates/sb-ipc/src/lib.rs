//! Named-pipe IPC server/client, binary frame codec, token authentication, Win32 ACLs, and payload manifest verification.

pub mod af_unix;
pub mod client;
pub mod frame;
pub mod payload;
pub mod pipe;
pub mod security;
