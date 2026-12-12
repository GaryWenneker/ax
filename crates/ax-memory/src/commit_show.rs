//! One commit in full for the History page: its message, author, files and diff
//! (`git show`), read-only. And the repository's remote, without credentials, so a
//! page can link a commit or pull request to the forge it lives on.

use serde::Serialize;
use std::path::Path;

/// The diff is cut at this many characters unless the caller asks for more.
pub const DEFAULT_DIFF_CHARS: usize = 60_000;
/// The most a caller can ask for.
pub const MAX_DIFF_CHARS: usize = 2_000_000;

/// One commit as `git show` reads it.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CommitDetail {
    pub hash: String,
    pub short: String,
    pub subject: String,
    /// The message after the subject line.
    pub body: String,
    pub author: String,
    pub at_ms: i64,
    pub files: Vec<String>,
    /// Per file: status letter, lines added and removed, binary.
    pub changes: Vec<FileChange>,
    /// The patch, at most the asked number of characters, cut at a line end.
    pub diff: String,
    /// Characters the whole patch has.
    pub diff_chars: usize,
    /// The patch was cut; ask again with a larger `diffChars` for the rest.
    pub truncated: bool,
    /// The repository's `origin` remote without user name or password, when it has one.
    pub remote: Option<String>,
}

/// One changed file of a commit, as `git show --numstat` and `--name-status` read it.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FileChange {
    pub path: String,
    /// The path before a rename or copy.
    pub old_path: Option<String>,
    /// A added, M modified, D deleted, R renamed, C copied, T type changed.
    pub status: String,
    pub added: u64,
    pub removed: u64,
    pub binary: bool,
}

/// Reads `--name-status -z` and `--numstat -z` output into one list, in git's order.
fn parse_changes(name_status: &str, numstat: &str) -> Vec<FileChange> {
    let mut out: Vec<FileChange> = Vec::new();
    let mut parts = name_status.split('\0').filter(|p| !p.is_empty());
    while let Some(code) = parts.next() {
        let status = code.chars().next().unwrap_or('M').to_string();
        let (old_path, path) = if matches!(status.as_str(), "R" | "C") {
            let old = parts.next().unwrap_or_default().to_string();
            (Some(old), parts.next().unwrap_or_default().to_string())
        } else {
            (None, parts.next().unwrap_or_default().to_string())
        };
        out.push(FileChange {
            path,
            old_path,
            status,
            added: 0,
            removed: 0,
            binary: false,
        });
    }
    // numstat -z: "added\tremoved\tpath\0", or for a rename "added\tremoved\t\0old\0new\0".
    let mut parts = numstat.split('\0');
    while let Some(head) = parts.next() {
        let head = head.trim_start_matches('\n');
        if head.is_empty() {
            continue;
        }
        let mut cols = head.splitn(3, '\t');
        let (Some(a), Some(r), Some(rest)) = (cols.next(), cols.next(), cols.next()) else {
            continue;
        };
        let path = if rest.is_empty() {
            let _old = parts.next();
            parts.next().unwrap_or_default().to_string()
        } else {
            rest.to_string()
        };
        let binary = a == "-" && r == "-";
        if let Some(c) = out.iter_mut().find(|c| c.path == path) {
            c.added = a.parse().unwrap_or(0);
            c.removed = r.parse().unwrap_or(0);
            c.binary = binary;
        }
    }
    out
}

/// A path inside the repository to narrow a diff to: relative, no `..`, not an option.
pub fn is_repo_path(path: &str) -> bool {
    let p = path.trim();
    !p.is_empty()
        && !p.starts_with('-')
        && !p.starts_with('/')
        && !p.contains('\0')
        && !p.split(['/', '\\']).any(|part| part == "..")
}

