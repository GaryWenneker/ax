//! How much a preflight block has to do with the prompt.
//!
//! Every block a preflight can send (a rule or skill body, a memory, a project
//! note, earlier work, an audit, the spec, the budget notice) is scored against
//! the prompt and the open files. A block below [`THRESHOLD`] is left out and
//! named in one line instead; a CRITICAL rule that is always applied keeps a
//! one-line pointer. The score is lexical and cheap: the prompt's words (with
//! simple English and Dutch inflections removed), plus the topics those words
//! open (an "admin page layout" prompt is a UI prompt, so rules tagged `ui`,
//! `a11y`, `badges` or `forms` are about it too).

use std::collections::{BTreeSet, HashMap};

/// Blocks scoring below this are left out of a preflight.
pub const THRESHOLD: f32 = 0.3;

/// Topics a prompt can be about, each with the words that open it. A block
/// whose name, tags or triggers carry one of a topic's words is about that
/// topic too.
const TOPICS: &[(&str, &[&str])] = &[
    (
        "ui",
        &[
            "ui",
            "admin",
            "page",
            "pagina",
            "layout",
            "screen",
            "scherm",
            "view",
            "polish",
            "professional",
            "design",
            "css",
            "style",
            "styling",
            "badge",
            "badges",
            "pill",
            "modal",
            "dialog",
            "form",
            "forms",
            "list",
            "lists",
            "lijst",
            "table",
            "tabel",
            "scroll",
            "contrast",
            "wcag",
            "a11y",
            "accessibility",
            "theme",
            "button",
            "web",
            "tsx",
            "react",
            "blade",
            "detail",
            "row",
            "rows",
            "frontend",
            "dashboard",
            "english",
            "label",
            "labels",
            "copy",
            "tree",
            "panel",
        ],
    ),
    (
        "policy",
        &[
            "preflight",
            "policy",
            "rule",
            "rules",
            "skill",
            "skills",
            "inject",
            "dedupe",
            "audit",
            "audits",
            "matching",
            "matched",
            "capture",
            "directive",
            "mcp",
            "cli",
            "parity",
            "ide",
            "subagent",
            "subagents",
            "callmcp",
            "startup",
            "preflight",
        ],
    ),
    (
        "release",
        &[
            "release",
            "releases",
            "chocolatey",
            "choco",
            "nuspec",
            "version",
            "changelog",
            "publish",
            "uitbrengen",
            "winget",
            "homebrew",
            "tag",
            "bump",
        ],
    ),
    (
        "install",
        &[
            "installer",
            "install",
            "installatie",
            "installeer",
            "upgrade",
            "winget",
            "homebrew",
            "platform",
            "platforms",
        ],
    ),
    (
        "docs",
        &[
            "docs",
            "doc",
            "documentation",
            "document",
            "guide",
            "readme",
            "site",
            "website",
            "homepage",
            "markdown",
        ],
    ),
    (
        "rust",
        &["rust", "cargo", "crate", "crates", "clippy", "tokio"],
    ),
    (
        "history",
        &[
            "history",
            "earlier",
            "yesterday",
            "gisteren",
            "vorige",
            "previous",
            "last",
            "eerder",
            "week",
            "geschiedenis",
            "turn",
            "turns",
            "when",
            "wanneer",
        ],
    ),
    (
        "testing",
        &[
            "test",
            "tests",
            "testen",
            "e2e",
            "sandbox",
            "regression",
            "fixture",
        ],
    ),
    (
        "git",
        &[
            "commit", "push", "merge", "branch", "pr", "pull", "worktree",
        ],
    ),
];

const STOP: &[&str] = &[
    "the", "and", "for", "with", "that", "this", "from", "into", "all", "are", "was", "has",
    "have", "not", "but", "you", "your", "its", "our", "can", "per", "how", "what", "why", "who",
    "het", "een", "van", "voor", "met", "dat", "die", "wat", "hoe", "niet", "maar", "ook", "naar",
    "aan", "bij", "zijn", "kan", "wel", "nog", "als", "dan", "dit", "deze", "must", "should",
    "every", "each", "any", "use", "used", "when", "then", "than", "also", "only", "new", "one",
    "two", "out", "off", "via", "get", "got", "set", "make",
];

/// A word without its common English or Dutch ending.
pub fn stem(word: &str) -> String {
    let w = word.to_lowercase();
    for suffix in ["ings", "ing", "ers", "ies", "es", "en", "ed", "er", "s"] {
        if w.len() > suffix.len() + 3 && w.ends_with(suffix) {
            let base = &w[..w.len() - suffix.len()];
            return if suffix == "ies" {
                format!("{base}y")
            } else {
                base.to_string()
            };
        }
    }
    w
}

