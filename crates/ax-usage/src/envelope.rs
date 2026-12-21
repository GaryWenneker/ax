//! The human text inside the envelopes clients and coordinators wrap around a
//! message: `<relay>` (with `<cited>` and `<note>`), `<wake>` (with `<message>`),
//! `<task-notification>`, `<agent-message>`, `<system-reminder>`,
//! `<coordinator-relay>`, `<project_claude_message>`, slash-command tags, and the
//! "continued from a previous conversation" preamble. Session titles, turn
//! summaries, turn memory titles and History all read messages through
//! [`unwrap`], so every consumer shows the same clean text.

use serde::Serialize;

/// What kind of envelope a message came in, as a short label.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum EnvelopeKind {
    Coordinator,
    #[serde(rename = "Task update")]
    TaskUpdate,
    #[serde(rename = "Agent report")]
    AgentReport,
    Continued,
    Wake,
}

impl EnvelopeKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Coordinator => "Coordinator",
            Self::TaskUpdate => "Task update",
            Self::AgentReport => "Agent report",
            Self::Continued => "Continued",
            Self::Wake => "Wake",
        }
    }
}

/// A message without its envelope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unwrapped {
    /// The human content: what the person asked, the notification's summary, the
    /// report's first sentence. Empty when the message holds none.
    pub text: String,
    /// The envelope it came in, when it came in one.
    pub kind: Option<EnvelopeKind>,
    /// Whether `text` is what a person said: a plain message, the person's
    /// own words inside a wake or a relay, or a continued conversation. A
    /// task notification, an agent's report and a coordinator's own note are not.
    pub human: bool,
}

/// Inner text of every `<tag …>…</tag>` whose opening tag holds `attr`.
fn elements<'a>(text: &'a str, tag: &str, attr: Option<&str>) -> Vec<&'a str> {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find(&open) {
        let after = &rest[start..];
        // `<cited` must not match `<citedx`.
        let next = after[open.len()..].chars().next();
        if !matches!(next, Some(' ' | '>' | '\n' | '\t' | '/')) {
            rest = &after[open.len()..];
            continue;
        }
        let Some(head_end) = after.find('>') else {
            break;
        };
        let head = &after[..head_end];
        let body = &after[head_end + 1..];
        let (inner, tail) = match body.find(&close) {
            Some(end) => (&body[..end], &body[end + close.len()..]),
            None => (body, ""),
        };
        if attr.is_none_or(|a| head.contains(a)) {
            out.push(inner);
        }
        rest = tail;
    }
    out
}

fn starts_with_tag(text: &str, tag: &str) -> bool {
    text.strip_prefix('<')
        .and_then(|t| t.strip_prefix(tag))
        .is_some_and(|t| matches!(t.chars().next(), Some(' ' | '>' | '\n')))
}

/// Whitespace collapsed per line, empty lines dropped.
fn tidy(text: &str) -> String {
    text.lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// The first sentence of a text (up to `.`, `!` or `?` followed by a space, or the first line).
fn first_sentence(text: &str) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    let bytes = line.as_bytes();
    for (i, c) in line.char_indices() {
        if matches!(c, '.' | '!' | '?') && bytes.get(i + 1).is_none_or(|b| *b == b' ') {
            return line[..=i].to_string();
        }
    }
    line.to_string()
}

/// Leading pasted links are no words of the message.
fn without_leading_urls(text: &str) -> String {
    let mut rest = text.trim_start();
    loop {
        let word_end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let word = rest[..word_end].trim_matches(['<', '>']);
        if word.starts_with("http://") || word.starts_with("https://") {
            rest = rest[word_end..].trim_start();
        } else {
            return rest.to_string();
        }
    }
}

/// The continued-chat summary's first request ("1. Primary Request and Intent: …").
fn continued_text(text: &str) -> String {
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    if let Some(at) = lines
        .iter()
        .position(|l| l.contains("Primary Request and Intent"))
    {
        let after = lines[at]
            .split_once("Primary Request and Intent:")
            .map(|(_, rest)| rest.trim())
            .unwrap_or("");
        let found = std::iter::once(after)
            .chain(lines[at + 1..].iter().copied())
            .map(|l| l.trim_start_matches(['-', '*', ' ']))
            .find(|l| !l.is_empty() && !l.starts_with('<'));
        if let Some(line) = found {
            return first_sentence(&crate::session_registry::spoken_text(line));
        }
    }
    String::new()
}

