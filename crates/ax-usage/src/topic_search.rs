//! Topic questions over all of a project's past: "geef mij informatie over het
//! animeren van de icons in de sidebar", "tell me about the focus lap".
//!
//! The question is cleaned into its content terms (question and filler words in
//! Dutch and English go), each term becomes a concept with its stem and a few
//! known synonyms, and every source is searched for text that holds the concepts
//! together: the person's requests, chats, agent turns, commits, specs, rules
//! and skills, the Vault, project memory and the docs. A text counts only when
//! it holds at least two of the topic's content concepts close together (one
//! when the topic has one); a single loose word is never a hit. When nothing
//! passes, the answer says so and names what was searched.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde::Serialize;
use sqlx::SqlitePool;

/// Phrases that only frame a question. Removed before the words are read.
const FILLER_PHRASES: &[&str] = &[
    "met betrekking tot",
    "in verband met",
    "ten aanzien van",
    "als het gaat om",
    "kan je mij",
    "kun je mij",
    "kunt u mij",
    "kan je me",
    "kun je me",
    "kan jij",
    "kan je",
    "kun je",
    "kunt u",
    "zou je",
    "wil je",
    "tell me about",
    "tell me",
    "give me",
    "can you",
    "could you",
    "would you",
    "information about",
    "info about",
    "informatie over",
    "in relation to",
    "with regard to",
    "related to",
    "what do you know about",
    "wat weet je over",
    "what about",
];

/// Words that frame a question or fill a sentence: they say nothing about the topic.
const STOP_WORDS: &[&str] = &[
    // Dutch verbs of asking and saying: "wat heb ik je gevraagd over X" is about X.
    "gevraagd",
    "vroeg",
    "gezegd",
    "zei",
    "verteld",
    // Dutch
    "geef",
    "geeft",
    "staat",
    "stond",
    "werkt",
    "werken",
    "works",
    "working",
    "doet",
    "gaat",
    "gebeurt",
    "gebeurde",
    "geven",
    "gegeven",
    "vertellen",
    "weten",
    "zeggen",
    "mij",
    "me",
    "mijn",
    "informatie",
    "info",
    "over",
    "de",
    "het",
    "een",
    "van",
    "voor",
    "met",
    "en",
    "of",
    "op",
    "in",
    "aan",
    "bij",
    "tot",
    "te",
    "is",
    "zijn",
    "was",
    "waren",
    "wat",
    "welke",
    "welk",
    "wie",
    "waar",
    "wanneer",
    "hoe",
    "waarom",
    "ik",
    "je",
    "jij",
    "jou",
    "jouw",
    "u",
    "we",
    "wij",
    "ze",
    "zij",
    "die",
    "dat",
    "dit",
    "deze",
    "er",
    "ook",
    "nog",
    "maar",
    "al",
    "alle",
    "alles",
    "hele",
    "heel",
    "gehele",
    "geheel",
    "uitleg",
    "leg",
    "uit",
    "toon",
    "laat",
    "zien",
    "vertel",
    "kan",
    "kun",
    "kunt",
    "wil",
    "zou",
    "graag",
    "alsjeblieft",
    "iets",
    "dingen",
    "betrekking",
    "betreffende",
    "omtrent",
    "aangaande",
    "gedaan",
    "gemaakt",
    "gebeurd",
    "heb",
    "hebben",
    "hebt",
    "heeft",
    "had",
    "jullie",
    "ons",
    "onze",
    "hun",
    "daar",
    "hier",
    "om",
    "dan",
    "als",
    "door",
    "naar",
    "wordt",
    "worden",
    "werd",
    "geplaatst",
    "toegevoegd",
    "aangepast",
    "veranderd",
    "gewijzigd",
    "applicatie",
    "applicaties",
    "wel",
    "niet",
    "geen",
    "eens",
    "even",
    "precies",
    "allemaal",
    "soort",
    "manier",
    // English
    "the",
    "a",
    "an",
    "to",
    "for",
    "with",
    "and",
    "or",
    "on",
    "at",
    "by",
    "from",
    "about",
    "what",
    "which",
    "who",
    "where",
    "when",
    "how",
    "why",
    "i",
    "you",
    "it",
    "its",
    "is",
    "are",
    "was",
    "were",
    "be",
    "been",
    "do",
    "does",
    "did",
    "have",
    "has",
    "had",
    "can",
    "could",
    "would",
    "should",
    "will",
    "tell",
    "give",
    "show",
    "explain",
    "describe",
    "please",
    "something",
    "things",
    "all",
    "whole",
    "entire",
    "everything",
    "information",
    "regarding",
    "concerning",
    "relation",
    "related",
    "my",
    "our",
    "your",
    "their",
    "this",
    "that",
    "these",
    "those",
    "there",
    "here",
    "also",
    "made",
    "done",
    "added",
    "placed",
    "changed",
    "application",
    "app",
    "know",
    "into",
    "of",
    "we",
    "us",
    "any",
    "some",
    // The product's own name is in almost everything it records.
    "ax",
];

/// Terms that narrow a topic but do not carry it alone: half weight.
const WEAK_TERMS: &[&str] = &[
    "admin",
    "page",
    "pagina",
    "code",
    "feature",
    "functie",
    "interface",
    "systeem",
    "system",
    "project",
    "work",
    "werk",
    "styl",
    "change",
    "screen",
    "scherm",
];

/// Words that mean the same thing in these projects, each group by its forms.
/// A form ending in `$` must be the whole word; others match a word's start.
const SYNONYMS: &[&[&str]] = &[
    &["anim", "motion", "bewegend", "plays$", "play$", "played$"],
    &["icon", "icoon", "icoontje", "pictogram"],
    &["sidebar", "nav", "navigat", "menu", "zijbalk"],
    &["border", "edge$", "edges$", "rand$", "randen$"],
    &["styl", "css", "opmaak"],
    &["spec", "specificatie"],
    &["commit"],
];

/// Suffixes stripped to find a word's stem, longest first.
const SUFFIXES: &[&str] = &[
    "aties", "ations", "ation", "atie", "eren", "ingen", "ing", "ies", "en", "es", "ed", "s", "e",
];

/// A spec or rule must hold this share of the topic before its commits are listed.
const SPEC_LINK_SCORE: f64 = 0.75;
/// Most content concepts a topic keeps: a long prompt keeps its first ones.
const MAX_CONCEPTS: usize = 6;
/// Words a text may span between the concepts it holds when the text is long.
const WINDOW_WORDS: usize = 30;
/// A text of more words than this must hold its concepts within the window.
const LONG_TEXT_WORDS: usize = 120;
/// Score added when the topic's core stands as a phrase in the question's own words.
const CORE_BONUS: f64 = 0.35;
/// Score taken from an ask a summary restates, so the person's own words lead.
const RESTATED_PENALTY: f64 = 0.05;

/// One content term of a topic and the word forms that stand for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Concept {
    pub term: String,
    /// The question's own word, stemmed: a synonym is a weaker match than it.
    pub own: String,
    pub forms: Vec<String>,
    pub weak: bool,
}

/// A question cleaned to what it is about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Topic {
    /// The content words, in the question's order ("animatie border styling admin").
    pub words: Vec<String>,
    pub concepts: Vec<Concept>,
    /// One strong concept is enough: the search inside a period the person named,
    /// before that period is given up for all time.
    #[serde(skip)]
    pub relaxed: bool,
    /// The question as asked, lower case with single spaces: what holds it
    /// word for word is listed first.
    #[serde(skip)]
    pub question: String,
}

impl Topic {
    pub fn is_empty(&self) -> bool {
        self.concepts.is_empty()
    }

    pub fn label(&self) -> String {
        self.words.join(" ")
    }

    fn strong(&self) -> usize {
        self.concepts.iter().filter(|c| !c.weak).count()
    }

    /// How many strong concepts a text must hold: two of a multi-term topic,
    /// and at least half of a long one.
    fn needed(&self) -> usize {
        let strong = self.strong();
        match strong {
            0 => 0,
            1 => 1,
            _ if self.relaxed => 1,
            n => (n.div_ceil(2)).max(2).min(n),
        }
    }
}

/// The stem of a word: common Dutch and English endings stripped, never below
/// three letters.
pub fn stem(word: &str) -> String {
    let lower = word.to_lowercase();
    for suffix in SUFFIXES {
        if let Some(head) = lower.strip_suffix(suffix) {
            // "focus", "class", "status": an `s` after `u` or `s` is not a plural.
            if *suffix == "s" && (head.ends_with('u') || head.ends_with('s')) {
                continue;
            }
            if head.chars().count() >= 3 {
                return head.to_string();
            }
        }
    }
    lower
}

