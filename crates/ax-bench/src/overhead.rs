//! Disabled-feature overhead (P15.E, plan decision 5). Owned by round R06:
//! interleaved A/B runs within one process, same binary and seed, at 100k
//! rows and on the fixture. The P01 figures are indicative only (OD-38
//! answer 1). R01 fixes the toggles and the sample shape.
//!
//! Where the toggles act: both switch what `ax_memory::provider` does for
//! `ax_recall` (`route_recall`) and for preflight's memory retrieval
//! (`route_prompt_memories`), so the A/B times those two entry points with
//! a router built in process (`Router::from_config`), never the machine
//! configuration file, which every test of the process would share.
//!
//! - [`AbToggle::Routing`]: off is no router (today's path, as with no
//!   `memoryProviders`); on is `memoryProviders.enabled` with the default
//!   order (hybrid, lexical).
//! - [`AbToggle::LearnedMemory`]: both sides route; off has
//!   `providers.learned` false, on has it true with no model (no adapter
//!   exists, and routing never starts learned memory).
//!
//! One run is `repetitions` rounds of `pairs` interleaved pairs, after an
//! untimed warm-up call per side in each round. The pairs are
//! counterbalanced (F04): pair `p` of repetition `r` runs off then on when
//! `p + r` is even and on then off otherwise (ABBA within a repetition,
//! and the first side alternates between repetitions); the warm-up order
//! alternates the same way. [`AbSummary::order`] records the rule and
//! [`AbSummary::order_deltas`] the P95 delta per order, so an order effect
//! shows.
//! P50 and P95 come from `ax_training::evaluation::summarise_latency` (the
//! P08 contract, decision 7), per side, per repetition and overall; the
//! spread is the range of the per-repetition deltas.

use std::collections::HashMap;
use std::time::Instant;

use anyhow::anyhow;
use ax_memory::provider::{
    route_prompt_memories, route_recall, MemoryProvidersConfig, ResolvedProject,
    Router as MemoryRouter,
};
use ax_memory::{Depth, SearchRequest};
use ax_training::evaluation::{summarise_latency, LatencySummary};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

/// What an A/B run switches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AbToggle {
    /// Learned memory off vs on with no model.
    LearnedMemory,
    /// Provider routing off vs on.
    Routing,
}

impl AbToggle {
    pub const ALL: [AbToggle; 2] = [AbToggle::LearnedMemory, AbToggle::Routing];
}

/// Which side of an A/B pair a sample is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AbSide {
    Off,
    On,
}

/// One timed call of an interleaved A/B run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AbSample {
    pub toggle: AbToggle,
    pub side: AbSide,
    /// Position in the interleaved order (A, B, A, B, ...).
    pub sequence: u64,
    pub repetition: u32,
    pub latency_ms: f64,
}

/// The read an A/B run times.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AbRead {
    /// `ax_recall`'s retrieval: `route_recall` (free text, hot depth).
    Recall,
    /// Preflight's memory retrieval: `route_prompt_memories`.
    Preflight,
}

impl AbRead {
    pub const ALL: [AbRead; 2] = [AbRead::Recall, AbRead::Preflight];
}

/// Plan decision 7: five repetitions.
pub const DEFAULT_REPETITIONS: u32 = 5;
/// Pairs per repetition (so 20 samples per side per repetition).
pub const DEFAULT_PAIRS: usize = 20;
/// The scale of the plan's 100k-row measurement.
pub const ROWS_100K: usize = 100_000;

/// One A/B run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AbConfig {
    pub toggle: AbToggle,
    pub read: AbRead,
    /// Off/on pairs per repetition.
    pub pairs: usize,
    pub repetitions: u32,
    /// The recall query, or the preflight prompt.
    pub query: String,
    pub limit: usize,
}

impl AbConfig {
    pub fn new(toggle: AbToggle, read: AbRead) -> Self {
        Self {
            toggle,
            read,
            pairs: DEFAULT_PAIRS,
            repetitions: DEFAULT_REPETITIONS,
            query: "retry lock".into(),
            limit: 5,
        }
    }
}

