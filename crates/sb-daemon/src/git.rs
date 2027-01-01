//! Read-only Git metadata for visible sessions (FR-208).

use std::ffi::OsStr;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use sb_protocol::{WorktreeCreatedBy, WorktreeInfo};
use tokio::process::Command;

pub(crate) const POLL_PERIOD: Duration = Duration::from_secs(5);

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct GitInfo {
    pub repo_root: String,
    pub branch: Option<String>,
    pub head: Option<String>,
    pub dirty_count: u32,
    pub linked_worktree: Option<WorktreeInfo>,
}

pub(crate) async fn collect(cwd: &Path) -> Option<GitInfo> {
    collect_with(OsStr::new("git"), cwd).await
}

async fn collect_with(executable: &OsStr, cwd: &Path) -> Option<GitInfo> {
    tokio::time::timeout(POLL_PERIOD, async {
        let root = query(executable, cwd, &["rev-parse", "--show-toplevel"]).await?;
        let root = String::from_utf8(root).ok()?;
        let root = root.trim_end_matches(['\n', '\r']).replace('/', "\\");
        let repo_root = crate::wsl::native(cwd, root);
        let linked_worktree = if Path::new(&repo_root).join(".git").is_file() {
            crate::worktree::list(Path::new(&repo_root))
                .await
                .into_iter()
                .find(|item| {
                    !item.is_main
                        && !item.prunable
                        && crate::worktree::same_path(&item.path, &repo_root)
                })
                .map(|item| WorktreeInfo {
                    path: item.path,
                    name: item.branch,
                    created_by: WorktreeCreatedBy::Existing,
                    is_main: false,
                })
        } else {
            None
        };
        let status = query(
            executable,
            cwd,
            &[
                "status",
                "--porcelain=v2",
                "--branch",
                "-z",
                "--untracked-files=all",
            ],
        )
        .await?;
        let mut result = GitInfo {
            repo_root,
            branch: None,
            head: None,
            dirty_count: 0,
            linked_worktree,
        };
        let mut records = status.split(|byte| *byte == 0);
        while let Some(record) = records.next() {
            if let Some(branch) = record.strip_prefix(b"# branch.head ") {
                if branch != b"(detached)" {
                    result.branch = Some(String::from_utf8_lossy(branch).into_owned());
                }
            } else if let Some(head) = record.strip_prefix(b"# branch.oid ") {
                if head != b"(initial)" {
                    result.head = Some(String::from_utf8_lossy(head).into_owned());
                }
            } else if matches!(record.first(), Some(b'1' | b'2' | b'u' | b'?')) {
                result.dirty_count = result.dirty_count.saturating_add(1);
                if record.first() == Some(&b'2') {
                    // A type-2 rename/copy record puts the original path after its first NUL.
                    records.next();
                }
            }
        }
        Some(result)
    })
    .await
    .ok()
    .flatten()
}

pub(crate) async fn query(executable: &OsStr, cwd: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let mut command = if let Some(place) = crate::wsl::Place::of(cwd) {
        // The distribution's own Git: Windows Git distrusts files it owns and reads them slowly.
        let mut command = Command::new(crate::wsl::exe());
        command.args(place.exec(&["env", "GIT_OPTIONAL_LOCKS=0", "git"]));
        command
    } else {
        let mut command = Command::new(executable);
        command.current_dir(cwd);
        command
    };
    #[cfg(windows)]
    command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    let output = command
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_COMMON_DIR")
        .args(["-c", "core.fsmonitor=false"])
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .output()
        .await
        .ok()?;
    output.status.success().then_some(output.stdout)
}

#[cfg(test)]
#[path = "git_tests.rs"]
mod tests;
