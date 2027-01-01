//! Sample data for the design scenes and the tests. Compiled out of release builds.

use std::collections::HashMap;

use serde_json::{Value, json};

use crate::daemon::Stream;
use crate::model::Model;
use crate::pane::{Mode, Pane};

const MINUTE: i64 = 60_000;

pub fn model(now: i64) -> Model {
    Model {
        daemon: Some("Daemon 0.1.0 running".into()),
        sessions: parse(sessions(now)),
        approvals: parse(approvals(now)),
        quota: parse(quota(now)),
        profiles: parse(profiles(now)),
        agents: parse(agents()),
        panes: panes(),
        ..Model::default()
    }
}

fn agents() -> Value {
    let agent = |id: &str, name: &str, version: Option<&str>, supported: &str| {
        json!({
            "agent": id, "displayName": name, "version": version, "minVersion": "1.0.0",
            "supported": supported, "capabilities": {}, "capabilityText": {},
        })
    };
    let mut shell = agent("generic", "PowerShell", None, "yes");
    shell["presetId"] = "powershell".into();
    json!([
        agent("claude", "Claude Code", Some("2.1.118"), "yes"),
        agent("codex", "Codex CLI", Some("0.125.0"), "yes"),
        agent("agy", "Antigravity CLI", Some("1.0.1"), "degraded"),
        agent("gemini", "Gemini CLI", None, "not_installed"),
        shell,
    ])
}

fn sessions(now: i64) -> Value {
    let minutes = |n: i64| now - n * MINUTE;
    let session = |n: i64,
                   name: &str,
                   agent: &str,
                   profile: &str,
                   repo: &str,
                   branch: &str,
                   state: &str,
                   detail: Option<&str>| {
        let since = if n == 2 { 1 } else { n * 3 };
        let cwd = format!(r"C:\work\{repo}");
        json!({
            "sessionId": format!("ses_{n:02}"), "name": name, "agent": agent,
            "profileId": profile, "cwd": cwd, "repoRoot": cwd, "branch": branch,
            "dirtyCount": if n == 5 { 42 } else { n % 4 },
            "state": {
                "state": state, "source": "hook", "since": minutes(since), "detail": detail,
                "seen": state != "needsYou" && state != "done",
            },
            "createdAt": minutes(90 + n), "lastActivityAt": minutes(n), "resumable": true,
            "live": state != "exited", "pendingApprovals": i32::from(state == "needsYou"),
            "capabilities": {
                "statusSources": ["hook"], "approvals": "answer", "quota": "vendor",
                "resume": true, "handoffLastMessage": "stop_hook", "hooks": "active",
                "osc7501": "active", "conptyHost": "openconsole", "launchMode": "direct",
                "selfChecks": {},
            },
        })
    };
    let ended = |n: i64, name: &str, agent: &str| {
        session(
            n,
            name,
            agent,
            "prf_default",
            "web-app",
            "main",
            "exited",
            None,
        )
    };
    #[rustfmt::skip]
    let list = json!([
        session(1, "Fix flaky pipe test", "claude", "prf_default", "switchbay", "fix/pipe-flake", "needsYou", Some("Write needs approval")),
        session(2, "Refactor store writer", "codex", "prf_codex2", "switchbay", "refactor/writer", "needsYou", Some("Command needs approval")),
        session(3, "Draft release notes", "claude", "prf_default", "switchbay", "main", "idle", None),
        session(4, "API pagination", "gemini", "prf_default", "billing-api", "feat/pagination", "working", None),
        session(5, "Migrate to vitest", "claude", "prf_work", "web-app", "chore/vitest", "done", Some("Finished: 42 files changed")),
        session(6, "Investigate OOM", "agy", "prf_default", "billing-api", "main", "error", Some("Rate limit reached")),
        session(7, "Trust prompt", "codex", "prf_default", "web-app", "main", "starting", None),
        ended(8, "Old spike", "claude"),
        ended(9, "Add retry to uploader", "claude"),
        ended(10, "Tidy CI cache keys", "codex"),
        ended(11, "Rename config keys", "claude"),
        ended(12, "Write migration guide", "codex"),
        ended(13, "Profile cold start", "claude"),
    ]);
    list
}