fn words_of(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// Cleans a question into its topic: filler phrases and question words go,
/// each remaining word becomes a concept (stem plus known synonyms).
pub fn clean_topic(question: &str) -> Topic {
    let mut text = format!(" {} ", question.to_lowercase());
    for phrase in FILLER_PHRASES {
        text = text.replace(&format!(" {phrase} "), " ");
    }
    let mut words: Vec<String> = Vec::new();
    let mut concepts: Vec<Concept> = Vec::new();
    for word in words_of(&text) {
        if word.chars().count() < 3 || STOP_WORDS.contains(&word.as_str()) {
            continue;
        }
        if word.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let root = stem(&word);
        let group = SYNONYMS.iter().find(|g| {
            g.iter()
                .any(|f| form_matches(f, &word) || form_matches(f, &root))
        });
        let forms: Vec<String> = match group {
            Some(g) => g.iter().map(|f| f.to_string()).collect(),
            None => vec![root.clone()],
        };
        let term = forms[0].trim_end_matches('$').to_string();
        if concepts.iter().any(|c| c.term == term) {
            continue;
        }
        let weak = WEAK_TERMS.contains(&term.as_str());
        words.push(word);
        concepts.push(Concept {
            term,
            own: root,
            forms,
            weak,
        });
        if concepts.len() == MAX_CONCEPTS {
            break;
        }
    }
    Topic {
        words,
        concepts,
        relaxed: false,
        question: plain(question),
    }
}

/// Lower case with single spaces: how a question and a text are compared word for word.
fn plain(text: &str) -> String {
    text.to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Score added to a finding that holds the question word for word.
const VERBATIM_BONUS: f64 = 0.5;

/// A finding that holds the whole question word for word (two words or more)
/// comes before the ones that only share its concepts: numbers and short words
/// are no concepts, so "request 25 of 50" and "request 01 of 50" are one topic.
fn prefer_verbatim(topic: &Topic, found: &mut [Finding]) {
    if topic.question.split(' ').count() < 2 {
        return;
    }
    for f in found.iter_mut() {
        if plain(&f.title).contains(&topic.question) || plain(&f.snippet).contains(&topic.question)
        {
            f.score += VERBATIM_BONUS;
        }
    }
}

fn form_matches(form: &str, word: &str) -> bool {
    match form.strip_suffix('$') {
        Some(whole) => word == whole,
        None => word.starts_with(form),
    }
}

/// How well a text holds a topic, when it passes the threshold.
#[derive(Debug, Clone, PartialEq)]
pub struct Relevance {
    /// About 0..1.6: the share of the topic's weight found together, plus a
    /// bonus when concepts stand next to each other and a larger one when the
    /// question's own strong words do (the core of the topic), less a little
    /// for each concept held only through a synonym (0.2).
    pub score: f64,
    /// The concepts found together.
    pub found: Vec<String>,
    /// Index of the first word of the best window.
    pub at_word: usize,
    /// Every strong concept of the topic is held.
    pub complete: bool,
}

/// Whether `text` is about `topic`: it holds enough of the topic's strong
/// concepts, close together in a long text. `None` is below the threshold.
pub fn relevance(topic: &Topic, text: &str) -> Option<Relevance> {
    if topic.is_empty() {
        return None;
    }
    let words = words_of(text);
    let mut hits: Vec<(usize, usize)> = Vec::new();
    // Hits by the question's own word, not by a synonym ("borders", not "edges").
    let mut own_hits: Vec<(usize, usize)> = Vec::new();
    for (i, word) in words.iter().enumerate() {
        for (c, concept) in topic.concepts.iter().enumerate() {
            if concept.forms.iter().any(|f| form_matches(f, word)) {
                hits.push((i, c));
                if !concept.own.is_empty() && form_matches(&concept.own, word) {
                    own_hits.push((i, c));
                }
            }
        }
    }
    if hits.is_empty() {
        return None;
    }
    // The core of the topic as a phrase: two strong concepts in the question's
    // own words within three words ("de animatie rondom de borders").
    let core = own_hits.iter().enumerate().any(|(n, &(p, c))| {
        !topic.concepts[c].weak
            && own_hits[n + 1..]
                .iter()
                .any(|&(q, d)| q - p <= 3 && d != c && !topic.concepts[d].weak)
    });
    let needed = topic.needed();
    let long = words.len() > LONG_TEXT_WORDS;
    let window = if long { WINDOW_WORDS } else { usize::MAX };
    let weight = |c: usize| if topic.concepts[c].weak { 0.5 } else { 1.0 };
    let total: f64 = (0..topic.concepts.len()).map(weight).sum();
    let mut best: Option<(f64, usize, BTreeSet<usize>, usize)> = None;
    // Every window that starts at a hit: the concepts it holds.
    for (start, &(first, _)) in hits.iter().enumerate() {
        let mut held = BTreeSet::new();
        let mut last = first;
        // Two different concepts within three words of each other read as a phrase.
        let mut phrase = false;
        let mut previous: Option<(usize, usize)> = None;
        for &(pos, c) in &hits[start..] {
            if pos - first > window {
                break;
            }
            if previous.is_some_and(|(p, pc)| pc != c && pos - p <= 3) {
                phrase = true;
            }
            previous = Some((pos, c));
            held.insert(c);
            last = pos;
        }
        let strong = held.iter().filter(|&&c| !topic.concepts[c].weak).count();
        if strong < needed {
            continue;
        }
        let mut score: f64 = held.iter().map(|&c| weight(c)).sum::<f64>() / total;
        let span = last - first;
        if phrase {
            score += 0.25;
        }
        // Held only through synonyms: weaker than the question's own words.
        let by_synonym = held
            .iter()
            .filter(|&&c| !topic.concepts[c].weak && !own_hits.iter().any(|&(_, oc)| oc == c))
            .count();
        score -= 0.2 * by_synonym as f64;
        if best
            .as_ref()
            .is_none_or(|(s, sp, _, _)| score > *s || (score == *s && span < *sp))
        {
            best = Some((score, span, held, first));
        }
    }
    let (score, _, held, at_word) = best?;
    let score = if core { score + CORE_BONUS } else { score };
    let complete = held.iter().filter(|&&c| !topic.concepts[c].weak).count() == topic.strong();
    Some(Relevance {
        complete,
        score,
        found: held
            .into_iter()
            .map(|c| topic.concepts[c].term.clone())
            .collect(),
        at_word,
    })
}

/// What kind of source a finding comes from, in the order an answer lists them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FindingKind {
    /// What the person asked for.
    Ask,
    Spec,
    Rule,
    Skill,
    Commit,
    /// A turn of an agent about the topic (its request is not the topic itself).
    Turn,
    /// An answer or a summary in a chat.
    Chat,
    Memory,
    Note,
    Doc,
}

impl FindingKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::Spec => "spec",
            Self::Rule => "rule",
            Self::Skill => "skill",
            Self::Commit => "commit",
            Self::Turn => "turn",
            Self::Chat => "chat",
            Self::Memory => "memory",
            Self::Note => "note",
            Self::Doc => "doc",
        }
    }

    fn cap(self) -> usize {
        match self {
            Self::Commit => 8,
            Self::Ask | Self::Chat | Self::Memory => 5,
            Self::Turn => 4,
            _ => 3,
        }
    }
}

/// One thing found about a topic.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    pub kind: FindingKind,
    /// Chat session, memory id, commit hash, spec or rule id, file path.
    pub id: String,
    pub title: String,
    pub snippet: String,
    /// When it happened, 0 when unknown.
    pub at_ms: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub score: f64,
    /// It holds every strong concept of the topic (or implements a spec that does).
    pub complete: bool,
    /// Similarity by meaning to the question, when a semantic model is on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub semantic: Option<f32>,
    /// Why it is listed: the concepts found, or the spec it names.
    pub why: String,
}

/// Embeds a query and passages with the active semantic model:
/// `(query, passages) -> (query vector, passage vectors)`, all normalised.
/// `None` when no model is on; the search then ranks by its words alone.
/// `Err` says why it did not run (no model on, built without the embedder).
pub type Embedder =
    std::sync::Arc<dyn Fn(&str, &[String]) -> Result<Embedded, String> + Send + Sync>;

/// What an embedder returns: its model, the query vector and one vector per passage.
pub struct Embedded {
    pub model: String,
    pub query: Vec<f32>,
    pub passages: Vec<Vec<f32>>,
}

/// How a topic answer was retrieved, for the answer and for validators: by
/// meaning with the semantic model, or by words alone.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Retrieval {
    /// `semantic` or `lexical`.
    pub mode: String,
    /// The semantic model, or `hash-v1` for words alone.
    pub model: String,
    /// Findings scored by meaning.
    pub reranked: usize,
    /// Why the search stayed lexical, or why the model ranked nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl Retrieval {
    pub fn lexical(note: &str) -> Self {
        Self {
            mode: "lexical".into(),
            model: ax_memory::embed::ACTIVE_MODEL.into(),
            reranked: 0,
            note: Some(note.into()),
        }
    }
}

impl Default for Retrieval {
    fn default() -> Self {
        Self::lexical("no embedder is registered in this process")
    }
}

static EMBEDDER: std::sync::OnceLock<Embedder> = std::sync::OnceLock::new();

/// Registers the embedder topic searches rerank with (once per process; the
/// embedder itself checks which model is on at each call).
pub fn set_embedder(embedder: Embedder) {
    let _ = EMBEDDER.set(embedder);
}

/// How many findings, best by words first, get a similarity by meaning.
/// How long the semantic rerank may take before the word ranking is used.
const RERANK_BUDGET: std::time::Duration = std::time::Duration::from_secs(4);
const RERANK_CANDIDATES: usize = 10;
/// Characters of a finding that are embedded.
const RERANK_CHARS: usize = 240;
/// Weight of the similarity by meaning next to the word score.
const SEMANTIC_WEIGHT: f64 = 0.6;
/// A partial match this far below the closest finding by meaning is dropped.
const SEMANTIC_SPREAD: f32 = 0.08;