/// The samples of one run, in the order they were taken.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AbRun {
    pub toggle: AbToggle,
    pub read: AbRead,
    pub samples: Vec<AbSample>,
}

/// The counterbalancing rule, recorded in [`AbSummary::order`].
pub const AB_ORDER: &str = "counterbalanced ABBA: pair p of repetition r is off,on when (p + r) \
                            is even, else on,off; warm-up order alternates per repetition";

/// The order of pair `pair` of `repetition` ([`AB_ORDER`]).
pub fn pair_sides(pair: usize, repetition: u32) -> [AbSide; 2] {
    if (pair + repetition as usize).is_multiple_of(2) {
        [AbSide::Off, AbSide::On]
    } else {
        [AbSide::On, AbSide::Off]
    }
}

/// The counterbalanced order of one repetition ([`AB_ORDER`]).
pub fn counterbalanced_sides(pairs: usize, repetition: u32) -> Vec<AbSide> {
    (0..pairs)
        .flat_map(|pair| pair_sides(pair, repetition))
        .collect()
}

/// The order of the first repetition: off, on, on, off, off, on, ...
pub fn interleaved_sides(pairs: usize) -> Vec<AbSide> {
    counterbalanced_sides(pairs, 0)
}

/// The provider configuration of one side, `None` for no router.
pub fn ab_providers_config(toggle: AbToggle, side: AbSide) -> Option<MemoryProvidersConfig> {
    let routed = MemoryProvidersConfig {
        enabled: true,
        ..MemoryProvidersConfig::default()
    };
    match (toggle, side) {
        (AbToggle::Routing, AbSide::Off) => None,
        (AbToggle::Routing, AbSide::On) => Some(routed),
        (AbToggle::LearnedMemory, AbSide::Off) => Some(routed),
        (AbToggle::LearnedMemory, AbSide::On) => {
            let mut config = routed;
            config.providers.learned = true;
            Some(config)
        }
    }
}

/// The router of one side for the project at `root` (`None`: routing off).
pub fn ab_router(toggle: AbToggle, side: AbSide, root: &std::path::Path) -> Option<MemoryRouter> {
    let resolved = ResolvedProject {
        replication_id: None,
        canonical_root: root.to_string_lossy().into_owned(),
    };
    ab_providers_config(toggle, side).and_then(|config| MemoryRouter::from_config(config, resolved))
}

async fn call(
    pool: &SqlitePool,
    router: Option<&MemoryRouter>,
    read: AbRead,
    query: &str,
    limit: usize,
) -> anyhow::Result<()> {
    match read {
        AbRead::Recall => {
            let request = SearchRequest {
                query: query.to_string(),
                depth: Depth::Hot,
                limit,
                ..SearchRequest::default()
            };
            route_recall(router, pool, &request)
                .await
                .map_err(|e| anyhow!("recall: {e}"))?;
        }
        AbRead::Preflight => {
            route_prompt_memories(router, pool, query, &[], limit)
                .await
                .map_err(|e| anyhow!("preflight memories: {e}"))?;
        }
    }
    Ok(())
}

/// Run one interleaved A/B on `pool` (the project at `root`). Both
/// routers are built once, so a side keeps its executor across the run.
pub async fn run_ab(
    pool: &SqlitePool,
    root: &std::path::Path,
    config: &AbConfig,
) -> anyhow::Result<AbRun> {
    let off = ab_router(config.toggle, AbSide::Off, root);
    let on = ab_router(config.toggle, AbSide::On, root);
    if ab_providers_config(config.toggle, AbSide::On).is_some() && on.is_none() {
        anyhow::bail!("the on side of {:?} did not build a router", config.toggle);
    }
    let router = |side: AbSide| match side {
        AbSide::Off => off.as_ref(),
        AbSide::On => on.as_ref(),
    };
    let mut samples = Vec::with_capacity(config.pairs * 2 * config.repetitions as usize);
    let mut sequence = 0u64;
    for repetition in 0..config.repetitions {
        // Untimed warm-up of both sides, so a cold cache is charged to
        // neither; the first side alternates per repetition.
        for side in pair_sides(0, repetition) {
            call(pool, router(side), config.read, &config.query, config.limit).await?;
        }
        for side in counterbalanced_sides(config.pairs, repetition) {
            let start = Instant::now();
            call(pool, router(side), config.read, &config.query, config.limit).await?;
            let latency_ms = start.elapsed().as_secs_f64() * 1_000.0;
            samples.push(AbSample {
                toggle: config.toggle,
                side,
                sequence,
                repetition,
                latency_ms,
            });
            sequence += 1;
        }
    }
    Ok(AbRun {
        toggle: config.toggle,
        read: config.read,
        samples,
    })
}

