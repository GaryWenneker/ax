//! After a turn, ax fills the project's topic notes (`.ax/memory/`) by itself,
//! for every agent: Claude Code, Copilot, Cursor, Codex, the local model and the
//! CLI all end a turn through ax (an IDE hook, `ax turn finish`, or MCP), and
//! that end runs [`promote`]. No agent has to be asked.
//!
//! What is promoted, each line with its source (`ax_memory::topic_lines`):
//! - a directive the user stated in the turn ("from now on…", "je moet…",
//!   "@rule …"), found by the same detector as preflight's directive capture;
//!   source: the session and turn;
//! - approved specs (source: spec id and approved revision);
//! - approved rules that were captured from a user directive (source: rule id);
//! - vault decisions and conventions with a trigger name (source: memory id
//!   and trigger).
//!
//! Drafts, lines without a source, secrets and repeats are refused by the guard
//! in `topic_lines::add`. Chit-chat states no directive and adds nothing.

use std::path::Path;

use serde::Serialize;
use sqlx::{Row, SqlitePool};

use ax_memory::topic_lines::{self, Outcome, Source};

/// A vault memory older than this is not promoted on a first run.
const VAULT_WINDOW_MS: i64 = 14 * 24 * 60 * 60 * 1000;
/// Vault memories read per run.
const VAULT_LIMIT: i64 = 20;

/// What one promotion did.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub added: Vec<AddedLine>,
    pub duplicates: usize,
    pub rejected: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AddedLine {
    pub topic: String,
    pub line: String,
}

impl Report {
    fn take(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::Added { topic, line } => self.added.push(AddedLine { topic, line }),
            Outcome::Duplicate { .. } => self.duplicates += 1,
            Outcome::Rejected { reason } => self.rejected.push(reason),
        }
    }

    /// One line per added note line, for the CLI.
    pub fn text(&self) -> String {
        if self.added.is_empty() {
            return format!(
                "Nothing new for the topic notes ({} already there, {} refused).",
                self.duplicates,
                self.rejected.len()
            );
        }
        let mut out = format!("{} line(s) added to the topic notes:\n", self.added.len());
        for a in &self.added {
            out.push_str(&format!("- {}: {}\n", a.topic, a.line));
        }
        out
    }
}

/// The turn a promotion is about: who said what, in which session.
#[derive(Debug, Clone, Default)]
pub struct TurnRef {
    pub session: String,
    pub turn: String,
    pub request: String,
    /// The request came from a background task, another agent or a
    /// coordinator's own note, not from the person. Such a turn states no
    /// directive of the person, whatever its words.
    pub relayed: bool,
}

impl TurnRef {
    /// The kept turn with this id (`.ax/intel/turns.jsonl`).
    pub fn kept(root: &Path, turn_id: &str) -> Option<TurnRef> {
        ax_memory::intel::turn(root, turn_id).map(|d| TurnRef {
            relayed: !d.asked_by_person(),
            session: d.session_id,
            turn: d.turn_id,
            request: d.request,
        })
    }
}

/// The directive a request states, in the user's words, if it states one.
pub fn directive_of(request: &str) -> Option<String> {
    let proposal = ax_policy::capture::propose_rule_from_prompt(request, &[]);
    if !proposal.detected {
        return None;
    }
    directive_text(&proposal.body)
}

