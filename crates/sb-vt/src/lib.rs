#![forbid(unsafe_code)]

//! Daemon-side VT pipeline: vt100 mirror, OSC router, terminal query responder, and ring buffer
//! (`04 §8`, `§10`; task C-07).

pub mod osc;
pub mod pipeline;
pub mod responder;
pub mod ring;
pub mod scan;
mod snapshot;

pub use osc::{HostTitleFilter, Osc7501Record, OscEvent};
pub use pipeline::{
    Counters, HostKind, Osc7501Status, PipelineConfig, StampedEvent, VtEvent, VtPipeline,
};
pub use responder::{OSC7501_REPLY, QueryKind, Rgb, Theme};
pub use ring::RawRing;
pub use snapshot::Snapshot;
pub use vt100;
