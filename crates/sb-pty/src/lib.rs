//! `DirectConptyBackend`, console host selection, npm shim launcher, quoting, and Job Objects.

pub mod console_mode;
pub mod direct;
pub mod host;
pub mod power;
pub mod probe;
pub mod quote;
pub mod shim;
pub mod winenv;

pub use direct::{
    BackgroundChild, ConsoleHost, JobDrainOutcome, JobHandle, OwnedHandle, PtyError, PtySize,
    SpawnRequest, SpawnedPty, spawn, spawn_with_host,
};
pub use host::{HostSelection, default_host, select_host};
pub use probe::reset_inherited_ctrl_c_ignore;
