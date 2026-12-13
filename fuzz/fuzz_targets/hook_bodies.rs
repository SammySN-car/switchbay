//! Hook bodies (C-10): any JSON body posted for any hook event never panics the Claude or
//! Gemini hook mappers. The first byte picks the event name; the rest is the body.
#![no_main]
use libfuzzer_sys::fuzz_target;
use serde_json::Value;

const CLAUDE: &[&str] = &[
    "SessionStart", "UserPromptSubmit", "PreToolUse", "PermissionRequest", "PostToolUse",
    "Notification", "Stop", "SubagentStop", "PreCompact", "SessionEnd", "Unknown",
];
const GEMINI: &[&str] = &[
    "SessionStart", "BeforeAgent", "BeforeTool", "AfterTool", "Notification", "AfterAgent",
    "PreCompress", "SessionEnd", "Unknown",
];

fuzz_target!(|data: &[u8]| {
    let Some((&pick, body)) = data.split_first() else { return };
    let Ok(body) = serde_json::from_slice::<Value>(body) else { return };
    let pick = usize::from(pick);
    let _ = sb_adapters::claude::on_hook(CLAUDE[pick % CLAUDE.len()], &body);
    let _ = sb_adapters::gemini::on_hook(GEMINI[pick % GEMINI.len()], &body);
});
