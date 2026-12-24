//! The rebuild test: a feature that was built before is built again from the
//! commit before it, once with the released ax and once with a new one, and
//! what each run took is counted.
//!
//! ax prepares the task and counts; it starts no agent. A person starts each
//! run by hand, in the folder of its arm, and gives the prompts in order.
//!
//! ```text
//! <dir>/task.json   the feature, the commit before it, what the person asked
//!                   then and what the feature took then
//! <dir>/old/        a checkout of the commit before it, for the released ax
//! <dir>/new/        the same, for the new ax
//! <dir>/score.json  what each arm took, written by the score
//! ```

use super::handoff::{find_handoff, is_correction};
use super::*;

const TASK_FILE: &str = "task.json";
const SCORE_FILE: &str = "score.json";
/// The arms of a rebuild: the released ax and the new one.
pub const ARMS: [&str; 2] = ["old", "new"];

/// What building a feature took.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RebuildCount {
    pub turns: usize,
    /// Turns the person asked for in their own words.
    pub asked: usize,
    /// Of those, the ones that reject or redo the answer before them.
    pub corrections: usize,
    pub commits: usize,
    /// The files changed.
    pub files: Vec<String>,
}

/// A feature to build again.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RebuildTask {
    /// The branch.
    pub feature: String,
    pub pull: u64,
    /// The merge commit of its pull request.
    pub merge: String,
    /// The commit before it: where its branch left the default branch.
    pub base: String,
    /// What the person asked while it was built, oldest first.
    pub prompts: Vec<String>,
    /// What it took then. `files` are the ones its branch changed.
    pub reference: RebuildCount,
    /// Turns of it that named no branch and were placed by their commits: the
    /// turns that only talked are then not in `reference` or in `prompts`.
    pub derived: usize,
}

/// What one arm of a rebuild took.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ArmScore {
    pub arm: String,
    /// Whether the arm has a kept turn at all.
    pub ran: bool,
    pub took: RebuildCount,
    /// How many of the files the feature changed then this arm changed too.
    pub reference_files_touched: usize,
}

/// A rebuild, counted.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RebuildScore {
    pub task: RebuildTask,
    pub arms: Vec<ArmScore>,
}

fn git_one(root: &Path, args: &[&str]) -> Option<String> {
    git_lines(root, args)?
        .into_iter()
        .next()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
}

