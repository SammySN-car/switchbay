//! C-07: `sb-vt` pipeline unit and property tests (`04 §8.1`–`§8.3`, `§10`).

use proptest::prelude::*;
use sb_vt::osc::{OscEvent, parse_7501};
use sb_vt::{
    HostKind, HostTitleFilter, OSC7501_REPLY, Osc7501Status, PipelineConfig, QueryKind, RawRing,
    Rgb, Theme, VtEvent, VtPipeline,
};

fn pipe(host: HostKind) -> VtPipeline {
    VtPipeline::new(PipelineConfig::new(24, 80, host))
}

fn replies(p: &mut VtPipeline, bytes: &[u8]) -> Vec<(String, Option<Vec<u8>>)> {
    p.process(bytes, 0)
        .into_iter()
        .filter_map(|e| match e.event {
            VtEvent::Query { kind, reply } => Some((kind.name(), reply)),
            _ => None,
        })
        .collect()
}

fn one(host: HostKind, q: &[u8]) -> Option<Vec<u8>> {
    let mut p = pipe(host);
    let r = replies(&mut p, q);
    assert_eq!(r.len(), 1, "{:?}", String::from_utf8_lossy(q));
    r.into_iter().next().and_then(|(_, r)| r)
}

#[test]
fn osc7501_reply_matches_doc_exactly() {
    assert_eq!(
        OSC7501_REPLY,
        b"\x1b]7501;?:states=idle,working,done,blocked,error:kinds=permission,question,auth\x1b\\"
    );
    for q in [&b"\x1b]7501;?\x1b\\"[..], b"\x1b]7501;?\x07"] {
        assert_eq!(
            one(HostKind::OpenConsole, q).as_deref(),
            Some(OSC7501_REPLY)
        );
    }
}

#[test]
fn responder_table_04_8_1() {
    let h = HostKind::OpenConsole;
    let s = |b: &[u8]| Some(b.to_vec());
    assert_eq!(one(h, b"\x1b[c"), s(b"\x1b[?62;22c"));
    assert_eq!(one(h, b"\x1b[0c"), s(b"\x1b[?62;22c"));
    assert_eq!(one(h, b"\x1b[>c"), s(b"\x1b[>0;10;1c"));
    assert_eq!(one(h, b"\x1b[>0c"), s(b"\x1b[>0;10;1c"));
    assert_eq!(one(h, b"\x1b[=c"), None);
    assert_eq!(one(h, b"\x1b[5n"), s(b"\x1b[0n"));
    assert_eq!(one(h, b"\x1b[6n"), s(b"\x1b[1;1R"));
    assert_eq!(one(h, b"\x1b[?6n"), s(b"\x1b[?1;1R"));
    assert_eq!(
        one(h, b"\x1b]10;?\x1b\\"),
        s(b"\x1b]10;rgb:cccc/cccc/cccc\x1b\\")
    );
    assert_eq!(
        one(h, b"\x1b]11;?\x07"),
        s(b"\x1b]11;rgb:1e1e/1e1e/1e1e\x1b\\")
    );
    assert_eq!(
        one(h, b"\x1b]12;?\x1b\\"),
        s(b"\x1b]12;rgb:cccc/cccc/cccc\x1b\\")
    );
    assert_eq!(
        one(h, b"\x1b]4;1;?;196;?\x1b\\"),
        s(b"\x1b]4;1;rgb:cdcd/0000/0000\x1b\\\x1b]4;196;rgb:ffff/0000/0000\x1b\\")
    );
    assert_eq!(one(h, b"\x1b[?2026$p"), s(b"\x1b[?2026;0$y"));
    assert_eq!(one(h, b"\x1b[?2027$p"), s(b"\x1b[?2027;0$y"));
    assert_eq!(one(h, b"\x1b[>q"), None);
    assert_eq!(one(h, b"\x1b[?u"), None);
    assert_eq!(one(h, b"\x1b[14t"), s(b"\x1b[4;408;640t"));
    assert_eq!(one(h, b"\x1b[18t"), s(b"\x1b[8;24;80t"));
    assert_eq!(one(h, b"\x1b]52;c;?\x07"), None);
    assert_eq!(one(h, b"\x1bP+q544e\x1b\\"), None);
    // Not queries: SGR, DECSCUSR (`CSI Ps SP q`), XTWINOPS de-iconify, DECSET.
    let mut p = pipe(h);
    assert_eq!(
        replies(&mut p, b"\x1b[1m\x1b[2 q\x1b[1t\x1b[?25h\x1b[8;5;5t"),
        Vec::new()
    );
}

