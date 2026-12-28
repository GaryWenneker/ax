//! Deterministic recall metrics for the memory benchmark.
//!
//! Scoring is pure. The temporary-database runner lives in
//! `tests/memory_bench.rs`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use ax_utils::errors::{AxError, DatabaseError};
use serde::Deserialize;
use serde_json::Value;
use sqlx::SqlitePool;

mod tune;

#[cfg(test)]
use crate::text_rank::is_stop;
use crate::text_rank::{tokens, unique};
pub use crate::text_rank::{
    CorpusIndex, PreparedCase, TextRankParams as TextStackParams, TEXT_RANK as TEXT_STACK_LOCKED,
};
pub use tune::{
    score_prepared, tune_objective, tune_text_stack, TuneOutcome, TuneStep, TUNE_START,
};

const K1: f64 = 1.2;
const B: f64 = 0.75;

pub const QUESTION_FAMILIES: [&str; 16] = [
    "named_trigger",
    "decision_why",
    "dutch_to_english",
    "paraphrase",
    "knowledge_update",
    "stale_after_code_change",
    "rename",
    "as_of",
    "abstention",
    "delivery_budget",
    "boilerplate_junk",
    "foreign_project",
    "multi_hop",
    "archived_400_days",
    "backup_only",
    "file_change",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bm25Doc {
    pub id: String,
    pub text: String,
    /// Turn-level passages when available; ranking may take max-over-passage.
    pub passages: Vec<String>,
}

impl Bm25Doc {
    /// The id and the text, as [`CorpusIndex::new`] takes a document.
    pub fn id_text(&self) -> (&str, &str) {
        (&self.id, &self.text)
    }
}

fn bm25_doc(id: impl Into<String>, text: impl Into<String>) -> Bm25Doc {
    let text = text.into();
    let passages = if text.is_empty() {
        Vec::new()
    } else {
        vec![text.clone()]
    };
    Bm25Doc {
        id: id.into(),
        text,
        passages,
    }
}

#[derive(Clone, Debug)]
pub struct EvidenceCase {
    pub id: String,
    pub prompt: String,
    pub relevant: Vec<String>,
    pub docs: Vec<Bm25Doc>,
    /// The question type (LongMemEval) or category (LoCoMo), when the set names one.
    pub group: Option<String>,
    /// The documents this case is ranked over: cases with the same corpus share
    /// their `docs`. A LoCoMo conversation, or the LongMemEval question itself.
    pub corpus: String,
}

/// The metrics of one ranking over a set of questions. `recall_at_k` is the
/// share of a question's evidence in the top k; `hit_at_k` counts a question as
/// soon as one piece of its evidence is there, which is what most memory tools
/// publish as "R@k". `mrr_at_10` is the reciprocal rank of the first piece of
/// evidence, 0 when none is in the top 10.
#[derive(Clone, Debug, PartialEq)]
pub struct PublicSummary {
    pub questions: usize,
    pub recall_at_5: f64,
    pub recall_at_10: f64,
    pub ndcg_at_10: f64,
    pub hit_at_1: f64,
    pub hit_at_5: f64,
    pub hit_at_10: f64,
    pub mrr_at_10: f64,
}

/// One question type or category: the scorer's summary beside plain BM25 on
/// the same questions.
#[derive(Clone, Debug, PartialEq)]
pub struct GroupScore {
    pub name: String,
    pub summary: PublicSummary,
    pub bm25_summary: PublicSummary,
}

/// The 1-based rank of the first relevant id in the top `k`.
pub fn first_hit(relevant: &[String], ranked: &[String], k: usize) -> Option<usize> {
    ranked
        .iter()
        .take(k)
        .position(|id| relevant.contains(id))
        .map(|index| index + 1)
}

/// Sums of the per-question metrics of one ranking.
#[derive(Clone, Debug, Default)]
struct Tally {
    questions: usize,
    recall5: f64,
    recall10: f64,
    ndcg: f64,
    hit1: f64,
    hit5: f64,
    hit10: f64,
    reciprocal: f64,
}

impl Tally {
    fn add(&mut self, relevant: &[String], ranked: &[String]) {
        self.questions += 1;
        self.recall5 += recall_at(relevant, ranked, 5).unwrap_or(0.0);
        self.recall10 += recall_at(relevant, ranked, 10).unwrap_or(0.0);
        self.ndcg += ndcg_at(relevant, ranked, 10);
        if let Some(rank) = first_hit(relevant, ranked, 10) {
            self.reciprocal += 1.0 / rank as f64;
            self.hit10 += 1.0;
            if rank <= 5 {
                self.hit5 += 1.0;
            }
            if rank == 1 {
                self.hit1 += 1.0;
            }
        }
    }

    fn summary(&self) -> PublicSummary {
        let n = self.questions.max(1) as f64;
        PublicSummary {
            questions: self.questions,
            recall_at_5: self.recall5 / n,
            recall_at_10: self.recall10 / n,
            ndcg_at_10: self.ndcg / n,
            hit_at_1: self.hit1 / n,
            hit_at_5: self.hit5 / n,
            hit_at_10: self.hit10 / n,
            mrr_at_10: self.reciprocal / n,
        }
    }
}

/// A scorer and plain BM25 over the same questions, in total and per group.
#[derive(Clone, Debug, Default)]
struct PairTally {
    scorer: Tally,
    bm25: Tally,
    groups: BTreeMap<String, (Tally, Tally)>,
    splits: BTreeMap<&'static str, (Tally, Tally)>,
}

impl PairTally {
    fn add(&mut self, case: &EvidenceCase, scorer: &[String], bm25: &[String]) {
        self.scorer.add(&case.relevant, scorer);
        self.bm25.add(&case.relevant, bm25);
        if let Some(group) = &case.group {
            let (group_scorer, group_bm25) = self.groups.entry(group.clone()).or_default();
            group_scorer.add(&case.relevant, scorer);
            group_bm25.add(&case.relevant, bm25);
        }
    }

    /// Count a case that [`Self::add`] already took under its half as well.
    fn add_split(
        &mut self,
        split: &'static str,
        case: &EvidenceCase,
        scorer: &[String],
        bm25: &[String],
    ) {
        let (split_scorer, split_bm25) = self.splits.entry(split).or_default();
        split_scorer.add(&case.relevant, scorer);
        split_bm25.add(&case.relevant, bm25);
    }

    fn groups(&self) -> Vec<GroupScore> {
        rows(self.groups.iter().map(|(name, pair)| (name.as_str(), pair)))
    }

    fn splits(&self) -> Vec<GroupScore> {
        rows(self.splits.iter().map(|(name, pair)| (*name, pair)))
    }
}

fn rows<'a>(pairs: impl Iterator<Item = (&'a str, &'a (Tally, Tally))>) -> Vec<GroupScore> {
    pairs
        .map(|(name, (scorer, bm25))| GroupScore {
            name: name.to_string(),
            summary: scorer.summary(),
            bm25_summary: bm25.summary(),
        })
        .collect()
}

/// The half of a set the constants of the text stack were chosen on.
pub const SPLIT_TUNE: &str = "tune";
/// The half that took no part in choosing them.
pub const SPLIT_HELD_OUT: &str = "held_out";

pub fn recall_at(relevant: &[String], ranked: &[String], k: usize) -> Option<f64> {
    let relevant = unique(relevant);
    if relevant.is_empty() {
        return None;
    }
    let top: BTreeSet<&str> = ranked.iter().take(k).map(String::as_str).collect();
    let hits = relevant
        .iter()
        .filter(|id| top.contains(id.as_str()))
        .count();
    Some(hits as f64 / relevant.len() as f64)
}

pub fn ndcg_at(relevant: &[String], ranked: &[String], k: usize) -> f64 {
    let relevant = unique(relevant);
    if relevant.is_empty() {
        return if ranked.iter().take(k).next().is_none() {
            1.0
        } else {
            0.0
        };
    }
    let ideal = dcg(&relevant, &relevant, k);
    if ideal == 0.0 {
        return 0.0;
    }
    let score = dcg(&relevant, ranked, k) / ideal;
    if score == 0.0 {
        0.0
    } else {
        score
    }
}

pub fn forbidden_absent(forbidden: &[String], ranked: &[String], k: usize) -> bool {
    let top: BTreeSet<&str> = ranked.iter().take(k).map(String::as_str).collect();
    forbidden.iter().all(|id| !top.contains(id.as_str()))
}

