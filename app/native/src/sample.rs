//! Sample data for the design scenes and the tests. Compiled out of release builds.

use std::collections::HashMap;

use serde_json::{Value, json};

use crate::daemon::Stream;
use crate::inventory::Stock;
use crate::model::Model;
use crate::pane::{Mode, Pane};
use crate::wsl::Distro;

const MINUTE: i64 = 60_000;

pub fn model(now: i64) -> Model {
    Model {
        daemon: Some("Daemon 0.1.0 running".into()),
        sessions: parse(sessions(now)),
        approvals: parse(approvals(now)),
        quota: parse(quota(now)),
        profiles: parse(profiles(now)),
        agents: parse(agents()),
        distros: distros(),
        handoffs: parse(handoffs(now)),
        panes: panes(),
        config: config(),
        config_path: Some(r"C:\Users\sam\AppData\Local\Switchbay\config.toml".into()),
        info: info(now),
        ..Model::default()
    }
}

/// The daemon's settings as they are before a person changes any.
pub fn config() -> Value {
    serde_json::to_value(sb_config::SwitchbayConfig::default()).expect("settings")
}

fn info(now: i64) -> Value {
    json!({
        "daemonVersion": "0.1.0", "protocolVersion": 1, "pid": 4242,
        "startedAt": now - 95 * MINUTE, "dataDir": r"C:\Users\sam\AppData\Local\Switchbay",
        "logDir": r"C:\Users\sam\AppData\Local\Switchbay\logs",
        "dbPath": r"C:\Users\sam\AppData\Local\Switchbay\switchbay.db",
        "liveSessions": 7, "clients": 1, "pipe": r"\\.\pipe\switchbay-S-1-5-21-1",
        "consoleHost": "OpenConsole 1.25.261109001",
        "checks": { "SC-H01": "pass", "SC-H02": "pass", "SC-C11": "fallback" },
    })
}

/// What the last scan of the agents found.
pub fn stock(now: i64) -> Stock {
    let shared =
        |notes: Value, readers: Value| json!({ "visibleTo": readers, "visibleNote": notes });
    let rules = json!({
        "kind": "instruction_file", "name": "AGENTS.md", "scope": "project",
        "path": r"C:\work\switchbay\AGENTS.md", "origin": "file",
        "details": shared(
            json!({ "gemini": "Only when context.fileName lists it" }),
            json!({ "claude": "no", "codex": "yes", "gemini": "conditional", "agy": "yes" }),
        ),
    });
    let skill = json!({
        "kind": "skill", "name": "review-notes", "scope": "user",
        "path": r"C:\Users\sam\.agents\skills\review-notes\SKILL.md", "origin": "file",
        "details": shared(
            json!({}),
            json!({ "claude": "no", "codex": "yes", "gemini": "yes", "agy": "yes" }),
        ),
    });
    let server = |name: &str, status: &str, command: &str| {
        json!({
            "kind": "mcp_server", "name": name, "scope": "user", "status": status,
            "origin": "claude mcp list", "details": { "command": command },
        })
    };
    let of = |agent: &str, items: Value, errors: Value| {
        json!({
            "snapshotId": format!("inv_{agent}"), "agent": agent, "profileId": "prf_default",
            "repoPath": r"C:\work\switchbay", "takenAt": now - 4 * MINUTE, "items": items,
            "errors": errors,
        })
    };
    let hook = json!({
        "kind": "hook", "name": "PreToolUse", "scope": "project", "enabled": true,
        "origin": ".claude/settings.json", "details": { "command": "cargo fmt --check", "count": 2 },
    });
    let claude = json!([
        server(
            "github",
            "connected",
            "npx -y @modelcontextprotocol/server-github"
        ),
        server("postgres", "needs sign-in", "postgres-mcp --read-only"),
        hook,
    ]);
    let failed = json!([{ "origin": "gemini mcp list", "message": "The command took too long." }]);
    Stock {
        snapshots: parse(json!([
            of("claude", claude, json!([])),
            of("codex", json!([&rules, &skill]), json!([])),
            of("gemini", json!([&rules, &skill]), failed),
            of("agy", json!([&rules]), json!([])),
        ])),
        ..Stock::default()
    }
}

/// How the agents of a profile are signed in.
pub fn signed() -> Vec<sb_protocol::AuthStatus> {
    parse(json!([
        { "agent": "claude", "state": "signed_in", "method": "claude.ai" },
        { "agent": "codex", "state": "signed_out" },
        { "agent": "gemini", "state": "unknown", "note": "Gemini CLI has no command that tells." },
    ]))
}

