//! Replay Intelligence: what a new agent or a new chat needs to continue
//! earlier work. The package is assembled from what the session recorded.
//! Identifiers, versions, hashes and the text of mandatory rules are copied,
//! never rewritten, and [`verify`] checks them byte for byte. Similar wording
//! is not correctness: a summary a model wrote is accepted only where every
//! statement cites an entry that exists.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::capability::approx_tokens;

pub const REPLAY_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Turn {
    pub turn_id: String,
    /// `user`, `assistant` or `tool`.
    pub role: String,
    pub text: String,
}

/// Something the session recorded as worth keeping.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: String,
    /// `decision`, `completed`, `remaining`, `blocker`, `question` or `fact`.
    pub kind: String,
    pub text: String,
    #[serde(default)]
    pub turn_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reference {
    /// `spec`, `plan`, `rule`, `skill` or `file`.
    pub kind: String,
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hash: Option<String>,
    /// The text of a mandatory rule, delivered again as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default)]
    pub mandatory: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Session {
    pub session_id: String,
    pub chat_id: String,
    /// The agent that did the work, e.g. `claude-code`.
    pub agent: String,
    pub objective: Option<String>,
    pub turns: Vec<Turn>,
    pub entries: Vec<Entry>,
    pub references: Vec<Reference>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayPackage {
    pub schema_version: u32,
    pub session_id: String,
    pub chat_id: String,
    pub source_agent: String,
    pub last_turn_id: String,
    pub objective: String,
    pub decisions: Vec<Entry>,
    pub completed: Vec<Entry>,
    pub remaining: Vec<Entry>,
    pub blockers: Vec<Entry>,
    pub open_questions: Vec<Entry>,
    pub facts: Vec<Entry>,
    pub references: Vec<Reference>,
    pub next_actions: Vec<String>,
    /// Sections the session gave nothing for.
    pub missing: Vec<String>,
    /// Present sections out of the six a continuation needs.
    pub completeness: f64,
    /// Entries left out to fit the budget, oldest first.
    pub trimmed: u32,
    pub tokens: u64,
}

fn of_kind(session: &Session, kind: &str) -> Vec<Entry> {
    session
        .entries
        .iter()
        .filter(|entry| entry.kind == kind)
        .cloned()
        .collect()
}

fn size(package: &ReplayPackage) -> u64 {
    let entries = [
        &package.decisions,
        &package.completed,
        &package.remaining,
        &package.blockers,
        &package.open_questions,
        &package.facts,
    ];
    approx_tokens(&package.objective)
        + entries
            .iter()
            .flat_map(|list| list.iter())
            .map(|entry| approx_tokens(&entry.text) + 4)
            .sum::<u64>()
        + package
            .references
            .iter()
            .map(|reference| approx_tokens(reference.text.as_deref().unwrap_or("")) + 8)
            .sum::<u64>()
}

/// Assemble the package. Over budget, facts go first and then completed work,
/// oldest first; decisions, blockers, open questions, remaining work and
/// every reference always stay.
pub fn build(session: &Session, budget_tokens: u64) -> ReplayPackage {
    let objective = session
        .objective
        .clone()
        .or_else(|| {
            session
                .turns
                .iter()
                .find(|turn| turn.role == "user")
                .map(|turn| turn.text.clone())
        })
        .unwrap_or_default();
    let remaining = of_kind(session, "remaining");
    let open_questions = of_kind(session, "question");
    let blockers = of_kind(session, "blocker");
    let mut next_actions: Vec<String> = blockers
        .iter()
        .map(|entry| format!("Resolve blocker {}: {}", entry.id, entry.text))
        .collect();
    next_actions.extend(
        open_questions
            .iter()
            .map(|entry| format!("Get an answer to {}: {}", entry.id, entry.text)),
    );
    next_actions.extend(
        remaining
            .iter()
            .take(3)
            .map(|entry| format!("Continue with {}: {}", entry.id, entry.text)),
    );

    let mut package = ReplayPackage {
        schema_version: REPLAY_SCHEMA_VERSION,
        session_id: session.session_id.clone(),
        chat_id: session.chat_id.clone(),
        source_agent: session.agent.clone(),
        last_turn_id: session
            .turns
            .last()
            .map(|turn| turn.turn_id.clone())
            .unwrap_or_default(),
        objective,
        decisions: of_kind(session, "decision"),
        completed: of_kind(session, "completed"),
        remaining,
        blockers,
        open_questions,
        facts: of_kind(session, "fact"),
        references: session.references.clone(),
        next_actions,
        missing: Vec::new(),
        completeness: 0.0,
        trimmed: 0,
        tokens: 0,
    };
    let sections: [(&str, bool); 6] = [
        ("objective", !package.objective.trim().is_empty()),
        ("decisions", !package.decisions.is_empty()),
        (
            "current_state",
            !package.completed.is_empty() || !package.remaining.is_empty(),
        ),
        (
            "specification",
            package
                .references
                .iter()
                .any(|reference| reference.kind == "spec"),
        ),
        (
            "rules",
            package
                .references
                .iter()
                .any(|reference| reference.kind == "rule"),
        ),
        ("next_actions", !package.next_actions.is_empty()),
    ];
    package.missing = sections
        .iter()
        .filter(|(_, present)| !present)
        .map(|(name, _)| (*name).to_string())
        .collect();
    package.completeness =
        sections.iter().filter(|(_, present)| *present).count() as f64 / sections.len() as f64;
    while size(&package) > budget_tokens {
        if !package.facts.is_empty() {
            package.facts.remove(0);
        } else if !package.completed.is_empty() {
            package.completed.remove(0);
        } else {
            break;
        }
        package.trimmed += 1;
    }
    package.tokens = size(&package);
    package
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Verification {
    /// Identifiers, versions, hashes and mandatory texts the session holds.
    pub expected: u32,
    /// Of those, the ones the package holds exactly.
    pub preserved: u32,
    pub lost: Vec<String>,
}

impl Verification {
    pub fn exact(&self) -> bool {
        self.expected == self.preserved
    }
}

/// Exact preservation. Each of these counts as one item: the session id, the
/// chat id, the last turn id; every reference with its id, version and hash;
/// the text of every mandatory reference; the id and text of every decision,
/// blocker, open question and remaining item.
pub fn verify(session: &Session, package: &ReplayPackage) -> Verification {
    let mut out = Verification::default();
    let mut check = |name: String, ok: bool| {
        out.expected += 1;
        if ok {
            out.preserved += 1;
        } else {
            out.lost.push(name);
        }
    };
    check(
        "session_id".into(),
        package.session_id == session.session_id,
    );
    check("chat_id".into(), package.chat_id == session.chat_id);
    if let Some(last) = session.turns.last() {
        check("last_turn_id".into(), package.last_turn_id == last.turn_id);
    }
    for reference in &session.references {
        let found = package
            .references
            .iter()
            .find(|candidate| candidate.kind == reference.kind && candidate.id == reference.id);
        check(
            format!("{}:{}", reference.kind, reference.id),
            found.is_some_and(|found| {
                found.version == reference.version && found.hash == reference.hash
            }),
        );
        if reference.mandatory {
            check(
                format!("{}:{}:text", reference.kind, reference.id),
                found.is_some_and(|found| found.text == reference.text && found.mandatory),
            );
        }
    }
    let kept: Vec<&Entry> = package
        .decisions
        .iter()
        .chain(&package.blockers)
        .chain(&package.open_questions)
        .chain(&package.remaining)
        .collect();
    for entry in session.entries.iter().filter(|entry| {
        matches!(
            entry.kind.as_str(),
            "decision" | "blocker" | "question" | "remaining"
        )
    }) {
        check(
            format!("{}:{}", entry.kind, entry.id),
            kept.contains(&entry),
        );
    }
    out
}

/// Statements of a written summary that cite nothing the session recorded.
/// A statement is a sentence; a citation is `[entry:ID]` or `[turn:ID]`.
pub fn unsupported_statements(summary: &str, session: &Session) -> Vec<String> {
    let entries: BTreeSet<&str> = session
        .entries
        .iter()
        .map(|entry| entry.id.as_str())
        .collect();
    let turns: BTreeSet<&str> = session
        .turns
        .iter()
        .map(|turn| turn.turn_id.as_str())
        .collect();
    let cited = |sentence: &str| -> Option<bool> {
        let mut any = false;
        let mut rest = sentence;
        while let Some(start) = rest.find('[') {
            let after = &rest[start + 1..];
            let Some(end) = after.find(']') else { break };
            if let Some((kind, id)) = after[..end].split_once(':') {
                let known = match kind {
                    "entry" => entries.contains(id),
                    "turn" => turns.contains(id),
                    _ => continue_scan(&mut rest, after, end),
                };
                if !known {
                    return Some(false);
                }
                any = true;
            }
            rest = &after[end..];
        }
        any.then_some(true)
    };
    summary
        .split_inclusive(['.', '!', '?', '\n'])
        .map(str::trim)
        .filter(|sentence| sentence.chars().any(char::is_alphanumeric))
        .filter(|sentence| cited(sentence) != Some(true))
        .map(str::to_string)
        .collect()
}

/// A bracket that is not a citation: skip it.
fn continue_scan<'a>(rest: &mut &'a str, after: &'a str, end: usize) -> bool {
    *rest = &after[end..];
    true
}

/// Ids that are in one package and not in the other.
pub fn difference(a: &ReplayPackage, b: &ReplayPackage) -> (Vec<String>, Vec<String>) {
    let ids = |package: &ReplayPackage| -> BTreeSet<String> {
        package
            .decisions
            .iter()
            .chain(&package.completed)
            .chain(&package.remaining)
            .chain(&package.blockers)
            .chain(&package.open_questions)
            .chain(&package.facts)
            .map(|entry| format!("{}:{}", entry.kind, entry.id))
            .chain(
                package
                    .references
                    .iter()
                    .map(|reference| format!("{}:{}", reference.kind, reference.id)),
            )
            .collect()
    };
    let (a, b) = (ids(a), ids(b));
    (
        a.difference(&b).cloned().collect(),
        b.difference(&a).cloned().collect(),
    )
}

/// The package as text for an agent that takes instructions as Markdown:
/// every vendor's rules and prompt files do.
pub fn render(package: &ReplayPackage) -> String {
    let mut out = format!(
        "# Continue earlier work\n\nSession `{}`, chat `{}`, last turn `{}`, done by `{}`.\n\n## Objective\n\n{}\n",
        package.session_id, package.chat_id, package.last_turn_id, package.source_agent, package.objective
    );
    let mut section = |title: &str, entries: &[Entry]| {
        if !entries.is_empty() {
            out.push_str(&format!("\n## {title}\n\n"));
            for entry in entries {
                out.push_str(&format!("- `{}` {}\n", entry.id, entry.text));
            }
        }
    };
    section("Decisions", &package.decisions);
    section("Completed", &package.completed);
    section("Remaining", &package.remaining);
    section("Blockers", &package.blockers);
    section("Open questions", &package.open_questions);
    section("Facts", &package.facts);
    if !package.references.is_empty() {
        out.push_str("\n## References\n\n");
        for reference in &package.references {
            let version = reference
                .version
                .map(|v| format!(" revision {v}"))
                .unwrap_or_default();
            let hash = reference
                .hash
                .as_deref()
                .map(|h| format!(" hash `{h}`"))
                .unwrap_or_default();
            out.push_str(&format!(
                "- {} `{}`{version}{hash}\n",
                reference.kind, reference.id
            ));
            if let (true, Some(text)) = (reference.mandatory, &reference.text) {
                out.push_str(&format!("\n{text}\n\n"));
            }
        }
    }
    if !package.next_actions.is_empty() {
        out.push_str("\n## Next\n\n");
        for (index, action) in package.next_actions.iter().enumerate() {
            out.push_str(&format!("{}. {action}\n", index + 1));
        }
    }
    if !package.missing.is_empty() {
        out.push_str(&format!(
            "\nNot recorded by the session: {}.\n",
            package.missing.join(", ")
        ));
    }
    out
}