/// Reranks `found` by meaning with `embed`: each candidate's score gains its
/// similarity to the question; a partial match well below the best is noise and
/// goes. Says how the findings were retrieved.
fn rerank(found: &mut Vec<Finding>, question: &str, embed: &Embedder) -> Retrieval {
    // The model that is on, asked without loading it (an empty question).
    let unranked = |note: Option<&str>| match embed("", &[]) {
        Ok(e) => Retrieval {
            mode: "semantic".into(),
            model: e.model,
            reranked: 0,
            note: note.map(str::to_string),
        },
        Err(why) => Retrieval::lexical(&why),
    };
    if found.is_empty() {
        // Nothing to rank: report the model that would have ranked.
        return unranked(None);
    }
    found.sort_by(|a, b| {
        b.complete.cmp(&a.complete).then(
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal),
        )
    });
    let take = found.len().min(RERANK_CANDIDATES);
    // The word order stands, and the model is not loaded, when meaning has
    // nothing to add to the words:
    // - more exact matches than the model ranks: a similarity for the first few
    //   only would lift those above the rest by chance (of fifty requests that
    //   hold every word, the ten that happened to be read outranked the one that
    //   holds the question word for word);
    // - a question of one word whose candidates all hold it: they differ in
    //   nothing the model can read from one word, and loading it made such a
    //   search three times as slow.
    // Partial matches below them go, as they do after a rerank.
    let complete = found.iter().filter(|f| f.complete).count();
    let one_word = question.split_whitespace().count() == 1;
    if complete > take || (one_word && complete == found.len()) {
        found.retain(|f| f.complete);
        return unranked(Some(if one_word {
            "a one-word question, so the word order stands"
        } else {
            "more exact matches than the model ranks, so the word order stands"
        }));
    }
    let texts: Vec<String> = found[..take]
        .iter()
        .map(|f| {
            // The matched passage first: the cut keeps what the topic is about.
            format!("{}\n{}", f.snippet, f.title)
                .chars()
                .take(RERANK_CHARS)
                .collect()
        })
        .collect();
    let (model, query, vectors) = match embed(question, &texts) {
        Ok(e) if e.passages.len() == texts.len() => (e.model, e.query, e.passages),
        Ok(_) => return Retrieval::lexical("the embedder returned too few vectors"),
        Err(why) => return Retrieval::lexical(&why),
    };
    let sims: Vec<f32> = vectors
        .iter()
        .map(|v| v.iter().zip(&query).map(|(a, b)| a * b).sum())
        .collect();
    let best = sims.iter().copied().fold(f32::MIN, f32::max);
    let mut keep = vec![true; found.len()];
    for (i, sim) in sims.iter().enumerate() {
        let f = &mut found[i];
        f.semantic = Some(*sim);
        f.score += SEMANTIC_WEIGHT * f64::from(*sim);
        if !f.complete && *sim < best - SEMANTIC_SPREAD {
            keep[i] = false;
        }
    }
    // Partial matches the embedder never saw rank below every one it saw: drop them.
    for (i, f) in found.iter().enumerate().skip(take) {
        if !f.complete {
            keep[i] = false;
        }
    }
    let mut i = 0;
    found.retain(|_| {
        let k = keep[i];
        i += 1;
        k
    });
    Retrieval {
        mode: "semantic".into(),
        model,
        reranked: take,
        note: None,
    }
}

/// Where a topic search looks.
pub struct Sources<'a> {
    /// The project's memory database (turns, Vault, rules, skills).
    pub memory: Option<&'a SqlitePool>,
    /// The chats database (requests and answers in every folder).
    pub chats: Option<&'a SqlitePool>,
    /// Search the chats of every folder. Without it only the chats of `root`
    /// are searched: what was said in another project is not found from here.
    pub every_folder: bool,
    /// The project folder: its git history, specs, project memory and docs.
    pub root: &'a Path,
}

/// What a topic search found, and where it looked.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TopicFindings {
    pub findings: Vec<Finding>,
    pub searched: Vec<String>,
    /// The search ran over all time after the given period found nothing.
    pub widened: bool,
    /// How the findings were retrieved: by meaning (the model) or by words.
    pub retrieval: Retrieval,
}

/// Searches every source for `topic` in the period (all time when both are `None`).
pub async fn search_topic(
    sources: &Sources<'_>,
    topic: &Topic,
    since_ms: Option<i64>,
    until_ms: Option<i64>,
) -> TopicFindings {
    let mut out = TopicFindings::default();
    if topic.is_empty() {
        return out;
    }
    let in_period =
        |at: i64| at == 0 || (since_ms.is_none_or(|s| at >= s) && until_ms.is_none_or(|u| at <= u));
    let mut found: Vec<Finding> = Vec::new();
    let timing = std::env::var_os("AX_TOPIC_TIMING").is_some();
    let mut clock = std::time::Instant::now();
    let mut lap = |what: &str| {
        if timing {
            eprintln!("  topic search: {what} {} ms", clock.elapsed().as_millis());
        }
        clock = std::time::Instant::now();
    };
    if let Some(pool) = sources.chats {
        out.searched.push("chats and requests".into());
        let own = crate::context_cache::project_scope(sources.root);
        let scope = (!sources.every_folder).then_some(own.as_str());
        found.extend(chat_findings(pool, topic, scope, since_ms, until_ms).await);
        lap("chats");
    }
    if let Some(pool) = sources.memory {
        out.searched.push("agent turns".into());
        out.searched.push("Vault".into());
        out.searched.push("rules and skills".into());
        found.extend(memory_findings(pool, topic).await);
        lap("turns and Vault");
        found.extend(policy_findings(pool, topic).await);
        lap("rules and skills");
    }
    out.searched.push("specs".into());
    found.extend(spec_findings(sources.root, topic));
    out.searched.push("project memory".into());
    found.extend(note_findings(sources.root, topic));
    out.searched.push("docs".into());
    found.extend(doc_findings(sources.root, topic));
    lap("specs, notes and docs");
    out.searched.push("commits".into());
    // Only a spec or rule that holds most of the topic leads to its commits.
    let named: Vec<(String, f64)> = found
        .iter()
        .filter(|f| matches!(f.kind, FindingKind::Spec | FindingKind::Rule))
        .filter(|f| f.score >= SPEC_LINK_SCORE)
        .map(|f| (f.id.clone(), f.score))
        .collect();
    found.extend(commit_findings(sources.root, topic, &named, since_ms, until_ms).await);
    lap("commits");
    // Specs, rules, skills, notes and docs hold now; the rest happened at a time.
    found.retain(|f| timeless(f.kind) || in_period(f.at_ms));
    if let Some(embed) = EMBEDDER.get() {
        let embed = embed.clone();
        let question = topic.label();
        let mut ranked = found.clone();
        let task = tokio::task::spawn_blocking(move || {
            let how = rerank(&mut ranked, &question, &embed);
            (ranked, how)
        });
        // The answer never waits on a slow model: past the budget the word ranking stands.
        match tokio::time::timeout(RERANK_BUDGET, task).await {
            Ok(Ok((back, how))) => {
                found = back;
                out.retrieval = how;
            }
            Ok(Err(e)) => {
                out.retrieval = Retrieval::lexical(&format!("the rerank task failed: {e}"))
            }
            Err(_) => {
                out.retrieval = Retrieval::lexical(&format!(
                    "the semantic model took over {} s, so the word ranking stands",
                    RERANK_BUDGET.as_secs()
                ))
            }
        }
        lap("rerank by meaning");
    }
    prefer_verbatim(topic, &mut found);
    out.findings = rank(found);
    out
}

/// Whether a finding of this kind stands outside time (it holds now).
pub fn timeless(kind: FindingKind) -> bool {
    matches!(
        kind,
        FindingKind::Spec
            | FindingKind::Rule
            | FindingKind::Skill
            | FindingKind::Note
            | FindingKind::Doc
    )
}

/// Best first: asks, then specs, rules and skills, then commits, then the rest;
/// within a kind the closest match, then the earliest (the original ask, the
/// first commit).
fn rank(mut found: Vec<Finding>) -> Vec<Finding> {
    found.sort_by(|a, b| {
        b.complete
            .cmp(&a.complete)
            .then(a.kind.cmp(&b.kind))
            .then(
                b.score
                    .partial_cmp(&a.score)
                    .unwrap_or(std::cmp::Ordering::Equal),
            )
            // The same ask is kept once: this project's own turn (it has the
            // turn id) comes before the chat line that recorded it.
            .then(a.project.is_some().cmp(&b.project.is_some()))
            .then(a.at_ms.cmp(&b.at_ms))
    });
    let mut seen = BTreeSet::new();
    let mut per_kind: std::collections::BTreeMap<FindingKind, usize> = Default::default();
    found.retain(|f| {
        let key = format!("{}|{}", f.kind.label(), dedup_key(f));
        if !seen.insert(key) {
            return false;
        }
        let n = per_kind.entry(f.kind).or_default();
        *n += 1;
        *n <= f.kind.cap()
    });
    found
}

fn dedup_key(f: &Finding) -> String {
    match f.kind {
        FindingKind::Ask | FindingKind::Turn => f
            .title
            .to_lowercase()
            .split_whitespace()
            .take(14)
            .collect::<Vec<_>>()
            .join(" "),
        // One chat can hold several items about the topic (an ask in a summary,
        // a report on it): each distinct passage counts once.
        FindingKind::Chat => format!(
            "{} {}",
            f.id,
            f.title
                .to_lowercase()
                .split_whitespace()
                .take(8)
                .collect::<Vec<_>>()
                .join(" ")
        ),
        FindingKind::Commit => crate::work_overview::commit_subject_key(&f.title),
        _ => f.id.clone(),
    }
}