fn quota(now: i64) -> Value {
    let window = |id: &str, used: i64, length: i64, resets_in: i64| {
        json!({
            "id": id, "usedPercent": used, "windowMinutes": length,
            "resetsAt": now + resets_in * MINUTE,
        })
    };
    let entry = |agent: &str, profile: &str, status: &str, source: &str, windows: Value| {
        json!({
            "agent": agent, "profileId": profile, "status": status, "source": source,
            "windows": windows, "observedAt": now - 4000,
        })
    };
    let mut gemini = entry("gemini", "prf_default", "unknown", "none", json!([]));
    gemini["unknownReason"] = "Shown only when its daily limit is reached".into();
    #[rustfmt::skip]
    let list = json!([
        entry("claude", "prf_default", "warn", "claude_statusline", json!([window("five_hour", 78, 300, 132), window("seven_day", 41, 10_080, 4896)])),
        entry("claude", "prf_work", "ok", "claude_statusline", json!([window("five_hour", 12, 300, 132), window("seven_day", 8, 10_080, 4896)])),
        entry("codex", "prf_codex2", "ok", "codex_app_server", json!([window("five_hour", 33, 300, 132)])),
        entry("agy", "prf_default", "limit", "agy_usage", json!([window("five_hour", 100, 300, 36)])),
        gemini,
    ]);
    list
}

fn approvals(now: i64) -> Value {
    json!([
        {
            "approvalId": "apr_1", "sessionId": "ses_01", "agent": "claude",
            "channel": "claude_hook", "kind": "file_change", "toolName": "Write",
            "input": {
                "file_path": "crates/sb-ipc/tests/pipe.rs",
                "content": "use std::time::Duration;\n\n/// Longer than the server's own retry, so a busy runner still connects.\nconst CONNECT: Duration = Duration::from_secs(5);\n",
            },
            "cwd": r"C:\work\switchbay",
            "options": ["allow_once", "allow_session", "deny", "deny_with_message"],
            "status": "pending", "createdAt": now - MINUTE, "expiresAt": now + 19_000,
        },
        {
            "approvalId": "apr_2", "sessionId": "ses_02", "agent": "codex",
            "channel": "codex_app_server", "kind": "command", "toolName": "shell",
            "input": { "command": "cargo test -p sb-store --no-fail-fast" },
            "cwd": r"C:\work\switchbay",
            "options": ["allow_once", "allow_session", "deny", "cancel_turn"],
            "status": "pending", "createdAt": now - MINUTE,
        },
    ])
}

fn profiles(now: i64) -> Value {
    json!([
        { "profileId": "prf_default", "name": "Default", "color": "#5b8def", "isDefault": true, "createdAt": now },
        { "profileId": "prf_work", "name": "Work", "color": "#e0833b", "isDefault": false, "createdAt": now },
        { "profileId": "prf_codex2", "name": "Codex 2", "color": "#38b583", "isDefault": false, "createdAt": now },
    ])
}

fn parse<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("sample data matches the protocol")
}

fn panes() -> HashMap<String, Pane> {
    SCREENS
        .iter()
        .zip(1..)
        .map(|((session, lines), id)| {
            let mut pane = Pane::new(Mode::Live, (140, 26), 0);
            pane.open(Stream { id, generation: 1 });
            // One packet of terminal output, numbered 0.
            let mut packet = vec![0x10, 0, 0, 0, 0, 0, 0, 0, 0];
            packet.extend(lines.join("\r\n").bytes());
            pane.take(&packet);
            ((*session).to_string(), pane)
        })
        .collect()
}