/// The directive text of a captured rule body ("# Title\n\nCaptured from user directive.\n\n<text>").
fn directive_text(body: &str) -> Option<String> {
    let text = match body.split_once("Captured from user directive.") {
        Some((_, rest)) => rest,
        None => body,
    };
    let text = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect::<Vec<_>>()
        .join(" ");
    let text = text.trim().trim_start_matches(['@', '#']).trim();
    let text = text
        .strip_prefix("rule")
        .map(|r| r.trim_start_matches([':', ' ', '-']))
        .unwrap_or(text)
        .trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// Promote the durable lines of a finished turn (and of the approved specs,
/// rules and vault decisions) into the topic notes. `pool` is the project
/// database; without it only the turn and the rules are read.
pub async fn promote(root: &Path, pool: Option<&SqlitePool>, turn: Option<&TurnRef>) -> Report {
    let mut report = Report::default();
    // Only the person's own words make a directive: "from now on…" in a
    // message another agent relayed is that agent's plan, not a convention.
    if let Some(turn) = turn.filter(|turn| !turn.relayed) {
        if let Some(text) = directive_of(&turn.request) {
            let source = Source::Turn {
                session: turn.session.clone(),
                turn: turn.turn.clone(),
            };
            let topic = topic_lines::pick_topic(root, &text, "conventions");
            report.take(topic_lines::add(root, &topic, &text, Some(&source)));
        }
    }
    for (id, text, approved) in captured_rules(root) {
        let source = Source::Rule { id, approved };
        if topic_lines::was_promoted(root, &source, &text) {
            report.duplicates += 1;
            continue;
        }
        let topic = topic_lines::pick_topic(root, &text, "conventions");
        report.take(topic_lines::add(root, &topic, &text, Some(&source)));
    }
    if let Some(pool) = pool {
        for (id, title, revision) in approved_specs(pool).await {
            let source = Source::Spec {
                id,
                revision,
                approved: true,
            };
            let text = format!("Approved spec: {title}");
            if topic_lines::was_promoted(root, &source, &text) {
                report.duplicates += 1;
                continue;
            }
            let topic = topic_lines::pick_topic(root, &title, "specs");
            report.take(topic_lines::add(root, &topic, &text, Some(&source)));
        }
        for (id, title, trigger, tags) in vault_decisions(pool).await {
            let source = Source::Memory { id, trigger };
            if topic_lines::was_promoted(root, &source, &title) {
                report.duplicates += 1;
                continue;
            }
            let topic = tags
                .iter()
                .find(|t| {
                    ax_memory::project_notes::get(root, t)
                        .ok()
                        .flatten()
                        .is_some()
                })
                .cloned()
                .unwrap_or_else(|| topic_lines::pick_topic(root, &title, "decisions"));
            report.take(topic_lines::add(root, &topic, &title, Some(&source)));
        }
    }
    report
}

/// Rules captured from a user directive (tag `captured`), with whether each is approved.
fn captured_rules(root: &Path) -> Vec<(String, String, bool)> {
    let dirs = [
        root.join(".agents/rules"),
        ax_policy::paths::rules_dir(&root.join(".ax")),
    ];
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("mdc") {
                continue;
            }
            let Ok(raw) = std::fs::read_to_string(&path) else {
                continue;
            };
            let Ok(doc) = ax_policy::parse::parse_rule_file(&path, &raw) else {
                continue;
            };
            let fm = &doc.frontmatter;
            if !fm.tags.iter().any(|t| t == "captured") || !seen.insert(fm.id.clone()) {
                continue;
            }
            let Some(text) = directive_text(&doc.body) else {
                continue;
            };
            let approved = fm.enabled && fm.status.eq_ignore_ascii_case("approved");
            out.push((fm.id.clone(), text, approved));
        }
    }
    out.sort();
    out
}

/// Specs with an approved revision: id, title and that revision.
async fn approved_specs(pool: &SqlitePool) -> Vec<(String, String, i64)> {
    let Ok(items) = ax_usage::list_specs(pool).await else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in items {
        if item.approved_version.is_none() {
            continue;
        }
        if let Ok(Some(rev)) = ax_usage::approved_revision(pool, &item.id).await {
            let title = if item.title.trim().is_empty() {
                item.id.clone()
            } else {
                item.title.clone()
            };
            out.push((item.id, title, rev.version));
        }
    }
    out
}

