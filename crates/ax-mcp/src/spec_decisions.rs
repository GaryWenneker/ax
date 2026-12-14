//! An approved spec is also a decision in the Vault.
//!
//! The knowledge "Gary approved the focus lap on 27 November" used to live
//! only in `docs/specs/<id>/SPEC.md`: `ax recall` and `ax history` found
//! nothing, so an agent working on a text box designed from scratch. Each
//! approved spec now has one Vault memory of kind `decision` (source
//! `spec:<id>`) with the approval date, the approver's words, the goal, the
//! files it names and triggers from its topic words. Approving a spec writes
//! it; a changed spec updates it; [`sync_all`] backfills existing specs and
//! reports what it would do first when `apply` is false.

use std::path::Path;

use serde_json::{json, Value};
use sqlx::SqlitePool;

use ax_memory::{MemoryRow, RememberInput};

/// What an approved spec says about its approval.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SpecApproval {
    pub id: String,
    pub path: String,
    pub title: String,
    pub goal: String,
    /// `YYYY-MM-DD`, from the status line.
    pub approved_on: Option<String>,
    pub approver: Option<String>,
    /// The approver's own words, the quoted part of the status line.
    pub words: Option<String>,
    pub files: Vec<String>,
    pub triggers: Vec<String>,
}

/// The source a spec's decision memory carries.
pub fn source_of(id: &str) -> String {
    format!("spec:{id}")
}

fn status_line(text: &str) -> Option<&str> {
    text.lines()
        .take(40)
        .find(|l| l.trim().to_ascii_lowercase().starts_with("status:"))
}

fn first_date(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    (0..bytes.len().saturating_sub(9)).find_map(|i| {
        let s = &text.get(i..i + 10)?;
        let ok = s.char_indices().all(|(j, c)| match j {
            4 | 7 => c == '-',
            _ => c.is_ascii_digit(),
        });
        ok.then(|| s.to_string())
    })
}

/// A date written out, `27 November 2026` or `November 27, 2026`, as `YYYY-MM-DD`.
fn written_date(text: &str) -> Option<String> {
    const MONTHS: [&str; 12] = [
        "january",
        "february",
        "march",
        "april",
        "may",
        "june",
        "july",
        "august",
        "september",
        "october",
        "november",
        "december",
    ];
    let words: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    for (i, w) in words.iter().enumerate() {
        let Some(m) = MONTHS.iter().position(|name| name == w) else {
            continue;
        };
        let num = |j: usize| words.get(j).and_then(|x| x.parse::<u32>().ok());
        let (day, year) = match (i.checked_sub(1).and_then(num), num(i + 1), num(i + 2)) {
            (Some(d), Some(y), _) if d <= 31 && y > 1900 => (d, y),
            (_, Some(d), Some(y)) if d <= 31 && y > 1900 => (d, y),
            _ => continue,
        };
        return Some(format!("{year:04}-{:02}-{day:02}", m + 1));
    }
    None
}

