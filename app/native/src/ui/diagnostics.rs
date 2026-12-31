//! What runs here, whether agent settings were left alone, and which self-checks passed.

use std::fmt::Write;

use rune::{El, LiveRegion, col, icon, row, text};
use sb_protocol::{
    AgentInfo, AgentSupport, FootprintAttribution, FootprintChangeKind, FootprintResult,
    FootprintVerdict, SelfCheckStatus,
};

use super::form::{item, select, switch};
use super::parts::{Look, button, enabled, facts, muted, titled, trouble};
use super::{Page, icons, tile};
use crate::app::App;
use crate::diagnostics::{Check, checks};
use crate::model::ago;
use crate::theme::{BODY, LABEL, MONO, Theme};
use crate::updates::Update;

pub fn tiles(app: &App, page: &Page) -> Vec<El> {
    vec![
        about(app, page),
        agents(app, page),
        footprint(app, page),
        self_checks(app, page),
        report(app, page),
    ]
}

fn about(app: &App, page: &Page) -> El {
    let t = &page.t;
    let info = &app.model.info;
    let started = info["startedAt"].as_i64().map(|at| ago(page.now - at));
    let version = Some(env!("CARGO_PKG_VERSION").to_owned());
    let lines = [
        ("Window", version),
        ("Daemon", app.model.about("daemonVersion")),
        ("Started", started),
        ("Process", app.model.about("pid")),
        ("Protocol", app.model.about("protocolVersion")),
        ("Console host", app.model.about("consoleHost")),
        ("Pipe", app.model.about("pipe")),
        ("Data", app.model.about("dataDir")),
        ("Logs", app.model.about("logDir")),
    ];
    let lines = lines
        .into_iter()
        .filter_map(|(name, value)| Some((name.to_owned(), value?)));
    let upgrade = info["pendingUpgrade"]["installedVersion"].as_str();
    let upgrade = upgrade.map(|version| {
        let words = format!("Version {version} is installed. It starts once no session is live.");
        text(words).font(BODY).color(t.text).wrap()
    });
    tile(t)
        .gap(16.0)
        .child(titled(t, "About", ""))
        .child(facts(t, lines))
        .children(upgrade)
        .child(newer(app, page))
}

/// What is known about newer versions, and the way to one.
fn newer(app: &App, page: &Page) -> El {
    let t = &page.t;
    let busy = matches!(app.update, Update::Checking | Update::Installing(_));
    let (words, notes) = match &app.update {
        _ if !app.checks_updates() => ("Checking for updates is off in the settings.".into(), None),
        Update::Unknown => ("Not checked for updates yet.".into(), None),
        Update::Checking => ("Looking for a newer version.".into(), None),
        Update::Latest => ("This is the latest version.".into(), None),
        Update::Unreachable(why) => (format!("No update information. {why}"), None),
        Update::Ready(new) => (
            format!("Version {} is available.", new.version),
            Some(new.notes.clone()),
        ),
        Update::Installing(new) => (format!("Downloading version {}.", new.version), None),
    };
    let action = if matches!(app.update, Update::Ready(_)) {
        button(t, "about-install", "Install", &Look::Primary, |app, _| {
            app.install_update();
        })
    } else {
        let check = button(t, "about-check", "Check now", &Look::Secondary, |app, _| {
            app.check_update();
        });
        enabled(check, app.checks_updates() && !busy).busy(busy)
    };
    let words = text(words).font(BODY).color(t.text).wrap();
    let line = row()
        .w_full()
        .gaps(12.0, 24.0)
        .flex_wrap()
        .center_y()
        .child(words.live_region(LiveRegion::Polite).w(260.0).grow(1.0))
        .child(action);
    let notes = notes.filter(|notes| !notes.trim().is_empty());
    let notes = notes.map(|notes| {
        let notes = text(notes).font(BODY).color(t.muted);
        notes.wrap().wrap_anywhere().max_lines(12)
    });
    col().w_full().gap(8.0).child(line).children(notes)
}

