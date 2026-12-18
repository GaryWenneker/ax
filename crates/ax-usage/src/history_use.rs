//! How often, and how recently, an item of the history was consulted.
//!
//! Every time a memory, a conversation, a session, a turn or a feature is
//! returned by a search, a recall or the pre-flight, [`record_use`] counts it in
//! `ax_history_use` (central usage database, one row per project, kind and id).
//! [`use_weight`] turns that into a factor for ranking: an item that was not
//! consulted for a long time weighs less, one that is consulted often a little
//! more. [`cleanup_suggestions`] lists what has not been consulted for a long
//! time; nothing is ever removed here. The owner confirms a removal in AX Admin.

use std::collections::HashMap;
use std::path::Path;

use serde::Serialize;
use sqlx::SqlitePool;

/// The table, created with the rest of the usage schema (see `store.rs`).
pub(crate) const HISTORY_USE_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS ax_history_use (
  project_id TEXT NOT NULL,
  kind TEXT NOT NULL,
  item_id TEXT NOT NULL,
  uses INTEGER NOT NULL DEFAULT 0,
  first_used_ms INTEGER NOT NULL,
  last_used_ms INTEGER NOT NULL,
  last_via TEXT,
  PRIMARY KEY (project_id, kind, item_id)
);
CREATE INDEX IF NOT EXISTS idx_ax_history_use_last
  ON ax_history_use(project_id, kind, last_used_ms)
";

/// What was consulted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum UseKind {
    Memory,
    Conversation,
    Session,
    Turn,
    /// A tool or other function of ax.
    Feature,
}

impl UseKind {
    pub fn as_str(self) -> &'static str {
        match self {
            UseKind::Memory => "memory",
            UseKind::Conversation => "conversation",
            UseKind::Session => "session",
            UseKind::Turn => "turn",
            UseKind::Feature => "feature",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "memory" => UseKind::Memory,
            "conversation" => UseKind::Conversation,
            "session" => UseKind::Session,
            "turn" => UseKind::Turn,
            "feature" => UseKind::Feature,
            _ => return None,
        })
    }
}

/// Where it was consulted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UseVia {
    Search,
    Recall,
    Preflight,
}

