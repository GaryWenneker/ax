//! A line for preflight when the project's checkout is far behind its default branch.
//!
//! The index, the files and `git log` describe the branch that is checked out. When
//! that branch is hundreds of commits behind `origin/main`, an agent that answers
//! "when did X change" or "what does file Y do" from it gives the state of weeks
//! ago, and calls a file that exists on main "not found". One line in preflight
//! says which branch the answer comes from and where the newer state is.
//!
//! git runs at most once per [`FRESH_FOR`] per project, off the async runtime,
//! and preflight waits for it at most [`BUDGET`].

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// How long a result is used without asking git again.
pub const FRESH_FOR: Duration = Duration::from_secs(120);
/// How long preflight waits for git.
pub const BUDGET: Duration = Duration::from_millis(300);
/// Fewer commits behind than this is ordinary work on a branch: no line.
pub const MIN_BEHIND: u64 = 50;

/// Where the checkout stands against the default branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checkout {
    pub branch: String,
    pub default: String,
    pub behind: u64,
    /// Committer date of HEAD, `YYYY-MM-DD`.
    pub head_date: String,
}

fn cache() -> &'static Mutex<HashMap<PathBuf, (Option<Checkout>, Instant)>> {
    type Cached = (Option<Checkout>, Instant);
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, Cached>>> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

fn git(root: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!text.is_empty()).then_some(text)
}

/// The checkout of `root` against `origin`'s default branch, read from git.
pub fn read(root: &Path) -> Option<Checkout> {
    let branch = git(root, &["rev-parse", "--abbrev-ref", "HEAD"])?;
    let default = git(
        root,
        &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"],
    )
    .or_else(|| {
        git(root, &["rev-parse", "--verify", "-q", "origin/main"]).map(|_| "origin/main".into())
    })?;
    let behind = git(root, &["rev-list", "--count", &format!("HEAD..{default}")])?
        .parse()
        .ok()?;
    let head_date = git(root, &["log", "-1", "--format=%cs", "HEAD"]).unwrap_or_default();
    Some(Checkout {
        branch,
        default,
        behind,
        head_date,
    })
}

/// The preflight line for a checkout, or None when it is close enough to its default branch.
pub fn note(checkout: &Checkout) -> Option<String> {
    if checkout.behind < MIN_BEHIND {
        return None;
    }
    let since = if checkout.head_date.is_empty() {
        String::new()
    } else {
        format!(", last commit {}", checkout.head_date)
    };
    Some(format!(
        "<ax_checkout branch=\"{}\" behind=\"{}\">The checkout is `{}`, {} commits behind `{}`{since}. \
         Code, files and git log here are that branch's state. For the current state of a file or \
         when it last changed, also look at `{}` (`git log {} -- <path>`, `git show {}:<path>`) and \
         say which branch the answer comes from.</ax_checkout>",
        checkout.branch,
        checkout.behind,
        checkout.branch,
        checkout.behind,
        checkout.default,
        checkout.default,
        checkout.default,
        checkout.default,
    ))
}

/// The line for `root`, from cache when fresh, else from git within [`BUDGET`].
pub async fn note_for(root: &Path) -> Option<String> {
    if let Some((value, at)) = cache().lock().unwrap_or_else(|e| e.into_inner()).get(root) {
        if at.elapsed() < FRESH_FOR {
            return value.as_ref().and_then(note);
        }
    }
    let path = root.to_path_buf();
    let task = tokio::task::spawn_blocking(move || {
        let value = read(&path);
        cache()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(path, (value.clone(), Instant::now()));
        value
    });
    match tokio::time::timeout(BUDGET, task).await {
        Ok(Ok(value)) => value.as_ref().and_then(note),
        _ => None,
    }
}

/// Words of a query that name a file or a symbol: `prompt_code.rs`, `index_stats_cache`,
/// `install-admin.ps1`. Plain words ("what", "cache") are not names.
pub fn named_things(query: &str) -> Vec<String> {
    let mut out: Vec<String> = query
        .split(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '.' | '-')))
        .map(|w| w.trim_matches(|c: char| matches!(c, '.' | '-')))
        .filter(|w| w.chars().count() >= 5)
        .filter(|w| {
            let file = w.rsplit_once('.').is_some_and(|(stem, ext)| {
                !stem.is_empty()
                    && (1..=5).contains(&ext.len())
                    && ext.chars().all(|c| c.is_ascii_alphanumeric())
            });
            file || w.contains('_')
        })
        .map(str::to_lowercase)
        .collect();
    out.sort();
    out.dedup();
    out
}

