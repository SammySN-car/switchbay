//! Process power-throttling control (`04 §10.1`).
//!
//! Windows 11 may run a windowless background process in efficiency mode (`EcoQoS`). On hybrid
//! CPUs that means efficiency cores, which roughly halves terminal throughput and fails
//! NFR-011. The daemon opts out of execution-speed throttling at startup, using the documented
//! `SetProcessInformation(ProcessPowerThrottling)` call. It does not change the priority class.

use windows::Win32::System::Threading::{
    GetCurrentProcess, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
    PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE,
    ProcessPowerThrottling, SetProcessInformation,
};

/// Sets execution-speed power throttling for the current process.
/// `throttled = false` opts out of efficiency mode; `true` asks for it (tests only use this to
/// reproduce the throttled condition).
///
/// # Errors
/// Returns the OS error if `SetProcessInformation` fails (for example on Windows versions that
/// predate the information class). Callers treat failure as non-fatal.
pub fn set_execution_speed_throttling(throttled: bool) -> windows::core::Result<()> {
    let state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: if throttled {
            PROCESS_POWER_THROTTLING_EXECUTION_SPEED
        } else {
            0
        },
    };
    // SAFETY: the pointer and size describe a live, correctly sized
    // `PROCESS_POWER_THROTTLING_STATE`; the pseudo-handle from `GetCurrentProcess` needs no close.
    unsafe {
        SetProcessInformation(
            GetCurrentProcess(),
            ProcessPowerThrottling,
            std::ptr::from_ref(&state).cast(),
            u32::try_from(std::mem::size_of::<PROCESS_POWER_THROTTLING_STATE>())
                .unwrap_or(u32::MAX),
        )
    }
}

/// Opts the current process out of efficiency mode. Best effort: failure is logged by the
/// caller and otherwise ignored.
///
/// # Errors
/// See [`set_execution_speed_throttling`].
pub fn opt_out_of_power_throttling() -> windows::core::Result<()> {
    set_execution_speed_throttling(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opting_in_and_out_of_power_throttling_succeeds() {
        set_execution_speed_throttling(true).expect("enable EcoQoS");
        opt_out_of_power_throttling().expect("disable EcoQoS");
    }
}