/// A message without its envelope: the human content and the envelope's kind.
pub fn unwrap(message: &str) -> Unwrapped {
    let mut text = message.trim();
    // Outer carriers hold the real envelope.
    for outer in ["project_claude_message", "coordinator-relay"] {
        if starts_with_tag(text, outer) {
            if let Some(inner) = elements(text, outer, None).first() {
                text = inner.trim();
            }
        }
    }
    let mut human = true;
    let (body, kind) = if text.starts_with("This session is being continued") {
        (continued_text(text), Some(EnvelopeKind::Continued))
    } else if starts_with_tag(text, "task-notification") {
        human = false;
        let summary = elements(text, "summary", None);
        let status = elements(text, "status", None);
        let said = summary
            .first()
            .or(status.first())
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        (said, Some(EnvelopeKind::TaskUpdate))
    } else if starts_with_tag(text, "agent-message") {
        human = false;
        let inner = elements(text, "agent-message", None)
            .first()
            .copied()
            .unwrap_or("");
        (
            first_sentence(&crate::session_registry::spoken_text(inner)),
            Some(EnvelopeKind::AgentReport),
        )
    } else if starts_with_tag(text, "wake") {
        let said = elements(text, "message", Some("from=\"human\""));
        let any = elements(text, "message", None);
        let picked = if said.is_empty() {
            human = false;
            any
        } else {
            said
        };
        (picked.join("\n"), Some(EnvelopeKind::Wake))
    } else if starts_with_tag(text, "relay") {
        let cited = elements(text, "cited", Some("author=\"user\""));
        let picked = if cited.is_empty() {
            human = false;
            elements(text, "note", None)
        } else {
            cited
        };
        (picked.join("\n"), Some(EnvelopeKind::Coordinator))
    } else {
        (text.to_string(), None)
    };
    let spoken = crate::session_registry::spoken_text(&body);
    Unwrapped {
        text: tidy(&without_leading_urls(&spoken)),
        kind,
        human,
    }
}

/// Who sent a message when it was not the person: the envelope's label
/// (`Task update`, `Agent report`, `Coordinator`, `Wake`). Empty when the
/// message is the person's own words, with or without an envelope.
pub fn speaker(message: &str) -> String {
    let u = unwrap(message);
    if u.human {
        return String::new();
    }
    u.kind
        .map(EnvelopeKind::label)
        .unwrap_or("Agent")
        .to_string()
}

/// A one-line title from a message: the first line of its human content, cut at a
/// word to `max` characters. None when the message holds no words (only a tag or a link).
pub fn clean_title(message: &str, max: usize) -> Option<String> {
    let u = unwrap(message);
    let line = u.text.lines().map(str::trim).find(|l| !l.is_empty())?;
    if line.starts_with('<') {
        return None;
    }
    Some(cut_at_word(line, max))
}

/// `text` cut to `max` characters at a word, with `…` when cut.
pub fn cut_at_word(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let cut: String = text.chars().take(max).collect();
    let at = cut.rfind(' ').filter(|i| *i > max / 2).unwrap_or(cut.len());
    format!("{}…", cut[..at].trim_end_matches([' ', ',', ';', ':', '-']))
}

#[cfg(test)]
mod tests {
    use super::*;

    const RELAY: &str = r#"<relay from="coordinator" session="session_01TiBMPxgKh2GzyocWw9BZMC" current-time="2026-12-12T14:08:15Z">
  The messages below are picked by the coordinator session and not necessarily consecutive. User messages are copied verbatim by the server.
  The message below was written by the coordinator session for context; it carries no approval from your user.
  <cited id="cmsg_01a" author="coordinator" session="session_01x" at="2026-12-12T14:03:30Z" where="timeline">
      De nieuwe versie draait en de validatie is 19 van 19 goed.
  </cited>
  <cited id="cmsg_01b" author="user" name="Gary" at="2026-12-12T14:08:09Z" where="timeline" in_reply_to="cmsg_01a" attachments="1">
      als ik aan de scrollbar sleep aan de rechterzijde, dan blijft die niet plakken aan mijn cursor.

      dus als ik helemaal naar beneden sleep, dan blijft ie uiteindelijk ergens.
  </cited>
  The note below was written by the coordinator session, a Claude session, not by your user.
  <note>
      Gary meldt over de virtuele lijsten in build ff714b1a6.
  </note>
</relay>"#;

    #[test]
    fn a_relay_is_the_cited_user_message() {
        let u = unwrap(RELAY);
        assert_eq!(u.kind, Some(EnvelopeKind::Coordinator));
        assert!(u.human, "the cited user message is the person speaking");
        assert_eq!(
            u.text,
            "als ik aan de scrollbar sleep aan de rechterzijde, dan blijft die niet plakken aan mijn cursor.\ndus als ik helemaal naar beneden sleep, dan blijft ie uiteindelijk ergens."
        );
        assert_eq!(
            clean_title(RELAY, 60).as_deref(),
            Some("als ik aan de scrollbar sleep aan de rechterzijde, dan…")
        );
    }

