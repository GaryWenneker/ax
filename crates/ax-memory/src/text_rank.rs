//! The text ranking of `recall`: a stemmed and a raw BM25 leg, mixed, and a
//! boost for documents that share rare words with the best one.
//!
//! `recall` asks FTS5 for candidates and orders them here ([`rerank`]); how
//! common a word is, is counted among those candidates. The benchmark ranks a
//! whole public set with the same code ([`CorpusIndex`], [`PreparedCase`]):
//! the documents are tokenized once and a question is then reduced to what its
//! ranking needs, so one question can be ranked under many constants. That is
//! what lets the constants be chosen on one half of a set and reported on the
//! other.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

/// The constants of the plain BM25 the benchmark compares with.
const K1: f64 = 1.2;
const B: f64 = 0.75;

/// The constants of the text stack.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextRankParams {
    /// BM25 term-frequency saturation.
    pub k1: f64,
    /// BM25 length normalization.
    pub b: f64,
    /// How much the share of query terms a document holds raises its score.
    pub coverage: f64,
    /// Weight of the stemmed leg; the raw leg gets the rest.
    pub mix_stem: f64,
    /// Weight of the rare-token overlap with the top documents.
    pub sibling_weight: f64,
    /// The most that overlap can add.
    pub sibling_cap: f64,
    /// A token is rare when at most this share of the documents holds it.
    pub sibling_df_share: f64,
    /// How many top documents the overlap is measured against.
    pub sibling_seeds: usize,
}

/// The constants `recall` ranks with and the benchmark reports with. They are what
/// [`crate::bench::tune_text_stack`] gives on the tune half of LongMemEval-S and
/// LoCoMo ([`crate::bench::tune_half`]); the held-out half took no part in the choice.
/// The ignored test `sweep_text_stack_constants` repeats the search and fails
/// when its outcome is not this.
///
/// The shape of the stack (two BM25 legs, a coverage bonus, a sibling boost)
/// was designed earlier with both whole sets in view, so the held-out half is
/// held out from these numbers, not from that design.
pub const TEXT_RANK: TextRankParams = TextRankParams {
    k1: 0.9,
    b: 0.1,
    coverage: 0.0,
    mix_stem: 0.6,
    sibling_weight: 0.02,
    sibling_cap: 0.5,
    sibling_df_share: 0.2,
    sibling_seeds: 1,
};

/// Term counts and lengths of the documents under one tokenization.
struct Leg {
    counts: Vec<HashMap<String, usize>>,
    lengths: Vec<f64>,
    avgdl: f64,
    df: HashMap<String, usize>,
}

impl Leg {
    fn new() -> Self {
        Self {
            counts: Vec::new(),
            lengths: Vec::new(),
            avgdl: 0.0,
            df: HashMap::new(),
        }
    }

    /// Add one document. A word is copied the first time the document holds
    /// it, so a long document costs its distinct words, not its length.
    fn push(&mut self, text: &str) {
        let mut tf = HashMap::<String, usize>::new();
        let mut length = 0usize;
        for token in lowercase_tokens(text) {
            length += 1;
            match tf.get_mut(token.as_ref()) {
                Some(count) => *count += 1,
                None => {
                    tf.insert(token.into_owned(), 1);
                }
            }
        }
        for term in tf.keys() {
            match self.df.get_mut(term) {
                Some(count) => *count += 1,
                None => {
                    self.df.insert(term.clone(), 1);
                }
            }
        }
        self.counts.push(tf);
        self.lengths.push(length as f64);
        self.avgdl = self.lengths.iter().sum::<f64>() / self.lengths.len() as f64;
    }

    /// What ranking `terms` needs from this leg: per document the frequency of
    /// each query term it holds, in query order.
    fn query(&self, terms: &[String]) -> QueryLeg {
        let n = self.counts.len() as f64;
        let idf: Vec<f64> = terms
            .iter()
            .map(|term| {
                let docs_with_term = self.df.get(term).copied().unwrap_or(0) as f64;
                ((n - docs_with_term + 0.5) / (docs_with_term + 0.5))
                    .ln()
                    .max(0.0)
            })
            .collect();
        let tf = self
            .counts
            .iter()
            .map(|counts| {
                terms
                    .iter()
                    .enumerate()
                    .filter_map(|(index, term)| counts.get(term).map(|freq| (index, *freq as f64)))
                    .collect()
            })
            .collect();
        QueryLeg {
            terms: terms.len(),
            idf,
            tf,
            lengths: self.lengths.clone(),
            avgdl: self.avgdl,
        }
    }
}