/// About 200 characters of `text` around word `at_word`.
fn snippet_at(text: &str, at_word: usize) -> String {
    let mut count = 0usize;
    let mut start = 0usize;
    let mut in_word = false;
    for (i, c) in text.char_indices() {
        let alnum = c.is_alphanumeric();
        if alnum && !in_word {
            if count == at_word.saturating_sub(8) {
                start = i;
                break;
            }
            count += 1;
        }
        in_word = alnum;
    }
    let piece: String = text[start..].chars().take(220).collect();
    piece.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn one_line(text: &str, max: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= max {
        return line;
    }
    let mut cut: String = line.chars().take(max).collect();
    cut.push('…');
    cut
}

/// Longest request that still reads as one ask of the person; longer user
/// entries are briefs, summaries and relays.
const ASK_MAX_CHARS: usize = 1_500;

/// A user entry that only carries context, not an ask of the person: a
/// summary, a relay or message between agents, a notification, a long brief.
pub(crate) fn is_context_entry(text: &str) -> bool {
    let t = text.trim_start();
    t.chars().count() > ASK_MAX_CHARS
        || t.starts_with('<')
        || !t
            .chars()
            .next()
            .is_some_and(|c| c.is_uppercase() || c.is_alphanumeric())
        || t.starts_with("This session is being continued")
        || t.starts_with("<task-notification>")
        || t.starts_with("<system-reminder>")
        || t.starts_with("Caveat:")
        || t.starts_with("[auto-continue]")
        || ax_memory::intel::is_unlabelled_notification(t)
}

// ---------- Long messages: one item at a time ----------

/// Characters of an item quoted as its title: the whole of a usual item.
const ITEM_TITLE_CHARS: usize = 360;

/// Most characters one segment keeps: a numbered item or a paragraph.
const SEGMENT_MAX_CHARS: usize = 700;

/// Whether a line opens a list item: `5.`, `5)`, `-`, `*`, `•`.
fn opens_item(line: &str) -> bool {
    let t = line.trim_start();
    if let Some(rest) = t.strip_prefix(['-', '*', '•']) {
        return rest.starts_with(' ');
    }
    let digits = t.chars().take_while(|c| c.is_ascii_digit()).count();
    digits > 0
        && digits <= 3
        && t[digits..].starts_with(['.', ')'])
        && t[digits + 1..].starts_with(' ')
}

/// A long message split into its items: each numbered or bulleted item with
/// the lines that continue it, and otherwise each paragraph. A paragraph that
/// introduces a list ("Gary's asks:") stays with nothing of the list.
pub fn segments(text: &str) -> Vec<String> {
    item_segments(text).into_iter().map(|s| s.text).collect()
}

/// One item or paragraph of a long message.
#[derive(Debug, Clone, PartialEq)]
pub struct Segment {
    pub text: String,
    /// A list item under a line that introduces asks ("Gary's asks, in this
    /// order:", "Dit wil ik allemaal:"): the item is an ask of the person.
    pub asked: bool,
}

/// Words of a line that introduces a list of asks, Dutch and English.
const ASK_INTRO: &[&str] = &[
    "ask",
    "asks",
    "asked",
    "request",
    "requests",
    "requested",
    "wants",
    "wanted",
    "vraag",
    "vragen",
    "vroeg",
    "verzoek",
    "verzoeken",
    "wensen",
    "wil",
];

fn introduces_asks(paragraph: &str) -> bool {
    let t = paragraph.trim();
    let last = t.lines().last().unwrap_or("").trim_end_matches(['*', ' ']);
    last.ends_with(':')
        && last
            .to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .any(|w| ASK_INTRO.contains(&w))
}

/// [`segments`] with whether each item stands in a list of asks.
pub fn item_segments(text: &str) -> Vec<Segment> {
    let mut out: Vec<Segment> = Vec::new();
    let mut current = String::new();
    let mut is_item = false;
    let mut under_asks = false;
    let mut flush = |current: &mut String, is_item: bool, out: &mut Vec<Segment>| {
        let piece = current.trim();
        if !piece.is_empty() {
            // A paragraph, or an item that is a heading ("1. Primary Request and
            // Intent:"), starts a new list: of asks or of something else.
            let heading = !is_item
                || piece
                    .lines()
                    .next()
                    .is_some_and(|l| l.trim_end().ends_with(':'));
            if heading {
                under_asks = introduces_asks(piece);
            }
            out.push(Segment {
                text: piece.chars().take(SEGMENT_MAX_CHARS).collect(),
                asked: is_item && !heading && under_asks,
            });
        }
        current.clear();
    };
    for line in text.lines() {
        let opens = opens_item(line);
        if line.trim().is_empty() || opens {
            flush(&mut current, is_item, &mut out);
            if opens {
                is_item = true;
            }
        }
        if !line.trim().is_empty() {
            if current.is_empty() && !opens {
                is_item = false;
            }
            current.push_str(line.trim());
            current.push('\n');
        }
    }
    flush(&mut current, is_item, &mut out);
    out
}

/// The opening of a message, for the checks that read how it starts.
fn head(text: &str) -> String {
    text.chars().take(ASK_MAX_CHARS).collect()
}

/// How a text matches the topic. A long text is scored one item (or
/// paragraph) at a time, so one ask of a message with many can rank on its
/// own: the best item comes back with the match, to quote instead of the
/// opening of the message. A short text is scored whole.
fn best_match(topic: &Topic, text: &str) -> Option<(Relevance, Option<Segment>)> {
    if text.split_whitespace().count() <= LONG_TEXT_WORDS {
        return relevance(topic, text).map(|r| (r, None));
    }
    let best = item_segments(text)
        .into_iter()
        .filter_map(|seg| relevance(topic, &seg.text).map(|r| (r, seg)))
        .max_by(|(a, x), (b, y)| {
            (a.complete, x.asked, a.score)
                .partial_cmp(&(b.complete, y.asked, b.score))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
    match best {
        Some((rel, seg)) => Some((rel, Some(seg))),
        None => relevance(topic, text).map(|r| (r, None)),
    }
}

/// Most chat entries a topic search reads.
const CHAT_SCAN: i64 = 4_000;

async fn chat_findings(
    pool: &SqlitePool,
    topic: &Topic,
    project: Option<&str>,
    since_ms: Option<i64>,
    until_ms: Option<i64>,
) -> Vec<Finding> {
    let Some(matcher) = fts_match(topic) else {
        return Vec::new();
    };
    let rows: Vec<(String, String, String, String, i64)> = sqlx::query_as(
        "SELECT s.project, s.session, e.kind, e.body, e.created_at
         FROM ax_durable_entry e
         JOIN ax_durable_scope s ON s.conversation = e.conversation_id
         WHERE e.kind IN ('user', 'assistant')
           AND (?1 IS NULL OR e.created_at >= ?1) AND (?2 IS NULL OR e.created_at <= ?2)
           AND e.id IN (SELECT rowid FROM ax_durable_entry_fts WHERE ax_durable_entry_fts MATCH ?3)
           AND (?5 IS NULL OR s.project = ?5)
         ORDER BY e.id DESC LIMIT ?4",
    )
    .bind(since_ms.map(|ms| ms.div_euclid(1000)))
    .bind(until_ms.map(|ms| ms.div_euclid(1000)))
    .bind(matcher)
    .bind(CHAT_SCAN)
    .bind(project)
    .fetch_all(pool)
    .await
    .unwrap_or_default();
    let mut out = Vec::new();
    for (project, session, kind, body, at) in rows {
        let request = if kind == "user" {
            crate::work_overview::request_text(&body)
        } else {
            String::new()
        };
        // A long message counts as an ask through its items: see `item.asked` below.
        let ask = kind == "user" && !is_context_entry(&request);
        let long_own = kind == "user" && !ask && !is_context_entry(&head(&request));
        let text = if ask || long_own { request } else { body };
        let Some((rel, item)) = best_match(topic, &text) else {
            continue;
        };
        let (title, snippet) = match &item {
            Some(item) => (
                one_line(&item.text, ITEM_TITLE_CHARS),
                snippet_at(&item.text, rel.at_word),
            ),
            None => (one_line(&text, 160), snippet_at(&text, rel.at_word)),
        };
        // An item in a list of the person's asks is an ask, also when a summary
        // or brief restates it ("Gary's asks, in this order: … 5. …").
        // The person's own words come before a summary's restatement of them.
        let restated = !ask && kind == "user" && item.as_ref().is_some_and(|i| i.asked);
        let ask = ask || restated;
        out.push(Finding {
            kind: if ask {
                FindingKind::Ask
            } else {
                FindingKind::Chat
            },
            id: session,
            title,
            snippet,
            at_ms: at * 1000,
            project: Some(project),
            path: None,
            score: if restated {
                rel.score - RESTATED_PENALTY
            } else {
                rel.score
            },
            complete: rel.complete,
            semantic: None,
            why: rel.found.join(" + "),
        });
    }
    out
}

/// An FTS5 query that needs two strong concepts together (one for a one-term
/// topic), each by any of its forms. Trigram search needs three letters.
fn fts_match(topic: &Topic) -> Option<String> {
    let groups: Vec<String> = topic
        .concepts
        .iter()
        .filter(|c| !c.weak)
        .filter_map(|c| {
            let forms: Vec<String> = c
                .forms
                .iter()
                .map(|f| f.trim_end_matches('$'))
                .filter(|f| f.chars().count() >= 3)
                .map(|f| format!("\"{}\"", f.replace('"', "\"\"")))
                .collect();
            (!forms.is_empty()).then(|| format!("({})", forms.join(" OR ")))
        })
        .collect();
    match groups.len() {
        0 => None,
        1 => Some(groups[0].clone()),
        _ if topic.relaxed => Some(groups.join(" OR ")),
        _ => {
            let mut pairs = Vec::new();
            for i in 0..groups.len() {
                for j in i + 1..groups.len() {
                    pairs.push(format!("({} AND {})", groups[i], groups[j]));
                }
            }
            Some(pairs.join(" OR "))
        }
    }
}

/// Agent turns (their request is an ask) and Vault memories.
/// The request of a turn memory: its title, or the first paragraph of its body
/// when the title is only the cut start of that paragraph (titles stop at 80
/// characters, so a longer request was never found word for word).
fn whole_request<'a>(title: &'a str, body: &'a str) -> &'a str {
    let lead = body.split("\n\n").next().unwrap_or("").trim();
    let start = title.trim().trim_end_matches(['…', '.']).trim_end();
    if !start.is_empty() && lead.len() > start.len() && lead.starts_with(start) {
        lead
    } else {
        title
    }
}

async fn memory_findings(pool: &SqlitePool, topic: &Topic) -> Vec<Finding> {
    // The kinds through their index: file changes and graph diffs are most of
    // the table and say nothing about a topic.
    let kinds: Vec<String> = sqlx::query_scalar("SELECT DISTINCT kind FROM memories")
        .fetch_all(pool)
        .await
        .unwrap_or_default()
        .into_iter()
        .filter(|k: &String| !matches!(k.as_str(), "file_change" | "graph_diff" | "git"))
        .collect();
    if kinds.is_empty() {
        return Vec::new();
    }
    let marks = vec!["?"; kinds.len()].join(", ");
    // A memory switched off (`ax memory disable`) is out of every answer, history too.
    let sql = format!(
        "SELECT id, kind, title, body, created_at FROM memories
         WHERE kind IN ({marks}) AND COALESCE(enabled, 1) = 1"
    );
    let mut query =
        sqlx::query_as::<_, (String, String, String, String, i64)>(sqlx::AssertSqlSafe(sql));
    for kind in &kinds {
        query = query.bind(kind);
    }
    let rows = query.fetch_all(pool).await.unwrap_or_default();
    let mut out = Vec::new();
    for (id, kind, title, body, at) in rows {
        if kind == "turn" {
            // A wrapped ask (relay, wake) is matched on its human text, read from the
            // whole body: the stored title may be only the envelope's first line.
            let opened = crate::envelope::unwrap(&body);
            let request = if opened.kind.is_some() && !opened.text.is_empty() {
                opened.text
            } else {
                crate::work_overview::request_text(whole_request(&title, &body))
            };
            if is_context_entry(&request) {
                continue;
            }
            if let Some(rel) = relevance(topic, &request) {
                out.push(Finding {
                    kind: FindingKind::Ask,
                    id,
                    title: one_line(&request, 160),
                    snippet: snippet_at(&request, rel.at_word),
                    at_ms: at,
                    project: None,
                    path: None,
                    score: rel.score,
                    complete: rel.complete,
                    semantic: None,
                    why: rel.found.join(" + "),
                });
            } else if let Some((rel, item)) = best_match(topic, &body) {
                out.push(Finding {
                    kind: FindingKind::Turn,
                    id,
                    title: one_line(&request, 160),
                    snippet: match &item {
                        Some(item) => snippet_at(&item.text, rel.at_word),
                        None => snippet_at(&body, rel.at_word),
                    },
                    at_ms: at,
                    project: None,
                    path: None,
                    score: rel.score,
                    complete: rel.complete,
                    semantic: None,
                    why: rel.found.join(" + "),
                });
            }
            continue;
        }
        let text = format!("{title}\n{body}");
        if let Some((rel, item)) = best_match(topic, &text) {
            out.push(Finding {
                kind: FindingKind::Memory,
                id,
                title: one_line(&title, 160),
                snippet: match &item {
                    Some(item) => snippet_at(&item.text, rel.at_word),
                    None => snippet_at(&text, rel.at_word),
                },
                at_ms: at,
                project: None,
                path: None,
                score: rel.score,
                complete: rel.complete,
                semantic: None,
                why: format!("{kind}: {}", rel.found.join(" + ")),
            });
        }
    }
    out
}

/// Rules and skills: their id or name counts as text, so `admin-focus-lap` is found by "focus lap".
async fn policy_findings(pool: &SqlitePool, topic: &Topic) -> Vec<Finding> {
    let rules: Vec<(String, String, i64)> =
        sqlx::query_as("SELECT id, body, updated_at FROM policy_rules")
            .fetch_all(pool)
            .await
            .unwrap_or_default();
    let skills: Vec<(String, String, String, i64)> =
        sqlx::query_as("SELECT name, description, body, updated_at FROM policy_skills")
            .fetch_all(pool)
            .await
            .unwrap_or_default();
    let mut out = Vec::new();
    let items = rules
        .into_iter()
        .map(|(id, body, at)| (FindingKind::Rule, id, String::new(), body, at))
        .chain(
            skills
                .into_iter()
                .map(|(name, desc, body, at)| (FindingKind::Skill, name, desc, body, at)),
        );
    for (kind, id, desc, body, at) in items {
        let head: String = body.chars().take(1_500).collect();
        let text = format!("{}\n{desc}\n{head}", id.replace(['-', '_'], " "));
        if let Some(rel) = relevance(topic, &text) {
            out.push(Finding {
                kind,
                id: id.clone(),
                title: id,
                snippet: snippet_at(&text, rel.at_word),
                at_ms: at,
                project: None,
                path: None,
                score: rel.score,
                complete: rel.complete,
                semantic: None,
                why: rel.found.join(" + "),
            });
        }
    }
    out
}

fn markdown_title(text: &str) -> Option<String> {
    for line in text.lines().take(40) {
        if let Some(rest) = line.strip_prefix("title:") {
            return Some(rest.trim().trim_matches(['"', '\'']).to_string());
        }
        if let Some(rest) = line.strip_prefix("# ") {
            return Some(rest.trim().to_string());
        }
    }
    None
}

/// The approval line of a spec ("Status: **approved** by … on 2026-11-27").
fn spec_status(text: &str) -> Option<String> {
    text.lines()
        .take(30)
        .find(|l| l.trim_start().to_lowercase().starts_with("status:"))
        .map(|l| l.replace("**", "").trim().to_string())
}

/// The date in a spec's status line, as local midnight.
fn status_date_ms(status: &str) -> i64 {
    status
        .split(|c: char| !(c.is_ascii_digit() || c == '-'))
        .find(|w| w.len() == 10 && w.as_bytes()[4] == b'-')
        .and_then(ax_memory::parse_since)
        .unwrap_or(0)
}

/// Specs under `docs/specs/<slug>/SPEC.md`: the slug, title and the head of the spec.
fn spec_findings(root: &Path, topic: &Topic) -> Vec<Finding> {
    let Ok(dirs) = std::fs::read_dir(root.join("docs/specs")) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for dir in dirs.flatten() {
        let path = dir.path().join("SPEC.md");
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let slug = dir.file_name().to_string_lossy().to_string();
        let title = markdown_title(&text).unwrap_or_else(|| slug.clone());
        let head: String = text.chars().take(2_500).collect();
        let doc = format!("{}\n{title}\n{head}", slug.replace('-', " "));
        let Some(rel) = relevance(topic, &doc) else {
            continue;
        };
        let status = spec_status(&text);
        out.push(Finding {
            kind: FindingKind::Spec,
            id: slug.clone(),
            title,
            snippet: status
                .clone()
                .unwrap_or_else(|| snippet_at(&doc, rel.at_word)),
            at_ms: status.as_deref().map_or(0, status_date_ms),
            project: None,
            path: Some(format!("docs/specs/{slug}/SPEC.md")),
            score: rel.score,
            complete: rel.complete,
            semantic: None,
            why: rel.found.join(" + "),
        });
    }
    out
}

/// Project memory notes in `.ax/memory/*.md`, read as they are (never moved).
fn note_findings(root: &Path, topic: &Topic) -> Vec<Finding> {
    let dir = root.join(ax_memory::project_notes::NOTES_DIR);
    markdown_findings(&dir, topic, FindingKind::Note, 1, root)
}

/// Guides and reference pages of the website docs: their title and opening.
fn doc_findings(root: &Path, topic: &Topic) -> Vec<Finding> {
    let dir = root.join("site/src/content/docs");
    markdown_findings(&dir, topic, FindingKind::Doc, 4, root)
}

fn markdown_findings(
    dir: &Path,
    topic: &Topic,
    kind: FindingKind,
    depth: usize,
    root: &Path,
) -> Vec<Finding> {
    let mut files: Vec<PathBuf> = Vec::new();
    collect_markdown(dir, depth, &mut files);
    let mut out = Vec::new();
    for path in files {
        if path.file_name().is_some_and(|n| n == "MEMORY.md") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let name = path
            .file_stem()
            .map(|s| s.to_string_lossy().replace(['-', '_'], " "))
            .unwrap_or_default();
        let title = markdown_title(&text).unwrap_or_else(|| name.clone());
        let head: String = text.chars().take(1_500).collect();
        let doc = format!("{name}\n{title}\n{head}");
        let Some(rel) = relevance(topic, &doc) else {
            continue;
        };
        let shown = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .to_string_lossy()
            .to_string();
        out.push(Finding {
            kind,
            id: shown.clone(),
            title,
            snippet: snippet_at(&doc, rel.at_word),
            at_ms: 0,
            project: None,
            path: Some(shown),
            score: rel.score,
            complete: rel.complete,
            semantic: None,
            why: rel.found.join(" + "),
        });
    }
    out
}

fn collect_markdown(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if depth > 0 {
                collect_markdown(&path, depth - 1, out);
            }
        } else if path.extension().is_some_and(|e| e == "md" || e == "mdx") {
            out.push(path);
        }
    }
}

/// Commits on every branch whose message holds the topic, and the commits that
/// name or touch a spec or rule the search found (they implemented it).
async fn commit_findings(
    root: &Path,
    topic: &Topic,
    named: &[(String, f64)],
    since_ms: Option<i64>,
    until_ms: Option<i64>,
) -> Vec<Finding> {
    let mut out = Vec::new();
    let forms: Vec<String> = topic
        .concepts
        .iter()
        .filter(|c| !c.weak)
        .flat_map(|c| c.forms.iter().map(|f| f.trim_end_matches('$').to_string()))
        .filter(|f| f.chars().all(|c| c.is_alphanumeric()))
        .collect();
    if !forms.is_empty() {
        let pattern = format!("(^|[^[:alnum:]])({})", forms.join("|"));
        let args = vec![
            "-i".to_string(),
            "-E".to_string(),
            format!("--grep={pattern}"),
        ];
        for (hash, at, subject, body) in git_log(root, &args, since_ms, until_ms).await {
            let text = format!("{subject}\n{body}");
            if let Some(rel) = relevance(topic, &text) {
                out.push(Finding {
                    kind: FindingKind::Commit,
                    id: hash,
                    title: subject,
                    snippet: snippet_at(&text, rel.at_word),
                    at_ms: at,
                    project: None,
                    path: None,
                    score: rel.score,
                    complete: rel.complete,
                    semantic: None,
                    why: rel.found.join(" + "),
                });
            }
        }
    }
    for (slug, spec_score) in named.iter().take(3) {
        let mut seen: BTreeSet<String> = BTreeSet::new();
        let by_name = vec!["-i".to_string(), "-F".to_string(), format!("--grep={slug}")];
        let by_path = vec![
            "--".to_string(),
            format!("docs/specs/{slug}"),
            format!(".agents/rules/{slug}.md"),
        ];
        for args in [by_name, by_path] {
            for (hash, at, subject, body) in git_log(root, &args, since_ms, until_ms).await {
                if !seen.insert(hash.clone()) {
                    continue;
                }
                out.push(Finding {
                    kind: FindingKind::Commit,
                    id: hash,
                    title: subject,
                    snippet: one_line(&body, 200),
                    at_ms: at,
                    project: None,
                    path: None,
                    // Just below the spec that leads to it.
                    score: spec_score * 0.9,
                    complete: true,
                    semantic: None,
                    why: format!("implements {slug}"),
                });
            }
        }
    }
    out
}

/// Commits as (short hash, epoch ms, subject, body), on every branch.
async fn git_log(
    root: &Path,
    args: &[String],
    since_ms: Option<i64>,
    until_ms: Option<i64>,
) -> Vec<(String, i64, String, String)> {
    let mut cmd = tokio::process::Command::new("git");
    cmd.current_dir(root).args([
        "log",
        "--all",
        "-n",
        "400",
        "--format=%x00%h%x1f%ct%x1f%s%x1f%b",
    ]);
    if let Some(since) = since_ms {
        cmd.arg(format!("--since=@{}", since.div_euclid(1000)));
    }
    if let Some(until) = until_ms {
        cmd.arg(format!("--until=@{}", until.div_euclid(1000)));
    }
    // Options before the pathspec separator.
    let split = args.iter().position(|a| a == "--").unwrap_or(args.len());
    cmd.args(&args[..split]);
    cmd.args(&args[split..]);
    let Ok(output) = cmd.output().await else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    String::from_utf8_lossy(&output.stdout)
        .split('\0')
        .filter_map(|chunk| {
            let mut parts = chunk.splitn(4, '\x1f');
            let hash = parts.next()?.trim().to_string();
            let at = parts.next()?.trim().parse::<i64>().ok()? * 1000;
            let subject = parts.next()?.trim().to_string();
            let body = parts
                .next()
                .unwrap_or("")
                .lines()
                .filter(|l| !l.starts_with("Co-Authored-By:"))
                .collect::<Vec<_>>()
                .join("\n");
            (!hash.is_empty()).then_some((hash, at, subject, body.trim().to_string()))
        })
        .collect()
}

/// A topic answer as text: what was found, best first, or plainly that nothing
/// relevant was found and where ax looked.
pub fn format_findings(topic: &Topic, found: &TopicFindings, period: Option<&str>) -> String {
    let scope = match (found.widened, period) {
        (true, Some(p)) => format!("nothing in {p}, so all time"),
        (_, Some(p)) => p.to_string(),
        _ => "all time".to_string(),
    };
    if found.findings.is_empty() {
        return format!(
            "Nothing relevant found about \"{}\". Searched {} over {scope}.",
            topic.label(),
            found.searched.join(", ")
        );
    }
    let mut out = format!(
        "About \"{}\" ({scope}; searched {}):\n",
        topic.label(),
        found.searched.join(", ")
    );
    let mut current: Option<(bool, FindingKind)> = None;
    let any_complete = found.findings.iter().any(|f| f.complete);
    for f in &found.findings {
        if any_complete && !f.complete && current.is_some_and(|(c, _)| c) {
            out.push_str("\nPartly related (holds only some of the topic):\n");
        }
        if current != Some((f.complete, f.kind)) {
            current = Some((f.complete, f.kind));
            out.push_str(&format!("\n{}:\n", section_title(f.kind)));
        }
        let when = if f.at_ms > 0 {
            format!("{} ", crate::work_overview::local_time(f.at_ms, "%Y-%m-%d"))
        } else {
            String::new()
        };
        let line = match f.kind {
            FindingKind::Commit => format!("{when}{} {} [{}]", f.id, f.title, f.why),
            FindingKind::Spec | FindingKind::Rule | FindingKind::Skill => format!(
                "{} {} — {}{}",
                f.kind.label(),
                f.id,
                f.title,
                if f.snippet.is_empty() {
                    String::new()
                } else {
                    format!(" — {}", f.snippet)
                }
            ),
            FindingKind::Note | FindingKind::Doc => {
                format!("{} — {}", f.path.as_deref().unwrap_or(&f.id), f.title)
            }
            FindingKind::Ask => format!("{when}asked in {}: {}", f.id, f.title),
            _ => format!("{when}{} {}: {}", f.kind.label(), f.id, f.snippet),
        };
        out.push_str(&format!("- {line}\n"));
    }
    out
}

fn section_title(kind: FindingKind) -> &'static str {
    match kind {
        FindingKind::Ask => "Asked",
        FindingKind::Spec => "Specs",
        FindingKind::Rule => "Rules",
        FindingKind::Skill => "Skills",
        FindingKind::Commit => "Commits",
        FindingKind::Turn => "Agent turns",
        FindingKind::Chat => "In chats",
        FindingKind::Memory => "Vault",
        FindingKind::Note => "Project memory",
        FindingKind::Doc => "Docs",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn terms(q: &str) -> Vec<String> {
        clean_topic(q)
            .concepts
            .into_iter()
            .map(|c| c.term)
            .collect()
    }

    #[test]
    fn dutch_question_words_and_filler_go() {
        assert_eq!(
            terms("kan je mij informatie geven over de animatie van de border met betrekking tot de styling van de hele ax admin applicatie?"),
            vec!["anim", "border", "styl", "admin"]
        );
        assert_eq!(
            terms("geef mij informatie over het animeren van de icons in de sidebar"),
            vec!["anim", "icon", "sidebar"]
        );
        assert_eq!(terms("wat weet je over de focus lap"), vec!["focus", "lap"]);
    }

    #[test]
    fn english_question_words_and_filler_go() {
        assert_eq!(
            terms("Tell me about the border animation in the admin"),
            vec!["border", "anim", "admin"]
        );
        assert_eq!(
            terms("What did we decide about pull requests?"),
            vec!["decid", "pull", "request"]
        );
        assert!(clean_topic("what is it about?").is_empty());
    }

    #[test]
    fn stems_join_dutch_and_english_forms() {
        assert_eq!(stem("animatie"), "anim");
        assert_eq!(stem("animeren"), "anim");
        assert_eq!(stem("animation"), "anim");
        assert_eq!(stem("borders"), "border");
        assert_eq!(stem("iconen"), "icon");
    }

    #[test]
    fn one_loose_word_is_below_the_threshold() {
        let topic = clean_topic("het animeren van de icons in de sidebar");
        assert!(relevance(&topic, "Install the website installers with SignPath").is_none());
        assert_eq!(
            relevance(&topic, "The settings route shows an icon"),
            None,
            "{topic:?}"
        );
        let hit = relevance(
            &topic,
            "The nav icon animates on click (respect reduced motion).",
        )
        .expect("all three together");
        assert!(hit.score > 1.0, "{hit:?}");
        assert!(relevance(&topic, "a clicked navigation item plays its icon once").is_some());
    }

    #[test]
    fn a_long_text_needs_its_concepts_close_together() {
        let topic = clean_topic("border animation");
        let filler = "word ".repeat(200);
        let far = format!("the border {filler} an animation");
        assert!(relevance(&topic, &far).is_none());
        let near = format!("{filler} the border animation runs once {filler}");
        assert!(relevance(&topic, &near).is_some());
    }

    #[test]
    fn a_weak_term_does_not_carry_a_hit() {
        let topic = clean_topic("animatie van de border in ax admin");
        assert!(relevance(&topic, "AX Admin border").is_none());
        assert!(relevance(&topic, "AX Admin: the border animation").is_some());
    }

    #[test]
    fn nothing_found_says_so_and_names_the_sources() {
        let topic = clean_topic("quantum teleport");
        let found = TopicFindings {
            findings: Vec::new(),
            searched: vec![
                "chats and requests".into(),
                "commits".into(),
                "specs".into(),
            ],
            widened: false,
            retrieval: Retrieval::default(),
        };
        let text = format_findings(&topic, &found, None);
        assert_eq!(
            text,
            "Nothing relevant found about \"quantum teleport\". Searched chats and requests, commits, specs over all time."
        );
    }

    #[test]
    fn an_ask_recorded_as_turn_and_as_chat_line_is_listed_as_the_turn() {
        let f = |id: &str, project: Option<&str>, at| Finding {
            kind: FindingKind::Ask,
            id: id.into(),
            title: "How many times should the ingest queue retry?".into(),
            snippet: String::new(),
            at_ms: at,
            project: project.map(str::to_string),
            path: None,
            score: 1.1,
            complete: false,
            semantic: None,
            why: String::new(),
        };
        // The chat line is the older of the two and came first before.
        let ranked = rank(vec![
            f("chat-04", Some("/work/project"), 1),
            f("turn-adf824078b8aa074", None, 2),
        ]);
        assert_eq!(ranked.len(), 1);
        assert_eq!(ranked[0].id, "turn-adf824078b8aa074");
    }

    #[test]
    fn a_finding_holding_the_question_word_for_word_comes_first() {
        let topic = clean_topic("VLONGab12 request 25 of 50");
        let f = |n: &str, at| Finding {
            kind: FindingKind::Ask,
            id: format!("turn-{n}"),
            title: format!("VLONGab12 request {n} of 50: please check the ledger"),
            snippet: String::new(),
            at_ms: at,
            project: None,
            path: None,
            score: 1.0,
            complete: true,
            semantic: None,
            why: String::new(),
        };
        let mut found = vec![f("01", 1), f("25", 25), f("50", 50)];
        prefer_verbatim(&topic, &mut found);
        assert_eq!(rank(found)[0].id, "turn-25");
    }

    #[test]
    fn a_turn_with_a_cut_title_is_matched_on_its_whole_request() {
        let body = "clamp(value) gives a wrong result at the boundary. Fix it and add a test that proves the fix.\n\nFiles: src/clamp.rs";
        let title = "clamp(value) gives a wrong result at the boundary. Fix it an";
        assert_eq!(
            whole_request(title, body),
            "clamp(value) gives a wrong result at the boundary. Fix it and add a test that proves the fix."
        );
        // A title that is not the start of the body stays.
        assert_eq!(whole_request("Another title", body), "Another title");
    }

    #[test]
    fn asks_specs_and_commits_rank_first() {
        let f = |kind, score: f64, at| Finding {
            kind,
            id: format!("{kind:?}{at}"),
            title: format!("t{at}"),
            snippet: String::new(),
            at_ms: at,
            project: None,
            path: None,
            score,
            complete: true,
            semantic: None,
            why: String::new(),
        };
        let ranked = rank(vec![
            f(FindingKind::Chat, 1.2, 1),
            f(FindingKind::Commit, 0.9, 5),
            f(FindingKind::Ask, 1.0, 9),
            f(FindingKind::Ask, 1.0, 3),
            f(FindingKind::Spec, 0.6, 0),
        ]);
        let order: Vec<_> = ranked.iter().map(|r| (r.kind, r.at_ms)).collect();
        assert_eq!(
            order,
            vec![
                (FindingKind::Ask, 3),
                (FindingKind::Ask, 9),
                (FindingKind::Spec, 0),
                (FindingKind::Commit, 5),
                (FindingKind::Chat, 1),
            ]
        );
    }

    // ---------- Gary's two prompts against seeded data ----------

    fn git(root: &Path, args: &[&str], date: &str) {
        let ok = std::process::Command::new("git")
            .current_dir(root)
            .args(args)
            .env("GIT_AUTHOR_DATE", date)
            .env("GIT_COMMITTER_DATE", date)
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
            .status()
            .unwrap()
            .success();
        assert!(ok, "git {args:?}");
    }

    fn commit(root: &Path, file: &str, subject: &str, date: &str) {
        let path = root.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, subject).unwrap();
        git(root, &["add", "-A"], date);
        git(root, &["commit", "-q", "-m", subject], date);
    }

    fn ms(rfc3339: &str) -> i64 {
        chrono::DateTime::parse_from_rfc3339(rfc3339)
            .unwrap()
            .timestamp_millis()
    }

    /// A project with the real shape of Gary's history: the asks, the approved
    /// focus-lap spec, the commits that implement both, and the noise that used
    /// to come back (website installers, SignPath, a Settings route).
    async fn seeded() -> (tempfile::TempDir, SqlitePool) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        std::fs::create_dir_all(&root).unwrap();
        git(&root, &["init", "-q"], "2026-11-20T10:00:00+01:00");
        commit(
            &root,
            "site/installers.md",
            "Website installers for macOS and Windows",
            "2026-11-20T10:00:00+01:00",
        );
        commit(
            &root,
            "ci/sign.yml",
            "SignPath signing for the Windows installer",
            "2026-11-21T10:00:00+01:00",
        );
        std::fs::create_dir_all(root.join("docs/specs/admin-focus-lap")).unwrap();
        commit(
            &root,
            "docs/specs/admin-focus-lap/SPEC.md",
            "# Admin focus lap\n\nStatus: **approved** by Gary Wenneker on 2026-11-27\n\nA focused text field shows a light that runs once around its border: the focus lap animation, in every AX Admin page.\n",
            "2026-11-27T11:00:00+01:00",
        );
        commit(&root, "web-ui/src/focus.css", "AX Admin: the focus lap animates the border of a focused field [implements admin-focus-lap]", "2026-11-27T15:00:00+01:00");
        commit(
            &root,
            "web-ui/src/settings.tsx",
            "Settings route keeps its tab in the address",
            "2026-12-09T10:00:00+01:00",
        );
        commit(
            &root,
            "web-ui/src/nav.tsx",
            "Sidebar: a clicked navigation item plays its icon animation once",
            "2026-12-10T16:00:00+01:00",
        );

        let pool = crate::store::open_pool_at(&dir.path().join("usage.db"))
            .await
            .unwrap();
        let entries = [
            ("c-border", "user", "Kun je de animatie rondom de borders van de tekstboxen in de hele admin maken, een lichtje dat over de rand loopt?", "2026-11-27T10:30:00+01:00"),
            ("c-nav", "user", MULTI_ASK, "2026-12-10T15:00:00+01:00"),
            ("c-noise", "user", "Zet de website installers klaar en regel SignPath voor de informatie op de downloadpagina", "2026-12-11T09:00:00+01:00"),
            ("c-noise", "user", "Geef de Settings route een eigen tab en geef mij informatie over de styling", "2026-12-11T10:00:00+01:00"),
        ];
        for (conversation, kind, body, at) in entries {
            crate::durable::append_entry_at(&pool, conversation, kind, body, ms(at))
                .await
                .unwrap();
            sqlx::query("INSERT OR IGNORE INTO ax_durable_scope (project, session, conversation) VALUES (?, ?, ?)")
                .bind(root.display().to_string())
                .bind(format!("s-{conversation}"))
                .bind(conversation)
                .execute(&pool)
                .await
                .unwrap();
        }
        (dir, pool)
    }

    /// Gary's 10 Dec message: many asks as numbered items, one of them the
    /// sidebar icons, longer than one ask is.
    const MULTI_ASK: &str = "Maak de AX Admin bewerkschermen professioneler. Dit wil ik allemaal in deze ronde:\n\
1. Every edit screen gets one form layout with labels above the fields, the same spacing and the same button row at the bottom, for rules, skills, agents, schedules and the server settings.\n\
2. The Files page must open fast on Windows, also with large folders, and every list grows while you scroll instead of paging.\n\
3. The footer shows the ax version and the AX Admin version next to each other, so I can see what runs.\n\
4. An extra multi color accent in Settings next to the existing accents, with a preview of the buttons and badges.\n\
5. Laat de icons in de sidebar animeren als je op een navigatie-item klikt, één keer, en respecteer reduced motion.\n\
6. The Global policy page and the memory view get the same professional forms, with a rich view of a memory and its links.\n\
7. Neural intelligence: make the features work end to end and show in the overview which model is active and how fresh the index is.";

    /// Gary, 2026-12-12: a line that matched "animations" and "edges" outranked
    /// his own ask "de animatie rondom de borders".
    #[test]
    fn the_core_pair_in_own_words_outranks_spread_out_synonyms() {
        let topic = clean_topic("kan je mij informatie geven over de animatie van de border met betrekking tot de styling van de hele ax admin applicatie?");
        let ask = relevance(
            &topic,
            "de animatie rondom de borders van de tekstboxen moeten veel subtieler.",
        )
        .unwrap();
        let noise = relevance(&topic, "Historical research. Git history, the original components, rendering, layout algorithm, nodes/edges/clusters, animations, interactions and styling.").unwrap();
        assert!(
            ask.score > noise.score + 0.3,
            "ask {} noise {}",
            ask.score,
            noise.score
        );
    }

    #[test]
    fn a_verb_of_asking_is_no_topic_word() {
        let topic = clean_topic("Wat heb ik je gevraagd over de embedding-modellen?");
        let terms: Vec<&str> = topic.concepts.iter().map(|c| c.term.as_str()).collect();
        assert!(!terms.iter().any(|t| t.starts_with("gevraag")), "{terms:?}");
        assert!(terms.iter().any(|t| t.starts_with("embedd")), "{terms:?}");
    }

    #[test]
    fn a_relaxed_topic_takes_a_text_that_holds_one_of_its_words() {
        let topic = clean_topic("embedding modellen");
        let text = "ja, de modellen mag je gewoon ergens neerzetten zodat ze te downloaden zijn";
        assert!(relevance(&topic, text).is_none());
        let relaxed = Topic {
            relaxed: true,
            ..topic.clone()
        };
        let rel = relevance(&relaxed, text).expect("one word is enough when relaxed");
        assert!(!rel.complete, "it holds only part of the topic");
        let strict = fts_match(&topic).unwrap();
        assert!(strict.contains(" AND "), "{strict}");
        let loose = fts_match(&relaxed).unwrap();
        assert!(!loose.contains(" AND "), "{loose}");
    }

    #[test]
    fn a_long_message_splits_into_its_items() {
        let items = segments(MULTI_ASK);
        assert_eq!(items.len(), 8, "{items:#?}");
        assert!(items[0].starts_with("Maak de AX Admin"));
        assert!(items[5].starts_with("5. Laat de icons in de sidebar"));
        // Without list items, paragraphs are the segments.
        assert_eq!(segments("first part\nstill first\n\nsecond part").len(), 2);
    }

    #[test]
    fn one_item_of_a_long_message_matches_and_is_quoted_alone() {
        let topic = clean_topic("geef mij informatie over het animeren van de icons in de sidebar");
        let (rel, item) = best_match(&topic, MULTI_ASK).expect("item 5 matches");
        assert!(rel.complete);
        let item = item.expect("a long message quotes its item");
        assert!(
            item.text
                .starts_with("5. Laat de icons in de sidebar animeren"),
            "{item:?}"
        );
        assert!(!item.text.contains("Files page"));
        assert!(
            item.asked,
            "an item under \"Dit wil ik allemaal:\" is an ask"
        );
    }

    #[test]
    fn items_under_an_ask_intro_are_asks_and_other_lists_are_not() {
        let summary = "**Package 1: Release**\n- Get CI green.\n- Verify the release.\n\n**Package 3: AX Admin.** Gary's asks, in this order:\n1. Token savings visible.\n5. Professional edit forms everywhere. The nav icon animates on click.\n9. Optional Next Step:\nTell the user the commit landed.\n10. Fix the build.\n\nNotes\n- a note";
        let segs = item_segments(summary);
        let asked: Vec<&str> = segs
            .iter()
            .filter(|s| s.asked)
            .map(|s| s.text.as_str())
            .collect();
        assert_eq!(
            asked,
            [
                "1. Token savings visible.",
                "5. Professional edit forms everywhere. The nav icon animates on click."
            ]
        );
    }

    fn top(found: &TopicFindings, n: usize) -> Vec<String> {
        found
            .findings
            .iter()
            .take(n)
            .map(|f| format!("{:?} {} {}", f.kind, f.id, f.title))
            .collect()
    }

    #[tokio::test]
    async fn a_switched_off_memory_is_not_a_finding() {
        let pool = sqlx::SqlitePool::connect("sqlite::memory:").await.unwrap();
        sqlx::query(
            "CREATE TABLE memories (id TEXT, kind TEXT, title TEXT, body TEXT,
             created_at INTEGER, enabled INTEGER)",
        )
        .execute(&pool)
        .await
        .unwrap();
        for (id, enabled) in [("on", 1), ("off", 0)] {
            sqlx::query("INSERT INTO memories VALUES (?, 'decision', ?, ?, 1, ?)")
                .bind(id)
                .bind(format!("embedding models download {id}"))
                .bind("embedding models come from the models-1 release")
                .bind(enabled)
                .execute(&pool)
                .await
                .unwrap();
        }
        let found = memory_findings(&pool, &clean_topic("embedding models download")).await;
        let ids: Vec<&str> = found.iter().map(|f| f.id.as_str()).collect();
        assert_eq!(ids, ["on"], "{ids:?}");
    }

    /// Gary, 2026-12-18: "Lekken moet je fixen". A chat of another project is
    /// not found from this one, unless every folder is asked for.
    #[tokio::test]
    async fn a_chat_of_another_project_is_found_only_when_every_folder_is_asked() {
        let (dir, pool) = seeded().await;
        let root = dir.path().join("project");
        crate::durable::append_entry_at(
            &pool,
            "c-elsewhere",
            "user",
            "The retry budget for the ingest queue is seven attempts with jittered backoff",
            ms("2026-12-12T09:00:00+01:00"),
        )
        .await
        .unwrap();
        sqlx::query("INSERT INTO ax_durable_scope (project, session, conversation) VALUES (?, 's-elsewhere', 'c-elsewhere')")
            .bind(dir.path().join("other-project").display().to_string())
            .execute(&pool)
            .await
            .unwrap();
        // Make this project's own chats findable under the scope ax derives for it.
        sqlx::query("UPDATE ax_durable_scope SET project = ? WHERE session != 's-elsewhere'")
            .bind(crate::context_cache::project_scope(&root))
            .execute(&pool)
            .await
            .unwrap();
        let topic = clean_topic("retry budget ingest queue seven attempts");
        let search = |every_folder| {
            let sources = Sources {
                memory: None,
                chats: Some(&pool),
                every_folder,
                root: &root,
            };
            let topic = topic.clone();
            async move { top_all(&search_topic(&sources, &topic, None, None).await) }
        };
        let own = search(false).await;
        assert!(!own.contains("seven attempts"), "leaked:\n{own}");
        let all = search(true).await;
        assert!(
            all.contains("seven attempts"),
            "not found with every folder:\n{all}"
        );
        // The project's own chats are still found without the wider search.
        let sources = Sources {
            memory: None,
            chats: Some(&pool),
            every_folder: false,
            root: &root,
        };
        let border = search_topic(
            &sources,
            &clean_topic("animatie borders tekstboxen"),
            None,
            None,
        )
        .await;
        assert!(top_all(&border).contains("animatie rondom de borders"));
    }

    #[tokio::test]
    async fn border_animation_finds_the_ask_the_spec_and_its_commit() {
        let (dir, pool) = seeded().await;
        let root = dir.path().join("project");
        let sources = Sources {
            memory: None,
            chats: Some(&pool),
            every_folder: true,
            root: &root,
        };
        let q = "kan je mij informatie geven over de animatie van de border met betrekking tot de styling van de hele ax admin applicatie?";
        let found = search_topic(&sources, &clean_topic(q), None, None).await;
        let top = top(&found, 4).join("\n");
        assert!(
            top.contains("animatie rondom de borders"),
            "the ask is missing:\n{top}"
        );
        assert!(
            top.contains("admin-focus-lap"),
            "the spec is missing:\n{top}"
        );
        assert!(
            top.contains("focus lap animates the border"),
            "the commit is missing:\n{top}"
        );
        let all = top_all(&found);
        assert!(
            !all.contains("SignPath") && !all.contains("installers"),
            "noise came back:\n{all}"
        );
    }

    #[tokio::test]
    async fn sidebar_icon_animation_finds_the_ask_and_the_commit_not_loose_words() {
        let (dir, pool) = seeded().await;
        let root = dir.path().join("project");
        let sources = Sources {
            memory: None,
            chats: Some(&pool),
            every_folder: true,
            root: &root,
        };
        let q = "geef mij informatie over het animeren van de icons in de sidebar";
        let found = search_topic(&sources, &clean_topic(q), None, None).await;
        let top = top(&found, 3).join("\n");
        // One item of the long 10 Dec message ranks and is quoted alone.
        assert!(
            top.contains("Ask s-c-nav 5. Laat de icons in de sidebar animeren"),
            "the ask's item is missing:\n{top}"
        );
        assert!(
            !top.contains("Files page"),
            "the whole message was quoted:\n{top}"
        );
        assert!(
            top.contains("plays its icon animation"),
            "the commit is missing:\n{top}"
        );
        let all = top_all(&found);
        for noise in ["SignPath", "installers", "Settings route"] {
            assert!(!all.contains(noise), "{noise} came back:\n{all}");
        }
    }

    #[tokio::test]
    async fn an_unknown_topic_says_nothing_relevant_was_found() {
        let (dir, pool) = seeded().await;
        let root = dir.path().join("project");
        let sources = Sources {
            memory: None,
            chats: Some(&pool),
            every_folder: true,
            root: &root,
        };
        let found = search_topic(
            &sources,
            &clean_topic("wat weet je over kubernetes autoscaling?"),
            None,
            None,
        )
        .await;
        assert!(found.findings.is_empty(), "{}", top_all(&found));
        assert!(
            format_findings(&clean_topic("kubernetes autoscaling"), &found, None)
                .starts_with("Nothing relevant found")
        );
    }

    fn top_all(found: &TopicFindings) -> String {
        top(found, usize::MAX).join("\n")
    }

    /// Every answer backend (Claude, Copilot, Codex, Cursor, the local model, ax
    /// alone) words what ax_history found, so they all get this ranking: with the
    /// search model on it is semantic and names the model, without it lexical.
    #[tokio::test]
    async fn retrieval_names_the_semantic_model_or_says_why_it_stayed_lexical() {
        let (dir, pool) = seeded().await;
        let root = dir.path().join("project");
        let sources = Sources {
            memory: None,
            chats: Some(&pool),
            every_folder: true,
            root: &root,
        };
        let topic = clean_topic("geef mij informatie over het animeren van de icons in de sidebar");
        let found = search_topic(&sources, &topic, None, None).await;
        assert!(!found.findings.is_empty());

        // A fake model: the nav commit means the most.
        let semantic: Embedder = std::sync::Arc::new(|_q: &str, texts: &[String]| {
            Ok(Embedded {
                model: "multilingual-e5-small".into(),
                query: vec![1.0, 0.0],
                passages: texts
                    .iter()
                    .map(|t| {
                        if t.contains("plays its icon") {
                            vec![1.0, 0.0]
                        } else {
                            vec![0.0, 1.0]
                        }
                    })
                    .collect(),
            })
        });
        let mut ranked = found.findings.clone();
        let how = rerank(&mut ranked, &topic.label(), &semantic);
        assert_eq!(how.mode, "semantic");
        assert_eq!(how.model, "multilingual-e5-small");
        assert!(how.reranked > 0);
        assert!(ranked.iter().any(|f| f.semantic.is_some()));
        let json = serde_json::to_value(&how).unwrap();
        assert_eq!(json["mode"], "semantic");

        let off: Embedder =
            std::sync::Arc::new(|_q: &str, _t: &[String]| Err("no semantic model is on".into()));
        let mut kept = found.findings.clone();
        let how = rerank(&mut kept, &topic.label(), &off);
        assert_eq!(how.mode, "lexical");
        assert_eq!(how.model, ax_memory::embed::ACTIVE_MODEL);
        assert_eq!(how.note.as_deref(), Some("no semantic model is on"));
        assert_eq!(
            kept, found.findings,
            "a lexical fallback keeps the word ranking"
        );
    }

    /// More exact matches than the model ranks, or a question of one word: no
    /// finding gets a similarity, the model is not loaded, and the partial
    /// matches below the exact ones go.
    #[tokio::test]
    async fn exact_matches_keep_their_word_order() {
        let (dir, pool) = seeded().await;
        let root = dir.path().join("project");
        let sources = Sources {
            memory: None,
            chats: Some(&pool),
            every_folder: true,
            root: &root,
        };
        let topic = clean_topic("geef mij informatie over het animeren van de icons in de sidebar");
        let one = search_topic(&sources, &topic, None, None).await.findings[0].clone();
        let mut found: Vec<Finding> = (0..RERANK_CANDIDATES + 2)
            .map(|n| Finding {
                id: format!("exact-{n}"),
                complete: true,
                score: 1.0,
                semantic: None,
                ..one.clone()
            })
            .collect();
        found.push(Finding {
            id: "partial".into(),
            complete: false,
            score: 0.4,
            semantic: None,
            ..one.clone()
        });
        let before: Vec<String> = found
            .iter()
            .filter(|f| f.complete)
            .map(|f| f.id.clone())
            .collect();
        let model_only: Embedder = std::sync::Arc::new(|q: &str, texts: &[String]| {
            assert!(q.is_empty() && texts.is_empty(), "the model is not loaded");
            Ok(Embedded {
                model: "multilingual-e5-small".into(),
                query: Vec::new(),
                passages: Vec::new(),
            })
        });
        let how = rerank(&mut found, &topic.label(), &model_only);
        assert_eq!(how.mode, "semantic");
        assert_eq!(how.model, "multilingual-e5-small");
        assert_eq!(how.reranked, 0);
        assert!(how.note.is_some());
        let after: Vec<String> = found.iter().map(|f| f.id.clone()).collect();
        assert_eq!(after, before, "exact matches in their order, no partial");
        assert!(found.iter().all(|f| f.semantic.is_none() && f.score == 1.0));

        // A question of one word whose findings all hold it: the same.
        let mut few: Vec<Finding> = before
            .iter()
            .take(3)
            .map(|id| Finding {
                id: id.clone(),
                complete: true,
                score: 1.0,
                semantic: None,
                ..one.clone()
            })
            .collect();
        let how = rerank(&mut few, "sidebar", &model_only);
        assert_eq!((how.mode.as_str(), how.reranked), ("semantic", 0));
        assert_eq!(few.len(), 3);
    }
}
