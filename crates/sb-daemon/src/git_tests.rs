use std::ffi::OsStr;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

use super::collect_with;

fn git(cwd: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args([
            "-c",
            "user.name=Switchbay test",
            "-c",
            "user.email=test@example.invalid",
        ])
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", cwd.join("no-global-config"))
        .current_dir(cwd)
        .args(args)
        .output()
        .expect("run git CLI");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .expect("git UTF-8 output")
        .trim_end()
        .to_owned()
}

#[tokio::test]
async fn branch_head_and_dirty_count_from_real_git() {
    let repo = TempDir::new().expect("isolated test repo");
    let root = repo.path();
    git(root, &["init", "-b", "main"]);
    std::fs::write(root.join("tracked"), "one").expect("create tracked file");
    git(root, &["add", "tracked"]);
    git(root, &["commit", "-m", "initial"]);
    let head = git(root, &["rev-parse", "HEAD"]);
    let executable = OsStr::new("git");
    let clean = collect_with(executable, root)
        .await
        .expect("read clean repo");
    assert_eq!(clean.branch.as_deref(), Some("main"));
    assert_eq!(clean.head.as_deref(), Some(head.as_str()));
    assert_eq!(clean.dirty_count, 0);

    std::fs::write(root.join("tracked"), "two").expect("modify tracked file");
    std::fs::write(root.join("untracked"), "new").expect("add an untracked file");
    let dirty = collect_with(executable, root)
        .await
        .expect("read dirty repo");
    assert_eq!(dirty.dirty_count, 2);
    assert_eq!(dirty.head, clean.head);

    git(root, &["checkout", "--detach"]);
    let detached = collect_with(executable, root)
        .await
        .expect("read detached repo");
    assert_eq!(detached.branch, None);
    assert_eq!(detached.head, clean.head);
    assert_eq!(detached.dirty_count, 2);
}

#[tokio::test]
async fn missing_git_or_non_repo_is_unavailable() {
    let folder = TempDir::new().expect("isolated non-repo directory");
    let missing = folder.path().join("git-is-missing.exe");
    assert!(
        collect_with(missing.as_os_str(), folder.path())
            .await
            .is_none()
    );
    assert!(
        collect_with(OsStr::new("git"), folder.path())
            .await
            .is_none()
    );
}