pub fn bm25_rank(docs: &[Bm25Doc], query: &str, k: usize) -> Vec<String> {
    if k == 0 || docs.is_empty() {
        return Vec::new();
    }
    let query_terms = unique(&tokens(query));
    if query_terms.is_empty() {
        return Vec::new();
    }
    let tokenized: Vec<Vec<String>> = docs.iter().map(|doc| tokens(&doc.text)).collect();
    let n = docs.len() as f64;
    let avgdl = tokenized.iter().map(Vec::len).sum::<usize>() as f64 / n;
    if avgdl == 0.0 {
        return Vec::new();
    }
    let mut df = BTreeMap::<String, usize>::new();
    for doc_tokens in &tokenized {
        for term in unique(doc_tokens) {
            *df.entry(term).or_insert(0) += 1;
        }
    }
    let mut scored = Vec::new();
    for (doc, doc_tokens) in docs.iter().zip(tokenized.iter()) {
        let mut tf = BTreeMap::<&str, usize>::new();
        for term in doc_tokens {
            *tf.entry(term.as_str()).or_insert(0) += 1;
        }
        let dl = doc_tokens.len() as f64;
        let mut score = 0.0;
        for term in &query_terms {
            let Some(freq) = tf.get(term.as_str()) else {
                continue;
            };
            let docs_with_term = df.get(term).copied().unwrap_or(0) as f64;
            let idf = ((n - docs_with_term + 0.5) / (docs_with_term + 0.5) + 1.0).ln();
            let freq = *freq as f64;
            let denom = freq + K1 * (1.0 - B + B * dl / avgdl);
            score += idf * (freq * (K1 + 1.0)) / denom;
        }
        if score > 0.0 {
            scored.push((score, doc.id.as_str()));
        }
    }
    scored.sort_by(|left, right| right.0.total_cmp(&left.0).then_with(|| left.1.cmp(right.1)));
    scored
        .into_iter()
        .take(k)
        .map(|(_, id)| id.to_string())
        .collect()
}

pub fn parse_longmemeval(value: &Value) -> Result<Vec<EvidenceCase>, String> {
    let items = array_items(value, "longmemeval")?;
    let mut cases = Vec::new();
    for item in items {
        let id = text_field(item, "question_id")?;
        let prompt = text_field(item, "question")?;
        let relevant = string_list(item, "answer_session_ids")?;
        let session_ids = string_list(item, "haystack_session_ids")?;
        let sessions = item
            .get("haystack_sessions")
            .and_then(Value::as_array)
            .ok_or_else(|| format!("longmemeval {id}: haystack_sessions must be an array"))?;
        if sessions.len() != session_ids.len() {
            return Err(format!(
                "longmemeval {id}: session ids and sessions differ in length"
            ));
        }
        let docs = session_ids
            .into_iter()
            .zip(sessions.iter())
            .map(|(id, session)| {
                let passages = turn_passages(session);
                let text = passages.join(" ");
                Bm25Doc { id, text, passages }
            })
            .collect();
        cases.push(EvidenceCase {
            corpus: id.clone(),
            id,
            prompt,
            relevant,
            docs,
            group: item
                .get("question_type")
                .and_then(Value::as_str)
                .map(str::to_string),
        });
    }
    Ok(cases)
}

pub fn parse_locomo(value: &Value) -> Result<Vec<EvidenceCase>, String> {
    let samples = array_items(value, "locomo")?;
    let mut cases = Vec::new();
    for sample in samples {
        let sample_id = sample
            .get("sample_id")
            .and_then(Value::as_str)
            .unwrap_or("sample");
        let docs = conversation_docs(sample)?;
        let questions = sample
            .get("qa")
            .and_then(Value::as_array)
            .ok_or_else(|| format!("locomo {sample_id}: qa must be an array"))?;
        for (index, question) in questions.iter().enumerate() {
            cases.push(EvidenceCase {
                id: format!("{sample_id}#{index}"),
                prompt: text_field(question, "question")?,
                relevant: string_list(question, "evidence")?,
                docs: docs.clone(),
                group: question
                    .get("category")
                    .and_then(Value::as_i64)
                    .map(|category| format!("category_{category}")),
                corpus: sample_id.to_string(),
            });
        }
    }
    Ok(cases)
}

pub fn score_evidence(cases: &[EvidenceCase]) -> PublicSummary {
    let mut tally = Tally::default();
    for case in cases {
        if case.relevant.is_empty() {
            continue;
        }
        tally.add(&case.relevant, &bm25_rank(&case.docs, &case.prompt, 10));
    }
    tally.summary()
}

fn dcg(relevant: &[String], ranked: &[String], k: usize) -> f64 {
    let rel: BTreeSet<&str> = relevant.iter().map(String::as_str).collect();
    ranked
        .iter()
        .take(k)
        .enumerate()
        .map(|(index, id)| {
            if rel.contains(id.as_str()) {
                1.0 / ((index + 2) as f64).log2()
            } else {
                0.0
            }
        })
        .sum()
}

fn array_items<'a>(value: &'a Value, name: &str) -> Result<Vec<&'a Value>, String> {
    if let Some(items) = value.as_array() {
        return Ok(items.iter().collect());
    }
    if let Some(items) = value.get("questions").and_then(Value::as_array) {
        return Ok(items.iter().collect());
    }
    Err(format!("{name}: expected a JSON array"))
}

fn text_field(value: &Value, field: &str) -> Result<String, String> {
    value
        .get(field)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_string)
        .ok_or_else(|| format!("missing {field}"))
}

fn string_list(value: &Value, field: &str) -> Result<Vec<String>, String> {
    value
        .get(field)
        .and_then(Value::as_array)
        .ok_or_else(|| format!("missing {field}"))?
        .iter()
        .map(|item| {
            item.as_str()
                .map(str::to_string)
                .ok_or_else(|| format!("{field} must be strings"))
        })
        .collect()
}

fn turn_passages(value: &Value) -> Vec<String> {
    let Some(turns) = value.as_array() else {
        let s = value.as_str().unwrap_or("").to_string();
        return if s.is_empty() { Vec::new() } else { vec![s] };
    };
    turns
        .iter()
        .filter_map(|turn| {
            turn.get("content")
                .and_then(Value::as_str)
                .or_else(|| turn.get("text").and_then(Value::as_str))
                .map(str::to_string)
        })
        .filter(|s| !s.is_empty())
        .collect()
}

fn conversation_docs(sample: &Value) -> Result<Vec<Bm25Doc>, String> {
    let conversation = sample
        .get("conversation")
        .and_then(Value::as_object)
        .ok_or_else(|| "locomo conversation must be an object".to_string())?;
    let mut docs = Vec::new();
    for turns in conversation.values() {
        let Some(turns) = turns.as_array() else {
            continue;
        };
        for turn in turns {
            let Some(id) = turn.get("dia_id").and_then(Value::as_str) else {
                continue;
            };
            let text = turn.get("text").and_then(Value::as_str).unwrap_or("");
            docs.push(bm25_doc(id, text));
        }
    }
    docs.sort_by(|left, right| left.id.cmp(&right.id));
    Ok(docs)
}

