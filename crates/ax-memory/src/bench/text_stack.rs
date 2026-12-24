//! The text stack of the public-set benchmark, over an index of the documents.
//!
//! A question's documents are tokenized once ([`CorpusIndex`]); a question is
//! then reduced to what its ranking needs ([`PreparedCase`]), so one question
//! can be ranked under many constants without reading the documents again.
//! That is what lets the constants be chosen on one half of a set and reported
//! on the other.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use super::{is_stop, tokens, unique, Bm25Doc, B, K1};

/// The constants of the text stack.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextStackParams {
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

/// The constants the benchmark reports with. They are what
/// [`super::tune_text_stack`] gives on the tune half of LongMemEval-S and
/// LoCoMo ([`super::tune_half`]); the held-out half took no part in the choice.
/// The ignored test `sweep_text_stack_constants` repeats the search and fails
/// when its outcome is not this.
///
/// The shape of the stack (two BM25 legs, a coverage bonus, a sibling boost)
/// was designed earlier with both whole sets in view, so the held-out half is
/// held out from these numbers, not from that design.
pub const TEXT_STACK_LOCKED: TextStackParams = TextStackParams {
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
    fn new(tokenized: &[Vec<String>]) -> Self {
        let mut counts = Vec::with_capacity(tokenized.len());
        let mut df = HashMap::<String, usize>::new();
        for doc in tokenized {
            let mut tf = HashMap::<String, usize>::new();
            for term in doc {
                *tf.entry(term.clone()).or_insert(0) += 1;
            }
            for term in tf.keys() {
                *df.entry(term.clone()).or_insert(0) += 1;
            }
            counts.push(tf);
        }
        let avgdl = if tokenized.is_empty() {
            0.0
        } else {
            tokenized.iter().map(Vec::len).sum::<usize>() as f64 / tokenized.len() as f64
        };
        Self {
            counts,
            lengths: tokenized.iter().map(|doc| doc.len() as f64).collect(),
            avgdl,
            df,
        }
    }

    /// What ranking `terms` needs from this leg: per document the frequency of
    /// each query term it holds, in query order.
    fn query(&self, terms: &[String]) -> QueryLeg {
        let n = self.counts.len() as f64;
        let idf = terms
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
    fn scores(&self, params: &TextStackParams, slot_of_doc: &[usize], slots: usize) -> Vec<f64> {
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
    pub fn new(docs: &[Bm25Doc]) -> Self {
        let ids: Vec<String> = docs
            .iter()
            .map(|doc| doc.id.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let slot_of_doc: Vec<usize> = docs
            .iter()
            .map(|doc| ids.binary_search(&doc.id).unwrap_or(0))
            .collect();
        let raw_tokens: Vec<Vec<String>> = docs.iter().map(|doc| tokens(&doc.text)).collect();
        let stem_tokens: Vec<Vec<String>> = docs
            .iter()
            .map(|doc| tokens(&crate::search_text::normalize_search_text(&doc.text)))
            .collect();

        // Of two documents with one id the later one gives the slot its set.
        let mut slot_sets: Vec<BTreeSet<&str>> = vec![BTreeSet::new(); ids.len()];
        for (doc, doc_tokens) in stem_tokens.iter().enumerate() {
            slot_sets[slot_of_doc[doc]] = doc_tokens
                .iter()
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

        Self {
            stem: Leg::new(&stem_tokens),
            raw: Leg::new(&raw_tokens),
            ids: Arc::new(ids),
            slot_of_doc: Arc::new(slot_of_doc),
            sibling: Arc::new(sibling),
        }
    }

    /// Plain BM25 over the raw tokens: the same ranking as [`super::bm25_rank`]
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

/// One question over one corpus, ready to rank under any constants.
pub struct PreparedCase {
    ids: Arc<Vec<String>>,
    slot_of_doc: Arc<Vec<usize>>,
    stem: QueryLeg,
    raw: QueryLeg,
    sibling: Arc<SiblingIndex>,
}

impl PreparedCase {
    pub fn new(index: &CorpusIndex, query: &str) -> Self {
        Self {
            ids: Arc::clone(&index.ids),
            slot_of_doc: Arc::clone(&index.slot_of_doc),
            stem: index.stem.query(&stem_terms(query)),
            raw: index.raw.query(&raw_terms(query)),
            sibling: Arc::clone(&index.sibling),
        }
    }

    /// The top `k` document ids: the stemmed and the raw BM25 leg mixed, then
    /// the sibling boost over the first 20.
    pub fn rank(&self, params: &TextStackParams, k: usize) -> Vec<String> {
        let slots = self.ids.len();
        if slots == 0 {
            return Vec::new();
        }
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
        let ranked: Vec<usize> = scored
            .into_iter()
            .take(k.max(20))
            .map(|(_, slot)| slot)
            .collect();
        self.sibling_boost(&ranked, params, k)
            .into_iter()
            .map(|slot| self.ids[slot].clone())
            .collect()
    }

    /// Raise a document that shares rare tokens with the top documents, so a
    /// question with evidence in several documents finds the second one.
    fn sibling_boost(&self, ranked: &[usize], params: &TextStackParams, k: usize) -> Vec<usize> {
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