impl UseVia {
    pub fn as_str(self) -> &'static str {
        match self {
            UseVia::Search => "search",
            UseVia::Recall => "recall",
            UseVia::Preflight => "preflight",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UseStat {
    pub uses: i64,
    pub first_used_ms: i64,
    pub last_used_ms: i64,
}

const DAY_MS: f64 = 86_400_000.0;

/// After this many idle days an item has lost half of what it can lose.
pub const IDLE_HALF_LIFE_DAYS: f64 = 90.0;
/// The lowest weight: an item never consulted for years keeps 60%.
pub const MIN_WEIGHT: f64 = 0.6;
/// The most frequent use adds at most 15%.
pub const MAX_USE_BONUS: f64 = 0.15;
/// Suggested for removal after this many days without being consulted.
pub const DEFAULT_IDLE_DAYS: i64 = 180;

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// A stored time in milliseconds: most memory rows hold seconds.
pub fn as_ms(time: i64) -> i64 {
    if time > 0 && time < 100_000_000_000 {
        time * 1000
    } else {
        time
    }
}

/// When the item was last consulted, or made when it never was.
fn last_touch(stat: Option<&UseStat>, created: i64) -> i64 {
    stat.map_or(as_ms(created), |s| s.last_used_ms.max(as_ms(created)))
}

/// Whole days since the item was last consulted (or made).
pub fn idle_days(stat: Option<&UseStat>, created: i64, now: i64) -> i64 {
    ((now - last_touch(stat, created)).max(0) as f64 / DAY_MS).floor() as i64
}

/// The factor a ranking score is multiplied by: between [`MIN_WEIGHT`] and
/// `1 + MAX_USE_BONUS`. Recency halves the distance to the floor every
/// [`IDLE_HALF_LIFE_DAYS`]; frequent use adds a small, capped bonus.
pub fn use_weight(stat: Option<&UseStat>, created: i64, now: i64) -> f64 {
    let idle = (now - last_touch(stat, created)).max(0) as f64 / DAY_MS;
    let recency = MIN_WEIGHT + (1.0 - MIN_WEIGHT) * 0.5f64.powf(idle / IDLE_HALF_LIFE_DAYS);
    let uses = stat.map_or(0, |s| s.uses).max(0) as f64;
    let bonus = (0.05 * (1.0 + uses).ln()).min(MAX_USE_BONUS);
    recency * (1.0 + bonus)
}

/// Count one use of each id, now.
pub async fn record_use_in(
    pool: &SqlitePool,
    project_id: &str,
    kind: UseKind,
    ids: &[String],
    via: UseVia,
    now: i64,
) -> Result<(), sqlx::Error> {
    if ids.is_empty() {
        return Ok(());
    }
    let mut tx = pool.begin().await?;
    let mut seen = std::collections::HashSet::new();
    for id in ids.iter().filter(|id| !id.is_empty()) {
        if !seen.insert(id.as_str()) {
            continue;
        }
        sqlx::query(
            "INSERT INTO ax_history_use (project_id, kind, item_id, uses, first_used_ms, last_used_ms, last_via)
             VALUES (?1, ?2, ?3, 1, ?4, ?4, ?5)
             ON CONFLICT(project_id, kind, item_id) DO UPDATE SET
               uses = uses + 1,
               last_used_ms = MAX(last_used_ms, excluded.last_used_ms),
               last_via = excluded.last_via",
        )
        .bind(project_id)
        .bind(kind.as_str())
        .bind(id)
        .bind(now)
        .bind(via.as_str())
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await
}

/// [`record_use_in`] on the shared usage database. Best effort: counting a use
/// never fails the search or recall that made it.
pub async fn record_use(root: &Path, kind: UseKind, ids: &[String], via: UseVia) {
    if ids.is_empty() {
        return;
    }
    let Ok(pool) = crate::project_store::open_project_pool(root).await else {
        return;
    };
    let project = crate::project_scope(root);
    if let Err(error) = record_use_in(&pool, &project, kind, ids, via, now_ms()).await {
        tracing::debug!(%error, "history use not recorded");
    }
}

/// The use of each id that was ever consulted.
pub async fn use_stats_in(
    pool: &SqlitePool,
    project_id: &str,
    kind: UseKind,
    ids: &[String],
) -> Result<HashMap<String, UseStat>, sqlx::Error> {
    let mut out = HashMap::new();
    for chunk in ids.chunks(400) {
        if chunk.is_empty() {
            continue;
        }
        let marks = vec!["?"; chunk.len()].join(",");
        let sql = format!(
            "SELECT item_id, uses, first_used_ms, last_used_ms FROM ax_history_use
             WHERE project_id = ? AND kind = ? AND item_id IN ({marks})"
        );
        let mut query = sqlx::query_as::<_, (String, i64, i64, i64)>(sqlx::AssertSqlSafe(sql))
            .bind(project_id)
            .bind(kind.as_str());
        for id in chunk {
            query = query.bind(id);
        }
        for (id, uses, first_used_ms, last_used_ms) in query.fetch_all(pool).await? {
            out.insert(
                id,
                UseStat {
                    uses,
                    first_used_ms,
                    last_used_ms,
                },
            );
        }
    }
    Ok(out)
}

/// Forget the use of an item that was removed.
pub async fn forget_use_in(
    pool: &SqlitePool,
    project_id: &str,
    kind: UseKind,
    id: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM ax_history_use WHERE project_id = ? AND kind = ? AND item_id = ?")
        .bind(project_id)
        .bind(kind.as_str())
        .bind(id)
        .execute(pool)
        .await
        .map(|_| ())
}

/// [`forget_use_in`] on the shared usage database, best effort.
pub async fn forget_use(root: &Path, kind: UseKind, id: &str) {
    if let Ok(pool) = crate::project_store::open_project_pool(root).await {
        let _ = forget_use_in(&pool, &crate::project_scope(root), kind, id).await;
    }
}

/// Re-rank recalled memories: each score is multiplied by its [`use_weight`].
/// The order of equal scores is kept. Returns the weight of each memory id.
pub async fn weigh_memory_matches(
    root: &Path,
    matches: &mut [ax_memory::MemoryMatch],
) -> HashMap<String, f64> {
    if matches.is_empty() {
        return HashMap::new();
    }
    let ids: Vec<String> = matches.iter().map(|m| m.memory.id.clone()).collect();
    let stats = match crate::project_store::open_project_pool(root).await {
        Ok(pool) => use_stats_in(&pool, &crate::project_scope(root), UseKind::Memory, &ids)
            .await
            .unwrap_or_default(),
        Err(_) => HashMap::new(),
    };
    weigh_with(matches, &stats, now_ms())
}

/// The pure part of [`weigh_memory_matches`].
pub fn weigh_with(
    matches: &mut [ax_memory::MemoryMatch],
    stats: &HashMap<String, UseStat>,
    now: i64,
) -> HashMap<String, f64> {
    let mut weights = HashMap::new();
    for m in matches.iter_mut() {
        let weight = use_weight(stats.get(&m.memory.id), m.memory.created_at, now);
        m.score *= weight;
        weights.insert(m.memory.id.clone(), weight);
    }
    matches.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    fuller_match_first(matches);
    ax_memory::later_turn_first(matches);
    weights
}

/// Use never outweighs the words: a match directly below one that holds fewer
/// of the query's words moves above it when the two scores are within what the
/// use weight can add. "benchmark the pulley helper" listed a note that held
/// only "helper", consulted often, above the turn that held every word.
fn fuller_match_first(matches: &mut [ax_memory::MemoryMatch]) {
    let terms = |m: &ax_memory::MemoryMatch| m.why.as_ref().map(|w| w.matched_terms.len());
    // Each match rises past every neighbour it out-holds, not only the first:
    // two much-used notes above the turn left it second after one step.
    for i in 1..matches.len() {
        let mut at = i;
        while at > 0 {
            let (upper, lower) = (&matches[at - 1], &matches[at]);
            let (Some(held_upper), Some(held_lower)) = (terms(upper), terms(lower)) else {
                break;
            };
            let near =
                upper.score > 0.0 && upper.score - lower.score <= MAX_USE_BONUS * upper.score;
            if held_lower <= held_upper || !near {
                break;
            }
            matches.swap(at - 1, at);
            at -= 1;
        }
    }
}

/// An item the caller holds, with when it was made.
#[derive(Debug, Clone)]
pub struct CleanupCandidate {
    pub id: String,
    pub title: String,
    pub created: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupSuggestion {
    pub id: String,
    pub title: String,
    pub kind: UseKind,
    pub created_ms: i64,
    pub uses: i64,
    pub last_used_ms: Option<i64>,
    pub idle_days: i64,
    pub weight: f64,
}

/// The candidates not consulted for at least `min_idle_days`, longest idle
/// first. A suggestion only: nothing is removed.
pub async fn cleanup_suggestions_in(
    pool: &SqlitePool,
    project_id: &str,
    kind: UseKind,
    candidates: &[CleanupCandidate],
    now: i64,
    min_idle_days: i64,
    limit: usize,
) -> Result<Vec<CleanupSuggestion>, sqlx::Error> {
    let ids: Vec<String> = candidates.iter().map(|c| c.id.clone()).collect();
    let stats = use_stats_in(pool, project_id, kind, &ids).await?;
    Ok(suggest(kind, candidates, &stats, now, min_idle_days, limit))
}

/// [`cleanup_suggestions_in`] on the shared usage database.
pub async fn cleanup_suggestions(
    root: &Path,
    kind: UseKind,
    candidates: &[CleanupCandidate],
    min_idle_days: i64,
    limit: usize,
) -> Result<Vec<CleanupSuggestion>, String> {
    let pool = crate::project_store::open_project_pool(root)
        .await
        .map_err(|e| e.to_string())?;
    cleanup_suggestions_in(
        &pool,
        &crate::project_scope(root),
        kind,
        candidates,
        now_ms(),
        min_idle_days,
        limit,
    )
    .await
    .map_err(|e| e.to_string())
}

fn suggest(
    kind: UseKind,
    candidates: &[CleanupCandidate],
    stats: &HashMap<String, UseStat>,
    now: i64,
    min_idle_days: i64,
    limit: usize,
) -> Vec<CleanupSuggestion> {
    let mut out: Vec<CleanupSuggestion> = candidates
        .iter()
        .filter_map(|c| {
            let stat = stats.get(&c.id);
            let idle = idle_days(stat, c.created, now);
            (idle >= min_idle_days).then(|| CleanupSuggestion {
                id: c.id.clone(),
                title: c.title.clone(),
                kind,
                created_ms: as_ms(c.created),
                uses: stat.map_or(0, |s| s.uses),
                last_used_ms: stat.map(|s| s.last_used_ms),
                idle_days: idle,
                weight: use_weight(stat, c.created, now),
            })
        })
        .collect();
    out.sort_by(|a, b| {
        b.idle_days
            .cmp(&a.idle_days)
            .then(a.uses.cmp(&b.uses))
            .then(a.id.cmp(&b.id))
    });
    out.truncate(limit);
    out
}

/// Count each recalled memory (and turn) as used once, now.
pub async fn record_recalled(root: &Path, matches: &[ax_memory::MemoryMatch]) {
    let (turns, memories): (Vec<_>, Vec<_>) = matches.iter().partition(|m| m.memory.kind == "turn");
    let ids = |list: Vec<&ax_memory::MemoryMatch>| -> Vec<String> {
        list.into_iter().map(|m| m.memory.id.clone()).collect()
    };
    record_use(root, UseKind::Memory, &ids(memories), UseVia::Recall).await;
    record_use(root, UseKind::Turn, &ids(turns), UseVia::Recall).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000_000;
    const DAY: i64 = 86_400_000;

    async fn pool() -> (tempfile::TempDir, SqlitePool) {
        let dir = tempfile::tempdir().unwrap();
        let pool = crate::store::open_pool_at(&dir.path().join("usage.db"))
            .await
            .unwrap();
        (dir, pool)
    }

    fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[tokio::test]
    async fn each_use_is_counted_once_per_call_and_keeps_its_first_time() {
        let (_dir, pool) = pool().await;
        record_use_in(
            &pool,
            "p",
            UseKind::Memory,
            &ids(&["a", "b", "a"]),
            UseVia::Recall,
            NOW - 10 * DAY,
        )
        .await
        .unwrap();
        record_use_in(
            &pool,
            "p",
            UseKind::Memory,
            &ids(&["a"]),
            UseVia::Search,
            NOW,
        )
        .await
        .unwrap();
        // Another project and another kind are apart.
        record_use_in(
            &pool,
            "q",
            UseKind::Memory,
            &ids(&["a"]),
            UseVia::Recall,
            NOW,
        )
        .await
        .unwrap();
        record_use_in(
            &pool,
            "p",
            UseKind::Turn,
            &ids(&["a"]),
            UseVia::Preflight,
            NOW,
        )
        .await
        .unwrap();
        let stats = use_stats_in(&pool, "p", UseKind::Memory, &ids(&["a", "b", "c"]))
            .await
            .unwrap();
        assert_eq!(
            stats["a"],
            UseStat {
                uses: 2,
                first_used_ms: NOW - 10 * DAY,
                last_used_ms: NOW
            }
        );
        assert_eq!(stats["b"].uses, 1);
        assert!(!stats.contains_key("c"));
        let via: (String,) = sqlx::query_as(
            "SELECT last_via FROM ax_history_use WHERE project_id = 'p' AND kind = 'memory' AND item_id = 'a'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(via.0, "search");

        forget_use_in(&pool, "p", UseKind::Memory, "a")
            .await
            .unwrap();
        let after = use_stats_in(&pool, "p", UseKind::Memory, &ids(&["a"]))
            .await
            .unwrap();
        assert!(after.is_empty());
    }

    #[test]
    fn long_unconsulted_items_weigh_less_and_frequent_ones_a_little_more() {
        let fresh = use_weight(None, NOW, NOW);
        assert!((fresh - 1.0).abs() < 1e-9);
        let half = use_weight(None, NOW - 90 * DAY, NOW);
        assert!((half - (MIN_WEIGHT + (1.0 - MIN_WEIGHT) / 2.0)).abs() < 1e-9);
        let ancient = use_weight(None, NOW - 3650 * DAY, NOW);
        assert!((MIN_WEIGHT..MIN_WEIGHT + 0.01).contains(&ancient));
        // An old memory consulted yesterday is as fresh as a new one.
        let used = UseStat {
            uses: 1,
            first_used_ms: NOW - DAY,
            last_used_ms: NOW - DAY,
        };
        assert!(use_weight(Some(&used), NOW - 3650 * DAY, NOW) > 0.99);
        // Use adds a capped bonus.
        let busy = UseStat {
            uses: 10_000,
            first_used_ms: NOW,
            last_used_ms: NOW,
        };
        let w = use_weight(Some(&busy), NOW, NOW);
        assert!((w - (1.0 + MAX_USE_BONUS)).abs() < 1e-9);
        // Seconds and milliseconds are both understood.
        assert_eq!(idle_days(None, (NOW - 200 * DAY) / 1000, NOW), 200);
    }

    fn matched(id: &str, score: f64, created: i64) -> ax_memory::MemoryMatch {
        let mut m: ax_memory::MemoryMatch = serde_json::from_value(serde_json::json!({
            "id": id, "kind": "note", "title": id, "body": "", "tags": [], "files": [],
            "confidence": 1.0, "source": "mcp", "created_at": created, "updated_at": created,
            "enabled": true, "tier": "t2", "score": 0.0
        }))
        .unwrap();
        m.score = score;
        m
    }

    #[test]
    fn a_recall_ranks_a_long_unconsulted_memory_below_an_equal_used_one() {
        let mut matches = vec![
            matched("stale", 1.0, NOW / 1000 - 400 * 86_400),
            matched("used", 0.9, NOW / 1000 - 400 * 86_400),
        ];
        let mut stats = HashMap::new();
        stats.insert(
            "used".to_string(),
            UseStat {
                uses: 5,
                first_used_ms: NOW - 300 * DAY,
                last_used_ms: NOW - DAY,
            },
        );
        let weights = weigh_with(&mut matches, &stats, NOW);
        assert_eq!(matches[0].memory.id, "used");
        assert!(weights["stale"] < 0.7, "{weights:?}");
        // A strong match still beats a weak one, whatever its use.
        let mut strong = vec![
            matched("strong", 5.0, NOW / 1000 - 400 * 86_400),
            matched("used", 0.9, NOW / 1000),
        ];
        weigh_with(&mut strong, &stats, NOW);
        assert_eq!(strong[0].memory.id, "strong");
    }

    #[test]
    fn a_later_turn_that_matches_about_equally_comes_before_the_earlier_one() {
        let turn = |id: &str, score: f64, created: i64| {
            let mut m = matched(id, score, created);
            m.memory.kind = "turn".into();
            m
        };
        let now = NOW / 1000;
        // "What is the export timeout?" and its later correction.
        let mut matches = vec![
            turn("first", 1.233, now - 30),
            turn("correction", 1.213, now),
        ];
        weigh_with(&mut matches, &HashMap::new(), NOW);
        assert_eq!(matches[0].memory.id, "correction");
        assert_eq!(matches[1].memory.id, "first");
        // A clearly better match stays first, and so does a note.
        let mut clear = vec![turn("first", 1.5, now - 30), turn("later", 1.2, now)];
        weigh_with(&mut clear, &HashMap::new(), NOW);
        assert_eq!(clear[0].memory.id, "first");
        let mut notes = vec![
            matched("first", 1.233, now - 30),
            matched("later", 1.213, now),
        ];
        weigh_with(&mut notes, &HashMap::new(), NOW);
        assert_eq!(notes[0].memory.id, "first");
    }

    #[test]
    fn a_match_holding_more_of_the_query_comes_before_a_much_used_one() {
        let held = |id: &str, score: f64, terms: &[&str]| {
            let mut m = matched(id, score, NOW / 1000);
            m.why = Some(ax_memory::WhyRecalled {
                matched_terms: terms.iter().map(|t| t.to_string()).collect(),
                ..Default::default()
            });
            m
        };
        let mut stats = HashMap::new();
        stats.insert(
            "note".to_string(),
            UseStat {
                uses: 500,
                first_used_ms: NOW - DAY,
                last_used_ms: NOW,
            },
        );
        let mut matches = vec![
            held("note", 1.10, &["helper"]),
            held("turn", 1.21, &["benchmark", "pulley", "helper"]),
        ];
        weigh_with(&mut matches, &stats, NOW);
        assert_eq!(matches[0].memory.id, "turn");
        // Two such notes above it: it passes both.
        stats.insert(
            "note2".to_string(),
            UseStat {
                uses: 500,
                first_used_ms: NOW - DAY,
                last_used_ms: NOW,
            },
        );
        let mut two = vec![
            held("note", 1.12, &["helper"]),
            held("note2", 1.10, &["helper"]),
            held("turn", 1.21, &["benchmark", "pulley", "helper"]),
        ];
        weigh_with(&mut two, &stats, NOW);
        assert_eq!(two[0].memory.id, "turn");
        // A clearly stronger match keeps its place, with fewer words too.
        let mut strong = vec![
            held("note", 3.0, &["helper"]),
            held("turn", 1.21, &["benchmark", "pulley", "helper"]),
        ];
        weigh_with(&mut strong, &stats, NOW);
        assert_eq!(strong[0].memory.id, "note");
    }

    #[tokio::test]
    async fn cleanup_suggests_only_what_was_not_consulted_for_long_and_removes_nothing() {
        let (_dir, pool) = pool().await;
        let candidates = vec![
            CleanupCandidate {
                id: "new".into(),
                title: "New".into(),
                created: (NOW - 5 * DAY) / 1000,
            },
            CleanupCandidate {
                id: "old-used".into(),
                title: "Old, used".into(),
                created: (NOW - 400 * DAY) / 1000,
            },
            CleanupCandidate {
                id: "old".into(),
                title: "Old".into(),
                created: (NOW - 400 * DAY) / 1000,
            },
            CleanupCandidate {
                id: "older".into(),
                title: "Older".into(),
                created: (NOW - 900 * DAY) / 1000,
            },
        ];
        record_use_in(
            &pool,
            "p",
            UseKind::Memory,
            &ids(&["old-used"]),
            UseVia::Recall,
            NOW - 3 * DAY,
        )
        .await
        .unwrap();
        record_use_in(
            &pool,
            "p",
            UseKind::Memory,
            &ids(&["old"]),
            UseVia::Recall,
            NOW - 200 * DAY,
        )
        .await
        .unwrap();
        let got = cleanup_suggestions_in(
            &pool,
            "p",
            UseKind::Memory,
            &candidates,
            NOW,
            DEFAULT_IDLE_DAYS,
            10,
        )
        .await
        .unwrap();
        let order: Vec<&str> = got.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(order, ["older", "old"]);
        assert_eq!(got[1].uses, 1);
        assert_eq!(got[1].idle_days, 200);
        assert_eq!(got[0].last_used_ms, None);
        let limited = cleanup_suggestions_in(&pool, "p", UseKind::Memory, &candidates, NOW, 0, 1)
            .await
            .unwrap();
        assert_eq!(limited.len(), 1);
        let rows: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM ax_history_use")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(rows.0, 2);
    }
}