#[derive(Clone, Debug, Deserialize)]
pub struct CodingFixture {
    pub memories: Vec<CodingMemory>,
    pub questions: Vec<CodingQuestion>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct CodingMemory {
    pub key: String,
    pub title: String,
    pub body: String,
    pub kind: String,
    #[serde(default)]
    pub triggers: Vec<String>,
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub age_days: i64,
    #[serde(default)]
    pub tier: Option<String>,
    #[serde(default = "insert_by_default")]
    pub insert: bool,
}

fn insert_by_default() -> bool {
    true
}

#[derive(Clone, Debug, Deserialize)]
pub struct CodingQuestion {
    pub id: String,
    pub family: String,
    pub prompt: String,
    pub channel: String,
    #[serde(default)]
    pub relevant: Vec<String>,
    #[serde(default)]
    pub forbidden: Vec<String>,
    #[serde(default)]
    pub latest: Option<String>,
    #[serde(default)]
    pub files: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct QuestionScore {
    pub id: String,
    pub family: String,
    pub channel: String,
    pub recall_at_5: Option<f64>,
    pub recall_at_10: Option<f64>,
    pub ndcg_at_10: f64,
    pub forbidden_absent: bool,
    pub latest_first: Option<bool>,
    pub abstained: bool,
    pub ax: Vec<String>,
    pub bm25: Vec<String>,
    pub bm25_recall_at_5: Option<f64>,
    pub block_bytes: Option<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CodingReport {
    pub inserted: Vec<String>,
    pub questions: Vec<QuestionScore>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DatasetScore {
    pub status: String,
    pub source: Option<String>,
    /// What produced `summary`: [`SCORER_TEXT_STACK`] or [`SCORER_BM25`]; `None` when skipped.
    pub scorer: Option<String>,
    /// Primary summary from `scorer`. Neither scorer runs `store::recall`, so this
    /// number does not measure FTS5 weights, RRF fusion, the vector leg or abstention.
    pub summary: Option<PublicSummary>,
    /// Plain BM25 evidence baseline (same docs/prompts as `summary` when both set).
    pub bm25_summary: Option<PublicSummary>,
    /// `summary.recall_at_5 - bm25_summary.recall_at_5` when both are present.
    pub recall_at_5_delta: Option<f64>,
    /// `summary` and `bm25_summary` per question type or category; empty when
    /// the set names none.
    pub groups: Vec<GroupScore>,
    /// `summary` and `bm25_summary` on each half of the set, [`SPLIT_TUNE`]
    /// and [`SPLIT_HELD_OUT`], for the text stack; empty for another scorer.
    pub splits: Vec<GroupScore>,
    /// The same set ranked by `store::recall`, when the runner did that.
    pub recall: Option<RecallRun>,
}

/// A public set, or a fixed sample of it, ranked by `store::recall` over a
/// temporary vault: FTS5 with its weights, the vector leg, fusion and the
/// floor that drops weak matches. Each evidence document is one `note` memory.
#[derive(Clone, Debug, PartialEq)]
pub struct RecallRun {
    /// Which questions were ranked: `all`, or `1 in N by question id`.
    pub sample: String,
    /// Temporary vaults written, one per corpus.
    pub corpora: usize,
    /// Evidence documents written as memories, over every vault.
    pub documents: usize,
    /// Questions `recall` gave no result for.
    pub unanswered: usize,
    /// Results per question, of the 10 asked for.
    pub results_per_question: f64,
    /// The share of all returned results that are evidence. The sets mark few
    /// documents per question as evidence, so this is low for any ranking; it
    /// compares two runs, and says what a floor costs or saves.
    pub precision: f64,
    pub summary: PublicSummary,
    /// Plain BM25 on the same questions.
    pub bm25_summary: PublicSummary,
    pub groups: Vec<GroupScore>,
    /// The tune and the held-out half of the questions that were ranked, by
    /// the split the text stack uses ([`tune_half`] of the whole set). A
    /// change to `recall` is chosen on the tune half and judged on the other.
    pub splits: Vec<GroupScore>,
}

/// In-memory ax text stack (search-text normalization, stemming, dual BM25 mix,
/// sibling boost). Not `store::recall`; its constants were tuned on these public sets.
pub const SCORER_TEXT_STACK: &str = "text_stack";
/// Plain BM25 over the evidence docs.
pub const SCORER_BM25: &str = "bm25";
/// `store::recall` over a temporary vault; see [`RecallRun`].
pub const SCORER_RECALL: &str = "recall";

const BENCH_NOW_MS: i64 = 1_794_700_800_000;
const DAY_MS: i64 = 86_400_000;

pub fn load_coding_fixture(text: &str) -> Result<CodingFixture, String> {
    serde_json::from_str(text).map_err(|err| err.to_string())
}

pub fn missing_families<'a>(present: impl IntoIterator<Item = &'a str>) -> Vec<&'static str> {
    let present: BTreeSet<&str> = present.into_iter().collect();
    QUESTION_FAMILIES
        .into_iter()
        .filter(|family| !present.contains(family))
        .collect()
}

pub async fn score_coding(
    pool: &SqlitePool,
    fixture: &CodingFixture,
) -> Result<CodingReport, AxError> {
    let seeded = seed_coding(pool, fixture).await?;
    let corpus = bm25_corpus(fixture, &seeded.inserted);
    let mut questions = Vec::with_capacity(fixture.questions.len());
    for question in &fixture.questions {
        questions.push(score_question(pool, question, &seeded.key_by_id, &corpus).await?);
    }
    Ok(CodingReport {
        inserted: seeded.inserted,
        questions,
    })
}

pub fn score_dataset_path(kind: &str, path: Option<&Path>) -> Result<DatasetScore, String> {
    let Some(path) = path else {
        return Ok(skipped_dataset());
    };
    if !path.is_file() {
        return Ok(skipped_dataset());
    }
    let text = std::fs::read_to_string(path).map_err(|err| err.to_string())?;
    let mut score = score_shape_text(kind, &text)?;
    score.source = Some("dataset".into());
    Ok(score)
}

/// Score a public evidence set with the in-memory ax text stack against plain BM25.
///
/// Nothing is written to a vault and `store::recall` is not called: see
/// [`score_public_with_ax`]. The result's `scorer` is [`SCORER_TEXT_STACK`].
/// Optional `AX_PUBLIC_BENCH_LIMIT` caps the number of scored questions (after
/// skipping empty-evidence rows).
pub fn score_dataset_text_stack(kind: &str, path: Option<&Path>) -> Result<DatasetScore, AxError> {
    match load_public_cases(kind, path)? {
        Some(cases) => score_public_with_ax(&cases),
        None => Ok(skipped_dataset()),
    }
}

/// The cases of a public set, or `None` when `path` is unset or no file.
pub fn load_public_cases(
    kind: &str,
    path: Option<&Path>,
) -> Result<Option<Vec<EvidenceCase>>, AxError> {
    let Some(path) = path.filter(|path| path.is_file()) else {
        return Ok(None);
    };
    let text = std::fs::read_to_string(path)
        .map_err(|err| AxError::Database(DatabaseError::new(err.to_string())))?;
    let value: Value = serde_json::from_str(&text)
        .map_err(|err| AxError::Database(DatabaseError::new(err.to_string())))?;
    let cases = match kind {
        "longmemeval" => parse_longmemeval(&value),
        "locomo" => parse_locomo(&value),
        other => Err(format!("unknown dataset {other}")),
    }
    .map_err(|err| AxError::Database(DatabaseError::new(err)))?;
    Ok(Some(cases))
}

/// The cases that have evidence, grouped by corpus in the order the set lists
/// them. Every group shares one list of documents.
pub fn corpora(cases: &[EvidenceCase]) -> Vec<Vec<&EvidenceCase>> {
    let mut index = BTreeMap::<&str, usize>::new();
    let mut groups: Vec<Vec<&EvidenceCase>> = Vec::new();
    for case in cases {
        if case.relevant.is_empty() {
            continue;
        }
        let at = *index.entry(case.corpus.as_str()).or_insert_with(|| {
            groups.push(Vec::new());
            groups.len() - 1
        });
        groups[at].push(case);
    }
    groups
}

/// Whether a question belongs to the fixed sample of one in `one_in`. The
/// choice is a hash of the id alone (FNV-1a), so it is the same on every run
/// and does not move when the set is reordered.
pub fn in_fixed_sample(id: &str, one_in: u64) -> bool {
    one_in <= 1 || fnv1a(id.as_bytes()).is_multiple_of(one_in)
}

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// The corpora of the tune half: the corpora that hold a question with
/// evidence, ordered by a hash of their name, the first half of them (the
/// larger half when the count is odd). The other corpora are the held-out half.
///
/// The halves are split by corpus and not by question, so no held-out question
/// is ranked over documents a tune question was ranked over. The order is a
/// hash of the name alone: it is the same on every run and does not move when
/// the set is reordered.
pub fn tune_half(cases: &[EvidenceCase]) -> BTreeSet<String> {
    let names: BTreeSet<&str> = cases
        .iter()
        .filter(|case| !case.relevant.is_empty())
        .map(|case| case.corpus.as_str())
        .collect();
    let mut ordered: Vec<(u64, &str)> = names
        .into_iter()
        .map(|name| (fnv1a(format!("tune-half:{name}").as_bytes()), name))
        .collect();
    ordered.sort();
    let take = ordered.len().div_ceil(2);
    ordered
        .into_iter()
        .take(take)
        .map(|(_, name)| name.to_string())
        .collect()
}

/// Every case with evidence, ready to rank under any constants of the text
/// stack. The documents of a corpus are tokenized once and then dropped.
pub fn prepare_cases(cases: &[EvidenceCase]) -> Vec<(&EvidenceCase, PreparedCase)> {
    let mut out = Vec::new();
    let mut current: Option<(&str, CorpusIndex)> = None;
    for case in cases {
        if case.relevant.is_empty() {
            continue;
        }
        if current.as_ref().map(|(name, _)| *name) != Some(case.corpus.as_str()) {
            current = Some((
                case.corpus.as_str(),
                CorpusIndex::new(case.docs.iter().map(Bm25Doc::id_text)),
            ));
        }
        if let Some((_, index)) = &current {
            out.push((case, PreparedCase::new(index, &case.prompt)));
        }
    }
    out
}

/// Ranks public cases with `store::recall`, one temporary vault per corpus.
/// The runner opens the vaults; this keeps the sums.
#[derive(Debug, Default)]
pub struct RecallScorer {
    tally: PairTally,
    tune: BTreeSet<String>,
    corpora: usize,
    documents: usize,
    unanswered: usize,
    results: usize,
    evidence_results: usize,
    write_time: std::time::Duration,
    recall_time: std::time::Duration,
}

impl RecallScorer {
    /// A scorer that reports the corpora in `tune` ([`tune_half`]) as the tune
    /// half and every other corpus as the held-out half.
    pub fn with_tune_half(tune: BTreeSet<String>) -> Self {
        Self {
            tune,
            ..Self::default()
        }
    }

