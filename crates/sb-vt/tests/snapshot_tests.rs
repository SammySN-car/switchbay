use sb_vt::{HostKind, PipelineConfig, VtPipeline};

fn pipeline() -> VtPipeline {
    VtPipeline::new(PipelineConfig::new(3, 12, HostKind::OpenConsole))
}

fn history(vt: &VtPipeline) -> Vec<String> {
    let mut screen = vt.screen().clone();
    let cols = screen.size().1.get();
    (1..=screen.scrollback_len())
        .rev()
        .map(|offset| {
            screen.set_scrollback(offset);
            screen.rows_formatted(0, cols).next().expect("history row")
        })
        .collect()
}

#[test]
fn snapshot_replays_styled_history_and_the_primary_buffer_behind_alternate() {
    let mut live = pipeline();
    live.process(
        b"oldest\r\n\x1b[31msecond\x1b[0m\r\nthird\r\n\x1b[44mfourth\x1b[0m\r\nprimary",
        0,
    );
    let expected_history = history(&live);
    assert_eq!(expected_history.len(), 2);

    live.process(
        b"\x1b[?1049h\x1b[?1h\x1b=\x1b[?2004h\x1b[?1002h\x1b[?1006h\x1b[?1004h\x1b[?25l\x1b[2;3H\x1b[1;34malt\x1b]2;Work\tTitle\x07\x1b[6n\x1b[c\x1b]10;?\x07",
        0,
    );
    let snapshot = live.capture_snapshot(1);
    assert_eq!(snapshot.seq, live.ring().end_seq());
    assert_eq!((snapshot.rows, snapshot.cols), (3, 12));
    assert_eq!(snapshot.title.as_deref(), Some("WorkTitle"));

    let expected_visible = live.screen().contents_formatted();
    let encoded = snapshot.render();
    assert!(encoded.starts_with(b"\x1bc\x1b[?1049l"));
    assert!(encoded.windows(8).any(|bytes| bytes == b"\x1b[?1004h"));
    assert!(
        sb_vt::scan::Scanner::new()
            .feed(&encoded)
            .iter()
            .all(|(_, seq)| sb_vt::responder::classify(seq).is_none()),
        "a snapshot must not solicit terminal replies"
    );

    let mut restored = pipeline();
    restored.process(&encoded, 0);
    assert!(restored.screen().alternate_screen());
    assert_eq!(restored.screen().contents_formatted(), expected_visible);
    assert_eq!(
        restored.screen().input_mode_formatted(),
        live.screen().input_mode_formatted()
    );
    assert_eq!(
        restored.capture_snapshot(1).title.as_deref(),
        Some("WorkTitle")
    );

    for vt in [&mut live, &mut restored] {
        vt.process(b"\x1b[?1049l+", 0);
    }
    assert!(!restored.screen().alternate_screen());
    assert_eq!(
        restored.screen().contents_formatted(),
        live.screen().contents_formatted()
    );
    assert_eq!(history(&restored), expected_history[1..]);
}

#[test]
fn exact_snapshot_cut_can_split_utf8_csi_and_osc() {
    let stream = "ready\x1b[2;1H\x1b[31m日本\x1b[0m\x1b]2;é \u{2728}\x1b\\\x1b[3;1Hdone";
    let mut uninterrupted = pipeline();
    uninterrupted.process(stream.as_bytes(), 0);
    let expected = uninterrupted.screen().contents_formatted();

    for cut in 0..=stream.len() {
        let (before, after) = stream.as_bytes().split_at(cut);
        let mut live = pipeline();
        live.process(before, 0);
        let snapshot = live.capture_snapshot(5);
        assert_eq!(snapshot.seq, cut as u64);

        let mut restored = pipeline();
        restored.process(&snapshot.render(), 0);
        restored.process(after, 0);
        assert_eq!(
            restored.screen().contents_formatted(),
            expected,
            "cut {cut}"
        );
        assert_eq!(
            restored.capture_snapshot(5).title.as_deref(),
            Some("é \u{2728}"),
            "cut {cut}"
        );
    }
}

#[test]
fn capture_is_independent_of_later_output_and_restores_pending_wrap() {
    let mut live = pipeline();
    live.process(b"\x1b[?25l\x1b[35m123456789ABC", 0);
    let capture = live.capture_snapshot(0);
    let cut = capture.seq;
    live.process(b"D", 0);
    assert_eq!(live.screen().cursor_position(), (1, 1));
    assert_eq!(live.ring().end_seq(), cut + 1);

    let mut restored = pipeline();
    restored.process(&capture.render(), 0);
    assert_eq!(restored.screen().contents(), "123456789ABC");
    restored.process(b"D", 0);
    assert_eq!(
        restored.screen().contents_formatted(),
        live.screen().contents_formatted()
    );
}