/// A tile's title with what can be done beside it.
fn head(t: &Theme, title: &str, blurb: &str, action: El) -> El {
    row()
        .w_full()
        .gaps(12.0, 24.0)
        .flex_wrap()
        .center_y()
        .child(titled(t, title, blurb).w(260.0).grow(1.0))
        .child(action)
}

fn agents(app: &App, page: &Page) -> El {
    let t = &page.t;
    let looking = app.checkup.looking;
    let words = if looking { "Looking" } else { "Look again" };
    let again = button(t, "agents-again", words, &Look::Secondary, |app, _| {
        app.find_agents();
    });
    let lines = app.model.agents.iter().map(|a| agent(t, a));
    tile(t)
        .gap(16.0)
        .child(head(
            t,
            "Agents on this computer",
            "",
            enabled(again, !looking),
        ))
        .child(col().w_full().gap(12.0).children(lines))
}

fn agent(t: &Theme, agent: &AgentInfo) -> El {
    let standing = match agent.supported {
        AgentSupport::Yes => "Ready".to_owned(),
        AgentSupport::Degraded => "Works with limits".into(),
        AgentSupport::No => format!("Needs version {} or later", agent.min_version),
        AgentSupport::NotInstalled => "Not installed".into(),
    };
    let version = agent.version.as_ref().map(|v| format!("version {v}"));
    let about: Vec<_> = [Some(standing), version].into_iter().flatten().collect();
    let path = agent.path.as_ref();
    let path = path.map(|path| muted(t, path).selectable(true).wrap_anywhere());
    let name = text(agent.display_name.clone()).font(LABEL).color(t.text);
    let line = row()
        .w_full()
        .gaps(4.0, 16.0)
        .flex_wrap()
        .justify_between()
        .child(name.wrap())
        .child(muted(t, about.join(", ")).wrap());
    col().w_full().gap(4.0).child(line).children(path)
}

fn footprint(app: &App, page: &Page) -> El {
    let t = &page.t;
    let state = &app.checkup;
    let own = app.checked_profile();
    let profiles = app.model.profiles.iter();
    let profiles = profiles.map(|p| item(p.profile_id.clone(), p.name.clone()));
    let profile = select(
        app,
        page,
        ("footprint-profile", "Profile"),
        profiles.collect(),
        (Some(&own.to_owned()), "Default"),
        |app, profile, _| app.checkup.profile = Some(profile),
    );
    let baseline = button(
        t,
        "footprint-baseline",
        "Remember files",
        &Look::Quiet,
        |app, _| app.footprint("footprint.baseline"),
    );
    let words = if state.hashing {
        "Checking"
    } else {
        "Check now"
    };
    let check = button(t, "footprint-check", words, &Look::Secondary, |app, _| {
        app.footprint("footprint.check");
    });
    let line = row()
        .w_full()
        .gap(8.0)
        .flex_wrap()
        .center_y()
        .child(profile.w(200.0))
        .child(enabled(check, !state.hashing))
        .child(enabled(baseline, !state.hashing));
    let result = state.results.iter().find(|r| r.profile_id == own);
    let result = match result {
        Some(result) => outcome(t, result, page.now),
        None => muted(
            t,
            "Nothing checked yet. Remember the files first, check later.",
        )
        .wrap(),
    };
    tile(t)
        .gap(16.0)
        .child(titled(
            t,
            "Agent settings left alone",
            "Remembers a fingerprint of the agents' settings files and shows later whether \
             Switchbay changed any. Sign-in files and conversations are never opened.",
        ))
        .child(line)
        .child(result)
        .children(state.error.as_ref().map(|why| trouble(t, why)))
}