    /// Time spent writing memories and time spent in `recall`, for a probe.
    /// Not part of a result: it differs from run to run.
    pub fn timings(&self) -> (std::time::Duration, std::time::Duration) {
        (self.write_time, self.recall_time)
    }

    /// Write the documents of `cases` (they share one corpus) into the empty
    /// vault behind `pool` as `note` memories, then rank every case with
    /// [`crate::recall`] and with plain BM25. A memory takes the id of its
    /// document, so a tie between two memories breaks the same way on every run.
    pub async fn corpus(
        &mut self,
        pool: &SqlitePool,
        cases: &[&EvidenceCase],
    ) -> Result<(), AxError> {
        let Some(first) = cases.first() else {
            return Ok(());
        };
        let mut written = BTreeSet::new();
        let started = std::time::Instant::now();
        for doc in &first.docs {
            if doc.text.trim().is_empty() || !written.insert(doc.id.as_str()) {
                continue;
            }
            remember_stable(
                pool,
                &doc.id,
                crate::RememberInput {
                    title: String::new(),
                    body: doc.text.clone(),
                    kind: Some("note".into()),
                    tags: Vec::new(),
                    files: Vec::new(),
                    source: None,
                },
            )
            .await?;
        }
        self.write_time += started.elapsed();
        self.corpora += 1;
        self.documents += written.len();
        let index = CorpusIndex::new(first.docs.iter().map(Bm25Doc::id_text));
        for case in cases {
            if case.relevant.is_empty() {
                continue;
            }
            let started = std::time::Instant::now();
            let ranked: Vec<String> = crate::recall(pool, &case.prompt, 10)
                .await?
                .into_iter()
                .map(|hit| hit.memory.id)
                .collect();
            self.recall_time += started.elapsed();
            let bm25 = index.bm25_rank(&case.prompt, 10);
            if ranked.is_empty() {
                self.unanswered += 1;
            }
            self.results += ranked.len();
            self.evidence_results += ranked
                .iter()
                .filter(|id| case.relevant.contains(id))
                .count();
            self.tally.add(case, &ranked, &bm25);
            let split = if self.tune.contains(&case.corpus) {
                SPLIT_TUNE
            } else {
                SPLIT_HELD_OUT
            };
            self.tally.add_split(split, case, &ranked, &bm25);
        }
        Ok(())
    }

    /// The run, or `None` when no question was ranked.
    pub fn finish(self, sample: impl Into<String>) -> Option<RecallRun> {
        if self.tally.scorer.questions == 0 {
            return None;
        }
        Some(RecallRun {
            sample: sample.into(),
            corpora: self.corpora,
            documents: self.documents,
            unanswered: self.unanswered,
            results_per_question: self.results as f64 / self.tally.scorer.questions as f64,
            precision: if self.results == 0 {
                0.0
            } else {
                self.evidence_results as f64 / self.results as f64
            },
            summary: self.tally.scorer.summary(),
            bm25_summary: self.tally.bm25.summary(),
            groups: self.tally.groups(),
            splits: self.tally.splits(),
        })
    }
}

/// Score public evidence with ax's text stack (normalize + stem + BM25 mix +
/// sibling boost) against the harness's plain BM25 baseline. Fast, in memory, no
/// vault writes. This is not `store::recall`. Its constants were chosen on the
/// tune half of each set ([`tune_half`]); the result reports both halves, and
/// only the held-out half says how the stack does on questions it was not
/// fitted to.
pub fn score_public_with_ax(cases: &[EvidenceCase]) -> Result<DatasetScore, AxError> {
    let limit = std::env::var("AX_PUBLIC_BENCH_LIMIT")
        .ok()
        .and_then(|v| v.parse::<usize>().ok());
    let mut tally = PairTally::default();
    let tune = tune_half(cases);
    let mut current: Option<(&str, CorpusIndex)> = None;

    for case in cases {
        if case.relevant.is_empty() {
            continue;
        }
        if limit.is_some_and(|n| tally.scorer.questions >= n) {
            break;
        }
        // Cases of one corpus follow each other and share their documents.
        if current.as_ref().map(|(name, _)| *name) != Some(case.corpus.as_str()) {
            current = Some((
                case.corpus.as_str(),
                CorpusIndex::new(case.docs.iter().map(Bm25Doc::id_text)),
            ));
        }
        let Some((_, index)) = &current else {
            continue;
        };
        let ax = PreparedCase::new(index, &case.prompt).rank(&TEXT_STACK_LOCKED, 10);
        let bm25 = index.bm25_rank(&case.prompt, 10);
        tally.add(case, &ax, &bm25);
        let split = if tune.contains(&case.corpus) {
            SPLIT_TUNE
        } else {
            SPLIT_HELD_OUT
        };
        tally.add_split(split, case, &ax, &bm25);
    }

    if tally.scorer.questions == 0 {
        return Err(AxError::Database(DatabaseError::new(
            "public dataset: parsed zero scorable questions",
        )));
    }
    let ax = tally.scorer.summary();
    let bm25 = tally.bm25.summary();
    Ok(DatasetScore {
        status: "scored".into(),
        source: Some("dataset".into()),
        scorer: Some(SCORER_TEXT_STACK.into()),
        recall_at_5_delta: Some(ax.recall_at_5 - bm25.recall_at_5),
        summary: Some(ax),
        bm25_summary: Some(bm25),
        groups: tally.groups(),
        splits: tally.splits(),
        recall: None,
    })
}

/// The text stack as it was written before [`crate::text_rank`] indexed the
/// documents: it tokenizes every document again for every question. Kept as
/// the reference the indexed ranking is compared with, at the constants it was
/// written with (`k1=1.8`, `b=0.2`, `cov=1.0`, mix=0.60, sibling
/// w=0.04/cap=0.35/df=0.10/seeds=2).
#[cfg(test)]
fn reference_text_rank(docs: &[Bm25Doc], query: &str, k: usize) -> Vec<String> {
    const MIX_STEM: f64 = 0.60;
    let ranked = fuse_scores(
        &score_map(docs, query, true, true),
        &score_map(docs, query, false, false),
        k.max(20),
        MIX_STEM,
    );
    sibling_boost(docs, &ranked, k)
}

#[cfg(test)]
fn fuse_scores(
    a: &BTreeMap<String, f64>,
    b: &BTreeMap<String, f64>,
    k: usize,
    w_stem: f64,
) -> Vec<String> {
    let mut ids: BTreeSet<String> = a.keys().cloned().collect();
    ids.extend(b.keys().cloned());
    let mut scored = Vec::new();
    for id in ids {
        let sa = a.get(&id).copied().unwrap_or(0.0);
        let sb = b.get(&id).copied().unwrap_or(0.0);
        let score = w_stem * sa + (1.0 - w_stem) * sb;
        if score > 0.0 {
            scored.push((score, id));
        }
    }
    scored.sort_by(|l, r| r.0.total_cmp(&l.0).then_with(|| l.1.cmp(&r.1)));
    scored.into_iter().take(k).map(|(_, id)| id).collect()
}

#[cfg(test)]
fn sibling_boost(docs: &[Bm25Doc], ranked: &[String], k: usize) -> Vec<String> {
    const W: f64 = 0.04;
    const CAP: f64 = 0.35;
    const DF_FRAC: f64 = 0.10;
    const N_SEEDS: usize = 2;
    if ranked.len() <= k {
        return ranked.iter().take(k).cloned().collect();
    }
    let token_sets: BTreeMap<String, BTreeSet<String>> = docs
        .iter()
        .map(|d| {
            let toks: BTreeSet<String> =
                tokens(&crate::search_text::normalize_search_text(&d.text))
                    .into_iter()
                    .filter(|t| !is_stop(t) && t.len() >= 4)
                    .collect();
            (d.id.clone(), toks)
        })
        .collect();
    let mut df = BTreeMap::<String, usize>::new();
    for set in token_sets.values() {
        for t in set {
            *df.entry(t.clone()).or_insert(0) += 1;
        }
    }
    let n = docs.len().max(1) as f64;
    let seeds: Vec<&BTreeSet<String>> = ranked
        .iter()
        .take(N_SEEDS)
        .filter_map(|id| token_sets.get(id))
        .collect();
    let mut scored: Vec<(f64, usize, String)> = ranked
        .iter()
        .enumerate()
        .map(|(i, id)| {
            let base = 1.0 / (i as f64 + 1.0);
            let boost = if i == 0 {
                0.0
            } else if let Some(set) = token_sets.get(id) {
                let mut rare_overlap = 0.0;
                for seed in &seeds {
                    for t in set.intersection(seed) {
                        let d = df.get(t).copied().unwrap_or(0) as f64;
                        if d > 0.0 && d <= n * DF_FRAC {
                            rare_overlap += 1.0 / d;
                        }
                    }
                }
                (rare_overlap * W).min(CAP)
            } else {
                0.0
            };
            (base + boost, i, id.clone())
        })
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    scored.into_iter().take(k).map(|(_, _, id)| id).collect()
}

#[cfg(test)]
fn score_map(docs: &[Bm25Doc], query: &str, stem: bool, use_lex: bool) -> BTreeMap<String, f64> {
    let mut out = BTreeMap::new();
    if docs.is_empty() {
        return out;
    }
    let query_norm = if stem {
        crate::search_text::normalize_search_text(query)
    } else {
        query.to_lowercase()
    };
    let mut query_terms: Vec<String> = unique(&tokens(&query_norm))
        .into_iter()
        .filter(|t| !is_stop(t))
        .collect();
    if use_lex && stem {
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
                    if !query_terms.iter().any(|t| t == &piece) {
                        query_terms.push(piece);
                    }
                }
            }
        }
    }
    if query_terms.is_empty() {
        query_terms = unique(&tokens(&query_norm));
    }
    let tokenized: Vec<Vec<String>> = docs
        .iter()
        .map(|doc| {
            if stem {
                tokens(&crate::search_text::normalize_search_text(&doc.text))
            } else {
                tokens(&doc.text)
            }
        })
        .collect();
    let n = docs.len() as f64;
    let avgdl = tokenized.iter().map(Vec::len).sum::<usize>() as f64 / n;
    if avgdl == 0.0 {
        return out;
    }
    const K1_PUB: f64 = 1.8;
    const B_PUB: f64 = 0.2;
    const COV_W: f64 = 1.0;
    let mut df = BTreeMap::<String, usize>::new();
    for doc_tokens in &tokenized {
        for term in unique(doc_tokens) {
            *df.entry(term).or_insert(0) += 1;
        }
    }
    for (doc, doc_tokens) in docs.iter().zip(tokenized.iter()) {
        let mut tf = BTreeMap::<&str, usize>::new();
        for term in doc_tokens {
            *tf.entry(term.as_str()).or_insert(0) += 1;
        }
        let dl = doc_tokens.len() as f64;
        let mut score = 0.0;
        let mut hits = 0usize;
        for term in &query_terms {
            let Some(freq) = tf.get(term.as_str()) else {
                continue;
            };
            hits += 1;
            let docs_with_term = df.get(term).copied().unwrap_or(0) as f64;
            let idf = ((n - docs_with_term + 0.5) / (docs_with_term + 0.5))
                .ln()
                .max(0.0);
            let freq = *freq as f64;
            let denom = freq + K1_PUB * (1.0 - B_PUB + B_PUB * dl / avgdl);
            score += idf * (freq * (K1_PUB + 1.0)) / denom;
        }
        if score > 0.0 {
            let coverage = hits as f64 / query_terms.len().max(1) as f64;
            score *= 1.0 + COV_W * coverage;
            out.insert(doc.id.clone(), score);
        }
    }
    out
}