/// One leg of one question: enough to score every document under any constants.
struct QueryLeg {
    terms: usize,
    idf: Vec<f64>,
    tf: Vec<Vec<(usize, f64)>>,
    lengths: Vec<f64>,
    avgdl: f64,
}

impl QueryLeg {
    /// The score per id slot. A document that scores above 0 sets its slot; of
    /// two documents with one id the later one wins.
    fn scores(&self, params: &TextRankParams, slot_of_doc: &[usize], slots: usize) -> Vec<f64> {
        let mut out = vec![0.0; slots];
        if self.avgdl == 0.0 {
            return out;
        }
        for (doc, tf) in self.tf.iter().enumerate() {
            let dl = self.lengths[doc];
            let mut score = 0.0;
            let mut hits = 0usize;
            for (term, freq) in tf {
                hits += 1;
                let denom = freq + params.k1 * (1.0 - params.b + params.b * dl / self.avgdl);
                score += self.idf[*term] * (freq * (params.k1 + 1.0)) / denom;
            }
            if score > 0.0 {
                let coverage = hits as f64 / self.terms.max(1) as f64;
                score *= 1.0 + params.coverage * coverage;
                out[slot_of_doc[doc]] = score;
            }
        }
        out
    }
}

/// The rare-token sets the sibling boost compares, one per id slot.
struct SiblingIndex {
    /// Token numbers in ascending order; a token's number is its place in the
    /// sorted vocabulary, so ascending numbers are ascending tokens.
    sets: Vec<Vec<u32>>,
    /// In how many slots each token occurs.
    df: Vec<usize>,
    /// Number of documents, at least 1.
    documents: f64,
}

/// The documents of one corpus, tokenized once.
pub struct CorpusIndex {
    /// The distinct document ids in ascending order; a slot is an index into it.
    ids: Arc<Vec<String>>,
    slot_of_doc: Arc<Vec<usize>>,
    stem: Leg,
    raw: Leg,
    sibling: Arc<SiblingIndex>,
}

impl CorpusIndex {
    /// An index over documents given as `(id, text)`.
    pub fn new<'a>(docs: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        Self::with_stems(docs.into_iter().map(|(id, text)| Candidate {
            id,
            text,
            stems: None,
        }))
    }

    /// An index over documents whose stemmed text may be stored already.
    pub fn with_stems<'a>(docs: impl IntoIterator<Item = Candidate<'a>>) -> Self {
        let docs: Vec<Candidate<'a>> = docs.into_iter().collect();
        let ids: Vec<String> = docs
            .iter()
            .map(|doc| doc.id.to_string())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let slot_of_doc: Vec<usize> = docs
            .iter()
            .map(|doc| {
                ids.binary_search_by(|known| known.as_str().cmp(doc.id))
                    .unwrap_or(0)
            })
            .collect();
        let mut raw = Leg::new();
        let mut stem = Leg::new();
        for doc in &docs {
            raw.push(doc.text);
            match doc.stems {
                Some(stems) => stem.push(stems),
                None => stem.push(&crate::search_text::normalize_search_text(doc.text)),
            }
        }

        // Of two documents with one id the later one gives the slot its set.
        let mut slot_sets: Vec<BTreeSet<&str>> = vec![BTreeSet::new(); ids.len()];
        for (doc, counts) in stem.counts.iter().enumerate() {
            slot_sets[slot_of_doc[doc]] = counts
                .keys()
                .map(String::as_str)
                .filter(|token| !is_stop(token) && token.len() >= 4)
                .collect();
        }
        let vocabulary: Vec<&str> = slot_sets
            .iter()
            .flatten()
            .copied()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let number: HashMap<&str, u32> = vocabulary
            .iter()
            .enumerate()
            .map(|(index, token)| (*token, index as u32))
            .collect();
        let mut df = vec![0usize; vocabulary.len()];
        let sets: Vec<Vec<u32>> = slot_sets
            .iter()
            .map(|set| {
                set.iter()
                    .map(|token| {
                        let token_number = number[token];
                        df[token_number as usize] += 1;
                        token_number
                    })
                    .collect()
            })
            .collect();
        let sibling = SiblingIndex {
            sets,
            df,
            documents: docs.len().max(1) as f64,
        };

        let sibling = Arc::new(sibling);
        Self {
            stem,
            raw,
            ids: Arc::new(ids),
            slot_of_doc: Arc::new(slot_of_doc),
            sibling,
        }
    }

    /// Plain BM25 over the raw tokens: the same ranking as [`crate::bench::bm25_rank`]
    /// on the documents this index was built from.
    pub fn bm25_rank(&self, query: &str, k: usize) -> Vec<String> {
        let docs = self.raw.counts.len();
        if k == 0 || docs == 0 {
            return Vec::new();
        }
        let query_terms = unique(&tokens(query));
        if query_terms.is_empty() || self.raw.avgdl == 0.0 {
            return Vec::new();
        }
        let n = docs as f64;
        let mut scored = Vec::new();
        for (doc, counts) in self.raw.counts.iter().enumerate() {
            let dl = self.raw.lengths[doc];
            let mut score = 0.0;
            for term in &query_terms {
                let Some(freq) = counts.get(term) else {
                    continue;
                };
                let docs_with_term = self.raw.df.get(term).copied().unwrap_or(0) as f64;
                let idf = ((n - docs_with_term + 0.5) / (docs_with_term + 0.5) + 1.0).ln();
                let freq = *freq as f64;
                let denom = freq + K1 * (1.0 - B + B * dl / self.raw.avgdl);
                score += idf * (freq * (K1 + 1.0)) / denom;
            }
            if score > 0.0 {
                scored.push((score, self.slot_of_doc[doc]));
            }
        }
        scored.sort_by(|left, right| {
            right
                .0
                .total_cmp(&left.0)
                .then_with(|| left.1.cmp(&right.1))
        });
        scored
            .into_iter()
            .take(k)
            .map(|(_, slot)| self.ids[slot].clone())
            .collect()
    }
}

