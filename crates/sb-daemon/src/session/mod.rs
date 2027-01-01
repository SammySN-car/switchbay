//! Session hosting (`04`) and the session manager (`03 §6.6–§6.11`, task C-09).

mod agy;
mod choices;
mod claude;
mod codex;
pub(crate) mod codex_server;
pub mod env;
mod gemini;
pub mod ids;
pub mod launch;
mod linux;
pub mod manager;
pub(crate) mod restore;
pub mod runtime;

pub use manager::{ManagerConfig, SessionManager};
