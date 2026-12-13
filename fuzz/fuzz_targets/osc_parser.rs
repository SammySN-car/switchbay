//! VT scanner and OSC router (C-07): arbitrary terminal output, split at an arbitrary point,
//! never panics the scanner, the OSC 7501 parser or the full pipeline on either host.
#![no_main]
use libfuzzer_sys::fuzz_target;
use sb_vt::pipeline::{HostKind, PipelineConfig, VtPipeline};
use sb_vt::scan::Scanner;

fuzz_target!(|data: &[u8]| {
    let Some((&split, rest)) = data.split_first() else { return };
    let cut = usize::from(split).min(rest.len());
    let (a, b) = rest.split_at(cut);

    let mut scanner = Scanner::new();
    let _ = scanner.feed(a);
    let _ = scanner.feed(b);

    let _ = sb_vt::osc::parse_7501(rest);

    for host in [HostKind::Inbox, HostKind::OpenConsole] {
        let mut cfg = PipelineConfig::new(24, 80, host);
        cfg.scrollback_lines = 100;
        cfg.raw_ring_bytes = 64 * 1024;
        let mut pipeline = VtPipeline::new(cfg);
        let _ = pipeline.process(a, 0);
        let _ = pipeline.process(b, 1);
    }
});