/// How many of the best documents the sibling boost reorders.
const WINDOW: usize = 20;
/// How many documents the sibling boost places; the constants were chosen for
/// a top 10.
const HEAD: usize = 10;

/// A candidate for [`rerank`].
pub struct Candidate<'a> {
    pub id: &'a str,
    /// What the raw leg reads.
    pub text: &'a str,
    /// The same text as `normalize_search_text` gives it, when it is stored;
    /// `None` has it worked out here.
    pub stems: Option<&'a str>,
}

/// A document the ranking placed.
#[derive(Clone, Debug, PartialEq)]
pub struct Ranked {
    pub id: String,
    /// The mixed BM25 score. The sibling boost moves a document without
    /// changing this. 0 for a document that holds words of the query which
    /// tell the candidates apart no longer.
    pub score: f64,
    /// The words of the query it holds, in the form the stemmer gives them.
    pub held: Vec<String>,
}

/// Rank the candidates of one query: every candidate that scores above 0,
/// best first, then those that hold a word of the query without a score, in
/// the order they were given. How common a word is, is counted among the
/// candidates. A word that more than half of them hold tells them apart no
/// longer and counts for nothing; when that goes for every word of the query,
/// no candidate has a score and the caller keeps the order it had.
pub fn rerank<'a>(candidates: impl IntoIterator<Item = Candidate<'a>>, query: &str) -> Vec<Ranked> {
    let index = CorpusIndex::with_stems(candidates);
    PreparedCase::new(&index, query).rank_all(&TEXT_RANK)
}

/// One question over one corpus, ready to rank under any constants.
pub struct PreparedCase {
    ids: Arc<Vec<String>>,
    slot_of_doc: Arc<Vec<usize>>,
    stem: QueryLeg,
    raw: QueryLeg,
    sibling: Arc<SiblingIndex>,
    /// The terms of the stemmed leg, as `stem.tf` numbers them.
    stem_terms: Vec<String>,
}

impl PreparedCase {
    pub fn new(index: &CorpusIndex, query: &str) -> Self {
        let stem_terms = stem_terms(query);
        Self {
            ids: Arc::clone(&index.ids),
            slot_of_doc: Arc::clone(&index.slot_of_doc),
            stem: index.stem.query(&stem_terms),
            raw: index.raw.query(&raw_terms(query)),
            sibling: Arc::clone(&index.sibling),
            stem_terms,
        }
    }

