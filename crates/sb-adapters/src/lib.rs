#![forbid(unsafe_code)]

//! Agent adapters (`claude`, `codex`, `gemini`, `agy`, `generic`) and executable detection.

pub mod agy;
pub mod auth;
pub mod claude;
pub mod codex;
pub mod detect;
pub mod gemini;
pub mod generic;
pub mod inventory;