/// The meaningful words of `text`, stemmed. Two-letter words are kept only
/// when they name something (`ui`, `pr`).
pub fn words(text: &str) -> BTreeSet<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .filter(|w| w.len() >= 3 || matches!(w.as_str(), "ui" | "pr" | "ci"))
        .filter(|w| !STOP.contains(&w.as_str()))
        .filter(|w| !w.chars().all(|c| c.is_ascii_digit()))
        .map(|w| stem(&w))
        .collect()
}

fn topics_of(words: &BTreeSet<String>) -> BTreeSet<&'static str> {
    TOPICS
        .iter()
        .filter(|(_, keys)| keys.iter().any(|k| words.contains(&stem(k))))
        .map(|(name, _)| *name)
        .collect()
}

/// The prompt and files a preflight scores its blocks against.
#[derive(Debug, Clone, Default)]
pub struct Query {
    pub words: BTreeSet<String>,
    pub topics: BTreeSet<&'static str>,
    pub files: Vec<String>,
    /// There is a prompt, but none of its words says anything ("ja"): no block
    /// is about it.
    pub says_nothing: bool,
    /// Every word of the prompt as written, lower case ("go", "c").
    raw_words: BTreeSet<String>,
}

impl Query {
    pub fn new(prompt: &str, files: &[String]) -> Self {
        let mut all = words(prompt);
        for file in files {
            all.extend(words(file));
        }
        let topics = topics_of(&all);
        Self {
            raw_words: prompt
                .split(|c: char| !c.is_alphanumeric())
                .filter(|w| !w.is_empty())
                .map(str::to_lowercase)
                .collect(),
            says_nothing: all.is_empty() && !prompt.trim().is_empty(),
            words: all,
            topics,
            files: files.to_vec(),
        }
    }

    /// True when there is no prompt to score against: every block counts as
    /// related then.
    pub fn is_empty(&self) -> bool {
        self.words.is_empty() && !self.says_nothing
    }
}

/// What is known about one block: its name, its categories (tags: what the
/// block is about), its labels (triggers, a title) and its text.
#[derive(Debug, Clone, Default)]
pub struct Item<'a> {
    pub name: &'a str,
    /// Curated categories (a rule's tags). The block's topics come from
    /// these and its name; without categories, from its labels.
    pub categories: Vec<&'a str>,
    pub labels: Vec<&'a str>,
    pub text: &'a str,
}

/// Why a block scored as it did; `score` is 0..=1.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Score {
    pub score: f32,
    pub words: Vec<String>,
    pub topics: Vec<&'static str>,
}

impl Score {
    pub fn related(&self) -> bool {
        self.score >= THRESHOLD
    }

    /// `words+topics`, for a reason string.
    pub fn reason(&self) -> String {
        self.words
            .iter()
            .map(String::as_str)
            .chain(self.topics.iter().copied())
            .collect::<Vec<_>>()
            .join("+")
    }
}

/// Languages and frameworks a rule can be for (its tag), with the file endings
/// that show one is being worked in.
const STACKS: &[(&str, &[&str])] = &[
    ("astro", &["astro"]),
    ("c", &["c", "h"]),
    ("csharp", &["cs"]),
    ("dotnet", &["cs", "csproj"]),
    ("go", &["go"]),
    ("java", &["java"]),
    ("javascript", &["js", "mjs", "cjs", "jsx"]),
    ("kotlin", &["kt", "kts"]),
    ("nextjs", &["tsx", "jsx"]),
    ("python", &["py"]),
    ("react", &["tsx", "jsx"]),
    ("rust", &["rs"]),
    ("typescript", &["ts", "tsx"]),
];

/// The item is for a language or framework the prompt does not name and no
/// open file is written in: "test the bridge" is not about Java tests.
fn other_stack(query: &Query, item: &Item<'_>) -> bool {
    let stacks: Vec<&(&str, &[&str])> = STACKS
        .iter()
        .filter(|(name, _)| item.categories.iter().any(|c| c.eq_ignore_ascii_case(name)))
        .collect();
    if stacks.is_empty() {
        return false;
    }
    !stacks.iter().any(|(name, endings)| {
        query.raw_words.contains(*name)
            || query.topics.contains(name)
            || query.files.iter().any(|f| {
                f.rsplit_once('.')
                    .is_some_and(|(_, end)| endings.contains(&end.to_lowercase().as_str()))
            })
    })
}