    /// Every document that scores above 0, best first: the first [`HEAD`] as
    /// [`Self::rank`] gives them, then the others by their score. After them
    /// the documents that hold a query word without a score, as they came.
    pub fn rank_all(&self, params: &TextRankParams) -> Vec<Ranked> {
        let scored = self.scored(params);
        let window: Vec<usize> = scored.iter().take(WINDOW).map(|(_, slot)| *slot).collect();
        let mut order = self.sibling_boost(&window, params, HEAD);
        let head: BTreeSet<usize> = order.iter().copied().collect();
        order.extend(
            scored
                .iter()
                .map(|(_, slot)| *slot)
                .filter(|slot| !head.contains(slot)),
        );
        let score_of: HashMap<usize, f64> =
            scored.iter().map(|(score, slot)| (*slot, *score)).collect();
        let mut held: Vec<Vec<String>> = vec![Vec::new(); self.ids.len()];
        for (doc, tf) in self.stem.tf.iter().enumerate() {
            held[self.slot_of_doc[doc]] = tf
                .iter()
                .map(|(term, _)| self.stem_terms[*term].clone())
                .collect();
        }
        let scored_slots: BTreeSet<usize> = order.iter().copied().collect();
        let mut listed = scored_slots.clone();
        for doc in 0..self.stem.tf.len() {
            let slot = self.slot_of_doc[doc];
            if !held[slot].is_empty() && listed.insert(slot) {
                order.push(slot);
            }
        }
        order
            .into_iter()
            .map(|slot| Ranked {
                id: self.ids[slot].clone(),
                score: score_of.get(&slot).copied().unwrap_or(0.0),
                held: std::mem::take(&mut held[slot]),
            })
            .collect()
    }

    /// The slots that score above 0 with their score, best first.
    fn scored(&self, params: &TextRankParams) -> Vec<(f64, usize)> {
        let slots = self.ids.len();
        let stem = self.stem.scores(params, &self.slot_of_doc, slots);
        let raw = self.raw.scores(params, &self.slot_of_doc, slots);
        let mut scored: Vec<(f64, usize)> = (0..slots)
            .filter_map(|slot| {
                let score = params.mix_stem * stem[slot] + (1.0 - params.mix_stem) * raw[slot];
                (score > 0.0).then_some((score, slot))
            })
            .collect();
        scored.sort_by(|left, right| {
            right
                .0
                .total_cmp(&left.0)
                .then_with(|| left.1.cmp(&right.1))
        });
        scored
    }

    /// The top `k` document ids: the stemmed and the raw BM25 leg mixed, then
    /// the sibling boost over the first 20.
    pub fn rank(&self, params: &TextRankParams, k: usize) -> Vec<String> {
        let ranked: Vec<usize> = self
            .scored(params)
            .into_iter()
            .take(k.max(WINDOW))
            .map(|(_, slot)| slot)
            .collect();
        self.sibling_boost(&ranked, params, k)
            .into_iter()
            .map(|slot| self.ids[slot].clone())
            .collect()
    }

    /// Raise a document that shares rare tokens with the top documents, so a
    /// question with evidence in several documents finds the second one.
    fn sibling_boost(&self, ranked: &[usize], params: &TextRankParams, k: usize) -> Vec<usize> {
        if ranked.len() <= k {
            return ranked.iter().take(k).copied().collect();
        }
        let sibling = &self.sibling;
        let seeds: Vec<&Vec<u32>> = ranked
            .iter()
            .take(params.sibling_seeds)
            .map(|slot| &sibling.sets[*slot])
            .collect();
        let rare_limit = sibling.documents * params.sibling_df_share;
        let mut scored: Vec<(f64, usize, usize)> = ranked
            .iter()
            .enumerate()
            .map(|(place, slot)| {
                let base = 1.0 / (place as f64 + 1.0);
                let boost = if place == 0 {
                    0.0
                } else {
                    let set = &sibling.sets[*slot];
                    let mut rare_overlap = 0.0;
                    for seed in &seeds {
                        for token in shared(set, seed) {
                            let holders = sibling.df[token as usize] as f64;
                            if holders > 0.0 && holders <= rare_limit {
                                rare_overlap += 1.0 / holders;
                            }
                        }
                    }
                    (rare_overlap * params.sibling_weight).min(params.sibling_cap)
                };
                (base + boost, place, *slot)
            })
            .collect();
        scored.sort_by(|left, right| {
            right
                .0
                .total_cmp(&left.0)
                .then_with(|| left.1.cmp(&right.1))
        });
        scored
            .into_iter()
            .take(k)
            .map(|(_, _, slot)| slot)
            .collect()
    }
}