fn file_names(root: &Path, rev: &str) -> Vec<String> {
    git(root, &["ls-tree", "-r", "--name-only", rev])
        .map(|t| t.lines().map(str::to_string).collect())
        .unwrap_or_default()
}

/// Paths on the default branch whose file name holds one of `names` while no file
/// in the checkout does: what an agent searched for and could not find here.
pub fn only_on_default(
    root: &Path,
    checkout: &Checkout,
    names: &[String],
) -> Vec<(String, String)> {
    if names.is_empty() || checkout.behind < MIN_BEHIND {
        return Vec::new();
    }
    let file_of = |p: &str| p.rsplit('/').next().unwrap_or(p).to_lowercase();
    let here = file_names(root, "HEAD");
    let there = file_names(root, &checkout.default);
    let mut found = Vec::new();
    for name in names {
        if here.iter().any(|p| file_of(p).contains(name.as_str())) {
            continue;
        }
        for path in there
            .iter()
            .filter(|p| file_of(p).contains(name.as_str()))
            .take(3)
        {
            let last = git(
                root,
                &[
                    "log",
                    "-1",
                    "--format=%h %cs %s",
                    &checkout.default,
                    "--",
                    path,
                ],
            )
            .unwrap_or_default();
            found.push((path.clone(), last));
        }
    }
    found.truncate(5);
    found
}

/// The line for names that exist only on the default branch.
pub fn elsewhere_note(checkout: &Checkout, found: &[(String, String)]) -> Option<String> {
    if found.is_empty() {
        return None;
    }
    let lines: Vec<String> = found
        .iter()
        .map(|(path, last)| {
            if last.is_empty() {
                format!("- `{path}`")
            } else {
                format!("- `{path}` (last change {last})")
            }
        })
        .collect();
    Some(format!(
        "<ax_checkout branch=\"{}\" behind=\"{}\">Not in this checkout: `{}` is {} commits behind `{}`, where these exist:\n{}\nRead one with `git show {}:<path>`, its history with `git log {} -- <path>`, and say the answer comes from `{}`.</ax_checkout>\n",
        checkout.branch,
        checkout.behind,
        checkout.branch,
        checkout.behind,
        checkout.default,
        lines.join("\n"),
        checkout.default,
        checkout.default,
        checkout.default,
    ))
}

/// For a graph answer about `query`: the line naming what exists only on the default
/// branch, or None. Uses the cached checkout and waits at most [`BUDGET`] for git.
pub async fn elsewhere_for(root: &Path, query: &str) -> Option<String> {
    let names = named_things(query);
    if names.is_empty() {
        return commits_for(root, query).await;
    }
    let path = root.to_path_buf();
    let task = tokio::task::spawn_blocking(move || {
        let cached = cache()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&path)
            .filter(|(_, at)| at.elapsed() < FRESH_FOR)
            .map(|(v, _)| v.clone());
        let checkout = match cached {
            Some(v) => v,
            None => {
                let v = read(&path);
                cache()
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(path.clone(), (v.clone(), Instant::now()));
                v
            }
        }?;
        let found = only_on_default(&path, &checkout, &names);
        elsewhere_note(&checkout, &found)
    });
    match tokio::time::timeout(BUDGET * 3, task).await {
        Ok(Ok(line)) => line,
        _ => None,
    }
}

/// Words of a question that can find a rule: five letters or more, not a word that
/// frames the question.
pub fn policy_words(query: &str) -> Vec<String> {
    const FRAME: &[&str] = &[
        "welke",
        "regel",
        "regels",
        "ingesteld",
        "afspraak",
        "gemaakt",
        "heb",
        "hebben",
        "which",
        "rule",
        "rules",
        "about",
        "voor",
        "over",
        "staat",
        "there",
        "where",
    ];
    let mut words: Vec<String> = query
        .split(|c: char| !c.is_alphanumeric())
        .map(str::to_lowercase)
        .filter(|w| w.chars().count() >= 5 && !FRAME.contains(&w.as_str()))
        // A stem of seven letters: "documentatie" finds "documentation",
        // "screenshots" finds "screenshot".
        .map(|w| w.chars().take(7).collect())
        .collect();
    words.sort();
    words.dedup();
    words
}