#[test]
fn cpr_and_decrqm_use_mirror_state_at_the_query_position() {
    let mut p = pipe(HostKind::Inbox);
    let r = replies(&mut p, b"ab\x1b[6n\r\nxyz\x1b[?6n");
    assert_eq!(
        r,
        [
            ("cpr".to_string(), Some(b"\x1b[1;3R".to_vec())),
            ("decxcpr".to_string(), Some(b"\x1b[?2;4R".to_vec()))
        ]
    );
    let modes = b"\x1b[?2004$p\x1b[?2004h\x1b[?2004$p\x1b[?7$p\x1b[?7l\x1b[?7$p\x1b[?1004h\x1b[?1004$p\x1b[?25$p\x1b[?25l\x1b[?25$p\x1b[?1049h\x1b[?1049$p\x1b[?47$p\x1b[?1000h\x1b[?1006h\x1b[?1000$p\x1b[?1003$p\x1b[?1006$p\x1b[?1h\x1b[?1$p";
    let got: Vec<String> = replies(&mut p, modes)
        .into_iter()
        .map(|(_, r)| String::from_utf8(r.expect("reply")).expect("utf8"))
        .collect();
    assert_eq!(
        got,
        [
            "\x1b[?2004;2$y",
            "\x1b[?2004;1$y",
            "\x1b[?7;1$y",
            "\x1b[?7;2$y",
            "\x1b[?1004;1$y",
            "\x1b[?25;1$y",
            "\x1b[?25;2$y",
            "\x1b[?1049;1$y",
            "\x1b[?47;1$y",
            "\x1b[?1000;1$y",
            "\x1b[?1003;2$y",
            "\x1b[?1006;1$y",
            "\x1b[?1;1$y"
        ]
    );
    // RIS restores the defaults the pipeline tracks itself.
    let got = replies(&mut p, b"\x1bc\x1b[?7$p\x1b[?1004$p");
    assert_eq!(got[0].1.as_deref(), Some(&b"\x1b[?7;1$y"[..]));
    assert_eq!(got[1].1.as_deref(), Some(&b"\x1b[?1004;2$y"[..]));
}

#[test]
fn osc7501_reply_precedes_da1_reply_and_handshake_states() {
    let mut p = pipe(HostKind::OpenConsole);
    assert_eq!(p.osc7501_status(), Osc7501Status::NotSeen);
    let r = replies(&mut p, b"\x1b]7501;?\x1b\\\x1b[c");
    assert_eq!(r[0].1.as_deref(), Some(OSC7501_REPLY));
    assert_eq!(r[1].1.as_deref(), Some(&b"\x1b[?62;22c"[..]));
    assert!(p.osc7501_query_seen());
    assert_eq!(p.osc7501_status(), Osc7501Status::QuerySeen);
    // A child record or an invalid record never activates; a valid root record does.
    let _ = p.process(b"\x1b]7501;state=working:id=task/1\x07", 1);
    let _ = p.process(b"\x1b]7501;state=bogus\x07", 2);
    assert_eq!(p.osc7501_status(), Osc7501Status::QuerySeen);
    let ev = p.process(b"\x1b]7501;state=working:app=x\x1b\\", 3);
    assert_eq!(p.osc7501_status(), Osc7501Status::Active);
    assert_eq!(p.osc7501_status().as_str(), "active");
    assert_eq!(ev[0].at_ms, 3);
    // Codex emits without a handshake: a root record alone activates.
    let mut p = pipe(HostKind::Inbox);
    let _ = p.process(b"\x1b]7501;state=idle:app=codex\x07", 0);
    assert_eq!(p.osc7501_status(), Osc7501Status::Active);
}

#[test]
fn inbox_counts_osc_replies_as_dropped() {
    let mut p = pipe(HostKind::Inbox);
    let _ = p.process(b"\x1b]7501;?\x07\x1b]11;?\x07\x1b[14t\x1b[=c", 0);
    assert_eq!(p.counters().queries_seen, 4);
    assert_eq!(p.counters().replies_written, 3);
    assert_eq!(p.counters().osc_reply_dropped, 2);
    let mut p = pipe(HostKind::OpenConsole);
    let _ = p.process(b"\x1b]7501;?\x07\x1b]11;?\x07", 0);
    assert_eq!(p.counters().osc_reply_dropped, 0);
}