/// A commit hash or a prefix of one: 4 to 64 hex characters. Anything else (a branch,
/// an option such as `--output`) is refused, so the text never reaches git as an option.
pub fn is_commit_hash(text: &str) -> bool {
    let t = text.trim();
    (4..=64).contains(&t.len()) && t.chars().all(|c| c.is_ascii_hexdigit())
}

/// The remote URL without credentials: `https://user:token@host/x` becomes
/// `https://host/x`. An scp-style SSH address (`git@github.com:o/r.git`) is kept: its
/// user is a fixed login name, not a secret.
pub fn strip_credentials(url: &str) -> String {
    let url = url.trim();
    if let Some((scheme, rest)) = url.split_once("://") {
        let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
        let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
        if path.is_empty() {
            return format!("{scheme}://{host}");
        }
        return format!("{scheme}://{host}/{path}");
    }
    url.to_string()
}

fn git(root: &Path, args: &[&str]) -> Option<String> {
    let output = std::process::Command::new("git")
        .current_dir(root)
        .args(args)
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

/// The `origin` remote of the repository at `root` (else its first remote), without credentials.
pub fn repo_remote(root: &Path) -> Option<String> {
    let url = git(root, &["remote", "get-url", "origin"]).or_else(|| {
        let first = git(root, &["remote"])?.lines().next()?.trim().to_string();
        git(root, &["remote", "get-url", &first])
    })?;
    let url = url.trim();
    (!url.is_empty()).then(|| strip_credentials(url))
}

/// `text` cut to at most `max` characters at the last line end before it.
fn cut_at_line(text: &str, max: usize) -> (String, bool) {
    if text.chars().count() <= max {
        return (text.to_string(), false);
    }
    let end = text.char_indices().nth(max).map_or(text.len(), |(i, _)| i);
    let head = &text[..end];
    let cut = head.rfind('\n').map_or(end, |i| i + 1);
    (text[..cut].to_string(), true)
}

/// The commit `hash` of the repository at `root`, its diff cut at `diff_chars`
/// characters. `None` when it is not a hash, or the repository has no such commit.
pub fn commit_detail(root: &Path, hash: &str, diff_chars: usize) -> Option<CommitDetail> {
    commit_detail_for(root, hash, diff_chars, None)
}

/// As [`commit_detail`], with the diff narrowed to one file when `path` is given.
pub fn commit_detail_for(
    root: &Path,
    hash: &str,
    diff_chars: usize,
    path: Option<&str>,
) -> Option<CommitDetail> {
    let path = path.filter(|p| is_repo_path(p));
    let hash = hash.trim();
    if !is_commit_hash(hash) {
        return None;
    }
    let spec = format!("{hash}^{{commit}}");
    let full = git(root, &["rev-parse", "--verify", "--quiet", &spec])?;
    let full = full.trim().to_string();
    let head = git(
        root,
        &[
            "show",
            "-s",
            "--no-color",
            "--format=%H%x00%h%x00%an%x00%ct%x00%s%x00%b",
            &full,
        ],
    )?;
    let mut parts = head.splitn(6, '\0');
    let (_, short, author, secs, subject, body) = (
        parts.next()?,
        parts.next()?.to_string(),
        parts.next()?.to_string(),
        parts.next()?.trim().parse::<i64>().unwrap_or(0),
        parts.next()?.to_string(),
        parts.next().unwrap_or("").trim().to_string(),
    );
    let files = git(
        root,
        &[
            "show",
            "--no-color",
            "--format=",
            "--name-only",
            "-M",
            &full,
        ],
    )
    .unwrap_or_default()
    .lines()
    .filter(|l| !l.trim().is_empty())
    .map(str::to_string)
    .collect();
    let changes = parse_changes(
        &git(
            root,
            &[
                "show",
                "--no-color",
                "--format=",
                "--name-status",
                "-z",
                "-M",
                &full,
            ],
        )
        .unwrap_or_default(),
        &git(
            root,
            &[
                "show",
                "--no-color",
                "--format=",
                "--numstat",
                "-z",
                "-M",
                &full,
            ],
        )
        .unwrap_or_default(),
    );
    let mut args = vec![
        "show",
        "--no-color",
        "--no-ext-diff",
        "--format=",
        "--patch",
        "-M",
        full.as_str(),
    ];
    if let Some(p) = path {
        args.push("--");
        args.push(p);
    }
    let patch = git(root, &args).unwrap_or_default();
    let patch = patch.trim_start_matches('\n');
    let max = diff_chars.clamp(1, MAX_DIFF_CHARS);
    let (diff, truncated) = cut_at_line(patch, max);
    Some(CommitDetail {
        hash: full,
        short: short.trim().to_string(),
        subject,
        body,
        author,
        at_ms: secs * 1000,
        files,
        changes,
        diff,
        diff_chars: patch.chars().count(),
        truncated,
        remote: repo_remote(root),
    })
}

/// The most commits `commits_changes` reads in one go.
pub const MAX_BATCH_COMMITS: usize = 500;

/// One commit's changed files, read in a batch.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CommitChanges {
    /// The hash as it was asked for (short or full).
    pub id: String,
    pub hash: String,
    pub changes: Vec<FileChange>,
}