pub fn score_shape_text(kind: &str, text: &str) -> Result<DatasetScore, String> {
    let value: Value = serde_json::from_str(text).map_err(|err| err.to_string())?;
    let cases = match kind {
        "longmemeval" => parse_longmemeval(&value)?,
        "locomo" => parse_locomo(&value)?,
        other => return Err(format!("unknown dataset {other}")),
    };
    let summary = score_evidence(&cases);
    if summary.questions == 0 {
        return Err(format!("{kind}: parsed zero questions"));
    }
    Ok(DatasetScore {
        status: "scored".into(),
        source: Some("shape-sample".into()),
        scorer: Some(SCORER_BM25.into()),
        summary: Some(summary.clone()),
        bm25_summary: Some(summary),
        recall_at_5_delta: Some(0.0),
        groups: Vec::new(),
        splits: Vec::new(),
        recall: None,
    })
}

pub fn baseline_json(
    report: &CodingReport,
    commit: &str,
    dirty: bool,
    longmemeval: &DatasetScore,
    locomo: &DatasetScore,
    longmemeval_sample: &DatasetScore,
    locomo_sample: &DatasetScore,
) -> Result<String, String> {
    let value = serde_json::json!({
        "commit": commit,
        "dirty": dirty,
        "mechanisms": "not_in_this_slice",
        "text_stack": {
            "constants": params_value(&TEXT_STACK_LOCKED),
            "chosen_on": "the tune half of LongMemEval-S and LoCoMo: recall@5 averaged over the two sets, by coordinate descent over a fixed grid from plain BM25",
            "halves": "by corpus (a LongMemEval-S question, a LoCoMo conversation), ordered by a hash of its name",
        },
        "coding": coding_value(report),
        "public": {
            "longmemeval": dataset_value(longmemeval),
            "locomo": dataset_value(locomo),
            "longmemeval_sample": dataset_value(longmemeval_sample),
            "locomo_sample": dataset_value(locomo_sample),
        }
    });
    let body = serde_json::to_string_pretty(&value).map_err(|err| err.to_string())?;
    Ok(format!("{body}\n"))
}

/// The constants of the text stack as the result file and the sweep print them.
pub fn params_value(params: &TextStackParams) -> Value {
    serde_json::json!({
        "k1": params.k1,
        "b": params.b,
        "coverage": params.coverage,
        "mix_stem": params.mix_stem,
        "sibling_weight": params.sibling_weight,
        "sibling_cap": params.sibling_cap,
        "sibling_df_share": params.sibling_df_share,
        "sibling_seeds": params.sibling_seeds,
    })
}

/// Insert with a caller-chosen id so a benchmark tie-break can be repeated.
/// Production `remember` still assigns a random id.
pub async fn remember_stable(
    pool: &SqlitePool,
    id: &str,
    input: crate::RememberInput,
) -> Result<crate::MemoryRow, AxError> {
    crate::store::remember_with_id(pool, id.to_string(), input).await
}

struct Seeded {
    inserted: Vec<String>,
    key_by_id: BTreeMap<String, String>,
}

async fn seed_coding(pool: &SqlitePool, fixture: &CodingFixture) -> Result<Seeded, AxError> {
    let mut inserted = Vec::new();
    let mut key_by_id = BTreeMap::new();
    for memory in &fixture.memories {
        if !memory.insert {
            continue;
        }
        let row = crate::remember(
            pool,
            crate::RememberInput {
                title: memory.title.clone(),
                body: memory.body.clone(),
                kind: Some(memory.kind.clone()),
                tags: Vec::new(),
                files: memory.files.clone(),
                source: memory.source.clone(),
            },
        )
        .await?;
        if !memory.triggers.is_empty() {
            crate::brain::register_cues(pool, &row, &memory.triggers).await?;
        }
        let created = BENCH_NOW_MS - memory.age_days * DAY_MS;
        sqlx::query("UPDATE memories SET created_at = ? WHERE id = ?")
            .bind(created)
            .bind(&row.id)
            .execute(pool)
            .await
            .map_err(db_err)?;
        if let Some(tier) = &memory.tier {
            sqlx::query("UPDATE memories SET tier = ? WHERE id = ?")
                .bind(tier)
                .bind(&row.id)
                .execute(pool)
                .await
                .map_err(db_err)?;
        }
        key_by_id.insert(row.id, memory.key.clone());
        inserted.push(memory.key.clone());
    }
    Ok(Seeded {
        inserted,
        key_by_id,
    })
}

