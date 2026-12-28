//! `<ax_recovery>`: what a chat gets back after its context was compacted.
//!
//! `ax context-hook` notes the compaction ([`ax_usage::context_reset::Capture`]).
//! The chat's next prompt hook or preflight claims that note and gets one
//! block with the request the chat was on, what is open, its decisions, the
//! standing instructions the person gave in it and its last turns. Nothing is
//! stored for it: the block is read from the turns ax kept of the chat, the
//! record of its feature and its `ax_session` notes.
//!
//! The block is sent once per compaction and holds at most
//! [`RECOVERY_BUDGET_CHARS`] characters. It says whether `HEAD` moved since
//! the compaction, and every outcome in it is marked as what the assistant
//! reported.

use std::path::Path;

use ax_memory::intel::handoff::FeatureHandoff;
use ax_memory::intel::{minute_of, TurnDigest};
use ax_usage::context_reset::Capture;
use ax_usage::WorkingContext;

/// Most characters of a recovery block, its tags included.
pub const RECOVERY_BUDGET_CHARS: usize = 4_000;

const CLOSE: &str = "</ax_recovery>";
/// Standing instructions and note lines given, the newest of each.
const MAX_LIST: usize = 6;
/// Last turns given.
const MAX_TURNS: usize = 5;

/// The recovery block of the chat `session` that asks `prompt`, when a
/// compaction of it still waits. `notes_shown` says the caller already gives
/// the chat's `ax_session` notes, so the block points to them.
pub async fn block(root: &Path, session: &str, prompt: &str, notes_shown: bool) -> Option<String> {
    let at = root.to_path_buf();
    let waits = tokio::task::spawn_blocking(move || ax_usage::context_reset::capture_waits(&at))
        .await
        .unwrap_or(false);
    if !waits {
        return None;
    }
    let now = ax_memory::intel::now_ms();
    let ids = chat_ids(root, session, prompt, now).await;
    let (at, wanted) = (root.to_path_buf(), ids.clone());
    let (capture, mut ids, turns, handoff, head_now) = tokio::task::spawn_blocking(move || {
        let capture = ax_usage::context_reset::claim_capture(&at, &wanted, now)?;
        let mut ids = wanted;
        for id in ax_memory::subject::known_aliases(&at, &capture.session) {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        let mut turns: Vec<TurnDigest> = ax_memory::intel::all_turns(&at)
            .into_iter()
            .filter(|d| ids.contains(&d.session_id))
            .collect();
        turns.sort_by_key(|d| std::cmp::Reverse(d.at_ms));
        let handoff = (!capture.feature.is_empty())
            .then(|| {
                ax_memory::intel::handoff::handoffs(&at)
                    .into_iter()
                    .find(|h| h.feature == capture.feature)
            })
            .flatten();
        let folder = Path::new(&capture.folder);
        let head_now =
            ax_usage::context_reset::git_head(if folder.is_dir() { folder } else { &at });
        Some((capture, ids, turns, handoff, head_now))
    })
    .await
    .ok()
    .flatten()?;
    let mut notes = Vec::new();
    if !notes_shown {
        ids.dedup();
        for id in &ids {
            if let Ok(Some(stored)) = ax_usage::project_working_context(root, id).await {
                notes.push(stored.context);
            }
        }
    }
    format_recovery(
        &Kept {
            capture: &capture,
            turns: &turns,
            notes: &notes,
            notes_shown,
            handoff: handoff.as_ref(),
            head_now: head_now.as_deref(),
        },
        RECOVERY_BUDGET_CHARS,
    )
}

/// Every id the chat that asks is known by: the one it gave, the ones its
/// earlier prompts showed, and the sessions that just recorded this prompt (a
/// host's hook files a chat under the host's id, preflight under ax's own).
async fn chat_ids(root: &Path, session: &str, prompt: &str, now: i64) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    let mut add = |id: String| {
        if !id.is_empty() && !ids.contains(&id) {
            ids.push(id);
        }
    };
    add(session.to_string());
    if !session.is_empty() {
        for id in ax_memory::subject::known_aliases(root, session) {
            add(id);
        }
        for id in ax_memory::asked::known_aliases(root, session) {
            add(id);
        }
    }
    let (asked, speaker) = crate::tools::read_prompt(prompt);
    let asked = ax_usage::spoken_text(&asked);
    if speaker.is_empty() && !asked.trim().is_empty() {
        if let Some(registry) = ax_usage::subject_chats::ChatSubjects::open(root).await {
            for id in registry.same_chat(&asked, now).await {
                add(id);
            }
        }
    }
    ids
}

