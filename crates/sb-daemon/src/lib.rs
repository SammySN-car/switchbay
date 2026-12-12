#![forbid(unsafe_code)]

//! Switchbay background session daemon library modules.

mod approvals;
pub mod diag;
mod footprint;
mod git;
mod handoff;
mod inventory;
pub mod lifecycle;
pub mod logging;
pub mod paths;
mod profiles;
mod quota;
pub mod selfcheck;
pub mod session;
mod settings;
pub mod term;
pub mod timeline;
mod worktree;