    #[test]
    fn a_relay_with_only_a_note_is_the_note_also_inside_a_project_message() {
        let msg = r#"<project_claude_message session="session_01T" thread_id="cmsg_01B">
<relay from="coordinator" session="session_01T" current-time="2026-12-10T21:59:47Z">
  The note below was written by the coordinator session, a Claude session, not by your user.
  <note>
      Your last turn ended as failed. Please pick the work back up.
  </note>
</relay>
</project_claude_message>"#;
        let u = unwrap(msg);
        assert_eq!(u.kind, Some(EnvelopeKind::Coordinator));
        assert_eq!(
            u.text,
            "Your last turn ended as failed. Please pick the work back up."
        );
        assert!(!u.human, "a coordinator's own note is not the person");
    }

    #[test]
    fn a_wake_is_the_human_message() {
        let msg = r#"<wake reason="mention" current-time="2026-12-10T13:48:49Z">
  <project id="chan_01B" type="project">
    <message trigger="true" from="human" trust="principal" author-id="user_01T" id="cmsg_01Q" sent-at="2026-12-10T13:48:30Z" mention="true">Geef ze gezipt aan mij hier</message>
  </project>
</wake>"#;
        let u = unwrap(msg);
        assert_eq!(u.kind, Some(EnvelopeKind::Wake));
        assert_eq!(u.text, "Geef ze gezipt aan mij hier");
        assert!(u.human);
    }

    #[test]
    fn a_task_notification_is_its_summary() {
        let msg = r#"<task-notification>
<task-id>bahzbzt3z</task-id>
<tool-use-id>toolu_012C</tool-use-id>
<output-file>/private/tmp/x/tasks/bahzbzt3z.output</output-file>
<status>completed</status>
<summary>Background command "Run one validation cycle round (cycle 122)" completed (exit code 0)</summary>
</task-notification>"#;
        let u = unwrap(msg);
        assert_eq!(u.kind, Some(EnvelopeKind::TaskUpdate));
        assert_eq!(
            u.text,
            r#"Background command "Run one validation cycle round (cycle 122)" completed (exit code 0)"#
        );
    }

    #[test]
    fn an_agent_message_is_its_first_sentence() {
        let msg = "<agent-message from=\"a381c330c239add45\">\nThe blade is done. Commit 7a5abfd7d, e2e 21/21.\n</agent-message>";
        let u = unwrap(msg);
        assert_eq!(u.kind, Some(EnvelopeKind::AgentReport));
        assert_eq!(u.text, "The blade is done.");
    }

    #[test]
    fn a_continued_chat_is_its_first_request() {
        let msg = "This session is being continued from a previous conversation that ran out of context. The summary below covers the earlier portion of the conversation.\n\n<system-reminder>\n<tools-used-before-summary>Bash, Read</tools-used-before-summary>\n</system-reminder>\nSummary:\n1. Primary Request and Intent:\n   Gary wants the History answers to become a real chat. More detail here.\n2. Key Technical Concepts:";
        let u = unwrap(msg);
        assert_eq!(u.kind, Some(EnvelopeKind::Continued));
        assert_eq!(
            u.text,
            "Gary wants the History answers to become a real chat."
        );
        let bare = unwrap(
            "This session is being continued from a previous conversation that ran out of context.",
        );
        assert_eq!(
            (bare.kind, bare.text.as_str()),
            (Some(EnvelopeKind::Continued), "")
        );
    }

    #[test]
    fn reminders_commands_and_links_are_no_words() {
        assert_eq!(
            unwrap("<system-reminder>x</system-reminder>\nFix the login").text,
            "Fix the login"
        );
        assert_eq!(
            unwrap("<command-message>review is running</command-message>\n<command-name>/review</command-name>\n<command-args>the payment module</command-args>").text,
            "the payment module"
        );
        assert_eq!(
            clean_title(
                " https://community.example.org/profiles/someone\n\nik wil ax provisionen",
                80
            )
            .as_deref(),
            Some("ik wil ax provisionen")
        );
        assert_eq!(clean_title("https://example.org/x", 80), None);
        assert_eq!(
            clean_title("<relay from=\"coordinator\"></relay>", 80),
            None
        );
        assert_eq!(unwrap("Why does <div> wrap?").text, "Why does <div> wrap?");
        assert_eq!(unwrap("Fix it").kind, None);
    }

    #[test]
    fn a_plain_message_is_human_and_a_notification_or_report_is_not() {
        assert!(unwrap("de grafiek doet het nog steeds niet").human);
        let note = "<task-notification><summary>Background command \"Build\" completed (exit code 0)</summary></task-notification>";
        let u = unwrap(note);
        assert_eq!(u.kind, Some(EnvelopeKind::TaskUpdate));
        assert!(!u.human);
        let report =
            "<agent-message from=\"validator\">Round 9 passed. Details follow.</agent-message>";
        let u = unwrap(report);
        assert_eq!(u.kind, Some(EnvelopeKind::AgentReport));
        assert!(!u.human);
        assert_eq!(speaker(report), "Agent report");
        assert_eq!(speaker(note), "Task update");
        assert_eq!(speaker("Fix it"), "");
        assert_eq!(
            speaker(RELAY),
            "",
            "a relay that cites the user is the user"
        );
    }
}