const SCREENS: &[(&str, &[&str])] = &[
    (
        "ses_01",
        &[
            "\x1b[2m>\x1b[0m the pipe test fails about one run in twenty on CI, find out why",
            "",
            "I'll run it in a loop first, to see it fail here.",
            "",
            "\x1b[32m●\x1b[0m \x1b[1mBash\x1b[0m(cargo test -p sb-ipc --test pipe)",
            "  └ running 6 tests",
            "    test accepts_two_clients ... \x1b[32mok\x1b[0m",
            "    test rejects_an_unknown_client ... \x1b[32mok\x1b[0m",
            "    test reconnects_after_a_restart ... \x1b[31mFAILED\x1b[0m",
            "    \x1b[2m+ 3 more\x1b[0m",
            "",
            "The client gives up after 500 ms, but the server waits up to 2 s before it",
            "opens the pipe again. The test only passes when the runner is quick.",
            "",
            "\x1b[32m●\x1b[0m \x1b[1mRead\x1b[0m(crates/sb-ipc/src/server.rs)",
            "  └ 214 lines",
            "",
            "\x1b[33m●\x1b[0m \x1b[1mWrite\x1b[0m(crates/sb-ipc/tests/pipe.rs)",
            "  └ \x1b[33mWaiting for approval\x1b[0m",
            "",
            "\x1b[2m>\x1b[0m ",
        ],
    ),
    (
        "ses_02",
        &[
            "\x1b[1mMoved the batch writer behind one channel.\x1b[0m",
            "",
            "\x1b[36m•\x1b[0m Edited \x1b[36mcrates/sb-store/src/writer.rs\x1b[0m \x1b[32m+84\x1b[0m \x1b[31m-131\x1b[0m",
            "\x1b[36m•\x1b[0m Edited \x1b[36mcrates/sb-store/src/lib.rs\x1b[0m \x1b[32m+6\x1b[0m \x1b[31m-19\x1b[0m",
            "",
            "Next: run the store tests.",
            "\x1b[2m$\x1b[0m cargo test -p sb-store --no-fail-fast",
            "\x1b[33mWaiting for approval\x1b[0m",
        ],
    ),
    (
        "ses_03",
        &[
            "The notes cover the four user-visible changes since 0.1.0.",
            "",
            "Two entries still need a decision from you:",
            "  1. Is the quota badge worth its own heading?",
            "  2. Should the installer size be listed?",
            "",
            "\x1b[2m>\x1b[0m ",
        ],
    ),
    (
        "ses_04",
        &[
            "\x1b[34m✦\x1b[0m Adding cursor parameters to the invoice list.",
            "",
            "\x1b[32m✓\x1b[0m ReadFile  src/routes/invoices.ts",
            "\x1b[32m✓\x1b[0m Edit      src/routes/invoices.ts",
            "\x1b[32m✓\x1b[0m Edit      src/db/invoices.ts",
            "\x1b[33m○\x1b[0m Shell     npm test -- invoices",
            "",
            "\x1b[2mRunning for 41 s\x1b[0m",
        ],
    ),
    (
        "ses_05",
        &[
            " \x1b[32m✓\x1b[0m test/upload.test.ts (18)",
            " \x1b[32m✓\x1b[0m test/session.test.ts (31)",
            " \x1b[32m✓\x1b[0m test/router.test.ts (24)",
            "",
            " Test Files  \x1b[32m42 passed\x1b[0m (42)",
            "      Tests  \x1b[32m318 passed\x1b[0m (318)",
            "",
            "All suites run on vitest now. 42 files changed.",
        ],
    ),
    (
        "ses_06",
        &[
            "Heap grows by about 40 MB for each export job.",
            "The job list keeps a reference to every finished buffer.",
            "",
            "\x1b[31mRate limit reached.\x1b[0m",
            "Try again in 36 minutes.",
        ],
    ),
    ("ses_07", &["Do you trust the files in this folder?"]),
];