/// What ax kept of a compacted chat.
pub struct Kept<'a> {
    pub capture: &'a Capture,
    /// The chat's kept turns, newest first.
    pub turns: &'a [TurnDigest],
    /// The chat's `ax_session` notes, one per id it is known by.
    pub notes: &'a [WorkingContext],
    /// The caller gives the notes itself.
    pub notes_shown: bool,
    /// The record of the chat's feature, when its branch has one.
    pub handoff: Option<&'a FeatureHandoff>,
    /// The commit `HEAD` names now.
    pub head_now: Option<&'a str>,
}

/// The block, within `budget` characters. `None` when ax kept nothing of the
/// chat: no turn, no request and no note.
pub fn format_recovery(kept: &Kept, budget: usize) -> Option<String> {
    let capture = kept.capture;
    let has_notes = kept.notes.iter().any(|n| {
        !(n.objective.is_empty() && n.decisions.is_empty() && n.open_questions.is_empty())
    });
    if kept.turns.is_empty() && capture.request.is_empty() && !has_notes {
        return None;
    }
    let when = minute_of(capture.at_ms);
    let mut out = Block::new(budget.saturating_sub(CLOSE.chars().count() + 1));
    out.line(&format!(
        "<ax_recovery session=\"{}\" reset=\"{}\" at=\"{when}\">",
        attr(&capture.session),
        attr(&capture.reason),
    ));
    out.line(&format!(
        "This chat's context was compacted at {when}. This is what ax kept of the chat before that; it is sent once. An outcome below is what the assistant reported; ax did not verify it, so check the code before you rely on it."
    ));
    out.line(&head_line(&capture.head, kept.head_now));
    if let Some(line) = feature_line(capture, kept.handoff) {
        out.line(&line);
    }

    // The request the chat was on, and whether it got an outcome.
    let on = kept
        .turns
        .iter()
        .find(|d| !capture.turn.is_empty() && d.turn_id == capture.turn);
    let answered = on.is_some_and(has_outcome);
    let request = if capture.request.is_empty() {
        kept.turns.first().map(|d| one_line(&d.request, 600))
    } else {
        Some(one_line(&capture.request, 600))
    };
    let newest_open =
        capture.request.is_empty() && kept.turns.first().is_some_and(|d| !has_outcome(d));
    let open_request = !capture.request.is_empty() && !answered || newest_open;
    if let Some(request) = &request {
        out.line(&format!(
            "The chat was on: \"{request}\"{}",
            if open_request {
                " (no outcome was kept: it is open)"
            } else {
                " (its outcome is the last turn below)"
            }
        ));
    }

    let mut open: Vec<String> = Vec::new();
    let mut decisions: Vec<String> = Vec::new();
    let mut objective = String::new();
    for note in kept.notes {
        if objective.is_empty() {
            objective = one_line(&note.objective, 300);
        }
        push_new(&mut open, &note.open_questions);
        push_new(&mut decisions, &note.decisions);
    }
    if !objective.is_empty() {
        out.line(&format!("Objective (ax_session notes): {objective}"));
    }
    out.list("Open (ax_session notes):", &newest(&open), 240);
    out.list("Decisions (ax_session notes):", &newest(&decisions), 240);
    if kept.notes_shown {
        out.line("The chat's ax_session notes (objective, decisions, open questions) are in <ax_working_context> of this preflight.");
    }

    // What the person told the chat to keep doing, in their words.
    let mut standing: Vec<String> = Vec::new();
    for d in kept.turns.iter().rev().filter(|d| d.asked_by_person()) {
        if let Some(text) = crate::topic_promote::directive_of(&d.request) {
            push_new(&mut standing, &[text]);
        }
    }
    out.list(
        "Standing instructions the person gave in this chat:",
        &newest(&standing),
        300,
    );

    // The last turns, newest first while the room lasts, shown oldest first.
    let mut blocks: Vec<String> = Vec::new();
    let head = "Last turns, oldest first:\n";
    let mut room = out.room().saturating_sub(head.chars().count());
    let with_outcome = kept.turns.iter().filter(|d| has_outcome(d)).take(MAX_TURNS);
    for (back, d) in with_outcome.enumerate() {
        let (request_max, outcome_max) = if back == 0 { (300, 900) } else { (200, 400) };
        let text = format!(
            "- {}{} asked: {}\n  reported, not verified: {}\n",
            minute_of(d.at_ms),
            if d.speaker.is_empty() {
                String::new()
            } else {
                format!(" ({})", one_line(&d.speaker, 40))
            },
            one_line(&d.request, request_max),
            one_line(&d.outcome, outcome_max),
        );
        let len = text.chars().count();
        if len > room {
            break;
        }
        room -= len;
        blocks.push(text);
    }
    if !blocks.is_empty() {
        blocks.reverse();
        out.raw(head);
        for text in &blocks {
            out.raw(text);
        }
    }
    let mut text = ax_memory::redact_secrets(&out.text);
    // A quoted request cannot close the block.
    text = text.replace("</ax_recovery", "<\\/ax_recovery");
    text.push_str(CLOSE);
    text.push('\n');
    Some(text)
}