pub fn footprints(now: i64) -> Vec<sb_protocol::FootprintResult> {
    parse(json!([{
        "checkId": "fpc_1", "profileId": "prf_default", "at": now - 12 * MINUTE,
        "baselineAt": now - 95 * MINUTE, "verdict": "pass", "filesChecked": 38,
        "changes": [{
            "path": r"C:\Users\sam\.codex\config.toml", "change": "modified",
            "attribution": "agent_or_user",
        }],
    }]))
}

fn distros() -> Vec<Distro> {
    let guest = json!({ "home": r"\\wsl.localhost\Ubuntu\home\sam", "agents": agents() });
    let distro = |name: &str, guest| Distro {
        name: name.into(),
        guest,
        ..Distro::default()
    };
    vec![distro("Ubuntu", Some(parse(guest))), distro("Debian", None)]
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

fn handoffs(now: i64) -> Value {
    let handoff = |n: i64, from: &str, by: &str, to: Option<&str>, target: &str, status: &str| {
        let minutes = |m: i64| now - m * MINUTE;
        let launched = matches!(status, "launched" | "completed" | "failed");
        json!({
            "handoffId": format!("hnd_{n}"), "sourceSessionId": from, "sourceAgent": by,
            "targetSessionId": to, "targetAgent": target, "targetProfileId": "prf_default",
            "reason": if n == 2 { "limit_hit" } else { "manual" }, "status": status,
            "worktreePath": r"C:\work\switchbay", "branch": "fix/pipe-flake", "dirtyCount": n % 3,
            "packageDir": r"C:\data\handoffs", "launchPrompt": "Read the handoff package.",
            "summaryRequested": false, "summaryCaptured": n == 1, "createdAt": minutes(n * 40),
            "launchedAt": launched.then(|| minutes(n * 40 - 2)),
            "error": (status == "failed").then_some("The agent ended before it read the package."),
        })
    };
    json!([
        handoff(1, "ses_01", "claude", None, "codex", "ready"),
        handoff(2, "ses_06", "agy", Some("ses_04"), "gemini", "launched"),
        handoff(3, "ses_08", "claude", Some("ses_02"), "codex", "completed"),
        handoff(4, "ses_09", "claude", None, "codex", "failed"),
    ])
}

/// What the daemon answers for a session's timeline.
pub fn timeline(now: i64) -> Value {
    let events = [
        (
            "approval_requested",
            "hook",
            "Write crates/sb-ipc/tests/pipe.rs",
        ),
        ("tool_done", "hook", "Read crates/sb-ipc/src/server.rs"),
        (
            "tool_failed",
            "hook",
            "cargo test -p sb-ipc --test pipe: 1 of 6 failed",
        ),
        (
            "prompt",
            "hook",
            "the pipe test fails about one run in twenty on CI, find out why",
        ),
        (
            "session_start",
            "daemon",
            "Claude Code 2.1.118 started in switchbay",
        ),
    ];
    let events = (0..)
        .zip(events)
        .map(|(n, (kind, source, summary)): (i64, _)| {
            json!({
                "eventId": 100 - n, "sessionId": "ses_01", "at": now - n * 2 * MINUTE,
                "kind": kind, "source": source, "summary": summary,
            })
        });
    json!({ "events": events.collect::<Vec<_>>(), "hasMore": true })
}

pub fn banners() -> Vec<sb_protocol::DaemonNoticeNotification> {
    parse(json!([{
        "level": "warn", "code": "handoff_limit_hit", "sessionId": "ses_06",
        "message": "Investigate OOM reached its limit. Another agent can go on with the task.",
    }]))
}

pub fn release() -> crate::updates::Release {
    crate::updates::Release {
        version: "0.3.0".into(),
        notes: "Sessions start faster, and the inbox keeps its place.".into(),
        url: String::new(),
        signature: String::new(),
    }
}

/// How a session ended that ran when the daemon stopped.
pub fn lost() -> sb_protocol::SessionExitInfo {
    parse(json!({ "code": null, "reason": "daemon_lost", "at": 1 }))
}

/// What the daemon answers when a handoff is prepared.
pub fn draft(now: i64) -> Value {
    let mut draft = handoffs(now)[0].take();
    draft["dirtyCount"] = 2.into();
    let preview = "# Handoff: Fix flaky pipe test\n\n## Goal\nFind out why the pipe test fails about \
        one run in twenty on CI.\n\n## Done\n- The client gives up after 500 ms, the server waits up \
        to 2 s.\n\n## Next step\nRaise the client's limit above the server's retry.\n";
    json!({ "handoff": draft, "preview": preview })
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
