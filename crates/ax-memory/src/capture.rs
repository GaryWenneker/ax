//! Auto-capture memories from git history.
//!
//! Commit subjects/bodies carry the "why" behind changes. This mines recent
//! non-merge commits into `kind = "git"` memories, linked to the files each
//! commit touched. Memory ids are derived from the commit hash so re-running
//! capture never duplicates.

use std::path::Path;

use serde::Serialize;
use sqlx::SqlitePool;

use ax_utils::errors::{AxError, DatabaseError};

#[derive(Debug, Clone, Serialize)]
pub struct GitCaptureResult {
    pub scanned: usize,
    pub captured: usize,
    pub skipped_existing: usize,
    pub skipped_trivial: usize,
    /// Memories of an older build that got the commit details added.
    pub upgraded: usize,
}

struct CommitInfo {
    hash: String,
    subject: String,
    body: String,
    author_time_ms: i64,
    files: Vec<String>,
    /// `+added -deleted path` per file, in the order git lists them.
    stats: Vec<String>,
    more_files: usize,
}

/// Files of one commit a memory lists.
const MAX_FILES: usize = 20;
/// First line of the part ax adds below the commit message.
const DETAILS_MARKER: &str = "\n\nCommit: ";

/// The commit message as older builds stored it: subject, then the body.
fn message_text(commit: &CommitInfo) -> (String, String) {
    let subject = crate::turns::redact_secrets(&commit.subject);
    let text = if commit.body.is_empty() {
        subject.clone()
    } else {
        format!(
            "{subject}\n\n{}",
            crate::turns::redact_secrets(&commit.body)
        )
    };
    (subject, text)
}

/// What a commit memory holds below the message: the commit, when it was made,
/// the agent turn that made it when ax recorded one, and what it changed.
fn details_text(commit: &CommitInfo, turn: Option<&str>) -> String {
    let mut text = format!(
        "{DETAILS_MARKER}{} ({})",
        commit.hash,
        crate::history::format_when(commit.author_time_ms)
    );
    if let Some(turn) = turn {
        text.push_str(&format!("\nTurn: {turn} (ax history --id {turn})"));
    }
    if !commit.stats.is_empty() {
        text.push_str(&format!(
            "\n\nChanged files ({}):",
            commit.stats.len() + commit.more_files
        ));
        for stat in &commit.stats {
            text.push_str(&format!("\n- {stat}"));
        }
        if commit.more_files > 0 {
            text.push_str(&format!("\n- and {} more", commit.more_files));
        }
    }
    text
}

/// The turn memory that lists this commit, when the agent hooks recorded one.
async fn turn_of_commit(pool: &SqlitePool, hash: &str) -> Option<String> {
    let short = &hash[..hash.len().min(7)];
    sqlx::query_scalar(
        "SELECT id FROM memories WHERE kind = 'turn' AND instr(body, ?) > 0
         ORDER BY created_at DESC LIMIT 1",
    )
    .bind(format!("\n- {short}"))
    .fetch_optional(pool)
    .await
    .ok()
    .flatten()
}

/// Subjects that carry no "why" and are not worth remembering.
fn is_trivial(subject: &str) -> bool {
    let s = subject.trim().to_lowercase();
    s.len() < 12
        || s.starts_with("wip")
        || s.starts_with("merge")
        || s.starts_with("bump")
        || s.starts_with("typo")
        || s.starts_with("format")
        || s.starts_with("lint")
}

