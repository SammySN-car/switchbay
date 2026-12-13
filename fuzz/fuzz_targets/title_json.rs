//! Title JSON (C-26, VT-10): the agy title-relay JSON and the Gemini window-title / OSC 9 /
//! OSC 777 parsers never panic on arbitrary input.
#![no_main]
use libfuzzer_sys::fuzz_target;
use serde_json::Value;

fuzz_target!(|data: &[u8]| {
    if let Ok(payload) = serde_json::from_slice::<Value>(data) {
        let _ = sb_adapters::agy::Title::parse(&payload, false, 0);
        let _ = sb_adapters::agy::Title::parse(&payload, true, 0);
    }
    let text = String::from_utf8_lossy(data);
    let _ = sb_adapters::gemini::title::parse(&text);
    let _ = sb_adapters::gemini::osc9::parse(&text);
    let (title, rest) = text.split_once(';').unwrap_or((&text, ""));
    let _ = sb_adapters::gemini::osc9::parse_777(title, rest);
});