/// Parse an approved spec's text. `None` for a draft or a spec without a
/// status line that says approved.
pub fn parse(id: &str, path: &str, text: &str) -> Option<SpecApproval> {
    let status = status_line(text)?;
    if !crate::preflight_gate::spec_is_approved(status) {
        return None;
    }
    let after = status.split_once(':').map(|x| x.1).unwrap_or("");
    let approver = after
        .split_once(" by ")
        .map(|(_, rest)| {
            rest.split(" on ")
                .next()
                .unwrap_or(rest)
                .trim_matches(|c: char| c == '*' || c.is_whitespace())
                .to_string()
        })
        .filter(|s| !s.is_empty() && s.len() < 60);
    let words = after
        .split_once("(\"")
        .and_then(|(_, rest)| rest.split_once('"'))
        .map(|(w, _)| w.to_string());
    let title = text
        .lines()
        .find(|l| l.starts_with("# "))
        .map(|l| {
            l.trim_start_matches("# ")
                .trim_start_matches("SPEC:")
                .trim()
                .to_string()
        })
        .unwrap_or_else(|| id.to_string());
    let mut goal = String::new();
    let mut in_goal = false;
    for line in text.lines() {
        if line.starts_with("## ") {
            if in_goal {
                break;
            }
            in_goal = line.to_ascii_lowercase().contains("goal");
            continue;
        }
        if in_goal && !line.trim().is_empty() {
            goal.push_str(line.trim());
            goal.push(' ');
        }
    }
    let mut files: Vec<String> = vec![path.to_string()];
    for word in text.split(|c: char| c.is_whitespace() || "`()[],;\"'".contains(c)) {
        let word = word.trim_end_matches(['.', ':']);
        if word.contains('/')
            && word.contains('.')
            && !word.contains("://")
            && !word.starts_with('/')
            && !word.contains("..")
            && word.split('/').count() >= 2
            && !files.iter().any(|f| f == word)
            && files.len() < 12
        {
            files.push(word.to_string());
        }
    }
    let mut triggers: Vec<String> = Vec::new();
    for part in id.split(['-', '_']).filter(|p| p.len() > 2) {
        if !triggers.iter().any(|t| t == part) {
            triggers.push(part.to_string());
        }
    }
    // Plain title words (not stems: a trigger is matched as written).
    const SKIP: &[&str] = &[
        "the", "and", "for", "with", "that", "this", "from", "into", "all", "are", "its", "our",
        "per", "how", "what", "when", "spec", "new", "one", "every",
    ];
    for word in title
        .split(|c: char| !c.is_alphanumeric())
        .map(str::to_lowercase)
    {
        if word.len() > 2
            && !SKIP.contains(&word.as_str())
            && !triggers.contains(&word)
            && triggers.len() < 10
        {
            triggers.push(word);
        }
    }
    Some(SpecApproval {
        id: id.to_string(),
        path: path.to_string(),
        title,
        goal: goal.trim().to_string(),
        approved_on: first_date(status).or_else(|| written_date(status)),
        approver,
        words,
        files,
        triggers,
    })
}

/// The Vault memory for an approved spec, and its triggers.
pub fn decision_input(spec: &SpecApproval) -> (RememberInput, Vec<String>) {
    let mut who = String::new();
    if let Some(on) = &spec.approved_on {
        who.push_str(&format!(" on {on}"));
    }
    if let Some(by) = &spec.approver {
        who.push_str(&format!(" by {by}"));
    }
    if let Some(words) = &spec.words {
        who.push_str(&format!(" (\"{words}\")"));
    }
    let goal = ax_utils::truncate_chars(&spec.goal, 600, "…");
    let body = format!(
        "Spec `{}` was approved{who}. {goal}\n\nThis is the agreement for this topic: follow it, and read {} before changing what it covers. Ask the user when the work seems to need something else.",
        spec.id, spec.path
    );
    let mut tags = vec![
        "spec".to_string(),
        format!("spec:{}", spec.id),
        "approved".to_string(),
    ];
    if let Some(on) = &spec.approved_on {
        tags.push(format!("approved:{on}"));
    }
    (
        RememberInput {
            title: format!("Approved spec: {}", spec.title),
            body,
            kind: Some("decision".into()),
            tags,
            files: spec.files.clone(),
            source: Some(source_of(&spec.id)),
        },
        spec.triggers.clone(),
    )
}

/// The decision memory of spec `id`, when there is one.
pub async fn decision_of(pool: &SqlitePool, id: &str) -> Option<MemoryRow> {
    let found: Option<String> = sqlx::query_scalar(
        "SELECT id FROM memories WHERE source = ? ORDER BY updated_at DESC LIMIT 1",
    )
    .bind(source_of(id))
    .fetch_optional(pool)
    .await
    .ok()
    .flatten();
    ax_memory::get(pool, &found?).await.ok().flatten()
}

/// What [`sync`] did or would do for one spec.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Created,
    Updated,
    Unchanged,
}

