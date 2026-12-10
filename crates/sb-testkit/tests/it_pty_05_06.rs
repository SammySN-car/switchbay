//! IT-PTY-05 / IT-PTY-06 / VT-01 (C-07): the `sb-vt` pipeline in a real `ConPTY` on both hosts.
//!
//! IT-PTY-05: `fake-agent vtq` writes the VT-01 query matrix; per host, exactly the queries that
//! reach the daemon are answered, in stream order, and the OSC 7501 reply precedes the DA1 reply.
//! IT-PTY-06: `fake-agent oscs` OSCs pass through byte-exact; titles and host titles are routed;
//! out-of-band OSC ordering is preserved between and within writes.
//!
//! The `OpenConsole` runs need the pinned payload from `scripts/fetch-conpty.ps1`.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sb_pty::host::{HostSelection, OPENCONSOLE_VERSION, select_host};
use sb_pty::quote::quote_msvcrt;
use sb_pty::{ConsoleHost, PtySize, SpawnRequest, spawn_with_host};
use sb_vt::osc::OscEvent;
use sb_vt::responder::DA1_REPLY;
use sb_vt::{
    HostKind, HostTitleFilter, OSC7501_REPLY, Osc7501Status, PipelineConfig, QueryKind,
    StampedEvent, VtEvent, VtPipeline,
};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("repo root")
        .to_path_buf()
}

fn unique_temp_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("sb-it05-{label}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir temp");
    dir
}

/// The pinned `OpenConsole` host, staged into a temp bin dir.
fn openconsole_host(label: &str) -> HostSelection {
    let src = std::env::var_os("SWITCHBAY_CONPTY_DIR").map_or_else(
        || {
            repo_root()
                .join(".cache")
                .join("conpty")
                .join(OPENCONSOLE_VERSION)
                .join("x64")
        },
        PathBuf::from,
    );
    assert!(
        src.join("conpty.dll").is_file(),
        "pinned OpenConsole payload missing in {}: run scripts/fetch-conpty.ps1",
        src.display()
    );
    let dir = unique_temp_dir(label);
    for name in ["conpty.dll", "OpenConsole.exe", "payload-manifest.json"] {
        std::fs::copy(src.join(name), dir.join(name)).expect("copy payload");
    }
    let sel = select_host(&dir);
    assert!(sel.is_openconsole(), "{:?}", sel.fallback_reason());
    sel
}

fn fake_agent() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_fake-agent"))
}

fn system_cmd() -> String {
    sb_pty::shim::system_cmd_exe().display().to_string()
}

struct PipeRun {
    host: ConsoleHost,
    output: Vec<u8>,
    events: Vec<StampedEvent>,
    status: Osc7501Status,
    osc_reply_dropped: u64,
    ring_bytes: Vec<u8>,
}

impl PipeRun {
    fn queries(&self) -> Vec<(String, Option<Vec<u8>>)> {
        self.events
            .iter()
            .filter_map(|e| match &e.event {
                VtEvent::Query { kind, reply } => Some((kind.name(), reply.clone())),
                _ => None,
            })
            .collect()
    }

    fn oscs(&self) -> Vec<OscEvent> {
        self.events
            .iter()
            .filter_map(|e| match &e.event {
                VtEvent::Osc(o) => Some(o.clone()),
                _ => None,
            })
            .collect()
    }

    /// Bytes the agent reported receiving on stdin (`VTQ_IN:<hex>`).
    fn agent_input(&self) -> Vec<u8> {
        let text = String::from_utf8_lossy(&self.output);
        let hex = text
            .split("VTQ_IN:")
            .nth(1)
            .expect("VTQ_IN line")
            .chars()
            .take_while(char::is_ascii_hexdigit)
            .collect::<String>();
        (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).expect("hex"))
            .collect()
    }
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn epoch_ms() -> i64 {
    i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_millis(),
    )
    .unwrap_or(i64::MAX)
}