#[test]
fn theme_cell_metrics_and_resize_feed_replies() {
    let mut cfg = PipelineConfig::new(10, 40, HostKind::OpenConsole);
    cfg.theme = Theme::light();
    cfg.cell_px = Some((9, 20));
    let mut p = VtPipeline::new(cfg);
    let r = replies(&mut p, b"\x1b]11;?\x07\x1b[14t");
    assert_eq!(
        r[0].1.as_deref(),
        Some(&b"\x1b]11;rgb:ffff/ffff/ffff\x1b\\"[..])
    );
    assert_eq!(r[1].1.as_deref(), Some(&b"\x1b[4;200;360t"[..]));
    p.resize(50, 132);
    p.set_cell_px(None);
    let mut t = Theme::dark();
    t.background = Rgb(1, 2, 3);
    p.set_theme(t);
    let r = replies(&mut p, b"\x1b[18t\x1b[14t\x1b]11;?\x07");
    assert_eq!(r[0].1.as_deref(), Some(&b"\x1b[8;50;132t"[..]));
    assert_eq!(r[1].1.as_deref(), Some(&b"\x1b[4;850;1056t"[..]));
    assert_eq!(
        r[2].1.as_deref(),
        Some(&b"\x1b]11;rgb:0101/0202/0303\x1b\\"[..])
    );
}

#[test]
fn osc_router_titles_host_titles_bel_and_ring() {
    let mut cfg = PipelineConfig::new(24, 80, HostKind::Inbox);
    cfg.title_filter = HostTitleFilter {
        child_image: Some(r"C:\a\agent.exe".into()),
        system_cmd: Some(r"C:\Windows\System32\cmd.exe".into()),
        comspec: None,
    };
    let mut p = VtPipeline::new(cfg);
    let stream = b"\x1b]0;C:\\A\\AGENT.EXE\x07\x1b]2;Real\x1b\\x\x07\x9d0;c1\x07";
    let ev: Vec<VtEvent> = p.process(stream, 0).into_iter().map(|e| e.event).collect();
    assert_eq!(
        ev,
        [
            VtEvent::Osc(OscEvent::HostTitleDropped),
            VtEvent::Osc(OscEvent::Title("Real".into())),
            VtEvent::Bell,
            VtEvent::Bell
        ]
    );
    assert_eq!(p.ring().read_from(0).expect("ring"), stream);
    assert_eq!(p.ring().end_seq(), stream.len() as u64);
    // Long titles are cut to 256 characters.
    let long = format!("\x1b]0;{}\x07", "t".repeat(400));
    let ev = p.process(long.as_bytes(), 0);
    assert!(matches!(&ev[0].event, VtEvent::Osc(OscEvent::Title(t)) if t.len() == 256));
}

const ATOMS: &[&[u8]] = &[
    b"\x1b",
    b"[",
    b"]",
    b"?",
    b";",
    b"7501",
    b"c",
    b"n",
    b"6",
    b"5",
    b"\x07",
    b"\\",
    b"$p",
    b"2004",
    b"h",
    b"l",
    b"t",
    b"14",
    b"18",
    b">",
    b"=",
    b"P+q",
    b"4;1;",
    b"10;",
    b"0;",
    b"state=working",
    b":id=x",
    b"\r\n",
    b"text",
    b"\x18",
    b"\xe2\x9c\xb3",
    b"\xc2\x80",
    b"u",
    b"q",
    b"\x00",
    b" ",
];

/// Streams built from sequence fragments and valid UTF-8 only.
fn tricky_utf8() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(
        prop::sample::select(ATOMS.to_vec()).prop_map(<[u8]>::to_vec),
        0..80,
    )
    .prop_map(|v| v.concat())
}

/// Like [`tricky_utf8`] plus arbitrary bytes (C1, lone continuation bytes, …).
fn tricky_bytes() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(
        prop_oneof![
            prop::sample::select(ATOMS.to_vec()).prop_map(<[u8]>::to_vec),
            any::<u8>().prop_map(|b| vec![b]),
        ],
        0..80,
    )
    .prop_map(|v| v.concat())
}

type Ev = (u64, VtEvent);

