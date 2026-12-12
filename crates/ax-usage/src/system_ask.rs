//! Questions about ax itself (its build, index, models, server, answer backend,
//! cache or usage) are answered from ax's own state, never from a search of
//! chat history. And a follow-up that only refines the previous question
//! ("maar ik bedoel hoe laat") carries that question along. Pure and
//! deterministic: Dutch and English.

use crate::topic_search::clean_topic;

/// What part of ax a system question is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemAsk {
    /// The running program: version, commit, build time.
    Build,
    /// The code index: when it was last indexed or synced, pending files.
    Index,
    /// The models: search (embedder) and answer model.
    Models,
    /// The answer backend (local model or a vendor CLI).
    Backend,
    /// The server that answers.
    Server,
    /// The context cache.
    Cache,
    /// Token usage and savings.
    Usage,
}

impl SystemAsk {
    pub fn id(self) -> &'static str {
        match self {
            Self::Build => "build",
            Self::Index => "index",
            Self::Models => "models",
            Self::Backend => "backend",
            Self::Server => "server",
            Self::Cache => "cache",
            Self::Usage => "usage",
        }
    }
}

/// Stems that name a part of ax, most specific first.
const SYSTEM_STEMS: &[(&str, SystemAsk)] = &[
    ("gebouwd", SystemAsk::Build),
    ("built", SystemAsk::Build),
    ("build", SystemAsk::Build),
    ("versie", SystemAsk::Build),
    ("version", SystemAsk::Build),
    ("binary", SystemAsk::Build),
    ("geïndexeerd", SystemAsk::Index),
    ("geindexeerd", SystemAsk::Index),
    ("index", SystemAsk::Index),
    ("sync", SystemAsk::Index),
    ("gesync", SystemAsk::Index),
    ("embedder", SystemAsk::Models),
    ("embedding", SystemAsk::Models),
    ("model", SystemAsk::Models),
    ("backend", SystemAsk::Backend),
    ("server", SystemAsk::Server),
    ("uptime", SystemAsk::Server),
    ("cache", SystemAsk::Cache),
    ("usage", SystemAsk::Usage),
    ("verbruik", SystemAsk::Usage),
    ("token", SystemAsk::Usage),
    ("besparing", SystemAsk::Usage),
    ("saving", SystemAsk::Usage),
];

/// Words that ask when or which, and words that point back ("deze", "laatste"):
/// they shape a system question without making it about something else.
const FRAME_STEMS: &[&str] = &[
    "laat", "tijd", "tijdstip", "wanneer", "when", "time", "datum", "date", "uur", "laatst",
    "latest", "last", "deze", "dez", "this", "current", "huidig", "actief", "active", "welk",
    "which", "gedaan", "done", "draai", "running", "run", "ax", "nieuw", "new", "nu", "now",
    "precies", "exact", "gebeurd", "answer", "antwoord", "search", "zoek", "aan", "used",
    "gebruikt",
];

/// Praise, thanks and refinement words: never a topic of their own.
const PRAISE_STEMS: &[&str] = &[
    "leuk",
    "mooi",
    "goed",
    "prima",
    "super",
    "top",
    "geweldig",
    "fijn",
    "bedankt",
    "dank",
    "thank",
    "thanks",
    "nice",
    "great",
    "cool",
    "awesome",
    "perfect",
    "heel",
    "erg",
    "echt",
    "bedoel",
    "bedoeld",
    "mean",
    "meant",
    "natuurlijk",
    "course",
    "obviously",
    "maar",
    "but",
    "nee",
    "no",
    "ja",
    "yes",
    "oke",
    "okay",
    "ok",
    "sorry",
];

fn matches(word: &str, stems: &[&str]) -> bool {
    stems.iter().any(|s| word.starts_with(s))
}

fn system_of(word: &str) -> Option<SystemAsk> {
    SYSTEM_STEMS
        .iter()
        .find(|(s, _)| word.starts_with(s))
        .map(|(_, a)| *a)
}

/// The part of ax a question asks about, when it asks about nothing else:
/// "hoe laat is deze laatste versie gebouwd" is Build, "wanneer was de laatste
/// index gedaan" is Index; "hoe werkt de release van de index-pagina" is a topic.
pub fn system_ask(question: &str) -> Option<SystemAsk> {
    let words = content_words(question);
    let mut ask = None;
    for w in &words {
        match system_of(w) {
            Some(a) => {
                ask.get_or_insert(a);
            }
            None if matches(w, FRAME_STEMS) || matches(w, PRAISE_STEMS) => {}
            None => return None,
        }
    }
    ask
}

/// The question's own words, filler and question words dropped.
fn content_words(question: &str) -> Vec<String> {
    clean_topic(question).words
}

/// Whether a question holds no topic of its own: only praise, refinement and
/// when/which words ("heel erg leuk, maar ik bedoel natuurlijk hoe laat").
pub fn is_contentless(question: &str) -> bool {
    content_words(question)
        .iter()
        .all(|w| matches(w, PRAISE_STEMS) || matches(w, FRAME_STEMS))
}

/// The question to answer: a follow-up with no topic of its own ("heel erg
/// leuk, maar ik bedoel hoe laat") carries the previous question along; any
/// other question stands alone.
pub fn with_previous(question: &str, previous: Option<&str>) -> String {
    let previous = previous.map(str::trim).filter(|p| !p.is_empty());
    match previous {
        Some(p) if is_contentless(question) => format!("{p} {}", question.trim()),
        _ => question.trim().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_questions_are_recognised_in_dutch_and_english() {
        assert_eq!(
            system_ask("hoe laat is deze laatste versie gebouwd"),
            Some(SystemAsk::Build)
        );
        assert_eq!(
            system_ask("en wanneer was de laatste index dan gedaan?"),
            Some(SystemAsk::Index)
        );
        assert_eq!(
            system_ask("When was this version built?"),
            Some(SystemAsk::Build)
        );
        assert_eq!(system_ask("welk model is actief?"), Some(SystemAsk::Models));
        assert_eq!(
            system_ask("which answer backend is on?"),
            Some(SystemAsk::Backend)
        );
    }

    #[test]
    fn topic_questions_are_not_system_questions() {
        assert_eq!(
            system_ask("geef mij informatie over het animeren van de icons in de sidebar"),
            None
        );
        assert_eq!(system_ask("hoe werkt de release?"), None);
        assert_eq!(
            system_ask("wat hebben we besloten over de index van de vault pagina"),
            None
        );
        assert_eq!(
            system_ask("heel erg leuk, maar ik bedoel natuurlijk hoe laat."),
            None
        );
    }

    #[test]
    fn praise_and_refinement_are_no_topic() {
        assert!(is_contentless(
            "heel erg leuk, maar ik bedoel natuurlijk hoe laat."
        ));
        assert!(is_contentless("thanks, great!"));
        assert!(!is_contentless("de animatie van de border"));
    }

    #[test]
    fn a_follow_up_carries_the_previous_question() {
        let previous = "hoe laat is deze laatste versie gebouwd";
        let asked = with_previous(
            "heel erg leuk, maar ik bedoel natuurlijk hoe laat.",
            Some(previous),
        );
        assert!(asked.starts_with(previous));
        assert_eq!(system_ask(&asked), Some(SystemAsk::Build));
        // A question with its own topic stands alone.
        assert_eq!(
            with_previous("geef mij informatie over de focus lap", Some(previous)),
            "geef mij informatie over de focus lap"
        );
        // Without an earlier question nothing is added.
        assert_eq!(with_previous("heel erg leuk", None), "heel erg leuk");
    }
}