/// Every toggle on every read, `pairs` × `repetitions` each.
pub async fn run_all(
    pool: &SqlitePool,
    root: &std::path::Path,
    pairs: usize,
    repetitions: u32,
) -> anyhow::Result<Vec<AbRun>> {
    let mut runs = Vec::new();
    for toggle in AbToggle::ALL {
        for read in AbRead::ALL {
            let config = AbConfig {
                pairs,
                repetitions,
                ..AbConfig::new(toggle, read)
            };
            runs.push(run_ab(pool, root, &config).await?);
        }
    }
    Ok(runs)
}

/// Whether `samples` are one interleaved run: sequence numbers strictly
/// increasing from 0 without gaps, one toggle, repetitions non-decreasing,
/// and each repetition made of consecutive pairs that hold one off and one
/// on sample, in either order (counterbalanced, F04).
pub fn is_interleaved(samples: &[AbSample]) -> bool {
    let Some(first) = samples.first() else {
        return false;
    };
    for (index, sample) in samples.iter().enumerate() {
        if sample.sequence != index as u64 || sample.toggle != first.toggle {
            return false;
        }
        if index > 0 && sample.repetition < samples[index - 1].repetition {
            return false;
        }
    }
    let mut start = 0;
    while start < samples.len() {
        let repetition = samples[start].repetition;
        let end = samples[start..]
            .iter()
            .position(|s| s.repetition != repetition)
            .map_or(samples.len(), |offset| start + offset);
        let block = &samples[start..end];
        if !block.len().is_multiple_of(2) {
            return false;
        }
        if !block.chunks(2).all(|pair| pair[0].side != pair[1].side) {
            return false;
        }
        start = end;
    }
    true
}

/// The P95 delta (on minus off) per pair order: what an order effect would
/// show as a difference between the two.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct OrderDeltas {
    /// Pairs that ran off first.
    pub off_first_pairs: u64,
    pub off_first_delta_p95_ms: Option<f64>,
    /// Pairs that ran on first.
    pub on_first_pairs: u64,
    pub on_first_delta_p95_ms: Option<f64>,
}

/// [`OrderDeltas`] of `samples` (pairs counted within each repetition).
pub fn order_deltas(samples: &[AbSample]) -> OrderDeltas {
    let mut off_first = (Vec::new(), Vec::new());
    let mut on_first = (Vec::new(), Vec::new());
    let mut pairs = (0u64, 0u64);
    let mut start = 0;
    while start < samples.len() {
        let repetition = samples[start].repetition;
        let end = samples[start..]
            .iter()
            .position(|s| s.repetition != repetition)
            .map_or(samples.len(), |offset| start + offset);
        for pair in samples[start..end].chunks(2) {
            let [a, b] = pair else { continue };
            if a.side == b.side {
                continue;
            }
            let (off, on) = if a.side == AbSide::Off {
                (a, b)
            } else {
                (b, a)
            };
            let target = if a.side == AbSide::Off {
                pairs.0 += 1;
                &mut off_first
            } else {
                pairs.1 += 1;
                &mut on_first
            };
            target.0.push(off.latency_ms);
            target.1.push(on.latency_ms);
        }
        start = end;
    }
    let delta = |(off, on): &(Vec<f64>, Vec<f64>)| {
        difference(summarise_latency(on).p95_ms, summarise_latency(off).p95_ms)
    };
    OrderDeltas {
        off_first_pairs: pairs.0,
        off_first_delta_p95_ms: delta(&off_first),
        on_first_pairs: pairs.1,
        on_first_delta_p95_ms: delta(&on_first),
    }
}