fn run_git_log(repo_root: &Path, limit: usize) -> Result<Vec<CommitInfo>, String> {
    // \x1f separates fields, \x1e separates commits; --name-only appends the file list.
    let output = std::process::Command::new("git")
        .current_dir(repo_root)
        .args([
            "log",
            "--no-merges",
            &format!("-n{limit}"),
            "--pretty=format:%x1e%H%x1f%at%x1f%s%x1f%b%x1f",
            "--numstat",
        ])
        .output()
        .map_err(|e| format!("git log failed: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "git log failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut commits = Vec::new();
    for record in text.split('\x1e').filter(|r| !r.trim().is_empty()) {
        let mut fields = record.splitn(5, '\x1f');
        let hash = fields.next().unwrap_or("").trim().to_string();
        let at: i64 = fields.next().unwrap_or("0").trim().parse().unwrap_or(0);
        let subject = fields.next().unwrap_or("").trim().to_string();
        let body = fields.next().unwrap_or("").trim().to_string();
        let mut files = Vec::new();
        let mut stats = Vec::new();
        let mut more_files = 0;
        for line in fields.next().unwrap_or("").lines() {
            // `added<TAB>deleted<TAB>path`; a binary file has `-` for both counts.
            let mut parts = line.trim().splitn(3, '\t');
            let (Some(added), Some(deleted), Some(path)) =
                (parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            if files.len() >= MAX_FILES {
                more_files += 1;
                continue;
            }
            files.push(path.to_string());
            stats.push(if added == "-" {
                format!("binary {path}")
            } else {
                format!("+{added} -{deleted} {path}")
            });
        }
        if hash.is_empty() || subject.is_empty() {
            continue;
        }
        commits.push(CommitInfo {
            hash,
            subject,
            body,
            author_time_ms: at * 1000,
            files,
            stats,
            more_files,
        });
    }
    Ok(commits)
}

pub async fn capture_git_history(
    pool: &SqlitePool,
    repo_root: &Path,
    limit: usize,
) -> Result<GitCaptureResult, AxError> {
    let commits = run_git_log(repo_root, limit.clamp(1, 500)).map_err(AxError::Other)?;

    let mut result = GitCaptureResult {
        scanned: commits.len(),
        captured: 0,
        skipped_existing: 0,
        skipped_trivial: 0,
        upgraded: 0,
    };

    for commit in commits {
        if is_trivial(&commit.subject) {
            result.skipped_trivial += 1;
            continue;
        }
        let id = format!("git-{}", &commit.hash[..commit.hash.len().min(12)]);
        let (subject, message) = message_text(&commit);
        let turn = turn_of_commit(pool, &commit.hash).await;
        let body = format!("{message}{}", details_text(&commit, turn.as_deref()));
        let embedding = crate::embed::embedding_to_blob(&crate::embed::embed_text(&body));
        let outcome = sqlx::query(
            r#"INSERT OR IGNORE INTO memories
               (id, kind, title, body, tags, files, confidence, source, created_at, updated_at, embedding)
               VALUES (?, 'git', ?, ?, '["git"]', ?, 0.8, 'git', ?, ?, ?)"#,
        )
        .bind(&id)
        .bind(subject.chars().take(120).collect::<String>())
        .bind(&body)
        .bind(serde_json::to_string(&commit.files).unwrap_or_else(|_| "[]".into()))
        .bind(commit.author_time_ms)
        .bind(commit.author_time_ms)
        .bind(embedding)
        .execute(pool)
        .await
        .map_err(|e| AxError::Database(DatabaseError::new(e.to_string())))?;

        if outcome.rows_affected() > 0 {
            let (_, model) = crate::embed::embed_labeled("ax");
            crate::brain::stamp_memory(pool, &id, "git", model).await?;
            if let Some(row) = crate::store::get(pool, &id).await? {
                crate::store::write_derived_columns(pool, &row)
                    .await
                    .map_err(|e| AxError::Database(DatabaseError::new(e.to_string())))?;
                crate::brain::register_cues(pool, &row, &[]).await?;
            }
            result.captured += 1;
        } else {
            // A memory an older build wrote holds the message only. It gets the
            // details when nobody has edited it since.
            let upgraded = sqlx::query(
                "UPDATE memories SET body = ?, embedding = ?
                 WHERE id = ? AND source = 'git' AND body = ?",
            )
            .bind(&body)
            .bind(crate::embed::embedding_to_blob(&crate::embed::embed_text(
                &body,
            )))
            .bind(&id)
            .bind(&message)
            .execute(pool)
            .await
            .map_err(|e| AxError::Database(DatabaseError::new(e.to_string())))?;
            if upgraded.rows_affected() > 0 {
                if let Some(row) = crate::store::get(pool, &id).await? {
                    crate::store::write_derived_columns(pool, &row)
                        .await
                        .map_err(|e| AxError::Database(DatabaseError::new(e.to_string())))?;
                }
                result.upgraded += 1;
            }
            result.skipped_existing += 1;
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_commit_memory_names_the_commit_its_turn_and_what_changed() {
        let commit = CommitInfo {
            hash: "290e2ec4d055acf743b53e1515a16693566f04a0".into(),
            subject: "Add the tax rule".into(),
            body: "Invoices over a thousand.".into(),
            author_time_ms: 1_790_000_000_000,
            files: vec!["tax_rule.rs".into()],
            stats: vec!["+12 -3 tax_rule.rs".into()],
            more_files: 4,
        };
        let (subject, message) = message_text(&commit);
        assert_eq!(subject, "Add the tax rule");
        assert_eq!(message, "Add the tax rule\n\nInvoices over a thousand.");
        let details = details_text(&commit, Some("turn-1"));
        assert!(details.starts_with("\n\nCommit: 290e2ec4d055acf743b53e1515a16693566f04a0 ("));
        assert!(details.contains("\nTurn: turn-1 (ax history --id turn-1)"));
        assert!(details.contains("Changed files (5):\n- +12 -3 tax_rule.rs\n- and 4 more"));
        assert!(!details_text(&commit, None).contains("Turn:"));
    }

    #[test]
    fn trivial_subjects_are_skipped() {
        assert!(is_trivial("wip"));
        assert!(is_trivial("Merge branch 'main'"));
        assert!(is_trivial("typo"));
        assert!(!is_trivial("Fix incremental sync to hash file contents"));
    }
}
