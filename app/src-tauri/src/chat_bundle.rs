//! "Copy project context for chat" (09 §14): one block of text describing the focused session's
//! git project, for the user to paste into the Claude or `ChatGPT` window.
//!
//! Switchbay never sends it anywhere. It reads only files git tracks (so `.gitignore` is honoured),
//! skips anything that looks like a secret, redacts what it does include with the same redactor as
//! the rest of Switchbay (12 §5.2), and stops at a size budget.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use sb_store::redact::Redactor;
use serde::Serialize;

/// About 15 000 tokens at four characters per token.
const BUDGET_CHARS: usize = 60_000;
/// Files larger than this are listed but not included.
const MAX_FILE_BYTES: u64 = 48 * 1024;
const MAX_TREE_LINES: usize = 300;
const MAX_DIFF_CHARS: usize = 10_000;

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Bundle {
    pub text: String,
    pub files_included: usize,
    pub files_skipped: usize,
    pub approx_tokens: usize,
    pub truncated: bool,
    pub project: String,
}

fn git(root: &Path, args: &[&str]) -> Option<String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

const NAMES: &[&str] = &[
    ".npmrc",
    ".netrc",
    "auth.json",
    "id_rsa",
    "id_ed25519",
    "id_ecdsa",
    "id_dsa",
    "package-lock.json",
    "pnpm-lock.yaml",
    "yarn.lock",
    "cargo.lock",
];

const SUFFIXES: &[&str] = &[
    ".pem",
    ".key",
    ".p12",
    ".pfx",
    ".kdbx",
    ".sqlite",
    ".sqlite3",
    ".db",
    ".keystore",
    ".jks",
    ".min.js",
    ".map",
    ".lock",
];

/// Names that may hold secrets or are never useful to a chat. Matched on the lower-cased path.
fn excluded(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let name = lower.rsplit('/').next().unwrap_or(&lower);
    name == ".env"
        || name.starts_with(".env.")
        || NAMES.contains(&name)
        || name.contains("secret")
        || name.contains("credential")
        || name.contains("token")
        || SUFFIXES.iter().any(|s| name.ends_with(s))
        || lower.starts_with("node_modules/")
        || lower.contains("/node_modules/")
}

/// Lower rank is included first: changed files, then top-level docs, then shallow small files.
fn rank(path: &str, changed: bool, size: u64) -> (u8, usize, u64) {
    let lower = path.to_ascii_lowercase();
    let top_doc = !path.contains('/')
        && (lower.starts_with("readme")
            || lower == "agents.md"
            || std::path::Path::new(&lower)
                .extension()
                .is_some_and(|e| e == "toml"));
    let tier = if changed {
        0
    } else if top_doc {
        1
    } else {
        2
    };
    (tier, path.matches('/').count(), size)
}

fn read_text(path: &Path) -> Option<String> {
    let meta = path.metadata().ok()?;
    if !meta.is_file() || meta.len() > MAX_FILE_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    if bytes.contains(&0) {
        return None;
    }
    String::from_utf8(bytes).ok()
}

fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut cut: String = text.chars().take(max).collect();
    cut.push_str("\n… (cut)");
    cut
}