/// The numbers two ascending lists share, ascending.
fn shared<'a>(left: &'a [u32], right: &'a [u32]) -> impl Iterator<Item = u32> + 'a {
    let mut at_left = 0;
    let mut at_right = 0;
    std::iter::from_fn(move || {
        while at_left < left.len() && at_right < right.len() {
            match left[at_left].cmp(&right[at_right]) {
                std::cmp::Ordering::Less => at_left += 1,
                std::cmp::Ordering::Greater => at_right += 1,
                std::cmp::Ordering::Equal => {
                    at_left += 1;
                    at_right += 1;
                    return Some(left[at_left - 1]);
                }
            }
        }
        None
    })
}

/// The query terms of the stemmed leg: normalized, without stop words, plus
/// the lexicon's expansions of each word.
fn stem_terms(query: &str) -> Vec<String> {
    let query_norm = crate::search_text::normalize_search_text(query);
    let mut terms: Vec<String> = unique(&tokens(&query_norm))
        .into_iter()
        .filter(|term| !is_stop(term))
        .collect();
    for term in tokens(query) {
        if is_stop(&term) {
            continue;
        }
        for extra in crate::lexicon::expand_token(&term) {
            let stemmed = crate::search_text::normalize_search_text(&extra);
            for piece in tokens(&stemmed) {
                if is_stop(&piece) {
                    continue;
                }
                if !terms.iter().any(|known| known == &piece) {
                    terms.push(piece);
                }
            }
        }
    }
    if terms.is_empty() {
        terms = unique(&tokens(&query_norm));
    }
    terms
}

/// The query terms of the raw leg: lowercased, without stop words.
fn raw_terms(query: &str) -> Vec<String> {
    let query_norm = query.to_lowercase();
    let terms: Vec<String> = unique(&tokens(&query_norm))
        .into_iter()
        .filter(|term| !is_stop(term))
        .collect();
    if terms.is_empty() {
        unique(&tokens(&query_norm))
    } else {
        terms
    }
}

/// The ids in the order given, each once.
pub(crate) fn unique(ids: &[String]) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for id in ids {
        if seen.insert(id.clone()) {
            out.push(id.clone());
        }
    }
    out
}

/// Lowercased runs of letters and digits.
/// The tokens of [`tokens`], borrowed where the text is lowercase already.
fn lowercase_tokens(text: &str) -> impl Iterator<Item = Cow<'_, str>> {
    text.split(|ch: char| !ch.is_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(|token| {
            if token.is_ascii() && !token.bytes().any(|byte| byte.is_ascii_uppercase()) {
                Cow::Borrowed(token)
            } else {
                Cow::Owned(token.to_lowercase())
            }
        })
}