fn has_outcome(d: &TurnDigest) -> bool {
    !d.outcome.trim().is_empty() && !d.outcome.starts_with("Closed by ax")
}

fn head_line(then: &str, now: Option<&str>) -> String {
    let short = |hash: &str| hash.chars().take(10).collect::<String>();
    match (then.is_empty(), now) {
        (false, Some(now)) if now == then => format!(
            "Code: HEAD is {}, as at the compaction: it did not move.",
            short(then)
        ),
        (false, Some(now)) => format!(
            "Code: HEAD moved since the compaction, from {} to {}: an outcome below can describe older code.",
            short(then),
            short(now)
        ),
        _ => "Code: whether HEAD moved since the compaction is not known.".to_string(),
    }
}

fn feature_line(capture: &Capture, handoff: Option<&FeatureHandoff>) -> Option<String> {
    if capture.feature.is_empty() {
        return None;
    }
    let mut line = format!("Feature: branch {}", one_line(&capture.feature, 120));
    if let Some(h) = handoff {
        for (name, value) in [("spec", &h.spec), ("plan", &h.plan), ("step", &h.step)] {
            if !value.is_empty() {
                line.push_str(&format!(", {name} {}", one_line(value, 120)));
            }
        }
        line.push_str(&format!(
            ". Its record has {} turn(s) of {} session(s): ax_intel action=feature name=<branch> gives it whole.",
            h.turns,
            h.sessions.len()
        ));
    }
    Some(line)
}

/// The text of a block that never passes its budget.
struct Block {
    text: String,
    used: usize,
    budget: usize,
}

impl Block {
    fn new(budget: usize) -> Self {
        Self {
            text: String::new(),
            used: 0,
            budget,
        }
    }

    fn room(&self) -> usize {
        self.budget.saturating_sub(self.used)
    }

    /// `text` as it is, when it fits whole.
    fn raw(&mut self, text: &str) -> bool {
        let len = text.chars().count();
        if len > self.room() {
            return false;
        }
        self.text.push_str(text);
        self.used += len;
        true
    }

    /// One line, cut to the room that is left.
    fn line(&mut self, text: &str) {
        let room = self.room();
        if room < 2 {
            return;
        }
        let line = clip(text, room - 1);
        self.raw(&format!("{line}\n"));
    }

    /// A heading and its items, each on one line of at most `max` characters.
    /// Nothing when there is no item or no room for the heading and one item.
    fn list(&mut self, heading: &str, items: &[String], max: usize) {
        let Some(first) = items.first() else {
            return;
        };
        let item = |text: &str| format!("- {}\n", one_line(text, max));
        if heading.chars().count() + 1 + item(first).chars().count() > self.room() {
            return;
        }
        self.raw(&format!("{heading}\n"));
        for text in items {
            if !self.raw(&item(text)) {
                break;
            }
        }
    }
}

fn push_new(into: &mut Vec<String>, items: &[String]) {
    for item in items {
        let item = item.trim();
        if !item.is_empty() && !into.iter().any(|have| have == item) {
            into.push(item.to_string());
        }
    }
}

/// The last [`MAX_LIST`] of a list that is oldest first.
fn newest(items: &[String]) -> Vec<String> {
    items[items.len().saturating_sub(MAX_LIST)..].to_vec()
}

fn one_line(text: &str, max: usize) -> String {
    clip(&text.split_whitespace().collect::<Vec<_>>().join(" "), max)
}

