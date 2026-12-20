//! Memory vectors for semantic search. They live in `neural_embedding` (entity kind
//! `memory`, keyed by memory id and model id), never in `memories.embedding`, which stays
//! hash-v1. A memory is embedded as "passage: <title>\n<body>"; a changed memory (another
//! content hash) is embedded again. Missing vectors are filled in on search, a few per call.

use super::{embed_passages, embed_query, search_active, ModelSpec};
use ax_memory::{MemoryFilter, MemoryMatch, SearchRequest};
use futures_util::TryStreamExt;
use sqlx::{Row, SqlitePool};

pub const ENTITY_KIND: &str = "memory";
/// Memories embedded per search call when vectors are missing (about 30 ms each).
pub const BACKFILL_PER_CALL: usize = 64;
/// Characters of a memory that are embedded; the model truncates to its token limit anyway.
const MAX_CHARS: usize = 2_000;
/// Hits within this distance of the best one are kept.
const SPREAD: f32 = 0.08;
/// Reciprocal-rank fusion constant.
const RRF_K: f64 = 60.0;
/// A hit must stand this many standard deviations above the query's mean
/// similarity over all memories. E5-style models put every passage at a cosine
/// of 0.75-0.85 to any query, so a fixed floor lets unrelated memories in: on
/// Gary's vault (2026-12-13) "kafka", a word no memory holds, returned eight
/// memories at 0.81-0.83 and every Dutch question got four "Candidate:" rows.
const MIN_STANDOUT_SIGMA: f32 = 3.0;
/// Below this many scored memories the spread says nothing: only the floor applies.
const MIN_ROWS_FOR_STANDOUT: usize = 30;

/// The memories that get a vector and are ranked by meaning. A memory without
/// text is not among them: the model gives an empty passage a vector that is
/// close to every question, so five empty notes filled a recall at 0.824 each.
const CANDIDATES: &str = "FROM memories m
    WHERE COALESCE(m.enabled, 1) = 1
      AND m.kind NOT IN ('turn', 'file_change')
      AND COALESCE(m.tier, 't2') != 't3'
      AND TRIM(COALESCE(m.title, '') || COALESCE(m.body, ''), ' ' || char(9, 10, 13)) != ''";

pub fn content_hash(title: &str, body: &str) -> String {
    blake3::hash(passage(title, body).as_bytes())
        .to_hex()
        .to_string()
}

fn passage(title: &str, body: &str) -> String {
    let text = format!("{title}\n{body}");
    match text.char_indices().nth(MAX_CHARS) {
        Some((i, _)) => text[..i].to_string(),
        None => text,
    }
}

/// Embeds up to `cap` memories that have no vector for `spec` (or an old one).
/// Returns how many were embedded.
pub async fn backfill(
    pool: &SqlitePool,
    spec: &'static ModelSpec,
    cap: usize,
) -> Result<usize, String> {
    let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
        "SELECT m.id, m.title, m.body,
            (SELECT e.content_hash FROM neural_embedding e
              WHERE e.entity_kind = 'memory' AND e.entity_id = m.id AND e.model_id = ?) AS hash
         {CANDIDATES}
         ORDER BY m.updated_at DESC"
    )))
    .bind(spec.id)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    let todo: Vec<(String, String, String)> = rows
        .into_iter()
        .filter_map(|row| {
            let id: String = row.get("id");
            let title: String = row.get("title");
            let body: String = row.get("body");
            let hash: Option<String> = row.get("hash");
            let now = content_hash(&title, &body);
            (hash.as_deref() != Some(now.as_str())).then(|| (id, passage(&title, &body), now))
        })
        .take(cap)
        .collect();
    if todo.is_empty() {
        return Ok(0);
    }
    let texts: Vec<String> = todo.iter().map(|(_, text, _)| text.clone()).collect();
    let vectors = tokio::task::spawn_blocking(move || embed_passages(spec, &texts))
        .await
        .map_err(|e| format!("embedding task failed: {e}"))??;
    for ((id, _, hash), vector) in todo.iter().zip(vectors) {
        store(pool, id, hash, spec.id, &vector).await?;
    }
    Ok(todo.len())
}