fn outcome(t: &Theme, result: &FootprintResult, now: i64) -> El {
    let (glyph, ink, words) = match result.verdict {
        FootprintVerdict::Pass => (&icons::CIRCLE_CHECK, t.success, "Switchbay changed nothing"),
        FootprintVerdict::Fail => (
            &icons::TRIANGLE_ALERT,
            t.danger,
            "Switchbay changed agent settings",
        ),
        FootprintVerdict::NoBaseline => (
            &icons::CIRCLE_HELP,
            t.muted,
            "Nothing to compare with. Remember the files first.",
        ),
    };
    let verdict = text(words).role("status").font(LABEL).color(t.text);
    let verdict = row()
        .w_full()
        .gap(8.0)
        .child(icon(glyph, 16.0).color(ink).a11y_hidden())
        .child(verdict.shrink().wrap());
    let mut about = format!(
        "{} files checked {}",
        result.files_checked,
        ago(now - result.at)
    );
    let changes = result.changes.iter();
    let own = changes.filter(|c| c.attribution == FootprintAttribution::Switchbay);
    let own = own.map(|change| {
        let what = match change.change {
            FootprintChangeKind::Added => "Added",
            FootprintChangeKind::Modified => "Changed",
            FootprintChangeKind::Removed => "Removed",
        };
        let lines = change.fingerprints.iter().flatten();
        let lines = lines.map(|f| {
            text(format!("{}: {}", f.line, f.text))
                .font(MONO)
                .color(t.muted)
                .wrap()
        });
        let path = format!("{what} {}", change.path);
        col()
            .w_full()
            .gap(4.0)
            .child(
                text(path)
                    .font(BODY)
                    .color(t.text)
                    .selectable(true)
                    .wrap_anywhere(),
            )
            .children(lines)
    });
    let changes = result.changes.iter();
    let others = changes.filter(|c| c.attribution == FootprintAttribution::AgentOrUser);
    let others = others.count();
    if others > 0 {
        let _ = write!(about, ". You or an agent changed {others}.");
    }
    col()
        .w_full()
        .gap(4.0)
        .child(verdict)
        .child(muted(t, about).wrap())
        .children(own)
}

fn self_checks(app: &App, page: &Page) -> El {
    let t = &page.t;
    let all = checks();
    let ended = |check: &Check| app.model.outcome(&check.id);
    let count = |status| all.iter().filter(|c| ended(c) == status).count();
    let summary = format!(
        "{} passed, {} on a fallback, {} not run yet",
        count(Some(SelfCheckStatus::Pass)),
        count(Some(SelfCheckStatus::Fallback)),
        count(None)
    );
    let every = app.checkup.every_check;
    let shown = all
        .iter()
        .filter(|check| every || ended(check) == Some(SelfCheckStatus::Fallback));
    let rows = shown.map(|check| {
        let status = match ended(check) {
            Some(SelfCheckStatus::Pass) => "Passed",
            Some(SelfCheckStatus::Fallback) => "On a fallback",
            _ => "Not run yet",
        };
        let name = text(check.about.clone()).font(LABEL).color(t.text);
        let what = (status == "On a fallback").then(|| muted(t, &check.text).wrap());
        let line = row()
            .w_full()
            .gap(16.0)
            .child(name.grow(1.0).min_w(0.0).wrap())
            .child(muted(t, status).nowrap());
        col()
            .w_full()
            .gap(4.0)
            .child(line)
            .children(what)
            .child(muted(t, &check.id))
    });
    tile(t)
        .gap(16.0)
        .child(titled(t, "Self-checks", &summary))
        .child(col().w_full().gap(16.0).children(rows))
        .child(switch(
            t,
            "checks-every",
            "Show every check",
            None,
            every,
            |app, on, _| app.checkup.every_check = on,
        ))
}

fn report(app: &App, page: &Page) -> El {
    let t = &page.t;
    let state = &app.checkup;
    let words = if state.collecting {
        "Collecting"
    } else {
        "Copy report"
    };
    let copy = button(t, "report-copy", words, &Look::Secondary, |app, _| {
        app.copy_report();
    });
    tile(t)
        .gap(16.0)
        .child(titled(
            t,
            "Report for support",
            "Versions and checks as text for a bug report. It goes to the clipboard and nowhere \
             else.",
        ))
        .child(switch(
            t,
            "report-logs",
            "Include recent log lines",
            None,
            state.logs,
            |app, on, _| app.checkup.logs = on,
        ))
        .child(switch(
            t,
            "report-settings",
            "Include Switchbay's settings",
            None,
            state.settings,
            |app, on, _| app.checkup.settings = on,
        ))
        .child(row().child(enabled(copy, !state.collecting)))
}