/// Per commit, the body of `git log --no-walk -z --format=%x01%H <diff option>`.
fn split_log(out: &str) -> Vec<(String, String)> {
    out.split('\u{1}')
        .filter_map(|chunk| {
            let (hash, rest) = chunk.split_once('\0')?;
            Some((
                hash.trim().to_string(),
                rest.trim_start_matches('\n').to_string(),
            ))
        })
        .collect()
}

/// The changed files of many commits with two git calls in all, instead of several per
/// commit: what a period's file tree needs. Unknown hashes are left out.
pub fn commits_changes(root: &Path, ids: &[String]) -> Vec<CommitChanges> {
    let ids: Vec<&str> = ids
        .iter()
        .map(|s| s.trim())
        .filter(|s| is_commit_hash(s))
        .take(MAX_BATCH_COMMITS)
        .collect();
    if ids.is_empty() {
        return Vec::new();
    }
    // An unknown hash would fail the whole log call: first keep the ones git knows (one call).
    let checked = {
        use std::io::Write;
        let child = std::process::Command::new("git")
            .current_dir(root)
            .args(["cat-file", "--batch-check=%(objectname) %(objecttype)"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn();
        let Ok(mut child) = child else {
            return Vec::new();
        };
        if let Some(mut stdin) = child.stdin.take() {
            for id in &ids {
                let _ = writeln!(stdin, "{id}^{{commit}}");
            }
        }
        let Ok(out) = child.wait_with_output() else {
            return Vec::new();
        };
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    // One line per id, in order: "<full> commit", or "<id> missing".
    let mut asked: Vec<(String, String)> = Vec::new();
    for (id, line) in ids.iter().zip(checked.lines()) {
        let mut cols = line.split_whitespace();
        if let (Some(full), Some("commit")) = (cols.next(), cols.next()) {
            asked.push(((*id).to_string(), full.to_string()));
        }
    }
    if asked.is_empty() {
        return Vec::new();
    }
    let log = |diff: &str| -> Vec<(String, String)> {
        let mut a: Vec<&str> = vec![
            "log",
            "--no-walk=unsorted",
            "--no-color",
            "-z",
            "-M",
            "--format=%x01%H",
            diff,
        ];
        a.extend(asked.iter().map(|(_, full)| full.as_str()));
        split_log(&git(root, &a).unwrap_or_default())
    };
    let status: std::collections::HashMap<String, String> =
        log("--name-status").into_iter().collect();
    let numstat: std::collections::HashMap<String, String> = log("--numstat").into_iter().collect();
    asked
        .into_iter()
        .map(|(id, full)| {
            let changes = parse_changes(
                status.get(&full).map_or("", String::as_str),
                numstat.get(&full).map_or("", String::as_str),
            );
            CommitChanges {
                id,
                hash: full,
                changes,
            }
        })
        .collect()
}

/// The commit as text for an agent or the CLI: header, message, files and (cut) diff.
pub fn format_commit(detail: &CommitDetail) -> String {
    let mut out = format!(
        "commit {}\nAuthor: {}\nDate: {}\n\n    {}\n",
        detail.hash,
        detail.author,
        crate::history::format_when(detail.at_ms),
        detail.subject
    );
    for line in detail.body.lines() {
        out.push_str(&format!("    {line}\n"));
    }
    out.push('\n');
    out.push_str(&detail.diff);
    if detail.truncated {
        out.push_str(&format!(
            "\n… diff cut at {} of {} characters; ask again with a larger diffChars.\n",
            detail.diff.chars().count(),
            detail.diff_chars
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn many_commits_read_in_one_batch() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let run = |args: &[&str]| {
            assert!(
                std::process::Command::new("git")
                    .current_dir(root)
                    .args(args)
                    .output()
                    .unwrap()
                    .status
                    .success(),
                "{args:?}"
            );
        };
        run(&["init", "-q"]);
        run(&["config", "user.email", "t@t"]);
        run(&["config", "user.name", "t"]);
        std::fs::write(root.join("a.rs"), "one\ntwo\n").unwrap();
        run(&["add", "."]);
        run(&["commit", "-qm", "first"]);
        std::fs::write(root.join("a.rs"), "one\n").unwrap();
        std::fs::write(root.join("b.bin"), [0u8, 1, 2]).unwrap();
        run(&["add", "."]);
        run(&["commit", "-qm", "second"]);
        run(&["mv", "a.rs", "c.rs"]);
        run(&["commit", "-qm", "rename"]);
        let hashes: Vec<String> = git(root, &["log", "--format=%h"])
            .unwrap()
            .lines()
            .map(str::to_string)
            .collect();
        let mut ids = hashes.clone();
        ids.push("deadbeef".into());
        let got = commits_changes(root, &ids);
        assert_eq!(got.len(), 3, "an unknown hash is left out: {got:?}");
        assert_eq!(got[0].id, hashes[0]);
        let rename = &got[0].changes[0];
        assert_eq!(
            (
                rename.status.as_str(),
                rename.path.as_str(),
                rename.old_path.as_deref()
            ),
            ("R", "c.rs", Some("a.rs"))
        );
        let second = &got[1].changes;
        let a = second.iter().find(|c| c.path == "a.rs").unwrap();
        assert_eq!((a.status.as_str(), a.added, a.removed), ("M", 0, 1));
        assert!(second.iter().find(|c| c.path == "b.bin").unwrap().binary);
        assert_eq!(got[2].changes[0].status, "A");
        // The batch reads the same as the one-commit reader.
        for c in &got {
            assert_eq!(c.changes, commit_detail(root, &c.hash, 1).unwrap().changes);
        }
    }

    use super::*;

    fn run(dir: &Path, args: &[&str]) {
        let ok = std::process::Command::new("git")
            .current_dir(dir)
            .args(args)
            .env("GIT_AUTHOR_NAME", "Tester")
            .env("GIT_AUTHOR_EMAIL", "t@example.com")
            .env("GIT_COMMITTER_NAME", "Tester")
            .env("GIT_COMMITTER_EMAIL", "t@example.com")
            .status()
            .unwrap()
            .success();
        assert!(ok, "git {args:?}");
    }

    #[test]
    fn hashes_only() {
        assert!(is_commit_hash("abc1234"));
        assert!(is_commit_hash("ABCDEF0123456789"));
        assert!(!is_commit_hash("abc"));
        assert!(!is_commit_hash("--output=x"));
        assert!(!is_commit_hash("main"));
        assert!(!is_commit_hash("HEAD~1"));
    }

    #[test]
    fn credentials_are_stripped_from_remotes() {
        assert_eq!(
            strip_credentials(&format!(
                "https://gary:{}@github.com/acme/app.git",
                "not-a-real-token"
            )),
            "https://github.com/acme/app.git"
        );
        assert_eq!(
            strip_credentials("https://acme@dev.azure.com/acme/Shop/_git/web"),
            "https://dev.azure.com/acme/Shop/_git/web"
        );
        assert_eq!(
            strip_credentials("git@github.com:acme/app.git"),
            "git@github.com:acme/app.git"
        );
        assert_eq!(strip_credentials("ssh://git@host:22"), "ssh://host:22");
    }

    #[test]
    fn a_commit_reads_in_full_and_its_diff_is_cut_on_request() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        run(dir, &["init", "-q"]);
        run(
            dir,
            &[
                "remote",
                "add",
                "origin",
                "https://me:token@github.com/acme/app.git",
            ],
        );
        let body: String = (0..200).map(|i| format!("line {i}\n")).collect();
        std::fs::write(dir.join("a.txt"), &body).unwrap();
        run(dir, &["add", "a.txt"]);
        run(
            dir,
            &[
                "commit",
                "-q",
                "-m",
                "Memory: store turns in the vault (#42)",
                "-m",
                "Fixes AB#1234",
            ],
        );
        let short = git(dir, &["rev-parse", "--short", "HEAD"]).unwrap();
        let detail = commit_detail(dir, short.trim(), DEFAULT_DIFF_CHARS).unwrap();
        assert_eq!(detail.subject, "Memory: store turns in the vault (#42)");
        assert_eq!(detail.body, "Fixes AB#1234");
        assert_eq!(detail.author, "Tester");
        assert_eq!(detail.files, vec!["a.txt".to_string()]);
        assert!(detail.diff.contains("+line 199"), "{}", detail.diff);
        assert!(!detail.truncated);
        assert_eq!(
            detail.remote.as_deref(),
            Some("https://github.com/acme/app.git")
        );
        assert!(format_commit(&detail).contains("Fixes AB#1234"));

        assert_eq!(detail.changes.len(), 1);
        assert_eq!(detail.changes[0].status, "A");
        assert_eq!(detail.changes[0].added, 200);

        std::fs::write(dir.join("b.bin"), [0u8, 1, 2, 0, 255]).unwrap();
        std::fs::write(dir.join("a.txt"), "line 0\nchanged\n").unwrap();
        run(dir, &["add", "."]);
        run(dir, &["commit", "-q", "-m", "second"]);
        let second = commit_detail(dir, "HEAD", 1000);
        assert!(second.is_none(), "HEAD is not a hash");
        let head = git(dir, &["rev-parse", "HEAD"]).unwrap();
        let second = commit_detail(dir, head.trim(), DEFAULT_DIFF_CHARS).unwrap();
        let a = second.changes.iter().find(|c| c.path == "a.txt").unwrap();
        assert_eq!((a.status.as_str(), a.added, a.removed), ("M", 1, 199));
        let b = second.changes.iter().find(|c| c.path == "b.bin").unwrap();
        assert!(b.binary && b.status == "A");
        let only_a =
            commit_detail_for(dir, head.trim(), DEFAULT_DIFF_CHARS, Some("a.txt")).unwrap();
        assert!(only_a.diff.contains("a/a.txt") && !only_a.diff.contains("b.bin"));
        assert!(!is_repo_path("../x") && !is_repo_path("--output=x") && is_repo_path("src/a.rs"));

        let small = commit_detail(dir, &detail.hash, 300).unwrap();
        assert!(small.truncated);
        assert!(small.diff.chars().count() <= 300);
        assert!(small.diff.ends_with('\n'));
        assert_eq!(small.diff_chars, detail.diff_chars);

        assert!(commit_detail(dir, "deadbeef", 100).is_none());
        assert!(commit_detail(dir, "--all", 100).is_none());
    }
}