fn run_split(
    bytes: &[u8],
    cuts: &[prop::sample::Index],
) -> (Vec<Ev>, Vec<Ev>, VtPipeline, VtPipeline) {
    let mut whole = pipe(HostKind::OpenConsole);
    let a: Vec<Ev> = whole
        .process(bytes, 0)
        .into_iter()
        .map(|e| (e.seq, e.event))
        .collect();
    let mut points: Vec<usize> = cuts.iter().map(|i| i.index(bytes.len() + 1)).collect();
    points.push(0);
    points.push(bytes.len());
    points.sort_unstable();
    points.dedup();
    let mut split = pipe(HostKind::OpenConsole);
    let mut b = Vec::new();
    for w in points.windows(2) {
        b.extend(
            split
                .process(&bytes[w[0]..w[1]], 0)
                .into_iter()
                .map(|e| (e.seq, e.event)),
        );
    }
    (a, b, whole, split)
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 512, failure_persistence: None, ..ProptestConfig::default() })]

    /// OSC parse fuzz over valid UTF-8 streams: split anywhere, the pipeline yields the same
    /// events, replies and screen as one write, and the ring holds the stream byte-exact.
    #[test]
    fn chunking_never_changes_events_replies_or_screen(
        bytes in tricky_utf8(),
        cuts in prop::collection::vec(any::<prop::sample::Index>(), 0..6),
    ) {
        let (a, b, whole, split) = run_split(&bytes, &cuts);
        prop_assert_eq!(&a, &b);
        prop_assert_eq!(whole.screen().contents(), split.screen().contents());
        prop_assert_eq!(whole.screen().cursor_position(), split.screen().cursor_position());
        prop_assert_eq!(split.ring().read_from(0).expect("ring"), bytes.clone());
        for (seq, _) in &a {
            prop_assert!(*seq <= bytes.len() as u64);
        }
    }

    /// OSC parse fuzz over arbitrary bytes (C1, lone continuation bytes, NUL, …): never panics,
    /// and splitting changes nothing (events, replies, screen, ring).
    #[test]
    fn chunking_never_changes_detected_sequences_for_arbitrary_bytes(
        bytes in tricky_bytes(),
        cuts in prop::collection::vec(any::<prop::sample::Index>(), 0..6),
    ) {
        let (a, b, whole, split) = run_split(&bytes, &cuts);
        prop_assert_eq!(&a, &b);
        prop_assert_eq!(whole.screen().contents(), split.screen().contents());
        prop_assert_eq!(split.ring().read_from(0).expect("ring"), bytes.clone());
    }

    /// Valid OSC 7501 records parse back to the same fields; `msg` round-trips through base64.
    #[test]
    fn osc7501_records_round_trip(
        state in prop::sample::select(vec!["idle", "working", "done", "blocked", "error", "clear"]),
        kind in prop::option::of(prop::sample::select(vec!["permission", "question", "auth"])),
        id in prop::option::of("[a-z]{1,8}/[a-z0-9]{1,8}"),
        msg in prop::option::of("[ -~\u{e9}\u{65e5}]{0,40}"),
        padded in any::<bool>(),
    ) {
        let mut body = format!("state={state}");
        if let Some(k) = kind { body = body + ":kind=" + k; }
        if let Some(i) = &id { body = body + ":id=" + i; }
        if let Some(m) = &msg {
            let mut enc = encode_b64(m.as_bytes());
            if !padded { enc = enc.trim_end_matches('=').to_string(); }
            body = body + ":msg=" + &enc;
        }
        body.push_str(":app=fake");
        let rec = parse_7501(body.as_bytes()).expect("valid record");
        prop_assert_eq!(rec.state(), Some(state));
        prop_assert_eq!(rec.get("kind"), kind);
        prop_assert_eq!(rec.is_root(), id.is_none());
        prop_assert_eq!(rec.msg.as_deref(), msg.as_deref());
    }

    /// The ring returns exactly the newest bytes for any push pattern.
    #[test]
    fn ring_matches_concatenation(chunks in prop::collection::vec(prop::collection::vec(any::<u8>(), 0..40), 0..20), cap in 1_usize..64) {
        let mut r = RawRing::with_exact_capacity(cap);
        let mut all = Vec::new();
        for c in &chunks {
            prop_assert_eq!(r.push(c), all.len() as u64);
            all.extend_from_slice(c);
        }
        let keep = all.len().min(cap);
        prop_assert_eq!(r.start_seq(), (all.len() - keep) as u64);
        prop_assert_eq!(r.read_from(r.start_seq()).expect("tail"), all[all.len() - keep..].to_vec());
    }
}

fn encode_b64(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in bytes.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= c.len() {
                out.push(char::from(T[((n >> (18 - 6 * i)) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[test]
fn query_kind_reply_is_osc_flags() {
    assert!(QueryKind::Osc7501.reply_is_osc());
    assert!(QueryKind::OscColor(11).reply_is_osc());
    assert!(!QueryKind::Da1.reply_is_osc());
}