/// One repetition's sides.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RepetitionSummary {
    pub repetition: u32,
    pub off: LatencySummary,
    pub on: LatencySummary,
    /// `on.p50_ms - off.p50_ms`.
    pub delta_p50_ms: Option<f64>,
    /// `on.p95_ms - off.p95_ms`.
    pub delta_p95_ms: Option<f64>,
}

/// The range of a statistic over the repetitions.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Spread {
    pub min: Option<f64>,
    pub max: Option<f64>,
    /// `max - min`.
    pub range: Option<f64>,
}

impl Spread {
    pub fn of(values: impl IntoIterator<Item = Option<f64>>) -> Self {
        let values: Vec<f64> = values
            .into_iter()
            .flatten()
            .filter(|v| v.is_finite())
            .collect();
        let min = values.iter().copied().reduce(f64::min);
        let max = values.iter().copied().reduce(f64::max);
        Self {
            min,
            max,
            range: max.zip(min).map(|(max, min)| max - min),
        }
    }
}

/// P50/P95 per side and the spread over repetitions of one run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AbSummary {
    pub toggle: AbToggle,
    pub read: AbRead,
    pub interleaved: bool,
    /// All samples of a side, every repetition pooled.
    pub off: LatencySummary,
    pub on: LatencySummary,
    pub delta_p50_ms: Option<f64>,
    pub delta_p95_ms: Option<f64>,
    pub repetitions: Vec<RepetitionSummary>,
    /// Range of the per-repetition P50 and P95 deltas.
    pub delta_p50_spread: Spread,
    pub delta_p95_spread: Spread,
    /// Range of each side's per-repetition P95.
    pub off_p95_spread: Spread,
    pub on_p95_spread: Spread,
    /// The order rule ([`AB_ORDER`]).
    #[serde(default)]
    pub order: String,
    /// The P95 delta per pair order.
    #[serde(default)]
    pub order_deltas: OrderDeltas,
}

fn difference(on: Option<f64>, off: Option<f64>) -> Option<f64> {
    Some(on? - off?)
}

fn side_latencies<'a>(samples: impl Iterator<Item = &'a AbSample>, side: AbSide) -> Vec<f64> {
    samples
        .filter(|sample| sample.side == side)
        .map(|sample| sample.latency_ms)
        .collect()
}

/// Summarise one run.
pub fn summarise(run: &AbRun) -> AbSummary {
    let off = summarise_latency(&side_latencies(run.samples.iter(), AbSide::Off));
    let on = summarise_latency(&side_latencies(run.samples.iter(), AbSide::On));
    let mut by_repetition: HashMap<u32, Vec<&AbSample>> = HashMap::new();
    for sample in &run.samples {
        by_repetition
            .entry(sample.repetition)
            .or_default()
            .push(sample);
    }
    let mut repetitions: Vec<RepetitionSummary> = by_repetition
        .into_iter()
        .map(|(repetition, samples)| {
            let off = summarise_latency(&side_latencies(samples.iter().copied(), AbSide::Off));
            let on = summarise_latency(&side_latencies(samples.iter().copied(), AbSide::On));
            RepetitionSummary {
                repetition,
                delta_p50_ms: difference(on.p50_ms, off.p50_ms),
                delta_p95_ms: difference(on.p95_ms, off.p95_ms),
                off,
                on,
            }
        })
        .collect();
    repetitions.sort_by_key(|summary| summary.repetition);
    AbSummary {
        toggle: run.toggle,
        read: run.read,
        interleaved: is_interleaved(&run.samples),
        delta_p50_ms: difference(on.p50_ms, off.p50_ms),
        delta_p95_ms: difference(on.p95_ms, off.p95_ms),
        delta_p50_spread: Spread::of(repetitions.iter().map(|r| r.delta_p50_ms)),
        delta_p95_spread: Spread::of(repetitions.iter().map(|r| r.delta_p95_ms)),
        off_p95_spread: Spread::of(repetitions.iter().map(|r| r.off.p95_ms)),
        on_p95_spread: Spread::of(repetitions.iter().map(|r| r.on.p95_ms)),
        order: AB_ORDER.to_string(),
        order_deltas: order_deltas(&run.samples),
        off,
        on,
        repetitions,
    }
}

