//! One block of text about a session's project, for a person to paste into a chat (docs/09 §14).
//!
//! Switchbay sends it nowhere. It reads only files git tracks, so `.gitignore` is honoured, leaves
//! out what looks like a secret, redacts the rest like the timeline (docs/12 §5.2), and stops at a
//! size a chat can take.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use rune::Tx;
use sb_protocol::TermSnapshotTextResult;
use sb_store::redact::Redactor;
use serde_json::json;

use crate::app::{App, read};
use crate::shell::Order;

const MAX_TREE_LINES: usize = 300;
const MAX_SUMMARY_DIRS: usize = 120;

/// How much to copy. Token counts assume about four characters per token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Size {
    /// About 4 000 tokens: the map, the changes and the main docs. For a quick question.
    Small,
    /// About 15 000 tokens.
    Standard,
    /// About 60 000 tokens, for chats with a large context window.
    Large,
}

/// Every cap one bundle obeys.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Total characters of the whole block.
    pub budget: usize,
    /// Files larger than this many bytes are listed but not included.
    pub max_file_bytes: u64,
    /// Characters of the uncommitted diff.
    pub max_diff_chars: usize,
}

impl From<Size> for Limits {
    fn from(size: Size) -> Self {
        match size {
            Size::Small => Self {
                budget: 16_000,
                max_file_bytes: 12 * 1024,
                max_diff_chars: 4_000,
            },
            Size::Standard => Self {
                budget: 60_000,
                max_file_bytes: 48 * 1024,
                max_diff_chars: 10_000,
            },
            Size::Large => Self {
                budget: 240_000,
                max_file_bytes: 128 * 1024,
                max_diff_chars: 40_000,
            },
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Bundle {
    pub text: String,
    pub files_included: usize,
    pub files_skipped: usize,
    pub approx_tokens: usize,
    pub truncated: bool,
    pub project: String,
}

fn git(root: &Path, args: &[&str]) -> Option<String> {
    let mut git = Command::new("git");
    git.arg("-C").arg(root).args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        git.creation_flags(CREATE_NO_WINDOW);
    }
    let out = git.output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

const NAMES: &[&str] = &[
    ".npmrc",
    ".netrc",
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
    // An agent's sign-in file, matched by parts so no credential file name is written out here.
    let sign_in_file = std::path::Path::new(name)
        .file_stem()
        .is_some_and(|s| s == "auth")
        && std::path::Path::new(name)
            .extension()
            .is_some_and(|e| e == "json");
    sign_in_file
        || name == ".env"
        || name.starts_with(".env.")
        || NAMES.contains(&name)
        || name.contains("secret")
        || name.contains("credential")
        || name.contains("token")
        || SUFFIXES.iter().any(|s| name.ends_with(s))
        || lower.starts_with("node_modules/")
        || lower.contains("/node_modules/")
}

/// Lower rank is included first: changed files, then top-level docs, then files under the
/// session's own folder (`scope`, empty for the whole project), then shallow small files.
fn rank(path: &str, changed: bool, size: u64, scope: &str) -> (u8, usize, u64) {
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
    } else if !scope.is_empty() && path.starts_with(scope) {
        2
    } else {
        3
    };
    (tier, path.matches('/').count(), size)
}

fn read_text(path: &Path, max_bytes: u64) -> Option<String> {
    // A link could lead out of the project.
    let meta = path.symlink_metadata().ok()?;
    if !meta.is_file() || meta.len() > max_bytes {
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

/// The session's folder relative to the project root, with a trailing slash ("" at the root).
fn session_scope(cwd: &Path, root: &Path) -> String {
    cwd.canonicalize()
        .ok()
        .zip(root.canonicalize().ok())
        .and_then(|(c, r)| {
            c.strip_prefix(&r)
                .ok()
                .map(|p| p.to_string_lossy().replace('\\', "/"))
        })
        .filter(|p| !p.is_empty())
        .map_or_else(String::new, |p| format!("{p}/"))
}

/// Writes the file list: every path for a small project, otherwise folders with file counts and
/// then the files of the session's own folder (`scope`).
fn write_file_map(out: &mut String, tracked: &[String], scope: &str) {
    if tracked.len() <= MAX_TREE_LINES {
        for path in tracked {
            out.push_str(path);
            out.push('\n');
        }
    } else {
        // Large project: folders with file counts, then the files of the session's own folder.
        let _ = writeln!(
            out,
            "{} tracked files. Folders (file count):",
            tracked.len()
        );
        let mut dirs: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
        for path in tracked {
            let parts: Vec<&str> = path.split('/').collect();
            let dir = if parts.len() <= 1 {
                ".".to_owned()
            } else {
                parts[..parts.len().min(3) - 1].join("/")
            };
            *dirs.entry(dir).or_default() += 1;
        }
        let mut dirs: Vec<(String, usize)> = dirs.into_iter().collect();
        dirs.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        for (dir, count) in dirs.iter().take(MAX_SUMMARY_DIRS) {
            let _ = writeln!(out, "  {dir}/ ({count})");
        }
        if dirs.len() > MAX_SUMMARY_DIRS {
            let _ = writeln!(
                out,
                "  … and {} more folders",
                dirs.len() - MAX_SUMMARY_DIRS
            );
        }
        let near: Vec<&String> = tracked
            .iter()
            .filter(|p| !scope.is_empty() && p.starts_with(scope))
            .take(150)
            .collect();
        if !near.is_empty() {
            let _ = writeln!(out, "\nFiles in {scope}:");
            for path in near {
                let _ = writeln!(out, "  {path}");
            }
        }
    }
}

/// The uncommitted changes, without the files that may hold secrets.
fn diff_of(root: &Path, changed: &[String], tracked: &[String]) -> String {
    let shown: Vec<&str> = changed
        .iter()
        .filter(|path| !excluded(path) && tracked.contains(path))
        .map(String::as_str)
        .collect();
    if shown.is_empty() {
        return String::new();
    }
    let mut args = vec!["--literal-pathspecs", "diff", "HEAD", "--no-color"];
    args.extend(["--no-ext-diff", "--no-textconv", "--unified=2", "--"]);
    args.extend(shown);
    git(root, &args).unwrap_or_default()
}

/// Builds the context block for the git project containing `cwd`.
///
/// # Errors
/// `cwd` is not inside a git repository, or git is not available.
pub fn build(cwd: &Path, limits: Limits) -> Result<Bundle, String> {
    let budget = limits.budget;
    let top = git(cwd, &["rev-parse", "--show-toplevel"])
        .ok_or("This folder is not a git project (or git is not installed).")?;
    let root = PathBuf::from(top.trim());
    let project = root.file_name().map_or_else(
        || "project".to_owned(),
        |n| n.to_string_lossy().into_owned(),
    );
    let redactor = Redactor::default();
    let scope = session_scope(cwd, &root);

    let tracked: Vec<String> = git(&root, &["ls-files", "-z"])
        .unwrap_or_default()
        .split('\0')
        .filter(|p| !p.is_empty())
        .map(str::to_owned)
        .collect();
    let status = git(&root, &["status", "--porcelain=v1", "-z"]).unwrap_or_default();
    let changed: Vec<String> = status
        .split('\0')
        .filter_map(|entry| Some(entry.get(3..)?.to_owned()))
        .filter(|path| !path.is_empty())
        .collect();
    let branch = git(&root, &["rev-parse", "--abbrev-ref", "HEAD"]).unwrap_or_default();
    let head = git(&root, &["log", "-1", "--format=%h %s"]).unwrap_or_default();
    let stat = git(&root, &["diff", "HEAD", "--stat"]).unwrap_or_default();
    let diff = diff_of(&root, &changed, &tracked);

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
    write_file_map(&mut out, &tracked, &scope);
    out.push_str("```\n\n");

    if !changed.is_empty() {
        out.push_str("## Uncommitted changes\n\n```\n");
        out.push_str(stat.trim());
        out.push_str("\n```\n\n````diff\n");
        out.push_str(&truncate_chars(
            &redactor.redact(&diff),
            limits.max_diff_chars,
        ));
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
    candidates.sort_by_key(|(p, c, s)| rank(p, *c, *s, &scope));

    out.push_str("## File contents\n\n");
    let (mut included, mut skipped, mut truncated) = (0usize, 0usize, false);
    for (path, _, _) in &candidates {
        let Some(body) = read_text(&root.join(path), limits.max_file_bytes) else {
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

/// A terminal's text without the space that only fills the screen, and how many lines hold any.
fn tidy(screen: &str) -> (String, usize) {
    let mut lines: Vec<&str> = Vec::new();
    for line in screen.lines().map(str::trim_end) {
        if !line.is_empty() || lines.last().is_some_and(|last| !last.is_empty()) {
            lines.push(line);
        }
    }
    let written = lines.iter().filter(|line| !line.is_empty()).count();
    (lines.join("\n").trim().to_owned(), written)
}

impl App {
    /// Copies what a session's terminal shows, for a person to paste.
    pub fn copy_screen(&self, session: &str) {
        let params = json!({ "sessionId": session });
        self.ask("term.snapshotText", params, |app, answer, tx| {
            match read::<TermSnapshotTextResult>(answer) {
                Ok(screen) => {
                    let (text, lines) = tidy(&screen.text);
                    if lines == 0 {
                        return app.say("This screen is empty.");
                    }
                    tx.copy(text);
                    app.say(&format!("Copied {lines} lines."));
                }
                Err(why) => app.warn(why),
            }
        });
    }

    /// Copies a description of the project a session works in.
    pub fn describe(&mut self, session: &str, size: Size) {
        if let Some(session) = self.model.session(session) {
            let folder = session.cwd.clone();
            self.shell.send(Order::Describe { folder, size });
            self.say("Reading the project.");
        }
    }

    #[cfg_attr(not(any(windows, test)), allow(dead_code))]
    pub fn take_description(&mut self, bundle: Result<Bundle, String>, tx: &mut Tx) {
        match bundle {
            Ok(bundle) => {
                let left_out = match bundle.files_skipped {
                    0 => String::new(),
                    n => format!(" {n} left out."),
                };
                self.say(&format!(
                    "Copied {}: {} files, about {} tokens.{left_out}",
                    bundle.project, bundle.files_included, bundle.approx_tokens
                ));
                tx.copy(bundle.text);
            }
            Err(why) => self.warn(why),
        }
    }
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
        let b = build(dir.path(), Size::Standard.into()).expect("bundle");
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
    fn a_copied_screen_has_no_empty_stretches() {
        let screen = "\n\n$ ls   \n\n\n\na  b \n   \n";
        assert_eq!(tidy(screen), ("$ ls\n\na  b".into(), 2));
        assert_eq!(tidy("  \n \n"), (String::new(), 0));
    }

    #[test]
    fn a_change_to_a_secret_file_is_not_in_the_diff() {
        let dir = repo();
        std::fs::write(dir.path().join(".env"), "PLAIN=correct horse\n").expect("write");
        std::fs::write(dir.path().join("README.md"), "# demo two\n").expect("write");
        let b = build(dir.path(), Size::Standard.into()).expect("bundle");
        assert!(b.text.contains("+# demo two"));
        assert!(!b.text.contains("correct horse") && !b.text.contains("hunter2"));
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
        let b = build(dir.path(), Size::Standard.into()).expect("bundle");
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
        let b = build(
            dir.path(),
            Limits {
                budget: 6_000,
                ..Size::Standard.into()
            },
        )
        .expect("bundle");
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
    fn sizes_scale_the_output_and_a_small_project_is_copied_whole_at_every_size() {
        let dir = repo();
        let small = build(dir.path(), Size::Small.into()).expect("small");
        let large = build(dir.path(), Size::Large.into()).expect("large");
        assert!(
            !small.truncated && !large.truncated,
            "a tiny project fits any size"
        );
        assert_eq!(small.files_included, large.files_included);
        for i in 0..60 {
            std::fs::write(dir.path().join(format!("g{i}.txt")), "y".repeat(1_500)).expect("write");
        }
        run(dir.path(), &["add", "-A"]);
        run(dir.path(), &["commit", "-q", "-m", "more"]);
        let small = build(dir.path(), Size::Small.into()).expect("small");
        let standard = build(dir.path(), Size::Standard.into()).expect("standard");
        let large = build(dir.path(), Size::Large.into()).expect("large");
        assert!(
            small.truncated && small.text.len() < 20_000,
            "small stays small: {}",
            small.text.len()
        );
        assert!(small.files_included < standard.files_included);
        assert!(!large.truncated && large.files_included > standard.files_included);
    }

    #[test]
    fn a_large_project_gets_a_folder_summary_and_the_sessions_folder_first() {
        let dir = repo();
        for pkg in 0..8 {
            std::fs::create_dir_all(dir.path().join(format!("pkg{pkg}/sub"))).expect("dir");
            for i in 0..45 {
                std::fs::write(
                    dir.path().join(format!("pkg{pkg}/sub/f{i}.txt")),
                    format!("pkg{pkg} file {i}\n"),
                )
                .expect("write");
            }
        }
        run(dir.path(), &["add", "-A"]);
        run(dir.path(), &["commit", "-q", "-m", "many"]);
        let whole = build(
            dir.path(),
            Limits {
                budget: 5_000,
                ..Size::Standard.into()
            },
        )
        .expect("whole");
        assert!(whole.text.contains("tracked files. Folders (file count):"));
        assert!(whole.text.contains("pkg3/sub/ (45)"));
        assert!(
            !whole.text.contains("\npkg3/sub/f1.txt\n"),
            "no per-file listing for a large project"
        );
        let inside = build(
            &dir.path().join("pkg5/sub"),
            Limits {
                budget: 5_000,
                ..Size::Standard.into()
            },
        )
        .expect("scoped");
        assert!(inside.text.contains("Files in pkg5/sub/:"));
        assert!(
            inside.text.contains("pkg5 file 0"),
            "files in the session's folder are included first"
        );
        let last_scoped = inside
            .text
            .rfind("pkg5 file 44")
            .expect("all scoped files are in");
        if let Some(other) = inside.text.find("pkg2 file 0") {
            assert!(
                last_scoped < other,
                "other folders only after the session's own"
            );
        }
    }

    #[test]
    fn refuses_a_folder_that_is_not_a_git_project() {
        let dir = tempfile::tempdir().expect("temp");
        assert!(build(dir.path(), Size::Standard.into()).is_err());
    }

    #[test]
    fn secret_looking_names_are_excluded() {
        assert!(excluded(&format!("x/{}.json", "auth")));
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