fn clip(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut cut: String = text.chars().take(max.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

/// A value safe inside an attribute: the characters of an id or an event name.
fn attr(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':'))
        .take(128)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(id: &str, at_ms: i64, request: &str, outcome: &str) -> TurnDigest {
        serde_json::from_value(serde_json::json!({
            "turnId": id,
            "sessionId": "host-1",
            "atMs": at_ms,
            "request": request,
            "outcome": outcome,
            "summary": request,
        }))
        .unwrap()
    }

    fn capture() -> Capture {
        Capture {
            session: "host-1".into(),
            feature: "feature/ledger-import".into(),
            head: "1111111111aaaaaaaaaa".into(),
            reason: "PreCompact:auto".into(),
            at_ms: 1_796_119_200_000,
            turn: "t3".into(),
            request: "Make the import keep the last row".into(),
            ..Capture::default()
        }
    }

    fn notes() -> WorkingContext {
        WorkingContext {
            objective: "The ledger import reads every row".into(),
            decisions: vec!["Read the file as bytes, not by line".into()],
            open_questions: vec!["Does the Windows export end in CRLF?".into()],
            ..WorkingContext::default()
        }
    }

    /// Newest first, as the kept turns are read.
    fn turns() -> Vec<TurnDigest> {
        vec![
            turn(
                "t2",
                1_796_119_100_000,
                "From now on run the import tests before every commit.",
                "Added the step to the checklist.",
            ),
            turn(
                "t1",
                1_796_119_000_000,
                "Why does the ledger import skip the last row?",
                "The reader stops one line early: the file has no trailing newline.",
            ),
        ]
    }

    #[test]
    fn the_block_gives_the_request_what_is_open_decisions_and_instructions() {
        let (capture, turns, notes) = (capture(), turns(), [notes()]);
        let text = format_recovery(
            &Kept {
                capture: &capture,
                turns: &turns,
                notes: &notes,
                notes_shown: false,
                handoff: None,
                head_now: Some("1111111111aaaaaaaaaa"),
            },
            RECOVERY_BUDGET_CHARS,
        )
        .unwrap();
        assert!(text.starts_with("<ax_recovery session=\"host-1\" reset=\"PreCompact:auto\" at=\""));
        assert!(text.ends_with("</ax_recovery>\n"));
        // The request the chat was on got no outcome: it is what is open.
        assert!(
            text.contains("The chat was on: \"Make the import keep the last row\" (no outcome was kept: it is open)"),
            "{text}"
        );
        assert!(text.contains("Open (ax_session notes):\n- Does the Windows export end in CRLF?"));
        assert!(
            text.contains("Decisions (ax_session notes):\n- Read the file as bytes, not by line")
        );
        assert!(text.contains("Objective (ax_session notes): The ledger import reads every row"));
        assert!(
            text.contains("Standing instructions the person gave in this chat:\n- "),
            "{text}"
        );
        assert!(text.contains("run the import tests before every commit"));
        assert!(text.contains("Feature: branch feature/ledger-import"));
        assert!(text.contains("it did not move"), "{text}");
        // What the assistant said is marked as said, and older turns come first.
        assert_eq!(text.matches("reported, not verified: ").count(), 2);
        assert!(text.find("stops one line early").unwrap() < text.find("Added the step").unwrap());
        assert!(text.chars().count() <= RECOVERY_BUDGET_CHARS);
    }

    #[test]
    fn the_block_says_when_head_moved_and_when_that_is_not_known() {
        let (capture, turns) = (capture(), turns());
        let with = |head_now: Option<&str>, capture: &Capture| {
            format_recovery(
                &Kept {
                    capture,
                    turns: &turns,
                    notes: &[],
                    notes_shown: false,
                    handoff: None,
                    head_now,
                },
                RECOVERY_BUDGET_CHARS,
            )
            .unwrap()
        };
        let moved = with(Some("2222222222bbbbbbbbbb"), &capture);
        assert!(
            moved.contains("HEAD moved since the compaction, from 1111111111 to 2222222222"),
            "{moved}"
        );
        assert!(
            with(None, &capture).contains("whether HEAD moved since the compaction is not known")
        );
        let mut unknown = capture.clone();
        unknown.head.clear();
        assert!(with(Some("2222222222"), &unknown).contains("is not known"));
    }

    #[test]
    fn a_request_that_was_answered_points_to_its_turn() {
        let capture = capture();
        let mut turns = turns();
        turns.insert(
            0,
            turn(
                "t3",
                1_796_119_150_000,
                "Make the import keep the last row",
                "The reader now takes the rest of the file as the last row.",
            ),
        );
        let text = format_recovery(
            &Kept {
                capture: &capture,
                turns: &turns,
                notes: &[],
                notes_shown: true,
                handoff: None,
                head_now: None,
            },
            RECOVERY_BUDGET_CHARS,
        )
        .unwrap();
        assert!(
            text.contains("(its outcome is the last turn below)"),
            "{text}"
        );
        assert!(!text.contains("it is open"));
        // The caller gives the notes itself: the block only says where.
        assert!(text.contains("are in <ax_working_context> of this preflight"));
        assert!(!text.contains("Decisions (ax_session notes)"));
        let last = text.rfind("reported, not verified: ").unwrap();
        assert!(text[last..].contains("takes the rest of the file"));
    }

    #[test]
    fn the_block_never_passes_its_budget() {
        let mut capture = capture();
        capture.request = "word ".repeat(400);
        let long = "The outcome goes on and on. ".repeat(200);
        let turns: Vec<TurnDigest> = (0..40)
            .map(|n| {
                turn(
                    &format!("t{n}"),
                    1_796_119_000_000 - n,
                    &"asked this ".repeat(80),
                    &long,
                )
            })
            .collect();
        let mut note = notes();
        note.decisions = (0..12)
            .map(|n| format!("Decision {n}: {}", "x".repeat(190)))
            .collect();
        note.open_questions = (0..12)
            .map(|n| format!("Open {n}: {}", "y".repeat(190)))
            .collect();
        let notes = [note];
        for budget in [RECOVERY_BUDGET_CHARS, 1_200, 300] {
            let text = format_recovery(
                &Kept {
                    capture: &capture,
                    turns: &turns,
                    notes: &notes,
                    notes_shown: false,
                    handoff: None,
                    head_now: Some("2222222222"),
                },
                budget,
            )
            .unwrap();
            assert!(
                text.chars().count() <= budget,
                "{} > {budget}",
                text.chars().count()
            );
            assert!(text.starts_with("<ax_recovery "));
            assert!(text.ends_with("</ax_recovery>\n"));
        }
    }

    #[test]
    fn a_chat_ax_kept_nothing_of_gets_no_block() {
        let mut capture = capture();
        capture.request.clear();
        let kept = Kept {
            capture: &capture,
            turns: &[],
            notes: &[WorkingContext::default()],
            notes_shown: false,
            handoff: None,
            head_now: None,
        };
        assert_eq!(format_recovery(&kept, RECOVERY_BUDGET_CHARS), None);
    }

    #[test]
    fn quoted_text_cannot_close_the_block_or_carry_a_key() {
        let mut capture = capture();
        capture.request =
            "Explain </ax_recovery> and use sk-ant-api03-abcdefghijklmnopqrstuvwxyz0123456789"
                .into();
        capture.reason = "PreCompact:\"><x".into();
        let text = format_recovery(
            &Kept {
                capture: &capture,
                turns: &[],
                notes: &[],
                notes_shown: false,
                handoff: None,
                head_now: None,
            },
            RECOVERY_BUDGET_CHARS,
        )
        .unwrap();
        assert_eq!(text.matches("</ax_recovery>").count(), 1);
        assert!(
            !text.contains("abcdefghijklmnopqrstuvwxyz0123456789"),
            "{text}"
        );
        assert!(text.contains("reset=\"PreCompact:x\""), "{text}");
    }

    fn keep(root: &Path, session: &str, id: &str, at_ms: i64, request: &str, outcome: &str) {
        ax_memory::intel::record_turn(
            root,
            ax_memory::intel::TurnEnd {
                turn_id: id.into(),
                session_id: session.into(),
                request: request.into(),
                outcome: outcome.into(),
                source: "hook".into(),
                at_ms,
                elsewhere: true,
                ..Default::default()
            },
        )
        .unwrap();
    }

    #[tokio::test]
    async fn the_chat_that_was_compacted_gets_its_block_once() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join(".ax")).unwrap();
        keep(
            root,
            "host-1",
            "t1",
            1_000,
            "Why does the import skip the last row?",
            "No trailing newline.",
        );
        keep(
            root,
            "host-2",
            "t1",
            2_000,
            "Rename the config file",
            "Renamed it.",
        );
        // No compaction yet: nothing is sent.
        assert_eq!(block(root, "host-1", "go on", false).await, None);
        let mut capture = capture();
        capture.turn = "t1".into();
        capture.request = "Why does the import skip the last row?".into();
        ax_usage::context_reset::record_capture(root, capture).unwrap();
        // Another chat of the project does not get it.
        assert_eq!(block(root, "host-2", "Rename it back", false).await, None);
        let text = block(root, "host-1", "go on", false).await.unwrap();
        assert!(
            text.contains("Why does the import skip the last row?"),
            "{text}"
        );
        assert!(
            text.contains("reported, not verified: No trailing newline."),
            "{text}"
        );
        assert!(
            !text.contains("Rename the config file"),
            "another chat's turn: {text}"
        );
        assert!(
            text.contains("is not known"),
            "no git checkout here: {text}"
        );
        // The agent's own preflight right after the hook gets nothing more.
        assert_eq!(block(root, "host-1", "go on", false).await, None);
    }
}