/// Builds the context block for the git project containing `cwd`.
///
/// # Errors
/// `cwd` is not inside a git repository, or git is not available.
pub fn build(cwd: &Path, budget: usize) -> Result<Bundle, String> {
    let top = git(cwd, &["rev-parse", "--show-toplevel"])
        .ok_or("This folder is not a git project (or git is not installed).")?;
    let root = PathBuf::from(top.trim());
    let project = root.file_name().map_or_else(
        || "project".to_owned(),
        |n| n.to_string_lossy().into_owned(),
    );
    let redactor = Redactor::default();

    let tracked: Vec<String> = git(&root, &["ls-files", "-z"])
        .unwrap_or_default()
        .split('\0')
        .filter(|p| !p.is_empty())
        .map(str::to_owned)
        .collect();
    let status = git(&root, &["status", "--porcelain=v1", "-z"]).unwrap_or_default();
    let changed: Vec<String> = status
        .split('\0')
        .filter(|entry| entry.len() > 3)
        .map(|entry| entry[3..].to_owned())
        .collect();
    let branch = git(&root, &["rev-parse", "--abbrev-ref", "HEAD"]).unwrap_or_default();
    let head = git(&root, &["log", "-1", "--format=%h %s"]).unwrap_or_default();
    let stat = git(&root, &["diff", "HEAD", "--stat"]).unwrap_or_default();
    let diff = git(&root, &["diff", "HEAD", "--no-color", "--unified=2"]).unwrap_or_default();

    let mut out = String::new();
    let _ = write!(out, "# Project context: {project}\n\n");
    let _ = write!(
        out,
        "Branch: {}\nLast commit: {}\nUncommitted changes: {}\n\n",
        branch.trim(),
        head.trim(),
        if changed.is_empty() {
            "none".to_owned()
        } else {
            format!("{} files", changed.len())
        }
    );
    out.push_str("This is a read-only snapshot copied by the user. Files marked (cut) or not shown were left out for size or because they may hold secrets.\n\n");

    out.push_str("## Files\n\n```\n");
    for path in tracked.iter().take(MAX_TREE_LINES) {
        out.push_str(path);
        out.push('\n');
    }
    if tracked.len() > MAX_TREE_LINES {
        let _ = writeln!(out, "… and {} more", tracked.len() - MAX_TREE_LINES);
    }
    out.push_str("```\n\n");

    if !changed.is_empty() {
        out.push_str("## Uncommitted changes\n\n```\n");
        out.push_str(stat.trim());
        out.push_str("\n```\n\n````diff\n");
        out.push_str(&truncate_chars(&redactor.redact(&diff), MAX_DIFF_CHARS));
        out.push_str("\n````\n\n");
    }

    let mut candidates: Vec<(String, bool, u64)> = tracked
        .iter()
        .filter(|p| !excluded(p))
        .map(|p| {
            let size = root.join(p).metadata().map_or(u64::MAX, |m| m.len());
            (p.clone(), changed.contains(p), size)
        })
        .collect();
    candidates.sort_by_key(|(p, c, s)| rank(p, *c, *s));

    out.push_str("## File contents\n\n");
    let (mut included, mut skipped, mut truncated) = (0usize, 0usize, false);
    for (path, _, _) in &candidates {
        let Some(body) = read_text(&root.join(path)) else {
            skipped += 1;
            continue;
        };
        let block = format!(
            "### {path}\n\n````\n{}\n````\n\n",
            redactor.redact(body.trim_end())
        );
        if out.len() + block.len() > budget {
            truncated = true;
            skipped += 1;
            continue;
        }
        out.push_str(&block);
        included += 1;
    }
    skipped += tracked.len().saturating_sub(candidates.len());
    if truncated {
        out.push_str("(More files exist than fit; ask for any file by name.)\n");
    }
    let approx_tokens = out.chars().count().div_ceil(4);
    Ok(Bundle {
        text: out,
        files_included: included,
        files_skipped: skipped,
        approx_tokens,
        truncated,
        project,
    })
}

