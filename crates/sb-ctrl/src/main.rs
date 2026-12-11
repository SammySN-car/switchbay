//! `switchbay-ctrl` — console-less helper that sends Ctrl+Break / Ctrl+C to process group 0
//! of a session's console (`04 §6`, `SC-H06`).
//!
//! Usage: `switchbay-ctrl.exe --pid <direct child pid> --event break|c`.
//! Exit codes: `0` delivered, `2` `AttachConsole` failed, `3` `GenerateConsoleCtrlEvent`
//! failed, `64` bad arguments.

use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use windows::Win32::System::Console::{
    AttachConsole, CTRL_BREAK_EVENT, CTRL_C_EVENT, FreeConsole, GenerateConsoleCtrlEvent,
    SetConsoleCtrlHandler,
};
use windows::core::BOOL;

/// Exit code when the helper cannot attach to the target console.
const EXIT_ATTACH_FAILED: u8 = 2;
/// Exit code when `GenerateConsoleCtrlEvent` fails.
const EXIT_GENERATE_FAILED: u8 = 3;
/// Exit code for a malformed command line.
const EXIT_USAGE: u8 = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Event {
    Break,
    CtrlC,
}

fn parse_args(args: &[String]) -> Option<(u32, Event)> {
    let mut pid = None;
    let mut event = None;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--pid" => pid = it.next()?.parse::<u32>().ok().filter(|p| *p != 0),
            "--event" => {
                event = match it.next()?.as_str() {
                    "break" => Some(Event::Break),
                    "c" => Some(Event::CtrlC),
                    _ => return None,
                };
            }
            _ => return None,
        }
    }
    Some((pid?, event?))
}

/// `CTRL_CLOSE_EVENT`: the console went away (the agent exited on the event and the daemon
/// closed its pseudoconsole while this helper was still attached).
const CTRL_CLOSE: u32 = 2;

/// Set once `GenerateConsoleCtrlEvent` succeeded.
static DELIVERED: AtomicBool = AtomicBool::new(false);

/// The real handler is required for `CTRL_BREAK`: with only `SetConsoleCtrlHandler(NULL, TRUE)`
/// the break event terminates the helper itself (`0xC000013A`, measured).
///
/// After `CTRL_CLOSE_EVENT` the system ends the process even when the handler returns TRUE
/// (exit `0xC000013A`, measured through the daemon). Exit with the delivery result instead.
unsafe extern "system" fn swallow_all(ctrl_type: u32) -> BOOL {
    if ctrl_type == CTRL_CLOSE {
        let code = if DELIVERED.load(Ordering::SeqCst) {
            0
        } else {
            i32::from(EXIT_GENERATE_FAILED)
        };
        std::process::exit(code);
    }
    BOOL(1)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((pid, event)) = parse_args(&args) else {
        eprintln!("usage: switchbay-ctrl --pid <pid> --event break|c");
        return ExitCode::from(EXIT_USAGE);
    };
    // SAFETY: plain Win32 console calls on this process; `swallow_all` is a valid
    // `PHANDLER_ROUTINE` for the life of the process.
    unsafe {
        let _ = FreeConsole();
        if AttachConsole(pid).is_err() {
            return ExitCode::from(EXIT_ATTACH_FAILED);
        }
        let _ = SetConsoleCtrlHandler(None, true);
        let _ = SetConsoleCtrlHandler(Some(swallow_all), true);
        let ctrl = match event {
            Event::Break => CTRL_BREAK_EVENT,
            Event::CtrlC => CTRL_C_EVENT,
        };
        // Always process group 0 (every process on the console, 04 §6).
        if GenerateConsoleCtrlEvent(ctrl, 0).is_err() {
            let _ = FreeConsole();
            return ExitCode::from(EXIT_GENERATE_FAILED);
        }
        DELIVERED.store(true, Ordering::SeqCst);
    }
    std::thread::sleep(Duration::from_millis(100));
    // SAFETY: detaching from the console attached above.
    unsafe {
        let _ = FreeConsole();
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::{Event, parse_args};

    fn args(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn parses_break_and_ctrl_c() {
        assert_eq!(
            parse_args(&args(&["--pid", "42", "--event", "break"])),
            Some((42, Event::Break))
        );
        assert_eq!(
            parse_args(&args(&["--event", "c", "--pid", "7"])),
            Some((7, Event::CtrlC))
        );
    }

    #[test]
    fn rejects_bad_arguments() {
        for bad in [
            &["--pid", "0", "--event", "break"][..],
            &["--pid", "x", "--event", "break"],
            &["--pid", "1", "--event", "kill"],
            &["--pid", "1"],
            &["--event", "c"],
            &["--pid", "1", "--event", "c", "--group", "5"],
        ] {
            assert_eq!(parse_args(&args(bad)), None, "{bad:?}");
        }
    }
}