fn bm25_corpus(fixture: &CodingFixture, inserted: &[String]) -> Vec<Bm25Doc> {
    let kept: BTreeSet<&str> = inserted.iter().map(String::as_str).collect();
    fixture
        .memories
        .iter()
        .filter(|memory| kept.contains(memory.key.as_str()))
        .map(|memory| {
            bm25_doc(
                memory.key.clone(),
                [
                    memory.title.as_str(),
                    memory.body.as_str(),
                    &memory.triggers.join(" "),
                    &memory.files.join(" "),
                ]
                .join(" "),
            )
        })
        .collect()
}

async fn score_question(
    pool: &SqlitePool,
    question: &CodingQuestion,
    key_by_id: &BTreeMap<String, String>,
    corpus: &[Bm25Doc],
) -> Result<QuestionScore, AxError> {
    let matches = rank_channel(pool, question).await?;
    let block_bytes = if question.channel == "preflight" {
        Some(crate::format_memory_match_titles(&matches).len())
    } else {
        None
    };
    let ax = matches
        .iter()
        .map(|hit| {
            key_by_id
                .get(&hit.memory.id)
                .cloned()
                .unwrap_or_else(|| hit.memory.id.clone())
        })
        .collect::<Vec<_>>();
    let bm25 = bm25_rank(corpus, &question.prompt, 10);
    Ok(QuestionScore {
        id: question.id.clone(),
        family: question.family.clone(),
        channel: question.channel.clone(),
        recall_at_5: recall_at(&question.relevant, &ax, 5),
        recall_at_10: recall_at(&question.relevant, &ax, 10),
        ndcg_at_10: ndcg_at(&question.relevant, &ax, 10),
        forbidden_absent: forbidden_absent(&question.forbidden, &ax, 10),
        latest_first: question
            .latest
            .as_ref()
            .map(|latest| ax.first().map(String::as_str) == Some(latest.as_str())),
        abstained: ax.is_empty(),
        bm25_recall_at_5: recall_at(&question.relevant, &bm25, 5),
        ax,
        bm25,
        block_bytes,
    })
}

async fn rank_channel(
    pool: &SqlitePool,
    question: &CodingQuestion,
) -> Result<Vec<crate::MemoryMatch>, AxError> {
    match question.channel.as_str() {
        "inject" => crate::recall_for_prompt(pool, &question.prompt, 10).await,
        "recall" => crate::recall(pool, &question.prompt, 10).await,
        "near" => crate::recall_for_prompt_near(pool, &question.prompt, &question.files, 10).await,
        "cue" => {
            crate::search(
                pool,
                &crate::SearchRequest {
                    cue: Some(question.prompt.clone()),
                    limit: 10,
                    ..crate::SearchRequest::default()
                },
            )
            .await
        }
        "archive" => {
            crate::search(
                pool,
                &crate::SearchRequest {
                    query: question.prompt.clone(),
                    depth: crate::Depth::Archive,
                    limit: 10,
                    ..crate::SearchRequest::default()
                },
            )
            .await
        }
        "preflight" => Ok(crate::memories_for_preflight(pool, &question.prompt, 10).await),
        other => Err(db_err(sqlx::Error::Protocol(format!(
            "unknown benchmark channel {other}"
        )))),
    }
}

fn skipped_dataset() -> DatasetScore {
    DatasetScore {
        status: "skipped".into(),
        source: None,
        scorer: None,
        summary: None,
        bm25_summary: None,
        recall_at_5_delta: None,
        groups: Vec::new(),
        splits: Vec::new(),
        recall: None,
    }
}

fn coding_value(report: &CodingReport) -> Value {
    let questions = report
        .questions
        .iter()
        .map(|score| {
            serde_json::json!({
                "id": score.id,
                "family": score.family,
                "channel": score.channel,
                "recall_at_5": score.recall_at_5,
                "recall_at_10": score.recall_at_10,
                "ndcg_at_10": score.ndcg_at_10,
                "forbidden_absent": score.forbidden_absent,
                "latest_first": score.latest_first,
                "abstained": score.abstained,
                "ax": score.ax,
                "bm25": score.bm25,
                "bm25_recall_at_5": score.bm25_recall_at_5,
                "block_bytes": score.block_bytes,
            })
        })
        .collect::<Vec<_>>();
    serde_json::json!({
        "inserted": report.inserted,
        "questions": questions,
    })
}

/// The fields of one summary, each under `prefix` + its name.
fn summary_fields(
    out: &mut serde_json::Map<String, Value>,
    prefix: &str,
    summary: Option<&PublicSummary>,
) {
    let fields: [(&str, Option<f64>); 7] = [
        ("recall_at_5", summary.map(|s| s.recall_at_5)),
        ("recall_at_10", summary.map(|s| s.recall_at_10)),
        ("ndcg_at_10", summary.map(|s| s.ndcg_at_10)),
        ("hit_at_1", summary.map(|s| s.hit_at_1)),
        ("hit_at_5", summary.map(|s| s.hit_at_5)),
        ("hit_at_10", summary.map(|s| s.hit_at_10)),
        ("mrr_at_10", summary.map(|s| s.mrr_at_10)),
    ];
    for (name, value) in fields {
        out.insert(format!("{prefix}{name}"), serde_json::json!(value));
    }
}

fn group_value(group: &GroupScore) -> Value {
    let mut out = serde_json::Map::new();
    out.insert("name".into(), serde_json::json!(group.name));
    out.insert(
        "questions".into(),
        serde_json::json!(group.summary.questions),
    );
    summary_fields(&mut out, "", Some(&group.summary));
    summary_fields(&mut out, "bm25_", Some(&group.bm25_summary));
    Value::Object(out)
}

fn dataset_value(score: &DatasetScore) -> Value {
    let mut out = serde_json::Map::new();
    out.insert("status".into(), serde_json::json!(score.status));
    out.insert("source".into(), serde_json::json!(score.source));
    out.insert("scorer".into(), serde_json::json!(score.scorer));
    out.insert(
        "questions".into(),
        serde_json::json!(score.summary.as_ref().map(|summary| summary.questions)),
    );
    summary_fields(&mut out, "", score.summary.as_ref());
    summary_fields(&mut out, "bm25_", score.bm25_summary.as_ref());
    out.insert(
        "recall_at_5_delta".into(),
        serde_json::json!(score.recall_at_5_delta),
    );
    out.insert(
        "groups".into(),
        Value::Array(score.groups.iter().map(group_value).collect()),
    );
    out.insert(
        "splits".into(),
        Value::Array(score.splits.iter().map(group_value).collect()),
    );
    out.insert(
        "recall_scorer".into(),
        score
            .recall
            .as_ref()
            .map(recall_value)
            .unwrap_or(Value::Null),
    );
    Value::Object(out)
}

fn recall_value(run: &RecallRun) -> Value {
    let mut out = serde_json::Map::new();
    out.insert("scorer".into(), serde_json::json!(SCORER_RECALL));
    out.insert("sample".into(), serde_json::json!(run.sample));
    out.insert("corpora".into(), serde_json::json!(run.corpora));
    out.insert("documents".into(), serde_json::json!(run.documents));
    out.insert("unanswered".into(), serde_json::json!(run.unanswered));
    out.insert(
        "results_per_question".into(),
        serde_json::json!(run.results_per_question),
    );
    out.insert("precision".into(), serde_json::json!(run.precision));
    out.insert("questions".into(), serde_json::json!(run.summary.questions));
    summary_fields(&mut out, "", Some(&run.summary));
    summary_fields(&mut out, "bm25_", Some(&run.bm25_summary));
    out.insert(
        "groups".into(),
        Value::Array(run.groups.iter().map(group_value).collect()),
    );
    out.insert(
        "splits".into(),
        Value::Array(run.splits.iter().map(group_value).collect()),
    );
    Value::Object(out)
}