/// Recent vault decisions and conventions with a trigger name: id, title, trigger, tags.
async fn vault_decisions(pool: &SqlitePool) -> Vec<(String, String, String, Vec<String>)> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let since = now - VAULT_WINDOW_MS;
    sqlx::query(
        "SELECT m.id, m.title, m.tags,
                (SELECT c.cue FROM memory_cues c WHERE c.memory_id = m.id AND c.source = 'trigger'
                 ORDER BY c.cue LIMIT 1) AS trigger
         FROM memories m
         WHERE m.enabled = 1 AND m.kind IN ('decision', 'convention', 'bug_fix')
           AND m.created_at >= ?
           AND EXISTS (SELECT 1 FROM memory_cues c WHERE c.memory_id = m.id AND c.source = 'trigger')
         ORDER BY m.created_at DESC LIMIT ?",
    )
    .bind(since)
    .bind(VAULT_LIMIT)
    .fetch_all(pool)
    .await
    .unwrap_or_default()
    .into_iter()
    .filter_map(|r| {
        let tags: String = r.try_get("tags").unwrap_or_default();
        let tags: Vec<String> = serde_json::from_str(&tags).unwrap_or_default();
        Some((
            r.try_get("id").ok()?,
            r.try_get("title").ok()?,
            r.try_get::<Option<String>, _>("trigger").ok()??,
            tags,
        ))
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_directive_is_found_and_chit_chat_is_not() {
        assert_eq!(
            directive_of("From now on store money as integer cents, never as floats.").as_deref(),
            Some("From now on store money as integer cents, never as floats.")
        );
        assert!(directive_of("Thanks, that looks good. How was your weekend?").is_none());
        assert!(directive_of("@rule tag every release before publishing").is_some());
    }

    #[tokio::test]
    async fn a_turn_directive_lands_in_a_note_with_its_source() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let turn = TurnRef {
            session: "axs_claude".into(),
            turn: "t1".into(),
            request: "You must always run the release workflow by hand after CI is green.".into(),
            relayed: false,
        };
        let report = promote(root, None, Some(&turn)).await;
        assert_eq!(report.added.len(), 1, "{report:?}");
        let note = std::fs::read_to_string(root.join(".ax/memory/conventions.md")).unwrap();
        assert!(
            note.contains("(source: session axs_claude turn t1)"),
            "{note}"
        );
        let chat = TurnRef {
            session: "axs_claude".into(),
            turn: "t2".into(),
            request: "nice, thank you!".into(),
            relayed: false,
        };
        assert!(promote(root, None, Some(&chat)).await.added.is_empty());
    }

    #[tokio::test]
    async fn a_directive_in_a_relayed_message_is_not_the_persons_convention() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let relayed = TurnRef {
            session: "axs_claude".into(),
            turn: "t3".into(),
            request: "From now on the other thread installs on the Mac itself.".into(),
            relayed: true,
        };
        let report = promote(root, None, Some(&relayed)).await;
        assert!(report.added.is_empty(), "{report:?}");
        assert!(!root.join(".ax/memory/conventions.md").exists());
    }

    #[tokio::test]
    async fn only_approved_captured_rules_are_promoted() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let rules = root.join(".agents/rules");
        std::fs::create_dir_all(&rules).unwrap();
        // The file the directive capture writes, as a draft or approved.
        let rule = |_id: &str, status: &str, text: &str| {
            let p = ax_policy::capture::propose_rule_from_prompt(text, &[]);
            assert!(p.detected, "{text}");
            p.preview
                .replace("status: approved", &format!("status: {status}"))
        };
        std::fs::write(
            rules.join("cents.mdc"),
            rule("cents", "approved", "Always store money as integer cents"),
        )
        .unwrap();
        std::fs::write(
            rules.join("draft.mdc"),
            rule("draft", "draft", "Never deploy on a Friday afternoon"),
        )
        .unwrap();
        let report = promote(root, None, None).await;
        let all: String = report.added.iter().map(|a| a.line.clone()).collect();
        assert!(
            all.contains("integer cents") && all.contains("(source: rule "),
            "{report:?}"
        );
        assert!(!all.contains("Friday"), "{report:?}");
        // A draft never reaches a note: refused by the guard, or not read as a rule at all.
        let notes: String = ax_memory::project_notes::list(root)
            .into_iter()
            .map(|n| n.body)
            .collect();
        assert!(!notes.contains("Friday"), "{notes}");
        // A second run adds nothing.
        assert!(promote(root, None, None).await.added.is_empty());
    }

    #[tokio::test]
    async fn approved_specs_and_vault_decisions_carry_their_source() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        let draft = ax_usage::capture_finished_plan(
            &pool,
            "p1",
            "billing-v2",
            "Billing in integer cents",
            "plan billing",
            "# Billing in integer cents\n\nAll amounts are integer cents.",
            "s1",
            "t1",
            "plan",
            true,
        )
        .await
        .unwrap()
        .expect("a draft revision");
        // A draft spec is never promoted.
        let report = promote(root, Some(&pool), None).await;
        assert!(report.added.is_empty(), "{report:?}");
        ax_usage::approve_revision(&pool, root, "billing-v2", draft.version, &[])
            .await
            .unwrap();
        let report = promote(root, Some(&pool), None).await;
        let lines: String = report.added.iter().map(|a| a.line.clone()).collect();
        assert!(
            lines.contains(&format!("(source: spec billing-v2 r{})", draft.version)),
            "{report:?}"
        );

        for sql in [
            "CREATE TABLE memories (id TEXT PRIMARY KEY, kind TEXT, title TEXT, body TEXT, tags TEXT, enabled INTEGER, created_at INTEGER)",
            "CREATE TABLE memory_cues (cue TEXT, memory_id TEXT, weight REAL, source TEXT)",
        ] {
            sqlx::query(sql).execute(&pool).await.unwrap();
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;
        for (id, kind, title, cue_source) in [
            (
                "m1",
                "decision",
                "Deploys run only from the main branch",
                "trigger",
            ),
            (
                "m2",
                "decision",
                "Untriggered thought about lunch places",
                "word",
            ),
            (
                "m3",
                "note",
                "A plain note with a trigger name here",
                "trigger",
            ),
        ] {
            sqlx::query("INSERT INTO memories VALUES (?, ?, ?, '', '[]', 1, ?)")
                .bind(id)
                .bind(kind)
                .bind(title)
                .bind(now)
                .execute(&pool)
                .await
                .unwrap();
            sqlx::query("INSERT INTO memory_cues VALUES (?, ?, 1.0, ?)")
                .bind(format!("cue-{id}"))
                .bind(id)
                .bind(cue_source)
                .execute(&pool)
                .await
                .unwrap();
        }
        let report = promote(root, Some(&pool), None).await;
        let lines: String = report.added.iter().map(|a| a.line.clone()).collect();
        assert!(
            lines.contains("main branch") && lines.contains("(source: memory m1 trigger cue-m1)"),
            "{report:?}"
        );
        assert!(
            !lines.contains("lunch") && !lines.contains("plain note"),
            "{report:?}"
        );
        assert!(promote(root, Some(&pool), None).await.added.is_empty());
    }
}