async fn store(
    pool: &SqlitePool,
    id: &str,
    hash: &str,
    model: &str,
    vector: &[f32],
) -> Result<(), String> {
    sqlx::query(
        "INSERT INTO neural_embedding (
            entity_kind, entity_id, content_hash, model_id, dim, embedding, created_at
        ) VALUES (?, ?, ?, ?, ?, ?, ?)
        ON CONFLICT(entity_kind, entity_id, model_id) DO UPDATE SET
            content_hash = excluded.content_hash,
            dim = excluded.dim,
            embedding = excluded.embedding,
            created_at = excluded.created_at",
    )
    .bind(ENTITY_KIND)
    .bind(id)
    .bind(hash)
    .bind(model)
    .bind(vector.len() as i64)
    .bind(ax_memory::embed::embedding_to_blob(vector))
    .bind(super::now_ms())
    .execute(pool)
    .await
    .map(|_| ())
    .map_err(|e| e.to_string())
}

/// How many memories have a vector for `model`, and how many could have one.
pub async fn coverage(pool: &SqlitePool, model: &str) -> Result<(i64, i64), String> {
    let total: i64 = sqlx::query(sqlx::AssertSqlSafe(format!(
        "SELECT COUNT(*) AS n {CANDIDATES}"
    )))
    .fetch_one(pool)
    .await
    .map_err(|e| e.to_string())?
    .get("n");
    let done: i64 = sqlx::query(
        "SELECT COUNT(*) AS n FROM neural_embedding WHERE entity_kind = 'memory' AND model_id = ?",
    )
    .bind(model)
    .fetch_one(pool)
    .await
    .map_err(|e| e.to_string())?
    .get("n");
    Ok((done.min(total), total))
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct Hit {
    pub id: String,
    pub score: f32,
}

/// Memories ranked by meaning, best first. `None` when semantic search is off.
pub async fn search(
    pool: &SqlitePool,
    query: &str,
    limit: usize,
) -> Result<Option<(&'static ModelSpec, Vec<Hit>)>, String> {
    search_with(pool, query, limit, true).await
}

/// `search`; with `near_best` false every hit above the model's floor is kept,
/// so a later filter (a period) still finds the best hits that pass it.
async fn search_with(
    pool: &SqlitePool,
    query: &str,
    limit: usize,
    near_best: bool,
) -> Result<Option<(&'static ModelSpec, Vec<Hit>)>, String> {
    let Some(spec) = search_active() else {
        return Ok(None);
    };
    let query = query.trim().to_string();
    if query.is_empty() {
        return Ok(Some((spec, Vec::new())));
    }
    backfill(pool, spec, BACKFILL_PER_CALL).await?;
    let q = tokio::task::spawn_blocking(move || embed_query(spec, &query))
        .await
        .map_err(|e| format!("embedding task failed: {e}"))??;
    Ok(Some((spec, rank(pool, spec, &q, limit, near_best).await?)))
}

async fn rank(
    pool: &SqlitePool,
    spec: &ModelSpec,
    q: &[f32],
    limit: usize,
    near_best: bool,
) -> Result<Vec<Hit>, String> {
    let mut rows = sqlx::query(sqlx::AssertSqlSafe(format!(
        "SELECT e.entity_id, e.embedding FROM neural_embedding e
         JOIN memories m ON m.id = e.entity_id
         WHERE e.entity_kind = 'memory' AND e.model_id = ? AND e.dim = ?
           AND m.title NOT LIKE 'Candidate:%'
           AND m.id IN (SELECT m.id {CANDIDATES})"
    )))
    .bind(spec.id)
    .bind(q.len() as i64)
    .fetch(pool);
    let mut hits = Vec::new();
    let mut background = Background::default();
    while let Some(row) = rows.try_next().await.map_err(|e| e.to_string())? {
        let blob: Vec<u8> = row.get("embedding");
        let Some(v) = ax_memory::embed::blob_to_embedding(&blob) else {
            continue;
        };
        if v.len() != q.len() {
            continue;
        }
        let score = ax_memory::embed::cosine(q, &v);
        background.add(score);
        if score >= spec.min_score {
            hits.push(Hit {
                id: row.get("entity_id"),
                score,
            });
        }
    }
    let floor = background.standout_floor();
    if std::env::var_os("AX_SEMANTIC_PROFILE").is_some() {
        eprintln!(
            "semantic rank: rows={} mean={:.3} sd={:.3} floor={:.3} top={:.3}",
            background.n,
            background.mean(),
            background.sd(),
            floor,
            hits.iter().map(|h| h.score).fold(0.0_f32, f32::max)
        );
    }
    hits.retain(|h| h.score >= floor);
    if !near_best {
        hits.sort_by(|a, b| b.score.total_cmp(&a.score));
        hits.truncate(limit);
        return Ok(hits);
    }
    Ok(select(hits, limit))
}

/// Running mean and spread of one query's similarity to every memory.
#[derive(Default)]
struct Background {
    n: usize,
    sum: f64,
    sum_sq: f64,
}

impl Background {
    fn add(&mut self, score: f32) {
        let s = f64::from(score);
        self.n += 1;
        self.sum += s;
        self.sum_sq += s * s;
    }

    fn mean(&self) -> f32 {
        if self.n == 0 {
            return 0.0;
        }
        (self.sum / self.n as f64) as f32
    }

    fn sd(&self) -> f32 {
        if self.n < 2 {
            return 0.0;
        }
        let mean = self.sum / self.n as f64;
        ((self.sum_sq / self.n as f64 - mean * mean).max(0.0)).sqrt() as f32
    }

    /// The score a hit needs to count as about this query rather than about
    /// anything: [`MIN_STANDOUT_SIGMA`] above the mean. 0.0 (no gate) with too
    /// few memories to measure a spread.
    fn standout_floor(&self) -> f32 {
        if self.n < MIN_ROWS_FOR_STANDOUT {
            return 0.0;
        }
        self.mean() + MIN_STANDOUT_SIGMA * self.sd()
    }
}

/// Best first; only hits close to the best one, at most `limit`.
fn select(mut hits: Vec<Hit>, limit: usize) -> Vec<Hit> {
    hits.sort_by(|a, b| b.score.total_cmp(&a.score));
    let top = hits.first().map_or(0.0, |h| h.score);
    hits.retain(|h| h.score >= top - SPREAD);
    hits.truncate(limit);
    hits
}

/// Adds semantic hits to a free-text recall and orders the result by reciprocal-rank
/// fusion of the lexical order and the semantic order. Does nothing when semantic search
/// is off, and for an id or cue lookup or a backup search. A filter keeps the hits
/// that pass it.
///
/// Exact hits come first and stand alone: when a lexical match holds every content
/// word of the query, the question is answered by its words, so the lexical result
/// is returned as it is. Neighbours by meaning are for a question whose words no
/// memory holds in full ("where do we store the compliance log" for "Postgres for
/// the audit trail"). Before this, a three-word query with one exact match came
/// back padded to the limit with memories that shared none of its words.
pub async fn fuse_recall(
    pool: &SqlitePool,
    request: &SearchRequest,
    filter: &MemoryFilter,
    matches: &mut Vec<MemoryMatch>,
    limit: usize,
) {
    if request.query.trim().is_empty()
        || request.id.as_deref().is_some_and(|s| !s.is_empty())
        || request.cue.as_deref().is_some_and(|s| !s.is_empty())
        || request.depth == ax_memory::Depth::Backup
    {
        return;
    }
    if answered_by_words(&request.query, matches) {
        return;
    }
    // A filter (period, session, kind, file) keeps only the semantic hits that
    // pass it, the same filter the word search applied: rank more of them first.
    let filtered = *filter != MemoryFilter::default();
    let wanted = if filtered {
        (limit * 10).clamp(50, 400)
    } else {
        limit.max(5)
    };
    let hits = match search_with(pool, &request.query, wanted, !filtered).await {
        Ok(Some((_, hits))) => hits,
        Ok(None) => return,
        Err(error) => {
            tracing_note(&error);
            return;
        }
    };
    if hits.is_empty() {
        return;
    }
    let mut extra = Vec::new();
    for hit in &hits {
        if matches.iter().any(|m| m.memory.id == hit.id) {
            continue;
        }
        if let Ok(Some(memory)) = ax_memory::store::get(pool, &hit.id).await {
            extra.push(MemoryMatch {
                memory,
                score: f64::from(hit.score),
                why: None,
            });
        }
    }
    let mut hits = hits;
    if filtered && !extra.is_empty() {
        if let Err(error) = ax_memory::store::apply_memory_filter(pool, &mut extra, filter).await {
            tracing_note(&error.to_string());
            return;
        }
        // Only hits close to the best one that passed the filter.
        let kept: Vec<Hit> = hits
            .iter()
            .filter(|h| {
                extra.iter().any(|m| m.memory.id == h.id)
                    || matches.iter().any(|m| m.memory.id == h.id)
            })
            .cloned()
            .collect();
        hits = select(kept, limit.max(5));
        extra.retain(|m| hits.iter().any(|h| h.id == m.memory.id));
    }
    let lexical = matches.len();
    matches.extend(extra);
    fuse_ranked(matches, &hits, lexical);
    matches.truncate(limit);
}

/// Whether a lexical match holds every content word of the query.
fn answered_by_words(query: &str, matches: &[MemoryMatch]) -> bool {
    matches
        .iter()
        .any(|m| ax_memory::store::holds_every_term(query, &m.memory))
}

fn tracing_note(error: &str) {
    eprintln!("ax: semantic search skipped: {error}");
}

/// Orders `matches` by reciprocal-rank fusion: the first `lexical` entries are the lexical
/// result in its order, the rest semantic additions. Semantic hits are marked in `why`.
fn fuse_ranked(matches: &mut Vec<MemoryMatch>, hits: &[Hit], lexical: usize) {
    let mut scored: Vec<(f64, usize, MemoryMatch)> = matches
        .drain(..)
        .enumerate()
        .map(|(i, mut m)| {
            let mut fused = 0.0;
            if i < lexical {
                fused += 1.0 / (RRF_K + i as f64 + 1.0);
            }
            if let Some(rank) = hits.iter().position(|h| h.id == m.memory.id) {
                fused += 1.0 / (RRF_K + rank as f64 + 1.0);
                let why = m.why.get_or_insert_with(Default::default);
                if !why.signals.iter().any(|s| s == "semantic") {
                    why.signals.push("semantic".into());
                }
            }
            (fused, i, m)
        })
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    matches.extend(scored.into_iter().map(|(_, _, m)| m));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str) -> MemoryMatch {
        MemoryMatch {
            memory: ax_memory::types::MemoryRow {
                id: id.into(),
                kind: "note".into(),
                title: id.into(),
                body: String::new(),
                tags: vec![],
                files: vec![],
                confidence: 1.0,
                source: "manual".into(),
                enabled: true,
                created_at: 0,
                updated_at: 0,
                tier: "t2".into(),
            },
            score: 1.0,
            why: None,
        }
    }

    #[test]
    fn a_query_a_memory_holds_in_full_is_answered_by_words() {
        let mut exact = row("exact");
        exact.memory.body = "The russet heron rampart setting was reviewed.".into();
        let mut partial = row("partial");
        partial.memory.body = "A heron was seen at the harbor.".into();
        assert!(answered_by_words(
            "russet heron rampart",
            &[partial.clone(), exact]
        ));
        // Some of the words, or none: neighbours by meaning may be added.
        assert!(!answered_by_words("russet heron rampart", &[partial]));
        assert!(!answered_by_words(
            "where do we store the compliance log",
            &[]
        ));
    }

    async fn vault(rows: &[(&str, &str, &str, &str)]) -> SqlitePool {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::query(
            "CREATE TABLE memories (id TEXT PRIMARY KEY, kind TEXT NOT NULL, title TEXT,
                body TEXT, enabled INTEGER, tier TEXT, updated_at INTEGER NOT NULL DEFAULT 0)",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "CREATE TABLE neural_embedding (entity_kind TEXT NOT NULL, entity_id TEXT NOT NULL,
                content_hash TEXT NOT NULL, model_id TEXT NOT NULL, dim INTEGER NOT NULL,
                embedding BLOB NOT NULL, created_at INTEGER NOT NULL,
                PRIMARY KEY (entity_kind, entity_id, model_id))",
        )
        .execute(&pool)
        .await
        .unwrap();
        for (id, kind, title, body) in rows {
            sqlx::query("INSERT INTO memories (id, kind, title, body) VALUES (?, ?, ?, ?)")
                .bind(id)
                .bind(kind)
                .bind(title)
                .bind(body)
                .execute(&pool)
                .await
                .unwrap();
        }
        pool
    }

    /// A memory without text gets no vector and is never a hit, also when an
    /// older build stored a vector for it.
    #[tokio::test]
    async fn an_empty_memory_is_not_ranked() {
        let pool = vault(&[
            ("note", "note", "Deploys", "Deploys go out on Thursday."),
            ("turn", "turn", "Which database?", "Outcome: Postgres."),
            ("empty", "note", "", ""),
            ("blank", "note", " ", "\n\t "),
            ("change", "file_change", "a.rs", "edited"),
        ])
        .await;
        let spec = super::super::spec("multilingual-e5-small").unwrap();
        assert_eq!(coverage(&pool, spec.id).await.unwrap(), (0, 1));
        for id in ["note", "turn", "empty", "blank", "change"] {
            store(&pool, id, "h", spec.id, &[1.0, 0.0]).await.unwrap();
        }
        let hits = rank(&pool, spec, &[1.0, 0.0], 10, false).await.unwrap();
        let mut ids: Vec<&str> = hits.iter().map(|h| h.id.as_str()).collect();
        ids.sort_unstable();
        assert_eq!(ids, ["note"]);
    }

    #[test]
    fn select_keeps_hits_near_the_best() {
        let hits = vec![
            Hit {
                id: "a".into(),
                score: 0.85,
            },
            Hit {
                id: "b".into(),
                score: 0.90,
            },
            Hit {
                id: "c".into(),
                score: 0.70,
            },
        ];
        let kept = select(hits, 5);
        assert_eq!(
            kept.iter().map(|h| h.id.as_str()).collect::<Vec<_>>(),
            ["b", "a"]
        );
    }

    #[test]
    fn fusion_puts_a_hit_found_both_ways_first() {
        // Lexical: x, lock. Semantic: lock, y (y added after the lexical ones).
        let mut matches = vec![row("x"), row("lock"), row("y")];
        let hits = vec![
            Hit {
                id: "lock".into(),
                score: 0.9,
            },
            Hit {
                id: "y".into(),
                score: 0.85,
            },
        ];
        fuse_ranked(&mut matches, &hits, 2);
        let order: Vec<&str> = matches.iter().map(|m| m.memory.id.as_str()).collect();
        assert_eq!(order[0], "lock");
        assert!(matches[0]
            .why
            .as_ref()
            .unwrap()
            .signals
            .contains(&"semantic".to_string()));
    }

    fn background(scores: &[f32]) -> Background {
        let mut b = Background::default();
        for s in scores {
            b.add(*s);
        }
        b
    }

    #[test]
    fn a_query_about_nothing_in_the_vault_keeps_no_hit() {
        // "kafka" on 2026-12-13: every memory between 0.74 and 0.83.
        let scores: Vec<f32> = (0..200).map(|i| 0.74 + (i % 10) as f32 * 0.01).collect();
        let b = background(&scores);
        assert!(0.83 < b.standout_floor(), "floor {}", b.standout_floor());
    }

    #[test]
    fn a_memory_that_is_about_the_query_stands_out() {
        let mut scores: Vec<f32> = (0..200).map(|i| 0.74 + (i % 10) as f32 * 0.01).collect();
        scores.push(0.93);
        let b = background(&scores);
        assert!(0.93 >= b.standout_floor(), "floor {}", b.standout_floor());
        assert!(0.83 < b.standout_floor());
    }

    #[test]
    fn a_small_vault_has_no_standout_gate() {
        let b = background(&[0.8, 0.81, 0.82]);
        assert_eq!(b.standout_floor(), 0.0);
    }

    #[test]
    fn content_hash_changes_with_the_text() {
        assert_ne!(content_hash("a", "b"), content_hash("a", "c"));
        assert_eq!(content_hash("a", "b"), content_hash("a", "b"));
        assert_eq!(passage("t", &"x".repeat(5000)).chars().count(), MAX_CHARS);
    }
}