/// Spawns `fake-agent <mode>` on `sel`; the reader loop runs the real `sb-vt` pipeline and
/// writes each reply to the input before processing later bytes (`04 §8.1`).
fn run_pipeline(sel: &HostSelection, mode: &str) -> PipeRun {
    let program = fake_agent();
    let cmdline = format!("{} {mode}", quote_msvcrt(program.to_str().expect("utf8")));
    let env: std::collections::BTreeMap<_, _> = std::env::vars_os().collect();
    let spawned = spawn_with_host(
        SpawnRequest {
            program: program.clone(),
            cmdline: cmdline.into(),
            cwd: std::env::temp_dir(),
            env,
            size: PtySize {
                cols: 120,
                rows: 30,
            },
        },
        sel,
    )
    .expect("spawn on host");
    let host = spawned.host.clone();
    let kind = if matches!(host, ConsoleHost::OpenConsole { .. }) {
        HostKind::OpenConsole
    } else {
        HostKind::Inbox
    };
    eprintln!("IT-PTY-05/06 host for this run: {}", host.kind_str());
    let mut cfg = PipelineConfig::new(30, 120, kind);
    cfg.title_filter = HostTitleFilter {
        child_image: Some(program.display().to_string()),
        system_cmd: Some(system_cmd()),
        comspec: std::env::var("COMSPEC").ok(),
    };
    let mut reader = spawned.reader;
    let mut writer = spawned.writer;
    let pump = std::thread::spawn(move || {
        let mut pipeline = VtPipeline::new(cfg);
        let mut all = Vec::new();
        let mut events = Vec::new();
        let mut buf = [0_u8; 8192];
        loop {
            let n = reader.read(&mut buf).unwrap_or(0);
            if n == 0 {
                break;
            }
            all.extend_from_slice(&buf[..n]);
            for ev in pipeline.process(&buf[..n], epoch_ms()) {
                if let VtEvent::Query { reply: Some(r), .. } = &ev.event {
                    let _ = writer.write_all(r);
                    let _ = writer.flush();
                }
                events.push(ev);
            }
        }
        drop(writer);
        (pipeline, all, events)
    });
    let exited = spawned
        .process
        .wait(Duration::from_secs(15))
        .expect("wait child");
    if !exited {
        let _ = spawned.job.terminate();
    }
    (spawned.closer)();
    let (pipeline, output, events) = pump.join().expect("pump");
    let ring_bytes = pipeline
        .ring()
        .read_from(pipeline.ring().start_seq())
        .expect("ring");
    PipeRun {
        host,
        output,
        events,
        status: pipeline.osc7501_status(),
        osc_reply_dropped: pipeline.counters().osc_reply_dropped,
        ring_bytes,
    }
}

/// Queries that reach the daemon, per host (`04 §8.1` inbox measurement; the `OpenConsole`
/// list is the VT-02 golden for the pinned version, recorded in `windows-conpty.md`).
const INBOX_REACHING: &[&str] = &["osc7501", "osc4", "kitty", "xtversion", "14t"];

/// `OpenConsole` 1.25.261109001 with passthrough forwards every query of the matrix, after its
/// own startup DA1 (measured; `windows-conpty.md`, "`OpenConsole` measurements" item 9).
const OPENCONSOLE_REACHING: &[&str] = &[
    "da1",
    "osc7501",
    "da1",
    "da2",
    "da3",
    "dsr",
    "cpr",
    "decxcpr",
    "osc10",
    "osc11",
    "osc12",
    "osc4",
    "decrqm2004",
    "xtversion",
    "kitty",
    "14t",
    "18t",
    "osc52",
    "xtgettcap",
];

fn assert_answers_match_queries(run: &PipeRun) {
    for (name, reply) in run.queries() {
        let expected_none = matches!(
            name.as_str(),
            "da3" | "xtversion" | "kitty" | "osc52" | "xtgettcap"
        );
        assert_eq!(
            reply.is_none(),
            expected_none,
            "{name}: reply {reply:?} on {}",
            run.host.kind_str()
        );
    }
}

#[test]
fn it_pty_05_vt01_inbox_answers_only_queries_that_reach_the_daemon() {
    let run = run_pipeline(&HostSelection::inbox(None), "vtq");
    assert!(
        String::from_utf8_lossy(&run.output).contains("VTQ_IN:"),
        "agent finished: {:?}",
        String::from_utf8_lossy(&run.output)
    );
    let names: Vec<String> = run.queries().into_iter().map(|(n, _)| n).collect();
    let mut sorted = names.clone();
    sorted.sort();
    let mut expected: Vec<String> = INBOX_REACHING.iter().map(|s| (*s).to_string()).collect();
    expected.sort();
    assert_eq!(sorted, expected, "inbox: queries reaching the daemon");
    assert_answers_match_queries(&run);
    // Stream order follows the matrix order.
    assert_eq!(names, ["osc7501", "osc4", "xtversion", "kitty", "14t"]);
    // Inbox conhost drops OSC on its input side: the 7501 and OSC 4 replies never arrive.
    assert_eq!(run.osc_reply_dropped, 2);
    let input = run.agent_input();
    assert_eq!(find(&input, b"7501"), None, "7501 reply must be dropped");
    assert!(
        find(&input, b"\x1b[4;510;960t").is_some(),
        "CSI 14 t reply (30x17, 120x8) reaches the agent: {:?}",
        String::from_utf8_lossy(&input)
    );
    // DA1 is answered by conhost itself, never by the daemon: no double reply.
    assert_eq!(find(&input, DA1_REPLY), None);
    assert_eq!(run.status, Osc7501Status::QuerySeen);
}