pub(crate) fn tokens(text: &str) -> Vec<String> {
    text.split(|ch: char| !ch.is_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(|token| token.to_lowercase())
        .collect()
}

/// English and Dutch function words the ranking leaves out of a query.
pub(crate) fn is_stop(term: &str) -> bool {
    matches!(
        term,
        "a" | "an"
            | "the"
            | "and"
            | "or"
            | "but"
            | "if"
            | "then"
            | "else"
            | "when"
            | "at"
            | "by"
            | "for"
            | "with"
            | "about"
            | "against"
            | "between"
            | "into"
            | "through"
            | "during"
            | "before"
            | "after"
            | "above"
            | "below"
            | "to"
            | "from"
            | "up"
            | "down"
            | "in"
            | "out"
            | "on"
            | "off"
            | "over"
            | "under"
            | "again"
            | "further"
            | "once"
            | "here"
            | "there"
            | "all"
            | "any"
            | "both"
            | "each"
            | "few"
            | "more"
            | "most"
            | "other"
            | "some"
            | "such"
            | "no"
            | "nor"
            | "not"
            | "only"
            | "own"
            | "same"
            | "so"
            | "than"
            | "too"
            | "very"
            | "can"
            | "will"
            | "just"
            | "don"
            | "should"
            | "now"
            | "i"
            | "me"
            | "my"
            | "we"
            | "our"
            | "you"
            | "your"
            | "he"
            | "she"
            | "it"
            | "they"
            | "them"
            | "what"
            | "which"
            | "who"
            | "whom"
            | "this"
            | "that"
            | "these"
            | "those"
            | "am"
            | "is"
            | "are"
            | "was"
            | "were"
            | "be"
            | "been"
            | "being"
            | "have"
            | "has"
            | "had"
            | "having"
            | "do"
            | "does"
            | "did"
            | "doing"
            | "of"
            | "as"
            | "until"
            | "while"
            | "de"
            | "het"
            | "een"
            | "van"
            | "en"
            | "ik"
            | "je"
            | "dat"
            | "die"
            | "op"
            | "met"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidates<'a>(docs: &'a [(&'a str, &'a str)]) -> impl Iterator<Item = Candidate<'a>> {
        docs.iter().map(|(id, text)| Candidate {
            id,
            text,
            stems: None,
        })
    }

    fn ids(ranked: &[Ranked]) -> Vec<&str> {
        ranked.iter().map(|hit| hit.id.as_str()).collect()
    }

    const DEPLOYS: [(&str, &str); 9] = [
        ("queue", "deploy with the retry queue on"),
        ("notes", "deploy notes of last week"),
        ("list", "deploy checklist for the release"),
        ("logs", "where the deploy logs are kept"),
        ("lunch", "the retry of the lunch order"),
        ("parking", "parking rules of the office"),
        ("fonts", "which fonts the site uses"),
        ("holiday", "holiday planning for december"),
        ("coffee", "the coffee machine manual"),
    ];

    #[test]
    fn the_candidate_that_holds_the_rare_word_comes_first() {
        let ranked = rerank(candidates(&DEPLOYS), "deploy retry");
        assert_eq!(ranked[0].id, "queue", "it holds both words: {ranked:?}");
        assert_eq!(
            ranked[0].held,
            ["deploy", "retry", "retri"],
            "the word and the stem the stemmer adds"
        );
        assert!(ranked.windows(2).all(|pair| pair[0].score >= pair[1].score));
    }

    #[test]
    fn a_word_most_candidates_hold_ranks_nothing() {
        // All four hold "deploy": it tells them apart no longer.
        let ranked = rerank(candidates(&DEPLOYS[..4]), "deploy");
        assert_eq!(
            ids(&ranked),
            ["queue", "notes", "list", "logs"],
            "they come back as they were given"
        );
        assert!(ranked.iter().all(|hit| hit.score == 0.0), "{ranked:?}");
        assert!(ranked.iter().all(|hit| hit.held == ["deploy"]));
        assert!(rerank(candidates(&DEPLOYS), "kubernetes").is_empty());
        assert!(rerank(candidates(&[]), "deploy").is_empty());
    }

    #[test]
    fn stored_stems_rank_as_stemming_here_does() {
        let stems: Vec<String> = DEPLOYS
            .iter()
            .map(|(_, text)| crate::search_text::normalize_search_text(text))
            .collect();
        let stored = rerank(
            DEPLOYS
                .iter()
                .zip(&stems)
                .map(|((id, text), stems)| Candidate {
                    id,
                    text,
                    stems: Some(stems),
                }),
            "retries of the deploys",
        );
        let here = rerank(candidates(&DEPLOYS), "retries of the deploys");
        assert_eq!(stored, here);
        assert_eq!(stored[0].id, "queue", "the stem finds retry for retries");
    }

    #[test]
    fn a_word_the_lexicon_gives_counts_as_the_word() {
        let docs = [
            ("repair", "repair of the gateway"),
            ("a", "gateway notes"),
            ("b", "lunch order"),
            ("c", "release list"),
            ("d", "parking rules"),
        ];
        let ranked = rerank(candidates(&docs), "fix gateway");
        assert_eq!(
            ids(&ranked)[0],
            "repair",
            "fix is held by the memory that says repair"
        );
    }

    #[test]
    fn borrowed_tokens_are_the_tokens() {
        for text in [
            "loadTurn finalize_after_extract",
            "Één ÉÉN twee",
            "a-b  C3PO.x",
            "",
        ] {
            let borrowed: Vec<String> = lowercase_tokens(text).map(Cow::into_owned).collect();
            assert_eq!(borrowed, tokens(text), "{text:?}");
        }
    }
}