/// Words too generic to tie a block to a prompt on their own: every rule is a
/// rule and every skill a skill.
const GENERIC: &[&str] = &["rule", "skill", "ax", "file", "code", "work", "change"];

/// Score `item` against `query`.
///
/// - prompt words among the block's name, categories and labels: 0.35 each,
///   counted at most twice;
/// - a topic the prompt and the block share: 0.35;
/// - further prompt words in the block's text: 0.05 each, at most 0.15;
/// - halved when the prompt has topics and the block shares none (a
///   trigger word that happens to occur in an unrelated prompt).
pub fn score(query: &Query, item: &Item<'_>) -> Score {
    if query.is_empty() {
        return Score {
            score: 1.0,
            ..Score::default()
        };
    }
    if query.says_nothing || other_stack(query, item) {
        return Score::default();
    }
    let mut meta = words(item.name);
    for label in item.categories.iter().chain(item.labels.iter()) {
        meta.extend(words(label));
    }
    let meta_hits: Vec<String> = query
        .words
        .intersection(&meta)
        .filter(|w| !GENERIC.contains(&w.as_str()))
        .cloned()
        .collect();
    let mut own = words(item.name);
    for c in &item.categories {
        own.extend(words(c));
    }
    let block_topics = if item.categories.is_empty() {
        topics_of(&meta)
    } else {
        topics_of(&own)
    };
    let shared: Vec<&'static str> = block_topics.intersection(&query.topics).copied().collect();
    let text = words(item.text);
    let text_hits = query
        .words
        .iter()
        .filter(|w| !meta_hits.contains(w) && text.contains(*w))
        .count();
    let mut raw = 0.35 * meta_hits.len().min(2) as f32
        + if shared.is_empty() { 0.0 } else { 0.35 }
        + (0.05 * text_hits as f32).min(0.15);
    if shared.is_empty() && !query.topics.is_empty() {
        raw *= 0.5;
    }
    Score {
        score: raw.min(1.0),
        words: meta_hits,
        topics: shared,
    }
}

/// Per-project weights from the blocks agents said they used (see
/// `ax preflight --used`): a block that is shown but never used counts a
/// little less, one that is used counts more. `weight` is 0.7..=1.3.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Feedback {
    /// block name → (times shown, times used), both decayed.
    #[serde(default)]
    pub blocks: HashMap<String, (f64, f64)>,
    /// Unix ms of the last update; counts decay from here.
    #[serde(default)]
    pub updated_ms: i64,
}

/// Counts halve every two weeks.
pub const FEEDBACK_HALF_LIFE_MS: f64 = 14.0 * 24.0 * 3_600_000.0;

impl Feedback {
    fn decay(&mut self, now_ms: i64) {
        if self.updated_ms > 0 && now_ms > self.updated_ms {
            let factor = 0.5f64.powf((now_ms - self.updated_ms) as f64 / FEEDBACK_HALF_LIFE_MS);
            for (shown, used) in self.blocks.values_mut() {
                *shown *= factor;
                *used *= factor;
            }
            self.blocks
                .retain(|_, (shown, used)| *shown > 0.01 || *used > 0.01);
        }
        self.updated_ms = now_ms;
    }

    /// Count `shown` blocks as shown once and `used` blocks as used once.
    pub fn record(&mut self, shown: &[String], used: &[String], now_ms: i64) {
        self.decay(now_ms);
        for name in shown {
            self.blocks.entry(name.clone()).or_default().0 += 1.0;
        }
        for name in used {
            let entry = self.blocks.entry(name.clone()).or_default();
            entry.1 += 1.0;
            // A block used without being shown still counts as shown.
            if entry.0 < entry.1 {
                entry.0 = entry.1;
            }
        }
    }