impl Outcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Outcome::Created => "created",
            Outcome::Updated => "updated",
            Outcome::Unchanged => "unchanged",
        }
    }
}

/// Write (or with `apply` false, only work out) the decision memory of one
/// approved spec.
pub async fn sync(
    pool: &SqlitePool,
    spec: &SpecApproval,
    apply: bool,
) -> Result<(Outcome, Option<String>), String> {
    let (input, triggers) = decision_input(spec);
    match decision_of(pool, &spec.id).await {
        Some(existing) if existing.title == input.title && existing.body == input.body => {
            Ok((Outcome::Unchanged, Some(existing.id)))
        }
        Some(existing) => {
            if apply {
                ax_memory::update(pool, &existing.id, input)
                    .await
                    .map_err(|e| e.to_string())?;
                if let Some(row) = ax_memory::get(pool, &existing.id)
                    .await
                    .map_err(|e| e.to_string())?
                {
                    ax_memory::brain::register_cues(pool, &row, &triggers)
                        .await
                        .map_err(|e| e.to_string())?;
                }
            }
            Ok((Outcome::Updated, Some(existing.id)))
        }
        None => {
            if !apply {
                return Ok((Outcome::Created, None));
            }
            let row = ax_memory::remember_with_triggers(pool, input, &triggers)
                .await
                .map_err(|e| e.to_string())?;
            Ok((Outcome::Created, Some(row.id)))
        }
    }
}

/// Read `docs/specs/<id>/SPEC.md` when it is approved.
pub fn read_spec(root: &Path, id: &str) -> Option<SpecApproval> {
    let path = format!("docs/specs/{id}/SPEC.md");
    let text = std::fs::read_to_string(root.join(&path)).ok()?;
    parse(id, &path, &text)
}

/// Every approved spec under `docs/specs/`, sorted by id.
pub fn approved_specs(root: &Path) -> Vec<SpecApproval> {
    let Ok(dir) = std::fs::read_dir(root.join("docs").join("specs")) else {
        return Vec::new();
    };
    let mut ids: Vec<String> = dir
        .flatten()
        .filter(|e| e.path().join("SPEC.md").is_file())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    ids.sort();
    ids.iter().filter_map(|id| read_spec(root, id)).collect()
}