/// The section (from one heading to the next) where the words occur most, cut to
/// whole lines within 2,600 characters: the part of a rule that answers the question.
fn best_section(text: &str, words: &[String]) -> Vec<String> {
    let mut sections: Vec<Vec<&str>> = vec![Vec::new()];
    for line in text.lines() {
        if line.starts_with('#') && !sections.last().is_some_and(Vec::is_empty) {
            sections.push(Vec::new());
        }
        if let Some(last) = sections.last_mut() {
            last.push(line);
        }
    }
    let score = |section: &Vec<&str>| -> usize {
        let lower = section.join("\n").to_lowercase();
        words
            .iter()
            .map(|w| lower.matches(w.as_str()).count())
            .sum()
    };
    let Some(best) = sections.iter().max_by_key(|s| score(s)) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut size = 0;
    for line in best.iter().filter(|l| !l.trim().is_empty()) {
        size += line.chars().count();
        if size > 2_600 {
            out.push("…".to_string());
            break;
        }
        out.push(line.trim_end().to_string());
    }
    out
}

/// Rules and skills that differ on the default branch and hold the question's words,
/// each with the section that holds them most: up to 3 files.
pub fn policy_on_default(
    root: &Path,
    checkout: &Checkout,
    words: &[String],
) -> Vec<(String, Vec<String>)> {
    let default = &checkout.default;
    let Some(changed) = git(
        root,
        &[
            "diff",
            "--name-only",
            "HEAD",
            default,
            "--",
            ".agents/rules",
            ".agents/skills",
        ],
    ) else {
        return Vec::new();
    };
    let changed: Vec<&str> = changed
        .lines()
        .filter(|l| l.ends_with(".md") || l.ends_with(".mdc"))
        .collect();
    let mut scored: Vec<(usize, String, Vec<String>)> = Vec::new();
    for file in changed {
        let Some(text) = git(root, &["show", &format!("{default}:{file}")]) else {
            continue;
        };
        let lower = text.to_lowercase();
        let hits = words.iter().filter(|w| lower.contains(w.as_str())).count();
        if hits < 2.min(words.len()) || hits == 0 {
            continue;
        }
        let lines = best_section(&text, words);
        scored.push((hits, file.to_string(), lines));
    }
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    scored.into_iter().take(3).map(|(_, f, l)| (f, l)).collect()
}

/// The note for rules newer on the default branch than in the checkout.
pub fn policy_note(checkout: &Checkout, found: &[(String, Vec<String>)]) -> Option<String> {
    if found.is_empty() {
        return None;
    }
    let mut out = format!(
        "<ax_policy_on_main behind=\"{}\">This checkout (`{}`) is {} commits behind `{}`; these rules and skills are newer there and hold the question's words (`git show {}:<path>` for all of it):\n",
        checkout.behind, checkout.branch, checkout.behind, checkout.default, checkout.default
    );
    for (file, lines) in found {
        out.push_str(&format!("- {file}\n"));
        for line in lines {
            out.push_str(&format!("  {line}\n"));
        }
    }
    out.push_str("</ax_policy_on_main>");
    Some(out)
}

/// [`policy_note`] for a question, within the time budget; None when the checkout is
/// close to the default branch.
pub async fn policy_for(root: &Path, query: &str) -> Option<String> {
    let words = policy_words(query);
    if words.is_empty() {
        return None;
    }
    let path = root.to_path_buf();
    let task = tokio::task::spawn_blocking(move || {
        let checkout = read(&path)?;
        if checkout.behind < MIN_BEHIND {
            return None;
        }
        let found = policy_on_default(&path, &checkout, &words);
        policy_note(&checkout, &found)
    });
    match tokio::time::timeout(BUDGET * 4, task).await {
        Ok(Ok(line)) => line,
        _ => None,
    }
}

/// Commits only on the default branch whose subject holds at least two of the
/// question's words (stems): for a question that names no file, such as "Waar haalt
/// ax zijn embedding-modellen vandaan?". Up to 5, newest first.
pub fn commits_on_default(root: &Path, checkout: &Checkout, words: &[String]) -> Vec<String> {
    if words.len() < 2 {
        return Vec::new();
    }
    // Five letters: "modellen" finds "models", "embedding" finds "embedder".
    let words: Vec<String> = words.iter().map(|w| w.chars().take(5).collect()).collect();
    let range = format!("HEAD..{}", checkout.default);
    let Some(log) = git(
        root,
        &[
            "log",
            &range,
            "--no-merges",
            "--format=%h %cs %s",
            "-n",
            "2000",
        ],
    ) else {
        return Vec::new();
    };
    log.lines()
        .filter(|line| {
            let lower = line.to_lowercase();
            words.iter().filter(|w| lower.contains(w.as_str())).count() >= 2
        })
        .take(5)
        .map(str::to_string)
        .collect()
}

