//! Git worktree listing and per-run discovery (11 §5).

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use sb_protocol::{WorktreeCreatedBy, WorktreeEntry, WorktreeInfo};

const QUERY_TIMEOUT: Duration = Duration::from_secs(3);
const DISCOVERY_TIMEOUT: Duration = Duration::from_secs(30);
const POLL_INTERVAL: Duration = Duration::from_secs(2);

pub(crate) async fn list(cwd: &Path) -> Vec<WorktreeEntry> {
    let output = tokio::time::timeout(
        QUERY_TIMEOUT,
        crate::git::query(
            OsStr::new("git"),
            cwd,
            &["worktree", "list", "--porcelain", "-z"],
        ),
    )
    .await
    .ok()
    .flatten()
    .unwrap_or_default();
    let mut trees = parse_worktrees(&output);
    for tree in &mut trees {
        tree.path = crate::wsl::native(cwd, std::mem::take(&mut tree.path));
    }
    trees
}

pub(crate) async fn valid_branch(cwd: &Path, name: &str) -> bool {
    let branch = format!("worktree-{name}");
    tokio::time::timeout(
        QUERY_TIMEOUT,
        crate::git::query(
            OsStr::new("git"),
            cwd,
            &["check-ref-format", "--branch", &branch],
        ),
    )
    .await
    .is_ok_and(|result| result.is_some())
}

pub(crate) fn same_path(left: &str, right: &str) -> bool {
    let key = |path: &str| {
        path.trim_start_matches(r"\\?\")
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_lowercase()
    };
    key(left) == key(right)
}

pub(crate) struct Discovery {
    pub(crate) root: PathBuf,
    name: String,
    pub(crate) next: Option<Instant>,
    pub(crate) deadline: Instant,
    known: Vec<WorktreeEntry>,
    expected: Expected,
}

pub(crate) enum Expected {
    Claude(PathBuf),
    Codex(Option<PathBuf>),
}

impl Discovery {
    pub(crate) fn target_exists(&self) -> bool {
        matches!(&self.expected, Expected::Claude(path) if path.symlink_metadata().is_ok())
    }

    pub(crate) fn new(
        root: PathBuf,
        name: String,
        known: Vec<WorktreeEntry>,
        expected: Expected,
    ) -> Self {
        let now = Instant::now();
        Self {
            root,
            name,
            next: Some(now),
            deadline: now + DISCOVERY_TIMEOUT,
            known,
            expected,
        }
    }

    pub(crate) fn finish_poll(
        &mut self,
        entries: Vec<WorktreeEntry>,
        now: Instant,
    ) -> Option<WorktreeInfo> {
        self.next = Some(now + POLL_INTERVAL);
        let mut candidates = entries.into_iter().filter(|item| {
            !item.is_main
                && !item.prunable
                && !self
                    .known
                    .iter()
                    .any(|old| same_path(&old.path, &item.path))
        });
        let tree = match &self.expected {
            Expected::Claude(path) => {
                candidates.find(|item| same_path(&item.path, &path.to_string_lossy()))
            }
            Expected::Codex(home) => {
                let matches: Vec<_> = candidates.collect();
                let expected = matches.iter().find(|item| {
                    let path = Path::new(&item.path);
                    item.branch.is_none()
                        && path.file_name() == self.root.file_name()
                        && home.as_ref().is_some_and(|home| {
                            path.ancestors().any(|ancestor| {
                                same_path(&ancestor.to_string_lossy(), &home.to_string_lossy())
                            })
                        })
                });
                expected
                    .or_else(|| (matches.len() == 1).then(|| &matches[0]))
                    .cloned()
            }
        }?;
        Some(WorktreeInfo {
            path: tree.path,
            name: Some(self.name.clone()),
            created_by: WorktreeCreatedBy::AgentFlag,
            is_main: false,
        })
    }
}

fn parse_worktrees(bytes: &[u8]) -> Vec<WorktreeEntry> {
    let mut worktrees: Vec<WorktreeEntry> = Vec::new();
    for record in bytes
        .split(|byte| *byte == 0)
        .filter_map(|line| std::str::from_utf8(line).ok())
    {
        if let Some(path) = record.strip_prefix("worktree ") {
            worktrees.push(WorktreeEntry {
                path: path.replace('/', "\\"),
                branch: None,
                head: String::new(),
                is_main: worktrees.is_empty(),
                locked: false,
                prunable: false,
                dirty_count: None,
            });
        } else if let Some(tree) = worktrees.last_mut() {
            if let Some(head) = record.strip_prefix("HEAD ") {
                head.clone_into(&mut tree.head);
            } else if let Some(branch) = record.strip_prefix("branch refs/heads/") {
                tree.branch = Some(branch.to_owned());
            } else if record == "locked" || record.starts_with("locked ") {
                tree.locked = true;
            } else if record == "prunable" || record.starts_with("prunable ") {
                tree.prunable = true;
            }
        }
    }
    worktrees.retain(|tree| !tree.head.is_empty());
    worktrees
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_linked_and_detached_worktrees_without_shell_quoting() {
        let output = b"worktree C:/src/shop\0HEAD 012\0branch refs/heads/main\0\0worktree C:/src/shop fix\0HEAD 123\0detached\0locked locked by user\0\0";
        let trees = parse_worktrees(output);
        assert_eq!(trees[0].branch.as_deref(), Some("main"));
        assert!(trees[0].is_main);
        assert_eq!(trees[1].path, "C:\\src\\shop fix");
        assert_eq!(trees[1].branch, None);
        assert!(trees[1].locked);
    }

    #[tokio::test]
    async fn discovers_an_agent_created_worktree_in_a_temp_repo() {
        // Long form of the temp dir: hosted runners use an 8.3 short name (`RUNNER~1`).
        let temp = tempfile::Builder::new()
            .tempdir_in(sb_pty::winenv::normalize_path(&std::env::temp_dir()))
            .expect("repo fixture");
        let repo = temp.path().join("repo");
        std::fs::create_dir(&repo).expect("repo directory");
        let run = |args: &[&str]| {
            assert!(
                std::process::Command::new("git")
                    .current_dir(&repo)
                    .args(args)
                    .status()
                    .expect("git")
                    .success()
            );
        };
        run(&["init", "-q"]);
        run(&[
            "-c",
            "user.name=Switchbay Test",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "--allow-empty",
            "-qm",
            "initial",
        ]);
        let target = repo.join(".claude").join("worktrees").join("fixture");
        let mut discovery = Discovery::new(
            repo.clone(),
            "fixture".into(),
            list(&repo).await,
            Expected::Claude(target.clone()),
        );
        assert!(
            discovery
                .finish_poll(list(&repo).await, Instant::now())
                .is_none()
        );
        assert!(valid_branch(&repo, "fixture").await);
        assert!(!valid_branch(&repo, "a..b").await);
        run(&[
            "worktree",
            "add",
            "-qb",
            "worktree-fixture",
            target.to_str().expect("UTF-8 test path"),
        ]);
        let found = discovery
            .finish_poll(list(&repo).await, Instant::now())
            .expect("new worktree");
        assert!(same_path(&found.path, &target.to_string_lossy()));
        assert_eq!(found.created_by, WorktreeCreatedBy::AgentFlag);
        let linked = crate::git::collect(&target)
            .await
            .and_then(|git| git.linked_worktree)
            .expect("linked worktree metadata");
        assert_eq!(linked.created_by, WorktreeCreatedBy::Existing);
        assert_eq!(linked.name.as_deref(), Some("worktree-fixture"));
    }
}