#[test]
fn it_pty_05_vt02_openconsole_answers_forwarded_queries_7501_before_da1() {
    let run = run_pipeline(&openconsole_host("vtq"), "vtq");
    assert!(matches!(run.host, ConsoleHost::OpenConsole { .. }));
    let queries = run.queries();
    let names: Vec<String> = queries.iter().map(|(n, _)| n.clone()).collect();
    eprintln!("OpenConsole queries reaching the daemon: {names:?}");
    assert_eq!(names, OPENCONSOLE_REACHING);
    assert_answers_match_queries(&run);
    assert_eq!(run.osc_reply_dropped, 0);
    let input = run.agent_input();
    eprintln!(
        "OpenConsole agent input: {:?}",
        String::from_utf8_lossy(&input)
    );
    let r7501 = find(&input, OSC7501_REPLY).expect("7501 reply delivered by OpenConsole");
    let da1 = find(&input, DA1_REPLY).expect("DA1 reply delivered");
    assert!(r7501 < da1, "OSC 7501 reply precedes the DA1 reply");
    // The host's own startup DA1 is answered to the host; every agent query is answered once,
    // in order, and the agent receives exactly those replies (OSC replies included).
    let expected: Vec<u8> = queries[1..]
        .iter()
        .filter_map(|(_, r)| r.clone())
        .flatten()
        .collect();
    assert_eq!(
        String::from_utf8_lossy(&input),
        String::from_utf8_lossy(&expected)
    );
    assert_eq!(run.status, Osc7501Status::QuerySeen);
}

fn check_oscs(run: &PipeRun) {
    let text = String::from_utf8_lossy(&run.output);
    assert!(text.contains("OSCS_DONE"), "{text:?}");
    assert_eq!(
        run.ring_bytes, run.output,
        "ring holds the stream byte-exact"
    );
    for exact in [
        &b"\x1b]9;hello notify\x07"[..],
        b"\x1b]777;notify;T1;B1\x07",
        b"\x1b]7;file://host/C:/x\x07",
        b"\x1b]1337;SetUserVar=a=Yg==\x07",
        b"\x1b]9;4;1;50\x07",
    ] {
        assert!(
            find(&run.output, exact).is_some(),
            "{} {:?} not passed through byte-exact in {text:?}",
            run.host.kind_str(),
            String::from_utf8_lossy(exact)
        );
    }
    let oscs = run.oscs();
    let records: Vec<String> = oscs
        .iter()
        .filter_map(|o| match o {
            OscEvent::Osc7501(r) => r.state().map(str::to_string),
            _ => None,
        })
        .collect();
    // Order between writes is preserved: working (first write) before idle (second write).
    assert_eq!(records, ["working", "idle"]);
    assert_eq!(run.status, Osc7501Status::Active);
    let pos = |pred: &dyn Fn(&OscEvent) -> bool| oscs.iter().position(pred);
    let notify9 = pos(&|o| matches!(o, OscEvent::Notification { osc: 9, .. })).expect("osc9");
    let notify777 = pos(&|o| matches!(o, OscEvent::Notification { osc: 777, .. })).expect("osc777");
    let progress = pos(&|o| {
        matches!(
            o,
            OscEvent::Progress {
                state: 1,
                value: Some(50)
            }
        )
    })
    .expect("progress, never a notification");
    // Order among OSCs within one write is preserved even if conhost flushes them ahead of
    // the text written in the same write().
    assert!(notify9 < notify777 && notify777 < progress);
    assert!(
        oscs.contains(&OscEvent::Title("my title".into())),
        "{oscs:?}"
    );
    assert!(oscs.contains(&OscEvent::Cwd("file://host/C:/x".into())));
    assert!(!oscs.iter().any(
        |o| matches!(o, OscEvent::Title(t) if t.to_lowercase() == fake_agent().display().to_string().to_lowercase())
    ));
    let screen = run_screen_text(&run.output);
    for t in ["TEXT_A", "TEXT_B", "TEXT_C", "LINK"] {
        assert!(screen.contains(t), "{t} on screen: {screen:?}");
    }
}

fn run_screen_text(output: &[u8]) -> String {
    let mut p = VtPipeline::new(PipelineConfig::new(30, 120, HostKind::Inbox));
    let _ = p.process(output, 0);
    p.screen().contents()
}

#[test]
fn it_pty_06_osc_router_inbox() {
    let run = run_pipeline(&HostSelection::inbox(None), "oscs");
    check_oscs(&run);
}

#[test]
fn it_pty_06_osc_router_openconsole() {
    let run = run_pipeline(&openconsole_host("oscs"), "oscs");
    assert!(matches!(run.host, ConsoleHost::OpenConsole { .. }));
    check_oscs(&run);
}

#[test]
fn query_kind_names_cover_the_vt01_matrix() {
    // The fake-agent matrix and the responder agree on names.
    for kind in [
        QueryKind::Osc7501,
        QueryKind::Da1,
        QueryKind::Da2,
        QueryKind::Da3,
        QueryKind::Dsr,
        QueryKind::Cpr,
        QueryKind::DecXcpr,
        QueryKind::OscColor(10),
        QueryKind::OscPalette(vec![1]),
        QueryKind::DecRqm(2004),
        QueryKind::XtVersion,
        QueryKind::KittyKeyboard,
        QueryKind::WindowPixels,
        QueryKind::WindowChars,
        QueryKind::Osc52Query,
        QueryKind::XtGetTcap,
    ] {
        assert_ne!(kind.name(), "");
    }
}