/// Builds the context block for the project containing `cwd` (the focused session's folder).
///
/// # Errors
/// `cwd` is not inside a git repository, or the work could not run.
#[tauri::command]
pub async fn build_chat_bundle(cwd: String) -> Result<Bundle, String> {
    tauri::async_runtime::spawn_blocking(move || build(Path::new(&cwd), BUDGET_CHARS))
        .await
        .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(dir: &Path, args: &[&str]) {
        let ok = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .status()
            .expect("git")
            .success();
        assert!(ok, "git {args:?}");
    }

    fn repo() -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("temp");
        let p = dir.path();
        run(p, &["init", "-q"]);
        run(p, &["config", "user.email", "t@example.com"]);
        run(p, &["config", "user.name", "t"]);
        std::fs::write(p.join("README.md"), "# demo\n").expect("write");
        std::fs::create_dir_all(p.join("src")).expect("dir");
        std::fs::write(p.join("src/main.rs"), "fn main() {}\n").expect("write");
        std::fs::write(p.join(".env"), "API_KEY=hunter2\n").expect("write");
        std::fs::write(
            p.join("key.pem"),
            "-----BEGIN PRIVATE KEY-----\nabc\n-----END PRIVATE KEY-----\n",
        )
        .expect("write");
        std::fs::write(p.join("blob.bin"), [0u8, 1, 2, 3]).expect("write");
        std::fs::write(p.join(".gitignore"), "ignored.txt\n").expect("write");
        std::fs::write(p.join("ignored.txt"), "never\n").expect("write");
        run(p, &["add", "-A", "-f", ".env", "key.pem"]);
        run(p, &["add", "-A"]);
        run(p, &["commit", "-q", "-m", "init"]);
        dir
    }

    #[test]
    fn includes_project_files_and_leaves_out_secrets_binaries_and_ignored_files() {
        let dir = repo();
        let b = build(dir.path(), BUDGET_CHARS).expect("bundle");
        assert!(b.text.contains("### README.md"));
        assert!(b.text.contains("fn main() {}"));
        assert!(
            !b.text.contains("hunter2"),
            "the .env file is tracked but must not appear"
        );
        assert!(!b.text.contains("BEGIN PRIVATE KEY"));
        assert!(
            !b.text.contains("### ignored.txt"),
            "ignored files are not read"
        );
        assert!(b.files_skipped >= 3, "env, key and binary file are skipped");
    }

    #[test]
    fn redacts_secret_values_inside_included_files() {
        let dir = repo();
        let secret = "sk-ant-abcdefghijklmnopqrstuvwxyz0123456789";
        std::fs::write(
            dir.path().join("src/main.rs"),
            format!("const K: &str = \"{secret}\";\n"),
        )
        .expect("write");
        let b = build(dir.path(), BUDGET_CHARS).expect("bundle");
        assert!(!b.text.contains(secret));
        assert!(b.text.contains("redacted"));
    }

    #[test]
    fn changed_files_come_first_and_the_budget_is_respected() {
        let dir = repo();
        for i in 0..40 {
            std::fs::write(dir.path().join(format!("f{i}.txt")), "x".repeat(2_000)).expect("write");
        }
        run(dir.path(), &["add", "-A"]);
        run(dir.path(), &["commit", "-q", "-m", "files"]);
        std::fs::write(dir.path().join("src/main.rs"), "fn changed() {}\n").expect("edit");
        let b = build(dir.path(), 6_000).expect("bundle");
        assert!(b.truncated);
        assert!(
            b.text.len() < 9_000,
            "stays near the budget, got {}",
            b.text.len()
        );
        assert!(
            b.text.contains("fn changed() {}"),
            "the edited file is included first"
        );
        assert!(b.text.contains("## Uncommitted changes"));
    }

    #[test]
    fn refuses_a_folder_that_is_not_a_git_project() {
        let dir = tempfile::tempdir().expect("temp");
        assert!(build(dir.path(), BUDGET_CHARS).is_err());
    }

    #[test]
    fn secret_looking_names_are_excluded() {
        for p in [
            ".env",
            ".env.local",
            "a/b/.env",
            "id_rsa",
            "x/server.pem",
            "my_secrets.json",
            "creds/credentials.json",
            "Cargo.lock",
            "node_modules/a/b.js",
        ] {
            assert!(excluded(p), "{p}");
        }
        for p in [
            "README.md",
            "src/main.rs",
            "docs/envelope.md",
            "environment.ts",
        ] {
            assert!(!excluded(p), "{p}");
        }
    }
}
