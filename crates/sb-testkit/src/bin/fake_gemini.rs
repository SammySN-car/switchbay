#![forbid(unsafe_code)]
//! Fake Gemini CLI (`fake-gemini.exe`) for adapter & E2E tests.

use sb_testkit::record::record_invocation_if_requested;
use sb_testkit::script::{ScriptContext, execute_script, load_script};
use std::path::PathBuf;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version" || a == "-v") {
        println!("0.55.1");
        return Ok(());
    }

    record_invocation_if_requested("fake-gemini", &args)?;
    if let Some(reply) = sb_testkit::inventory_reply("gemini", &args) {
        print!("{reply}");
        return Ok(());
    }

    let mut script_path = std::env::var_os("SWITCHBAY_FAKE_SCRIPT").map(PathBuf::from);
    #[cfg(debug_assertions)]
    if script_path.is_none() {
        script_path = std::env::var_os("SB_TESTKIT_GEMINI_SCRIPT").map(PathBuf::from);
    }
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--script" && i + 1 < args.len() {
            script_path = Some(PathBuf::from(&args[i + 1]));
            i += 2;
        } else {
            i += 1;
        }
    }

    if let Some(path) = script_path {
        let base_dir = path.parent().map(PathBuf::from);
        let script = load_script(&path)?;
        let ctx = ScriptContext {
            plugin_dir: None,
            settings_path: None,
            base_dir,
        };
        let code = execute_script(&script, &ctx)?;
        std::process::exit(code);
    }

    Ok(())
}
