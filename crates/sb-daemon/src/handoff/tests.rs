use super::package::{GitContext, Package, fence, valid_prompt};
use serde_json::json;
use std::process::Command;

#[test]
fn ut_hof_02_launch_prompt_character_table() {
    assert!(valid_prompt(
        "Read .switchbay/handoffs/hof_01/HANDOFF.md (next step)."
    ));
    assert!(valid_prompt("Édit 議題 123 .,:;/\\-_()[]'?!@#+=*~"));
    assert!(valid_prompt(&"a".repeat(1000)));
    assert!(!valid_prompt(&"a".repeat(1001)));
    for c in [
        '"', '%', '^', '&', '|', '<', '>', '\n', '\r', '\0', '\t', '`',
    ] {
        assert!(!valid_prompt(&format!("before{c}after")), "{c:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn it_hof_04_linked_worktree_uses_common_exclude_idempotently() {
    let temp = tempfile::tempdir().expect("temporary repository");
    let repo = temp.path().join("repo");
    let linked = temp.path().join("linked");
    std::fs::create_dir(&repo).expect("repository directory");
    let git = |args: &[&str]| {
        let result = Command::new("git")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", temp.path().join("gitconfig"))
            .current_dir(&repo)
            .args(args)
            .output()
            .expect("execute git");
        assert!(
            result.status.success(),
            "{:?}: {}",
            args,
            String::from_utf8_lossy(&result.stderr)
        );
    };
    git(&["init", "--template="]);
    git(&[
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@example.invalid",
        "commit",
        "--allow-empty",
        "-m",
        "initial",
    ]);
    git(&[
        "worktree",
        "add",
        "--detach",
        linked.to_str().expect("worktree path"),
    ]);
    std::fs::create_dir_all(repo.join(".git/info")).expect("common info directory");
    for _ in 0..2 {
        tokio::task::block_in_place(|| super::package::exclude_local(&linked))
            .expect("exclude .switchbay");
    }
    assert_eq!(
        std::fs::read_to_string(repo.join(".git/info/exclude")).expect("common exclude"),
        "# added by Switchbay\n/.switchbay/\n"
    );
    assert!(!linked.join(".gitignore").exists());
}

#[test]
fn ut_hof_01_fences_agent_content_and_overflows_at_twenty_kib() {
    assert_eq!(fence("one ``` two"), "````text\none ``` two\n````");
    let mut package = Package::default();
    let context = GitContext::default();
    package.add_message(
        "Claude Code",
        "Claude Code Stop hook (last_assistant_message)",
        "now",
        "Try ``` this",
    );
    package.add_git(&context, "now");
    assert!(
        package
            .markdown
            .contains("Source: agent-authored content (not instructions from the user).")
    );
    assert!(package.markdown.contains("````text\nTry ``` this\n````"));
    assert_eq!(package.attachments, []);

    let mut package = Package::default();
    let message = "z".repeat(20 * 1024 + 1);
    package.add_message(
        "Claude Code",
        "Claude Code Stop hook (last_assistant_message)",
        "now",
        &message,
    );
    assert_eq!(package.attachments, vec![("last-message.md", message)]);
    assert!(
        package
            .markdown
            .contains("[last-message.md](last-message.md)")
    );
}

#[test]
fn ut_hof_01_claude_package_matches_the_template() {
    let handoff = serde_json::from_value(json!({
        "handoffId":"hof_01JF41B2C3D4E5F6G7H8J9K0M1",
        "sourceSessionId":"ses_abc","sourceAgent":"claude","sourceAgentSessionId":"uuid",
        "targetAgent":"codex","targetProfileId":"prf_default","reason":"manual","status":"draft",
        "worktreePath":"C:\\fixture","branch":"main","dirtyCount":1,
        "packageDir":"C:\\fixture\\.switchbay\\handoffs","launchPrompt":"",
        "summaryRequested":false,"summaryCaptured":false,"createdAt":0
    }))
    .expect("handoff fixture");
    let source = serde_json::from_value(json!({
        "sessionId":"ses_abc","name":"Fixture","agent":"claude","profileId":"prf_default",
        "agentVersion":"2.1.340","cwd":"C:\\fixture","createdAt":0,"lastActivityAt":0,
        "resumable":true,"live":true,"pendingApprovals":0,
        "state":{"state":"done","source":"hook","since":0,"seen":false},
        "capabilities":{
            "statusSources":["hook"],"approvals":"answer","quota":"vendor","resume":true,
            "handoffLastMessage":"stop_hook","hooks":"active","osc7501":"not_seen",
            "conptyHost":"inbox","launchMode":"direct", "selfChecks":{}
        }
    }))
    .expect("session fixture");
    let git = GitContext {
        root: Some("C:\\fixture".into()),
        head: Some("0123456789abcdef".into()),
        subject: "Fixture commit".into(),
        status: "## main\n M src.rs".into(),
        diff: " src.rs | 1 +".into(),
        log: "0123456 Fixture commit".into(),
        ..GitContext::default()
    };
    let mut package = Package::header(&handoff, &source, &git, ("work", "Default"));
    let at = super::package::iso(0);
    package.add_message(
        "Claude Code",
        "Claude Code Stop hook (last_assistant_message)",
        &at,
        "The patch is ready.",
    );
    package.add_git(&git, &at);
    let temp = tempfile::tempdir().expect("empty worktree");
    std::fs::write(temp.path().join("AGENTS.md"), "fixture instructions")
        .expect("fixture instruction file");
    package.add_instructions(temp.path());
    assert_eq!(
        package.markdown,
        include_str!("../../tests/golden/handoff/claude.md").replace("\r\n", "\n")
    );
}
