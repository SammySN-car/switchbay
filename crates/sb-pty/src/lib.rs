//! `DirectConptyBackend`, console host selection, npm shim launcher, quoting, and Job Objects.

pub mod console_mode;
pub mod direct;
pub mod probe;
pub mod quote;
pub mod shim;

pub use direct::{
    ConsoleHost, JobDrainOutcome, JobHandle, OwnedHandle, PtyError, PtySize, SpawnRequest,
    SpawnedPty, spawn,
};
pub use probe::reset_inherited_ctrl_c_ignore;