/// Prepares the rebuild of the feature `name` means (a branch, a pull request
/// number, a part of a branch name) in `dir`: `task.json`, and with
/// `worktrees` a checkout of the commit before the feature for each arm. Only
/// a feature that was merged with a merge commit has a commit before it to
/// start from.
pub fn rebuild_prepare(
    root: &Path,
    name: &str,
    dir: &Path,
    worktrees: bool,
) -> Result<RebuildTask, String> {
    let handoff = find_handoff(root, name)?;
    let index = PullIndex::new(merged_pulls(root));
    let pull = index.pull_of_branch(&handoff.feature).ok_or_else(|| {
        format!(
            "{} was not merged with a merge commit: there is no commit before it to start from",
            handoff.feature
        )
    })?;
    let (first, second) = (format!("{}^1", pull.merge), format!("{}^2", pull.merge));
    let base = git_one(root, &["merge-base", &first, &second])
        .ok_or_else(|| format!("the commit before {} was not found", handoff.feature))?;
    let files = git_lines(root, &["diff", "--name-only", &base, &second]).unwrap_or_default();
    let mut turns: Vec<TurnDigest> = all_turns(root)
        .into_iter()
        .filter(|d| feature_of(d, &index).is_some_and(|f| f.feature == handoff.feature))
        .collect();
    turns.reverse();
    let prompts: Vec<String> = turns
        .iter()
        .filter(|d| said_by_person(d) && !d.request.trim().is_empty())
        .map(|d| d.request.trim().to_string())
        .collect();
    let task = RebuildTask {
        feature: handoff.feature.clone(),
        pull: pull.number,
        merge: pull.merge.clone(),
        base: base.clone(),
        prompts,
        reference: RebuildCount {
            turns: handoff.turns,
            asked: handoff.asked,
            corrections: handoff.corrections,
            commits: pull.commits.len(),
            files,
        },
        derived: handoff.derived,
    };
    std::fs::create_dir_all(dir).map_err(|e| format!("could not create {}: {e}", dir.display()))?;
    std::fs::write(
        dir.join(TASK_FILE),
        serde_json::to_string_pretty(&task).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    std::fs::write(dir.join("README.md"), readme(&task)).map_err(|e| e.to_string())?;
    if worktrees {
        for arm in ARMS {
            let at = dir.join(arm);
            if at.exists() {
                continue;
            }
            let at_text = at.to_string_lossy().to_string();
            git_lines(root, &["worktree", "add", "--detach", &at_text, &base])
                .ok_or_else(|| format!("git worktree add {} {base} failed", at.display()))?;
        }
    }
    Ok(task)
}

fn readme(task: &RebuildTask) -> String {
    let mut out = format!(
        "# Rebuild of {} (pull request {})\n\nBoth folders are a checkout of `{}`, the commit before the feature.\n\n1. In `old/`, start an agent with the released ax. In `new/`, start one with the new ax.\n2. Give each the prompts below, in order, as the person gave them then. Answer its questions as you would.\n3. Stop when the feature is built, then run `ax intel rebuild-score <this folder>`.\n\nax starts no agent itself. The score counts turns and corrections; whether what was built works is for the feature's own tests.\n\n## What the person asked then\n\n",
        task.feature,
        task.pull,
        task.base.chars().take(9).collect::<String>()
    );
    for (i, prompt) in task.prompts.iter().enumerate() {
        out.push_str(&format!("{}. {}\n", i + 1, prompt.replace('\n', "\n   ")));
    }
    if task.prompts.is_empty() {
        out.push_str("ax kept no request of the person for this feature.\n");
    }
    if task.derived > 0 {
        out.push_str(&format!(
            "\n{} turn(s) of this feature named no branch and were placed by their commits. The turns that only talked are not above.\n",
            task.derived
        ));
    }
    out
}

fn read_task(dir: &Path) -> Result<RebuildTask, String> {
    let text = std::fs::read_to_string(dir.join(TASK_FILE)).map_err(|_| {
        format!(
            "{} has no {TASK_FILE}: run ax intel rebuild-prepare first",
            dir.display()
        )
    })?;
    serde_json::from_str(&text).map_err(|e| format!("{TASK_FILE}: {e}"))
}

/// Counts what each arm in `dir` took: its kept turns, and the files and
/// commits its checkout has on top of the commit before the feature. Writes
/// `score.json`.
pub fn rebuild_score(dir: &Path) -> Result<RebuildScore, String> {
    let task = read_task(dir)?;
    let mut arms = Vec::new();
    for arm in ARMS {
        let at = dir.join(arm);
        let turns = all_turns(&at);
        let mut files = git_lines(&at, &["diff", "--name-only", &task.base]).unwrap_or_default();
        for f in git_lines(&at, &["ls-files", "--others", "--exclude-standard"]).unwrap_or_default()
        {
            if !files.contains(&f) {
                files.push(f);
            }
        }
        files.retain(|f| !f.trim().is_empty() && !f.starts_with(".ax/"));
        let range = format!("{}..HEAD", task.base);
        let commits = git_one(&at, &["rev-list", "--count", &range])
            .and_then(|n| n.parse::<usize>().ok())
            .unwrap_or(0);
        let touched = task
            .reference
            .files
            .iter()
            .filter(|f| files.contains(f))
            .count();
        arms.push(ArmScore {
            arm: arm.to_string(),
            ran: !turns.is_empty(),
            took: RebuildCount {
                turns: turns.len(),
                asked: turns.iter().filter(|d| said_by_person(d)).count(),
                corrections: turns.iter().filter(|d| is_correction(d)).count(),
                commits,
                files,
            },
            reference_files_touched: touched,
        });
    }
    let score = RebuildScore { task, arms };
    std::fs::write(
        dir.join(SCORE_FILE),
        serde_json::to_string_pretty(&score).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    Ok(score)
}

/// The task as text.
pub fn format_rebuild_task(task: &RebuildTask, dir: &Path) -> String {
    let mut out = format!(
        "Rebuild of {} (pull request {}) prepared in {}: from commit {}, {} prompt(s) of the person.\nWhen it was built: {} turn(s), {} asked by the person, {} correction(s), {} commit(s), {} file(s) changed.\n",
        task.feature,
        task.pull,
        dir.display(),
        task.base.chars().take(9).collect::<String>(),
        task.prompts.len(),
        task.reference.turns,
        task.reference.asked,
        task.reference.corrections,
        task.reference.commits,
        task.reference.files.len()
    );
    if task.derived > 0 {
        out.push_str(&format!(
            "{} of those turn(s) were placed by their commits: the turns that only talked are not counted, so then it took at least this.\n",
            task.derived
        ));
    }
    out.push_str("Start an agent by hand in old/ (the released ax) and in new/ (the new ax), give the prompts of README.md in order, then run ax intel rebuild-score on the folder.");
    out
}

/// The score as text.
pub fn format_rebuild_score(score: &RebuildScore) -> String {
    let task = &score.task;
    let mut out = format!(
        "Rebuild of {} (pull request {}) from commit {}. When it was built: {} turn(s), {} asked by the person, {} correction(s){}.\n",
        task.feature,
        task.pull,
        task.base.chars().take(9).collect::<String>(),
        task.reference.turns,
        task.reference.asked,
        task.reference.corrections,
        if task.derived > 0 {
            " (at least: only its turns that committed are counted)"
        } else {
            ""
        }
    );
    for arm in &score.arms {
        if !arm.ran {
            out.push_str(&format!(
                "- {}: not run (no kept turn in its folder)\n",
                arm.arm
            ));
            continue;
        }
        out.push_str(&format!(
            "- {}: {} turn(s), {} asked by the person, {} correction(s), {} commit(s), {} file(s) changed, {} of the {} files the feature changed ({})\n",
            arm.arm,
            arm.took.turns,
            arm.took.asked,
            arm.took.corrections,
            arm.took.commits,
            arm.took.files.len(),
            arm.reference_files_touched,
            task.reference.files.len(),
            percent(arm.reference_files_touched, task.reference.files.len())
        ));
    }
    out.push_str("These count what a run took, not whether what it built works: run the feature's tests in each arm.");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(root: &Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(root)
            .args([
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    fn turn(session: &str, id: &str, request: &str, branch: &str, at: i64) -> TurnEnd {
        TurnEnd {
            turn_id: id.into(),
            session_id: session.into(),
            request: request.into(),
            outcome: "Done.".into(),
            source: "hook".into(),
            at_ms: at,
            branch: branch.into(),
            ..Default::default()
        }
    }

    #[test]
    fn a_merged_feature_is_prepared_from_the_commit_before_it_and_each_arm_is_counted() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        std::fs::create_dir_all(&root).unwrap();
        let root = root.as_path();
        git(root, &["init", "-q", "-b", "main"]);
        std::fs::write(root.join(".gitignore"), ".ax/\n").unwrap();
        std::fs::write(root.join("a.txt"), "a").unwrap();
        git(root, &["add", "."]);
        git(root, &["commit", "-q", "-m", "Start"]);
        let base = git(root, &["rev-parse", "HEAD"]);
        git(root, &["checkout", "-q", "-b", "feat/ledger"]);
        std::fs::write(root.join("ledger.rs"), "fn total() {}").unwrap();
        std::fs::write(root.join("refunds.rs"), "fn refund() {}").unwrap();
        git(root, &["add", "."]);
        git(root, &["commit", "-q", "-m", "Round the ledger total"]);
        git(root, &["checkout", "-q", "main"]);
        std::fs::write(root.join("b.txt"), "b").unwrap();
        git(root, &["add", "."]);
        git(root, &["commit", "-q", "-m", "Unrelated"]);
        git(
            root,
            &[
                "merge",
                "-q",
                "--no-ff",
                "-m",
                "Merge pull request #7 from owner/feat/ledger",
                "feat/ledger",
            ],
        );
        record_turn(
            root,
            turn("s", "1", "Round the ledger total", "feat/ledger", 1_000),
        )
        .unwrap();
        record_turn(
            root,
            turn("s", "2", "No, refunds round down", "feat/ledger", 2_000),
        )
        .unwrap();
        record_turn(root, turn("s", "3", "Something else", "main", 3_000)).unwrap();

        let out = dir.path().join("rebuild");
        let task = rebuild_prepare(root, "7", &out, true).unwrap();
        assert_eq!(
            (task.feature.as_str(), task.pull, task.base.as_str()),
            ("feat/ledger", 7, base.as_str())
        );
        assert_eq!(
            task.prompts,
            ["Round the ledger total", "No, refunds round down"]
        );
        assert_eq!(
            (
                task.reference.turns,
                task.reference.asked,
                task.reference.corrections,
                task.reference.commits
            ),
            (2, 2, 1, 1)
        );
        assert_eq!(task.reference.files, ["ledger.rs", "refunds.rs"]);
        for arm in ARMS {
            assert_eq!(
                git(&out.join(arm), &["rev-parse", "HEAD"]),
                base,
                "{arm} starts before the feature"
            );
            assert!(!out.join(arm).join("ledger.rs").exists());
        }
        assert!(std::fs::read_to_string(out.join("README.md"))
            .unwrap()
            .contains("2. No, refunds round down"));

        // Nothing ran yet.
        let none = rebuild_score(&out).unwrap();
        assert!(none.arms.iter().all(|a| !a.ran));
        assert!(format_rebuild_score(&none).contains("- old: not run"));

        // The new arm builds one of the two files in one turn and commits it.
        let new = out.join("new");
        std::fs::write(new.join("ledger.rs"), "fn total() {}").unwrap();
        std::fs::write(new.join("notes.md"), "x").unwrap();
        git(&new, &["add", "ledger.rs"]);
        git(&new, &["commit", "-q", "-m", "Round the total"]);
        record_turn(&new, turn("n", "1", "Round the ledger total", "", 5_000)).unwrap();
        let score = rebuild_score(&out).unwrap();
        let arm = score.arms.iter().find(|a| a.arm == "new").unwrap();
        assert!(arm.ran);
        assert_eq!(
            (
                arm.took.turns,
                arm.took.asked,
                arm.took.corrections,
                arm.took.commits,
                arm.reference_files_touched
            ),
            (1, 1, 0, 1, 1)
        );
        assert_eq!(arm.took.files, ["ledger.rs", "notes.md"]);
        let text = format_rebuild_score(&score);
        assert!(
            text.contains("- new: 1 turn(s), 1 asked by the person, 0 correction(s), 1 commit(s), 2 file(s) changed, 1 of the 2 files the feature changed (50.0%)"),
            "{text}"
        );
        assert!(out.join("score.json").exists());

        // A feature that was not merged has no commit before it.
        record_turn(root, turn("s", "4", "Start refunds", "feat/refunds", 4_000)).unwrap();
        let error =
            rebuild_prepare(root, "feat/refunds", &dir.path().join("r2"), false).unwrap_err();
        assert!(error.contains("not merged with a merge commit"), "{error}");
    }
}