/// Backfill or refresh the decision memory of every approved spec. With
/// `apply` false nothing is written: the reply lists what would change.
pub async fn sync_all(pool: &SqlitePool, root: &Path, apply: bool) -> Result<Value, String> {
    let mut rows = Vec::new();
    let (mut created, mut updated, mut unchanged) = (0, 0, 0);
    for spec in approved_specs(root) {
        let (outcome, memory) = sync(pool, &spec, apply).await?;
        match outcome {
            Outcome::Created => created += 1,
            Outcome::Updated => updated += 1,
            Outcome::Unchanged => unchanged += 1,
        }
        rows.push(json!({
            "spec": spec.id,
            "outcome": outcome.as_str(),
            "memory": memory,
            "approvedOn": spec.approved_on,
            "approver": spec.approver,
            "words": spec.words,
            "triggers": spec.triggers,
        }));
    }
    let verb = if apply { "" } else { "would be " };
    let text = format!(
        "Approved specs as Vault decisions: {created} {verb}created, {updated} {verb}updated, {unchanged} unchanged.{}",
        if apply {
            ""
        } else {
            " Dry run: nothing was written. Pass apply=true (CLI: --args '{\"action\":\"decisions\",\"apply\":true}') to write."
        }
    );
    Ok(json!({
        "text": text,
        "applied": apply,
        "created": created,
        "updated": updated,
        "unchanged": unchanged,
        "specs": rows,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FOCUS: &str = "# SPEC: a light that laps the border of a focused text box (ax-admin)\n\nStatus: **approved** by Gary Wenneker on 2026-11-27 (\"Approve spec\")\nScope: `crates/ax-admin/web-ui` only.\n\n## Goal\n\nWhen the cursor enters a text box anywhere in the remote admin, a highlight\ntravels once around its border. Change `crates/ax-admin/web-ui/src/styles/design.css`.\n\n## Decisions\n";

    #[test]
    fn the_status_line_gives_date_approver_and_words() {
        let spec = parse(
            "admin-focus-lap",
            "docs/specs/admin-focus-lap/SPEC.md",
            FOCUS,
        )
        .unwrap();
        assert_eq!(spec.approved_on.as_deref(), Some("2026-11-27"));
        assert_eq!(spec.approver.as_deref(), Some("Gary Wenneker"));
        assert_eq!(spec.words.as_deref(), Some("Approve spec"));
        assert!(spec.goal.starts_with("When the cursor enters a text box"));
        assert!(spec
            .files
            .contains(&"crates/ax-admin/web-ui/src/styles/design.css".to_string()));
        for t in ["focus", "lap", "admin", "border", "text", "box"] {
            assert!(
                spec.triggers.iter().any(|x| x == t),
                "{t}: {:?}",
                spec.triggers
            );
        }
        let (input, _) = decision_input(&spec);
        assert_eq!(input.kind.as_deref(), Some("decision"));
        assert!(input
            .body
            .contains("approved on 2026-11-27 by Gary Wenneker (\"Approve spec\")"));
    }

    #[test]
    fn a_written_out_date_is_read() {
        let text = "# Fixes\n\nStatus: **approved by the owner on 27 November 2026**\n";
        let spec = parse(
            "full-review-fixes",
            "docs/specs/full-review-fixes/SPEC.md",
            text,
        )
        .unwrap();
        assert_eq!(spec.approved_on.as_deref(), Some("2026-11-27"));
        assert_eq!(
            written_date("approved on November 3, 2026").as_deref(),
            Some("2026-11-03")
        );
    }

    #[test]
    fn a_draft_is_not_a_decision() {
        let draft = FOCUS.replace("**approved** by", "draft, not approved by");
        assert!(parse("x", "docs/specs/x/SPEC.md", &draft).is_none());
    }

    #[tokio::test]
    async fn backfill_is_a_dry_run_first_and_idempotent() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("docs/specs/admin-focus-lap")).unwrap();
        std::fs::write(root.join("docs/specs/admin-focus-lap/SPEC.md"), FOCUS).unwrap();
        std::fs::create_dir_all(root.join("docs/specs/draft-one")).unwrap();
        std::fs::write(
            root.join("docs/specs/draft-one/SPEC.md"),
            "# Draft\n\nStatus: draft\n",
        )
        .unwrap();
        let ax = ax_core::Ax::init(root).await.unwrap();
        let pool = ax.db_pool();
        let dry = sync_all(pool, root, false).await.unwrap();
        assert_eq!(dry["created"], 1);
        assert!(decision_of(pool, "admin-focus-lap").await.is_none());
        let applied = sync_all(pool, root, true).await.unwrap();
        assert_eq!(applied["created"], 1);
        let row = decision_of(pool, "admin-focus-lap").await.unwrap();
        assert_eq!(row.kind, "decision");
        let again = sync_all(pool, root, true).await.unwrap();
        assert_eq!(again["unchanged"], 1);
        // A changed spec updates the same memory.
        std::fs::write(
            root.join("docs/specs/admin-focus-lap/SPEC.md"),
            FOCUS.replace("travels once", "travels twice"),
        )
        .unwrap();
        let changed = sync_all(pool, root, true).await.unwrap();
        assert_eq!(changed["updated"], 1);
        let after = decision_of(pool, "admin-focus-lap").await.unwrap();
        assert_eq!(after.id, row.id);
        assert!(after.body.contains("travels twice"));
        let found = ax_memory::recall(pool, "focus lap text box border", 5)
            .await
            .unwrap();
        assert!(found.iter().any(|m| m.memory.id == row.id));
    }
}
