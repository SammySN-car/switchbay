//! Win32 console-mode and Ctrl+C / Ctrl+Break signal helpers for `sb-testkit`.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};
use thiserror::Error;
use windows::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows::Win32::System::Console::{
    CONSOLE_MODE, CTRL_BREAK_EVENT, CTRL_C_EVENT, ENABLE_ECHO_INPUT, ENABLE_LINE_INPUT,
    ENABLE_PROCESSED_INPUT, ENABLE_VIRTUAL_TERMINAL_INPUT, GetConsoleMode, GetStdHandle,
    STD_INPUT_HANDLE, SetConsoleCtrlHandler, SetConsoleMode,
};
use windows::core::BOOL;

/// Bit flag indicating `CTRL_C_EVENT` was observed.
pub const SIGNAL_CTRL_C: u32 = 1 << 0;
/// Bit flag indicating `CTRL_BREAK_EVENT` was observed.
pub const SIGNAL_CTRL_BREAK: u32 = 1 << 1;

static CTRL_SIGNALS: OnceLock<AtomicU32> = OnceLock::new();

/// Errors returned when querying or updating Win32 console input mode.
#[derive(Debug, Error)]
pub enum ConsoleModeError {
    /// Failed to obtain `STD_INPUT_HANDLE` or query its mode.
    #[error("console handle error: {0}")]
    Win32(#[from] windows::core::Error),
    /// Standard input handle was invalid.
    #[error("invalid standard input handle")]
    InvalidHandle,
}

/// Switches `STD_INPUT_HANDLE` between raw VT input and cooked line input.
///
/// # Errors
/// Returns [`ConsoleModeError`] if the handle is invalid or Win32 refuses the mode change.
pub fn set_stdin_raw_mode(enable: bool) -> Result<(), ConsoleModeError> {
    // SAFETY: `GetStdHandle` is thread-safe for querying process std handles.
    let handle = unsafe { GetStdHandle(STD_INPUT_HANDLE)? };
    if handle == INVALID_HANDLE_VALUE || handle.is_invalid() {
        return Err(ConsoleModeError::InvalidHandle);
    }

    let mut mode = CONSOLE_MODE(0);
    // SAFETY: `handle` was validated above and `mode` is a valid stack pointer.
    unsafe { GetConsoleMode(handle, &raw mut mode)? };

    let cooked_bits = ENABLE_LINE_INPUT | ENABLE_ECHO_INPUT | ENABLE_PROCESSED_INPUT;
    let new_mode = if enable {
        CONSOLE_MODE((mode.0 & !cooked_bits.0) | ENABLE_VIRTUAL_TERMINAL_INPUT.0)
    } else {
        CONSOLE_MODE((mode.0 | cooked_bits.0) & !ENABLE_VIRTUAL_TERMINAL_INPUT.0)
    };

    // SAFETY: `handle` is a valid console input handle obtained above.
    unsafe { SetConsoleMode(handle, new_mode)? };
    Ok(())
}

/// Installs a process-wide Win32 console control handler that records Ctrl+C and Ctrl+Break.
///
/// # Errors
/// Returns [`ConsoleModeError`] if `SetConsoleCtrlHandler` fails.
pub fn install_ctrl_tracker() -> Result<&'static AtomicU32, ConsoleModeError> {
    let flags = CTRL_SIGNALS.get_or_init(|| AtomicU32::new(0));
    // SAFETY: `ctrl_handler` uses the `system` ABI and only performs atomic operations.
    unsafe { SetConsoleCtrlHandler(Some(ctrl_handler), true)? };
    Ok(flags)
}

unsafe extern "system" fn ctrl_handler(ctrl_type: u32) -> BOOL {
    let Some(flags) = CTRL_SIGNALS.get() else {
        return BOOL(0);
    };
    match ctrl_type {
        CTRL_C_EVENT => {
            flags.fetch_or(SIGNAL_CTRL_C, Ordering::SeqCst);
            BOOL(1)
        }
        CTRL_BREAK_EVENT => {
            flags.fetch_or(SIGNAL_CTRL_BREAK, Ordering::SeqCst);
            BOOL(1)
        }
        _ => BOOL(0),
    }
}
