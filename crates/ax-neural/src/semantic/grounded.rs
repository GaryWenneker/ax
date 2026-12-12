//! ax's local models never make things up: every answer a model writes is checked
//! against the evidence it was given before anyone sees it. A line that names a
//! path, symbol-like name, commit hash, number or date the evidence does not hold
//! is dropped; with numbered evidence a bullet must also cite a source (`[n]`).
//! When nothing survives, the answer says plainly that nothing was found.
//!
//! AX Admin runs the same check in `groundedAnswer.ts` (same rules, same tests).

use serde::Serialize;

/// The checked answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Checked {
    /// The lines that passed, as Markdown.
    pub text: String,
    /// Lines that were dropped because the evidence does not hold them.
    pub dropped: usize,
    /// Nothing passed (or there was no evidence): `text` says nothing was found.
    pub empty: bool,
}

/// The citation numbers the evidence offers: lines that start with `[n]`.
fn evidence_numbers(evidence: &str) -> Vec<u64> {
    evidence
        .lines()
        .filter_map(|l| {
            let rest = l.trim_start().strip_prefix('[')?;
            let (n, _) = rest.split_once(']')?;
            n.parse().ok()
        })
        .collect()
}

/// The `[n]` and `[n, m]` citations of a line, and the line without them.
fn citations(line: &str) -> (Vec<u64>, String) {
    let mut cites = Vec::new();
    let mut out = String::new();
    let mut rest = line;
    while let Some(open) = rest.find('[') {
        let after = &rest[open + 1..];
        match after.find(']') {
            Some(close)
                if !after[..close].is_empty()
                    && after[..close]
                        .chars()
                        .all(|c| c.is_ascii_digit() || c == ',' || c == ' ' || c == ';') =>
            {
                out.push_str(&rest[..open]);
                cites.extend(
                    after[..close]
                        .split([',', ';'])
                        .filter_map(|n| n.trim().parse::<u64>().ok()),
                );
                rest = &after[close + 1..];
            }
            _ => {
                out.push_str(&rest[..=open]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    (cites, out)
}

/// The facts a line states that must be in the evidence: paths and file names,
/// code names (`snake_case`, `CamelCase`, `a::b`), commit hashes, numbers and dates.
pub fn facts(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    for raw in line.split(|c: char| c.is_whitespace() || "()\"'`“”‘’,;!?<>*".contains(c)) {
        let word = raw.trim_matches(|c: char| ".:".contains(c));
        if word.is_empty() {
            continue;
        }
        let has_digit = word.chars().any(|c| c.is_ascii_digit());
        let has_alpha = word.chars().any(char::is_alphabetic);
        let is_hash = word.len() >= 7
            && word.chars().all(|c| c.is_ascii_hexdigit())
            && has_digit
            && has_alpha;
        let is_number = has_digit && !has_alpha;
        let is_path = (word.contains('/') || word.contains('\\')) && has_alpha
            || word.rsplit_once('.').is_some_and(|(stem, ext)| {
                !stem.is_empty()
                    && (1..=5).contains(&ext.len())
                    && ext.chars().all(|c| c.is_ascii_alphanumeric())
                    && ext.chars().any(|c| c.is_ascii_alphabetic())
                    && !ext.chars().all(|c| c.is_ascii_digit())
            });
        let is_code = word.contains("::")
            || (word.contains('_') && has_alpha)
            || (word.chars().next().is_some_and(char::is_lowercase)
                && word.chars().skip(1).any(char::is_uppercase))
            || (has_alpha
                && word.split('-').count() >= 3
                && word
                    .split('-')
                    .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric())));
        if is_hash || is_number || is_path || is_code {
            out.push(word.to_lowercase());
        }
    }
    out
}

/// A fact is in the evidence: as written, or a number written with a comma or point.
fn holds(evidence: &str, fact: &str) -> bool {
    evidence.contains(fact)
        || evidence.contains(&fact.replace(',', "."))
        || evidence.contains(&fact.replace('.', ","))
}

/// "Nothing found for …", in the language of the question.
pub fn nothing_found(question: &str, dutch: bool) -> String {
    let q = question.trim();
    if dutch {
        format!("Ik vond niets over “{q}”.")
    } else {
        format!("Nothing found for “{q}”.")
    }
}

/// Checks a model's Markdown answer against the evidence it was given. See the module.
pub fn check_answer(answer: &str, evidence: &str, question: &str, dutch: bool) -> Checked {
    let ev = evidence.to_lowercase();
    let numbers = evidence_numbers(evidence);
    let numbered = !numbers.is_empty();
    let no_evidence = evidence.trim().is_empty() || evidence.trim() == "(nothing found)";
    let mut kept: Vec<String> = Vec::new();
    let mut dropped = 0;
    let mut bullets = 0;
    let mut in_fence = false;
    for line in answer.lines() {
        let t = line.trim();
        if t.starts_with("```") {
            in_fence = !in_fence;
            kept.push(line.to_string());
            continue;
        }
        if t.is_empty() || in_fence {
            kept.push(line.to_string());
            continue;
        }
        let bullet = t.starts_with("- ")
            || t.starts_with("* ")
            || t.starts_with("• ")
            || t.split_once(". ")
                .is_some_and(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
        let (cites, bare) = citations(t);
        let cited_ok = cites.iter().any(|n| numbers.contains(n));
        let facts_ok = facts(&bare).iter().all(|f| holds(&ev, f));
        let keep = !no_evidence
            && facts_ok
            && (!numbered || !bullet || cited_ok)
            && cites.iter().all(|n| !numbered || numbers.contains(n));
        if keep {
            bullets += usize::from(bullet);
            kept.push(line.to_string());
        } else {
            dropped += 1;
        }
    }
    let body = kept.join("\n").trim().to_string();
    // With numbered evidence the answer is its cited bullets; a lone intro is not an answer.
    let empty = no_evidence || body.is_empty() || (numbered && bullets == 0);
    Checked {
        text: if empty {
            nothing_found(question, dutch)
        } else {
            body
        },
        dropped,
        empty,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EVIDENCE: &str = "Topic: geheugenopslag\n[1] 2026-12-11 turn: Store turns in the vault -> crates/ax-memory/src/turns.rs\n[2] 2026-12-10 commit: Vault: keep engrams (#42) abc1234\n";

    #[test]
    fn empty_evidence_says_nothing_was_found() {
        let c = check_answer(
            "- Gisteren 10.5 uur gewerkt",
            "(nothing found)\n",
            "hoeveel tijd gisteren?",
            true,
        );
        assert!(c.empty);
        assert_eq!(c.text, "Ik vond niets over “hoeveel tijd gisteren?”.");
        assert!(check_answer("Anything", "", "x", false)
            .text
            .starts_with("Nothing found for"));
    }

    #[test]
    fn an_invented_item_is_dropped() {
        let answer = "Dit is gedaan:\n- Turns opgeslagen in de vault [1]\n- PHP code in src/legacy.php aangepast [2]\n- Documentatie bijgewerkt\n- Engrams bewaard (#42) [2]\n- Er is 10.5 uur gewerkt [1]";
        let c = check_answer(answer, EVIDENCE, "wat is er gedaan?", true);
        assert!(!c.empty);
        assert_eq!(
            c.text,
            "Dit is gedaan:\n- Turns opgeslagen in de vault [1]\n- Engrams bewaard (#42) [2]"
        );
        assert_eq!(c.dropped, 3);
    }

    #[test]
    fn citations_must_exist_and_only_an_intro_is_no_answer() {
        let c = check_answer("Dit vond ik:\n- Iets anders [9]", EVIDENCE, "q", true);
        assert!(c.empty);
        let raw = check_answer(
            "De vault bewaart turns sinds 2026-12-11.",
            "History:\n- 2026-12-11 turn \"vault\"\n",
            "q",
            true,
        );
        assert!(!raw.empty, "{raw:?}");
        let invented = check_answer(
            "Je werkte aan payment_service.rs op 2026-12-09.",
            "History:\n- 2026-12-11 turn \"vault\"\n",
            "q",
            true,
        );
        assert!(invented.empty);
    }

    #[test]
    fn facts_are_paths_names_hashes_numbers_and_dates() {
        assert_eq!(
            facts("Fixed crates/a/b.rs and record_payment in abc1234 on 2026-12-11, 3 files, parseHistory, ax::core."),
            vec!["crates/a/b.rs", "record_payment", "abc1234", "2026-12-11", "3", "parsehistory", "ax::core"]
        );
        assert!(facts("Stored the turns in the vault").is_empty());
        assert_eq!(
            facts("no-emoji-rule and a follow-up"),
            vec!["no-emoji-rule"]
        );
    }
}