// ---------------------------------------------------------------------------
// The 100k-row store
// ---------------------------------------------------------------------------

const WORDS: [&str; 20] = [
    "retention",
    "ledger",
    "cache",
    "queue",
    "rounding",
    "billing",
    "session",
    "index",
    "upgrade",
    "policy",
    "rollback",
    "latency",
    "webhook",
    "tenant",
    "invoice",
    "schema",
    "token",
    "replica",
    "backup",
    "migration",
];

/// The columns a seeded row gets its own value for, bound as `?1`..`?4`.
const REPLACED: [&str; 4] = ["id", "title", "body", "embedding"];

fn topic(i: usize) -> String {
    format!(
        "{} {} {}",
        WORDS[i % 20],
        WORDS[(i / 20) % 20],
        WORDS[(i / 400) % 20]
    )
}

/// Seed `rows` hot memories into `pool`, as `ax-memory`'s `brain_scale.rs`
/// does for archived ones: one template row written through
/// `ax_memory::remember`, then `rows` copies of it in a few transactions,
/// each with its own id (`bench-row-<i>`), title, body and embedding (one
/// embedding per topic, 8,000 topics). The full-text index follows through
/// the table's triggers. Deterministic: the same `rows` gives the same
/// store.
pub async fn seed_rows(pool: &SqlitePool, rows: usize) -> anyhow::Result<()> {
    let template = ax_memory::remember(
        pool,
        ax_memory::RememberInput {
            title: "Scale template".into(),
            body: "Template row cloned for the overhead benchmark.".into(),
            kind: Some("decision".into()),
            source: Some("ax-bench".into()),
            ..Default::default()
        },
    )
    .await
    .map_err(|e| anyhow!("template row: {e}"))?;
    let columns: Vec<String> = sqlx::query_scalar("SELECT name FROM pragma_table_info('memories')")
        .fetch_all(pool)
        .await?;
    let selected: Vec<String> = columns
        .iter()
        .map(|column| match REPLACED.iter().position(|r| r == column) {
            Some(slot) => format!("?{}", slot + 1),
            None => column.clone(),
        })
        .collect();
    let insert = format!(
        "INSERT INTO memories ({}) SELECT {} FROM memories WHERE id = ?5",
        columns.join(", "),
        selected.join(", ")
    );
    let mut embeddings: HashMap<String, Vec<u8>> = HashMap::new();
    let mut tx = pool.begin().await?;
    for i in 0..rows {
        let topic = topic(i);
        let blob = embeddings
            .entry(topic.clone())
            .or_insert_with(|| {
                let (vector, _) = ax_memory::embed::embed_labeled(&format!("{topic}\n{topic}"));
                ax_memory::embed::embedding_to_blob(&vector)
            })
            .clone();
        sqlx::query(sqlx::AssertSqlSafe(insert.as_str()))
            .bind(format!("bench-row-{i}"))
            .bind(format!("Note {i} on {topic}"))
            .bind(format!("Decision about {topic} for row {i}."))
            .bind(blob)
            .bind(&template.id)
            .execute(&mut *tx)
            .await?;
        if (i + 1) % 50_000 == 0 {
            tx.commit().await?;
            tx = pool.begin().await?;
        }
    }
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn memory_pool() -> (tempfile::TempDir, ax_db::Database) {
        let dir = tempfile::tempdir().unwrap();
        let ax_dir = dir.path().join(".ax");
        std::fs::create_dir_all(&ax_dir).unwrap();
        let db = ax_db::Database::open(&ax_dir.join("ax.db")).await.unwrap();
        for (title, body) in [
            (
                "Retry locked database writes",
                "Wrap every write in retry_locked so a busy lock does not fail the turn.",
            ),
            (
                "Lock order for the vault",
                "Take the vault lock before the index lock to avoid a retry storm.",
            ),
        ] {
            ax_memory::remember(
                db.pool(),
                ax_memory::RememberInput {
                    title: title.into(),
                    body: body.into(),
                    kind: Some("decision".into()),
                    source: Some("ax-bench".into()),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        }
        (dir, db)
    }

    fn sample(side: AbSide, sequence: u64, repetition: u32) -> AbSample {
        AbSample {
            toggle: AbToggle::Routing,
            side,
            sequence,
            repetition,
            latency_ms: 1.0,
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn ab_runs_are_interleaved() {
        let (dir, db) = memory_pool().await;
        let runs = run_all(db.pool(), dir.path(), 3, 2).await.unwrap();
        assert_eq!(runs.len(), 4, "two toggles on two reads");
        for run in &runs {
            assert_eq!(run.samples.len(), 12, "{run:?}");
            assert!(is_interleaved(&run.samples), "{run:?}");
            // Counterbalanced: ABBA within the first repetition, and the
            // second repetition starts on the other side.
            let sides: Vec<AbSide> = run.samples.iter().take(4).map(|s| s.side).collect();
            assert_eq!(sides, [AbSide::Off, AbSide::On, AbSide::On, AbSide::Off]);
            assert_eq!(run.samples[6].repetition, 1);
            assert_eq!(run.samples[6].side, AbSide::On);
            let summary = summarise(run);
            assert!(summary.interleaved);
            assert_eq!(summary.order, AB_ORDER);
            assert_eq!(
                summary.order_deltas.off_first_pairs + summary.order_deltas.on_first_pairs,
                6
            );
            assert_eq!(summary.order_deltas.off_first_pairs, 3);
            assert_eq!(summary.off.samples, 6);
            assert_eq!(summary.on.samples, 6);
            assert_eq!(summary.repetitions.len(), 2);
            assert!(summary.off.p50_ms.is_some() && summary.on.p95_ms.is_some());
            assert!(summary.delta_p95_spread.range.is_some_and(|r| r >= 0.0));
        }

        // Blocks of one side, a gap, or a run ending on off are not interleaved.
        let blocked = [
            sample(AbSide::Off, 0, 0),
            sample(AbSide::Off, 1, 0),
            sample(AbSide::On, 2, 0),
            sample(AbSide::On, 3, 0),
        ];
        assert!(!is_interleaved(&blocked));
        let gap = [sample(AbSide::Off, 0, 0), sample(AbSide::On, 2, 0)];
        assert!(!is_interleaved(&gap));
        let open = [
            sample(AbSide::Off, 0, 0),
            sample(AbSide::On, 1, 0),
            sample(AbSide::Off, 2, 0),
        ];
        assert!(!is_interleaved(&open));
        assert!(!is_interleaved(&[]));
        // Both pair orders are interleaved.
        let abba = [
            sample(AbSide::Off, 0, 0),
            sample(AbSide::On, 1, 0),
            sample(AbSide::On, 2, 0),
            sample(AbSide::Off, 3, 0),
            sample(AbSide::On, 4, 1),
            sample(AbSide::Off, 5, 1),
        ];
        assert!(is_interleaved(&abba));
        assert_eq!(
            counterbalanced_sides(2, 1),
            [AbSide::On, AbSide::Off, AbSide::Off, AbSide::On]
        );
    }

    #[test]
    fn the_toggles_switch_what_the_plan_says() {
        assert!(ab_providers_config(AbToggle::Routing, AbSide::Off).is_none());
        let on = ab_providers_config(AbToggle::Routing, AbSide::On).unwrap();
        assert!(on.enabled && !on.providers.learned);
        let off = ab_providers_config(AbToggle::LearnedMemory, AbSide::Off).unwrap();
        let on = ab_providers_config(AbToggle::LearnedMemory, AbSide::On).unwrap();
        assert!(off.enabled && on.enabled);
        assert!(!off.providers.learned && on.providers.learned);
    }

    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "seeds 100,000 rows; run in release with --ignored"]
    async fn overhead_at_100k_rows() {
        let (dir, db) = memory_pool().await;
        seed_rows(db.pool(), ROWS_100K).await.unwrap();
        let runs = run_all(db.pool(), dir.path(), DEFAULT_PAIRS, DEFAULT_REPETITIONS)
            .await
            .unwrap();
        for run in &runs {
            let summary = summarise(run);
            assert!(summary.interleaved);
            println!("{}", serde_json::to_string(&summary).unwrap());
        }
    }
}