/// The note for [`commits_on_default`].
pub fn commits_note(checkout: &Checkout, commits: &[String]) -> Option<String> {
    if commits.is_empty() {
        return None;
    }
    let mut out = format!(
        "<ax_on_main behind=\"{}\">This checkout (`{}`) is {} commits behind `{}`. Commits there that match the question (`git show <hash>` for the change):\n",
        checkout.behind, checkout.branch, checkout.behind, checkout.default
    );
    for c in commits {
        out.push_str(&format!("- {c}\n"));
    }
    out.push_str("</ax_on_main>");
    Some(out)
}

/// [`commits_note`] for a question, within the time budget.
pub async fn commits_for(root: &Path, query: &str) -> Option<String> {
    let words = policy_words(query);
    if words.len() < 2 {
        return None;
    }
    let path = root.to_path_buf();
    let task = tokio::task::spawn_blocking(move || {
        let checkout = read(&path)?;
        if checkout.behind < MIN_BEHIND {
            return None;
        }
        commits_note(&checkout, &commits_on_default(&path, &checkout, &words))
    });
    match tokio::time::timeout(BUDGET * 3, task).await {
        Ok(Ok(line)) => line,
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checkout(behind: u64) -> Checkout {
        Checkout {
            branch: "feat/old".into(),
            default: "origin/main".into(),
            behind,
            head_date: "2026-12-03".into(),
        }
    }

    #[test]
    fn a_checkout_far_behind_main_gets_a_line() {
        let line = note(&checkout(656)).expect("a line");
        assert!(
            line.contains("`feat/old`, 656 commits behind `origin/main`, last commit 2026-12-03")
        );
        assert!(line.contains("git show origin/main:<path>"));
    }

    #[test]
    fn a_checkout_close_to_main_gets_none() {
        assert_eq!(note(&checkout(0)), None);
        assert_eq!(note(&checkout(MIN_BEHIND - 1)), None);
    }

    #[test]
    fn file_and_symbol_names_are_named_things() {
        assert_eq!(
            named_things("Wat doet prompt_code.rs in ax-mcp en wie roept index_stats_cache aan?"),
            ["index_stats_cache", "prompt_code.rs"]
        );
        assert_eq!(
            named_things("Wanneer is install-admin.ps1 aangepast?"),
            ["install-admin.ps1"]
        );
        assert!(named_things("Waar haalt ax zijn embedding-modellen vandaan?").is_empty());
    }

    #[test]
    fn a_file_only_on_main_is_named_with_its_last_change() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let run = |args: &[&str]| {
            let ok = Command::new("git")
                .arg("-C")
                .arg(root)
                .args(args)
                .env("GIT_AUTHOR_NAME", "t")
                .env("GIT_AUTHOR_EMAIL", "t@t")
                .env("GIT_COMMITTER_NAME", "t")
                .env("GIT_COMMITTER_EMAIL", "t@t")
                .output()
                .unwrap()
                .status
                .success();
            assert!(ok, "git {args:?}");
        };
        run(&["init", "-q", "-b", "main"]);
        std::fs::write(root.join("a.rs"), "a").unwrap();
        run(&["add", "."]);
        run(&["commit", "-qm", "first"]);
        run(&["branch", "old"]);
        std::fs::create_dir(root.join("src")).unwrap();
        std::fs::write(root.join("src/prompt_code.rs"), "b").unwrap();
        run(&["add", "."]);
        run(&["commit", "-qm", "code for the prompt"]);
        run(&["checkout", "-q", "old"]);
        let checkout = Checkout {
            branch: "old".into(),
            default: "main".into(),
            behind: MIN_BEHIND,
            head_date: String::new(),
        };
        let found = only_on_default(
            root,
            &checkout,
            &named_things("what does prompt_code.rs do"),
        );
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, "src/prompt_code.rs");
        assert!(found[0].1.ends_with("code for the prompt"));
        let line = elsewhere_note(&checkout, &found).unwrap();
        assert!(line.contains("git show main:<path>"));
        assert!(only_on_default(root, &checkout, &named_things("what does a_b.rs do")).is_empty());
    }

    #[test]
    fn a_folder_without_git_gets_none() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read(dir.path()), None);
    }

    #[test]
    fn a_rule_question_keeps_its_topic_words() {
        let words = policy_words(
            "Welke regel heb ik ingesteld voor screenshots in de documentatie van ax?",
        );
        assert_eq!(words, vec!["documen".to_string(), "screens".to_string()]);
    }
}
