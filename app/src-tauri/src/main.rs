#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![forbid(unsafe_code)]

fn main() {
    let mut args = std::env::args_os().skip(1);
    if args.next().is_some_and(|arg| arg == "--shutdown-daemon") {
        let force = args.next().is_some_and(|arg| arg == "--force");
        std::process::exit(switchbay_app_lib::shutdown_for_uninstall(force));
    }
    switchbay_app_lib::run();
}