    /// The factor a block's score is multiplied by: 1.0 without evidence,
    /// toward 0.4 when shown and never used, toward 1.3 when always used. At
    /// 0.7 a rule sent 37 times and used 3 still passed (round 18).
    pub fn weight(&self, name: &str) -> f32 {
        let Some((shown, used)) = self.blocks.get(name) else {
            return 1.0;
        };
        // Evidence grows with how often the block was seen (max at ~5 views).
        let evidence = (shown / 5.0).min(1.0);
        let ratio = if *shown > 0.0 { used / shown } else { 0.0 };
        (1.0 + evidence * (ratio * 0.9 - 0.6)) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule<'a>(name: &'a str, labels: &[&'a str]) -> Item<'a> {
        Item {
            name,
            categories: labels.to_vec(),
            ..Item::default()
        }
    }

    #[test]
    fn a_ui_prompt_relates_to_ui_rules_and_not_to_release_rules() {
        let q = Query::new(
            "admin polish: budgets page and all AX Admin pages professional layout",
            &[],
        );
        assert!(q.topics.contains("ui"));
        for (name, labels) in [
            ("wcag-contrast", vec!["a11y", "wcag", "theme", "contrast"]),
            ("outline-badges", vec!["ui", "badges", "lists", "badge"]),
            ("modal-forms", vec!["ax-web", "ui", "modal", "forms"]),
            ("first-row-open", vec!["ax-admin", "ui", "lists", "page"]),
            ("ax-admin-infinite-scroll", vec!["ax-admin", "ui", "scroll"]),
            ("english-only", vec!["language", "english"]),
        ] {
            assert!(score(&q, &rule(name, &labels)).related(), "{name}");
        }
        for (name, labels) in [
            ("chocolatey-changelog", vec!["ops", "release", "chocolatey"]),
            ("java-review", vec!["java", "maven", "gradle"]),
            ("utf8-no-bom", vec!["utf8", "encoding"]),
            ("domain", vec!["graph", "domain", "onboarding"]),
        ] {
            assert!(!score(&q, &rule(name, &labels)).related(), "{name}");
        }
    }

    #[test]
    fn a_language_rule_needs_its_language() {
        let java = Item {
            name: "java-tests",
            categories: vec!["java"],
            labels: vec!["java", "junit", "test"],
            ..Item::default()
        };
        let test = Query::new("Test of die bridge echt goed werkt", &[]);
        assert!(!score(&test, &java).related());
        assert!(score(&Query::new("write a Java test for the parser", &[]), &java).related());
        let open = Query::new("add a test", &["src/Parser.java".to_string()]);
        assert!(score(&open, &java).related());
        let c = Item {
            name: "c-errors",
            categories: vec!["c"],
            labels: vec!["c", "errno"],
            ..Item::default()
        };
        assert!(!score(&Query::new("fix the errors on the page", &[]), &c).related());
    }

    #[test]
    fn a_prompt_that_says_nothing_relates_to_no_rule() {
        let item = rule("wcag-contrast", &["a11y"]);
        assert!(!score(&Query::new("ja", &[]), &item).related());
        // No prompt at all: the caller wants everything.
        assert!(score(&Query::new("", &[]), &item).related());
    }

    #[test]
    fn a_trigger_word_in_an_unrelated_prompt_is_not_enough() {
        // "footer" is a trigger of the contrast rule; this prompt is about Rust.
        let q = Query::new(
            "Rust: make ax_expand in the MCP server keep the cache footer",
            &[],
        );
        let item = Item {
            name: "wcag-contrast",
            categories: vec!["a11y", "wcag"],
            labels: vec!["theme", "contrast", "footer"],
            ..Item::default()
        };
        assert!(!score(&q, &item).related());
    }

    #[test]
    fn inflections_and_dutch_endings_match() {
        assert_eq!(stem("pages"), "page");
        assert_eq!(stem("audits"), "audit");
        assert_eq!(stem("testen"), "test");
        assert_eq!(stem("matching"), "match");
        let q = Query::new("fix the audits", &[]);
        assert!(score(&q, &rule("x", &["audit"])).related());
    }

    #[test]
    fn an_empty_prompt_relates_to_everything() {
        let q = Query::new("", &[]);
        assert!(score(&q, &rule("anything", &[])).related());
    }

    #[test]
    fn text_alone_cannot_carry_a_block_over_the_threshold() {
        let q = Query::new("budget layout page", &[]);
        let item = Item {
            name: "unrelated",
            categories: vec!["java"],
            text: "budget layout page budget layout page",
            ..Item::default()
        };
        assert!(!score(&q, &item).related());
    }

    #[test]
    fn feedback_raises_used_blocks_and_lowers_ignored_ones_and_decays() {
        let mut fb = Feedback::default();
        let day = 24 * 3_600_000;
        for i in 0..6 {
            fb.record(
                &["rule:a".into(), "rule:b".into()],
                &["rule:a".into()],
                i * day,
            );
        }
        assert!(fb.weight("rule:a") > 1.2, "{}", fb.weight("rule:a"));
        assert!(fb.weight("rule:b") < 0.8, "{}", fb.weight("rule:b"));
        assert_eq!(fb.weight("rule:c"), 1.0);
        // Two months later the evidence has mostly faded.
        fb.record(&[], &[], 66 * day);
        assert!(
            (fb.weight("rule:b") - 1.0).abs() < 0.1,
            "{}",
            fb.weight("rule:b")
        );
    }
}
