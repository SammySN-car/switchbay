#![forbid(unsafe_code)]

//! Deterministic session state machine, source priorities, approval locking, and signal mapping (`docs/06-state-machine.md`).

pub mod engine;
pub mod signals;

pub use engine::{
    ApprovalOutcome, ClaimInput, ResolveResult, StateConfig, StateEngine, StateEvent,
    StateTransitionRecord, source_priority,
};
pub use signals::{
    ParsedSignal, claude_session_registry_claim, codex_app_server_resolved, map_agy_title_json,
    map_gemini_title, map_osc9, map_osc7501, strip_agy_email,
};