/// A recall run as the result file holds it; a probe prints the same.
pub fn recall_run_value(run: &RecallRun) -> Value {
    recall_value(run)
}

fn db_err(err: sqlx::Error) -> AxError {
    AxError::Database(DatabaseError::new(err.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn doc(id: &str, text: &str) -> Bm25Doc {
        bm25_doc(id, text)
    }

    #[test]
    fn recall_at_counts_hits_inside_k() {
        assert_eq!(
            recall_at(&["a".into()], &["b".into(), "a".into()], 1),
            Some(0.0)
        );
        assert_eq!(
            recall_at(&["a".into()], &["b".into(), "a".into()], 2),
            Some(1.0)
        );
        assert_eq!(recall_at(&[], &["a".into()], 5), None);
    }

    #[test]
    fn ndcg_rewards_the_top_rank_and_abstention() {
        let perfect = ndcg_at(&["a".into()], &["a".into()], 5);
        let late = ndcg_at(&["a".into()], &["b".into(), "a".into()], 5);
        assert!((perfect - 1.0).abs() < 1e-9);
        assert!(late > 0.0 && late < perfect);
        assert_eq!(ndcg_at(&["a".into()], &["b".into()], 5), 0.0);
        assert_eq!(ndcg_at(&[], &[], 5), 1.0);
        assert_eq!(ndcg_at(&[], &["a".into()], 5), 0.0);
    }

    #[test]
    fn bm25_omits_a_miss_and_breaks_ties_by_id() {
        let docs = vec![
            doc("b", "hash vectors"),
            doc("a", "hash vectors"),
            doc("c", "purple quartz"),
        ];
        assert_eq!(
            bm25_rank(&docs, "hash", 5),
            vec!["a".to_string(), "b".to_string()]
        );
        assert!(bm25_rank(&docs, "telescope", 5).is_empty());
        assert_eq!(bm25_rank(&docs, "hash", 5), bm25_rank(&docs, "hash", 5));
    }

    #[test]
    fn a_missing_dataset_is_skipped() {
        let score = score_dataset_path("longmemeval", None).unwrap();
        assert_eq!(score.status, "skipped");
        assert!(score.summary.is_none());
        assert!(score.source.is_none());
    }

    #[test]
    fn forbidden_ids_must_be_outside_k() {
        assert!(!forbidden_absent(
            &["junk".into()],
            &["junk".into(), "real".into()],
            5
        ));
        assert!(forbidden_absent(&["junk".into()], &["real".into()], 5));
        assert!(forbidden_absent(&[], &["real".into()], 5));
    }

    #[test]
    fn public_shape_samples_are_parsed_by_the_unit_fixtures() {
        let longmem = json!([{
            "question_id": "q1",
            "question": "where was the car parked",
            "answer_session_ids": ["s1"],
            "haystack_session_ids": ["s1", "s2"],
            "haystack_sessions": [
                [{"role": "user", "content": "the car was parked on Oak street"}],
                [{"role": "user", "content": "recipe for soup"}]
            ]
        }]);
        let cases = parse_longmemeval(&longmem).unwrap();
        let summary = score_evidence(&cases);
        assert_eq!(summary.questions, 1);
        assert!((summary.recall_at_5 - 1.0).abs() < 1e-9);

        let locomo = json!([{
            "sample_id": "conv-1",
            "qa": [{
                "question": "where was the car parked",
                "answer": "Oak street",
                "evidence": ["D1:1"]
            }],
            "conversation": {
                "speaker_a": "A",
                "session_1": [
                    {"speaker": "A", "dia_id": "D1:1", "text": "the car was parked on Oak street"},
                    {"speaker": "B", "dia_id": "D1:2", "text": "The soup needs salt"}
                ]
            }
        }]);
        let cases = parse_locomo(&locomo).unwrap();
        let summary = score_evidence(&cases);
        assert_eq!(summary.questions, 1);
        assert!((summary.recall_at_5 - 1.0).abs() < 1e-9);
        assert!((summary.ndcg_at_10 - 1.0).abs() < 1e-9);
    }

    #[test]
    fn a_hit_counts_one_piece_of_evidence_and_recall_counts_all() {
        let relevant = vec!["a".to_string(), "b".to_string()];
        let ranked: Vec<String> = ["x", "a", "y", "z", "w", "b"]
            .iter()
            .map(|id| id.to_string())
            .collect();
        assert_eq!(first_hit(&relevant, &ranked, 10), Some(2));
        assert_eq!(first_hit(&relevant, &ranked, 1), None);
        let mut tally = Tally::default();
        tally.add(&relevant, &ranked);
        tally.add(&["q".to_string()], &ranked);
        let summary = tally.summary();
        assert_eq!(summary.questions, 2);
        assert!((summary.hit_at_1 - 0.0).abs() < 1e-12);
        assert!((summary.hit_at_5 - 0.5).abs() < 1e-12);
        assert!((summary.hit_at_10 - 0.5).abs() < 1e-12);
        assert!((summary.recall_at_5 - 0.25).abs() < 1e-12);
        assert!((summary.recall_at_10 - 0.5).abs() < 1e-12);
        assert!((summary.mrr_at_10 - 0.25).abs() < 1e-12);
    }

    #[test]
    fn a_public_set_is_scored_per_question_type() {
        let longmem = json!([
            {
                "question_id": "q1", "question_type": "multi-session",
                "question": "where was the car parked",
                "answer_session_ids": ["s1"], "haystack_session_ids": ["s1", "s2", "s3"],
                "haystack_sessions": [
                    [{"role": "user", "content": "the car was parked on Oak street"}],
                    [{"role": "user", "content": "recipe for soup"}],
                    [{"role": "user", "content": "the ferry leaves at noon"}]
                ]
            },
            {
                "question_id": "q2", "question_type": "knowledge-update",
                "question": "which telescope was bought",
                "answer_session_ids": ["s2"], "haystack_session_ids": ["s1", "s2", "s3"],
                "haystack_sessions": [
                    [{"role": "user", "content": "the car was parked on Oak street"}],
                    [{"role": "user", "content": "recipe for soup"}],
                    [{"role": "user", "content": "the ferry leaves at noon"}]
                ]
            }
        ]);
        let cases = parse_longmemeval(&longmem).unwrap();
        assert_eq!(cases[0].group.as_deref(), Some("multi-session"));
        assert_eq!(cases[0].corpus, "q1");
        let score = score_public_with_ax(&cases).unwrap();
        let names: Vec<&str> = score.groups.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(names, vec!["knowledge-update", "multi-session"]);
        // With two documents a term in one of them has an idf of 0 in the text
        // stack, so the fixture holds three.
        assert!((score.groups[1].summary.hit_at_1 - 1.0).abs() < 1e-12);
        assert!((score.groups[0].summary.hit_at_10 - 0.0).abs() < 1e-12);
        let value = dataset_value(&score);
        assert_eq!(value["groups"][1]["name"], "multi-session");
        assert_eq!(value["hit_at_5"], 0.5);
        assert_eq!(value["recall_scorer"], Value::Null);
    }

    #[test]
    fn locomo_cases_carry_their_category_and_conversation() {
        let locomo = json!([{
            "sample_id": "conv-1",
            "qa": [
                {"question": "where was the car parked", "evidence": ["D1:1"], "category": 2},
                {"question": "what needs salt", "evidence": [], "category": 5},
                {"question": "what needs salt", "evidence": ["D1:2"]}
            ],
            "conversation": {
                "session_1": [
                    {"speaker": "A", "dia_id": "D1:1", "text": "the car was parked on Oak street"},
                    {"speaker": "B", "dia_id": "D1:2", "text": "The soup needs salt"}
                ]
            }
        }]);
        let cases = parse_locomo(&locomo).unwrap();
        assert_eq!(cases[0].group.as_deref(), Some("category_2"));
        assert_eq!(cases[2].group, None);
        let groups = corpora(&cases);
        assert_eq!(groups.len(), 1, "one conversation is one corpus");
        assert_eq!(
            groups[0].len(),
            2,
            "a question without evidence is left out"
        );
    }

    /// Documents that share words in many ways, two of them under one id, so
    /// ties, the sibling boost and the last-document-wins rule all take part.
    fn mixed_corpus() -> Vec<Bm25Doc> {
        let themes = [
            "ledger retention policy archive quarterly audit",
            "webhook tenant routing gateway timeout retries",
            "telescope mirror polishing aperture astronomy night",
            "sourdough starter hydration flour baking weekend",
            "marathon training interval tempo recovery stretching",
            "invoice ledger archive export quarterly tenant",
            "gateway retries backoff jitter webhook delivery",
            "astronomy club meeting telescope aperture eyepiece",
        ];
        let mut docs = Vec::new();
        for index in 0..40usize {
            let theme = themes[index % themes.len()];
            let other = themes[(index * 3 + 1) % themes.len()];
            let id = if index == 17 {
                "doc-05".to_string()
            } else {
                format!("doc-{index:02}")
            };
            docs.push(doc(
                &id,
                &format!(
                    "{theme}. Notes of day {index}: {other} and the running plans were revisited."
                ),
            ));
        }
        docs
    }

    /// The constants [`reference_text_rank`] has in its code.
    const REFERENCE_PARAMS: TextStackParams = TextStackParams {
        k1: 1.8,
        b: 0.2,
        coverage: 1.0,
        mix_stem: 0.60,
        sibling_weight: 0.04,
        sibling_cap: 0.35,
        sibling_df_share: 0.10,
        sibling_seeds: 2,
    };

    #[test]
    fn the_indexed_text_stack_ranks_as_the_reference_does() {
        let docs = mixed_corpus();
        let index = CorpusIndex::new(docs.iter().map(Bm25Doc::id_text));
        for query in [
            "ledger retention policy",
            "which telescope aperture was polished",
            "What were the webhook retries and the gateway timeout?",
            "running marathon training plans",
            "baking",
            "the and of",
            "zebra crossing",
            "",
        ] {
            for k in [1usize, 5, 10, 25] {
                assert_eq!(
                    PreparedCase::new(&index, query).rank(&REFERENCE_PARAMS, k),
                    reference_text_rank(&docs, query, k),
                    "text stack, query {query:?}, k {k}"
                );
                assert_eq!(
                    index.bm25_rank(query, k),
                    bm25_rank(&docs, query, k),
                    "bm25, query {query:?}, k {k}"
                );
            }
        }
        assert!(
            PreparedCase::new(&CorpusIndex::new(std::iter::empty()), "ledger")
                .rank(&TEXT_STACK_LOCKED, 10)
                .is_empty()
        );
    }

    #[test]
    fn the_constants_change_the_ranking() {
        // "long" names the ledger twice among many other words, "short" once.
        let filler = "alpha beta gamma delta epsilon zeta eta theta iota kappa ".repeat(6);
        let docs = [
            doc("long", &format!("ledger ledger {filler}")),
            doc("short", "ledger note"),
            doc("other-1", "soup recipe"),
            doc("other-2", "ferry timetable"),
            doc("other-3", "telescope mirror"),
            doc("other-4", "marathon plan"),
        ];
        let index = CorpusIndex::new(docs.iter().map(Bm25Doc::id_text));
        let case = PreparedCase::new(&index, "ledger");
        let no_length_norm = TextStackParams {
            b: 0.0,
            ..TEXT_STACK_LOCKED
        };
        let full_length_norm = TextStackParams {
            b: 1.0,
            ..TEXT_STACK_LOCKED
        };
        assert_eq!(case.rank(&no_length_norm, 10), vec!["long", "short"]);
        assert_eq!(case.rank(&full_length_norm, 10), vec!["short", "long"]);
    }

    #[test]
    fn the_halves_are_split_by_corpus() {
        let case = |corpus: &str, index: usize| EvidenceCase {
            id: format!("{corpus}#{index}"),
            prompt: "ledger".into(),
            relevant: vec!["doc-00".into()],
            docs: Vec::new(),
            group: None,
            corpus: corpus.into(),
        };
        let mut cases = Vec::new();
        for corpus in ["a", "b", "c", "d", "e"] {
            for index in 0..3 {
                cases.push(case(corpus, index));
            }
        }
        let tune = tune_half(&cases);
        assert_eq!(tune.len(), 3, "the larger half of five corpora");
        cases.reverse();
        assert_eq!(
            tune_half(&cases),
            tune,
            "the order of the set does not matter"
        );
        let mut no_evidence = case("z", 0);
        no_evidence.relevant.clear();
        cases.push(no_evidence);
        assert_eq!(
            tune_half(&cases),
            tune,
            "a corpus without evidence is in no half"
        );
    }

    #[test]
    fn a_scored_set_reports_both_halves() {
        let docs = mixed_corpus();
        let cases: Vec<EvidenceCase> = ["a", "b", "c", "d"]
            .iter()
            .map(|corpus| EvidenceCase {
                id: format!("{corpus}#0"),
                prompt: "ledger retention policy".into(),
                relevant: vec!["doc-00".into()],
                docs: docs.clone(),
                group: None,
                corpus: corpus.to_string(),
            })
            .collect();
        let score = score_public_with_ax(&cases).unwrap();
        let names: Vec<&str> = score.splits.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, vec![SPLIT_HELD_OUT, SPLIT_TUNE]);
        assert_eq!(score.splits[0].summary.questions, 2);
        assert_eq!(score.splits[1].summary.questions, 2);
        let value = dataset_value(&score);
        assert_eq!(value["splits"][0]["name"], SPLIT_HELD_OUT);
        assert_eq!(prepare_cases(&cases).len(), 4);
    }

    #[test]
    fn the_search_for_constants_never_ends_below_its_start() {
        let docs = mixed_corpus();
        let cases: Vec<EvidenceCase> = [
            ("a", "which telescope aperture was polished", "doc-02"),
            ("a", "gateway retries and the webhook delivery", "doc-06"),
            ("b", "ledger archive export for the tenant", "doc-05"),
            ("b", "sourdough starter hydration", "doc-03"),
        ]
        .iter()
        .enumerate()
        .map(|(index, (corpus, prompt, relevant))| EvidenceCase {
            id: format!("{corpus}#{index}"),
            prompt: prompt.to_string(),
            relevant: vec![relevant.to_string(), "doc-11".to_string()],
            docs: docs.clone(),
            group: None,
            corpus: corpus.to_string(),
        })
        .collect();
        let prepared = prepare_cases(&cases);
        let sets = [prepared.as_slice()];
        let outcome = tune_text_stack(&sets);
        assert!(outcome.objective >= outcome.start_objective);
        assert!((tune_objective(&sets, &outcome.params) - outcome.objective).abs() < 1e-12);
        assert!((tune_objective(&sets, &TUNE_START) - outcome.start_objective).abs() < 1e-12);
        assert_eq!(tune_text_stack(&sets), outcome, "the search is repeatable");
        let mut last = outcome.start_objective;
        for step in &outcome.steps {
            assert!(step.objective > last, "{step:?}");
            last = step.objective;
        }
        assert_eq!(score_prepared(&prepared, &outcome.params).questions, 4);
        assert_eq!(tune_objective(&[], &TUNE_START), 0.0);
    }

    #[test]
    fn the_fixed_sample_depends_on_the_id_alone() {
        assert!(in_fixed_sample("anything", 1));
        let ids: Vec<String> = (0..1000).map(|n| format!("question-{n}")).collect();
        let picked: Vec<&String> = ids.iter().filter(|id| in_fixed_sample(id, 10)).collect();
        assert!(picked.len() > 60 && picked.len() < 140, "{}", picked.len());
        let again: Vec<&String> = ids
            .iter()
            .rev()
            .filter(|id| in_fixed_sample(id, 10))
            .collect();
        assert_eq!(picked.len(), again.len());
    }

    /// The public-set score comes from the in-memory text stack, not from
    /// `store::recall`; the result must say so instead of passing as ax recall.
    #[test]
    fn public_score_is_labelled_as_the_text_stack() {
        let cases = vec![EvidenceCase {
            id: "q1".into(),
            prompt: "ledger retention policy".into(),
            relevant: vec!["s1".into()],
            docs: vec![
                doc("s1", "ledger retention policy for the archive"),
                doc("s2", "webhook tenant routing"),
            ],
            group: None,
            corpus: "q1".into(),
        }];
        let score = score_public_with_ax(&cases).unwrap();
        assert_eq!(score.scorer.as_deref(), Some(SCORER_TEXT_STACK));
        let value = dataset_value(&score);
        assert_eq!(value["scorer"], SCORER_TEXT_STACK);
        assert_eq!(dataset_value(&skipped_dataset())["scorer"], Value::Null);
    }
}
