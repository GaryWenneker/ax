use ax_memory::bench::{load_coding_fixture, score_coding, CodingFixture, CodingReport};
use ax_memory::embed::embed_text;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::{Duration, Instant};

pub(crate) const FAMILIES: [(&str, &str); 4] = [
    ("named_trigger", "top result is the named memory"),
    ("paraphrase", "a relevant memory in the top 3"),
    ("abstention", "nothing returned"),
    (
        "delivery_budget",
        "a relevant memory in the preflight memory block",
    ),
];

/// True when `neural-runtime` is on and the lexical challenger beats hash-v1
/// on the admission fixture (ADR 002): the coding fixture with its paraphrase
/// question replaced by the held-out set in
/// `benchmarks/memory/paraphrase-held-out.json`. Both sides are measured on
/// that fixture: hash-v1 through the memory bench in a temporary database, the
/// challenger in memory. Nothing is compared with a stored number.
///
/// The synonym table in `lexical.rs` was written for the coding fixture's own
/// paraphrase question, so that question is left out: admission says whether
/// the challenger answers paraphrases it was not tuned on. When it does not,
/// search, status, model_list and dispatch keep hash-v1.
///
/// Both fixtures are compiled in, so the answer is fixed for a build: it is
/// computed once per process and kept. A failed computation (for example a
/// temporary database error) answers "not admitted" for that call and is
/// retried on the next one.
///
/// The first computation scores a fixture in a database and blocks the
/// caller. Async code calls [`challenger_admitted_async`] instead.
pub fn challenger_admitted() -> bool {
    admitted_in(&ADMITTED, compute_challenger_admitted)
}

/// [`challenger_admitted`] for async callers: the first computation runs on
/// the blocking pool, so it never holds an async runtime thread.
pub async fn challenger_admitted_async() -> bool {
    admitted_off_runtime(&ADMITTED, compute_challenger_admitted).await
}

static ADMITTED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

/// Returns the cached admission, or computes it and caches only a computed
/// answer. An error answers false without being cached. Concurrent first
/// callers wait for one computation instead of each running their own.
fn admitted_in(
    cell: &std::sync::OnceLock<bool>,
    compute: impl FnOnce() -> Result<bool, String>,
) -> bool {
    static COMPUTING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    if let Some(admitted) = cell.get() {
        return *admitted;
    }
    let _computing = COMPUTING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(admitted) = cell.get() {
        return *admitted;
    }
    match compute() {
        Ok(admitted) => *cell.get_or_init(|| admitted),
        Err(_) => false,
    }
}

/// [`admitted_in`] with the computation on the blocking pool.
async fn admitted_off_runtime<F>(cell: &'static std::sync::OnceLock<bool>, compute: F) -> bool
where
    F: FnOnce() -> Result<bool, String> + Send + 'static,
{
    if let Some(admitted) = cell.get() {
        return *admitted;
    }
    tokio::task::spawn_blocking(move || admitted_in(cell, compute))
        .await
        .unwrap_or(false)
}

#[cfg(test)]
static ADMISSION_COMPUTATIONS: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

fn compute_challenger_admitted() -> Result<bool, String> {
    #[cfg(test)]
    ADMISSION_COMPUTATIONS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    if !crate::runtime_built() {
        return Ok(false);
    }
    let fixture = admission_fixture(crate::CODING_FIXTURE, crate::PARAPHRASE_HELD_OUT)?;
    challenger_beats_measured_baseline(&fixture)
}

/// The fixture `coding` with every paraphrase question replaced by the
/// questions in `held_out`. The other families and all memories stay.
pub(crate) fn admission_fixture(coding: &str, held_out: &str) -> Result<CodingFixture, String> {
    let mut fixture: Value = serde_json::from_str(coding).map_err(|error| error.to_string())?;
    let held_out: Value = serde_json::from_str(held_out).map_err(|error| error.to_string())?;
    let held_out = held_out["questions"]
        .as_array()
        .filter(|questions| !questions.is_empty())
        .ok_or("the held-out set has no questions")?;
    if held_out
        .iter()
        .any(|question| question["family"] != "paraphrase")
    {
        return Err("the held-out set may only hold paraphrase questions".into());
    }
    let questions = fixture["questions"]
        .as_array_mut()
        .ok_or("the fixture has no questions")?;
    questions.retain(|question| question["family"] != "paraphrase");
    questions.extend(held_out.iter().cloned());
    load_coding_fixture(&fixture.to_string())
}

/// Scores hash-v1 and the lexical challenger on `fixture` and applies the
/// ADR 002 pass rule. hash-v1 is scored on a thread with its own runtime, so
/// sync callers and callers inside an async runtime both work.
fn challenger_beats_measured_baseline(fixture: &CodingFixture) -> Result<bool, String> {
    let baseline = std::thread::scope(|scope| {
        scope
            .spawn(|| {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|error| error.to_string())?
                    .block_on(hash_v1_families(fixture))
            })
            .join()
            .map_err(|_| "hash-v1 scoring panicked".to_string())
    })??;
    let challenger = lexical_challenger_families(fixture);
    Ok(crate::lexical::beats_baseline(&baseline, &challenger))
}

/// hash-v1 family scores on the fixture, measured in a temporary database.
async fn hash_v1_families(fixture: &CodingFixture) -> Result<Value, String> {
    let (report, _) = score_in_temporary_database(fixture).await?;
    Ok(Value::Object(
        FAMILIES
            .iter()
            .map(|(family, rule)| {
                let summary = family_summary(fixture, &report, family, rule);
                (family.to_string(), summary)
            })
            .collect(),
    ))
}

/// Runs the memory bench on the fixture in a fresh temporary database and
/// returns the report with the scoring time in milliseconds.
async fn score_in_temporary_database(
    fixture: &CodingFixture,
) -> Result<(CodingReport, f64), String> {
    let dir = tempfile::tempdir().map_err(|error| error.to_string())?;
    let database = ax_db::Database::open(&dir.path().join("bakeoff.db"))
        .await
        .map_err(|error| error.to_string())?;
    let started = Instant::now();
    let scored = score_coding(database.pool(), fixture).await;
    let score_millis = millis(started.elapsed());
    database.pool().close().await;
    let report = scored.map_err(|error| error.to_string())?;
    Ok((report, score_millis))
}

/// Locked-family scores of the lexical challenger on the fixture.
fn lexical_challenger_families(
    fixture: &CodingFixture,
) -> std::collections::HashMap<String, Value> {
    crate::lexical::score_locked_families(
        &crate::fixture::lexical_docs(fixture),
        &crate::fixture::locked_questions(fixture),
    )
}

/// Scores hash-v1 with the locked fusion through the memory bench, in a temporary database.
/// When `neural-runtime` is on, also scores the pure-Rust lexical challenger.
/// `challengerFamilies` are its scores on `text` itself, whose paraphrase
/// question the synonym table was tuned on; admission and the winner come from
/// `heldOut`, where both sides are measured with the held-out paraphrase set.
pub async fn baseline_report(text: &str) -> Result<Value, String> {
    let fixture = load_coding_fixture(text)?;
    let (report, score_millis) = score_in_temporary_database(&fixture).await?;
    let mut families = serde_json::Map::new();
    let mut without_ax = serde_json::Map::new();
    for (family, rule) in FAMILIES {
        families.insert(
            family.to_string(),
            family_summary(&fixture, &report, family, rule),
        );
        without_ax.insert(
            family.to_string(),
            family_summary_rank(&fixture, &report, family, rule, RankSource::Bm25),
        );
    }
    let challenger = evaluate_lexical_challenger(text, &fixture).await?;
    let mut candidates = serde_json::Map::new();
    candidates.insert("hash-v1".into(), json!("built"));
    candidates.insert("onnx-runtime-cpu".into(), json!("not_built"));
    candidates.insert("candle-cpu".into(), json!("not_built"));
    candidates.insert(
        "cpu-blake3".into(),
        json!(if crate::runtime_built() {
            "built-not-admissible"
        } else {
            "not_built"
        }),
    );
    candidates.insert(
        crate::lexical::CHALLENGER_ID.into(),
        json!(challenger.status),
    );
    let candidates = Value::Object(candidates);
    Ok(json!({
        "fixture": "benchmarks/memory/coding.json (built in)",
        "baseline": "hash-v1 with the locked fusion, scored by ax_memory::bench::score_coding",
        "candidates": candidates,
        "winner": challenger.winner,
        "challengerAdmitted": challenger.admitted,
        "challengerFamilies": challenger.families,
        "heldOut": challenger.held_out,
        "withoutAx": {
            "method": "bm25 rankings from the same coding fixture (no Ax fusion)",
            "families": without_ax
        },
        "runtimeFeature": crate::runtime_built(),
        "queryLatency": query_latency(&fixture, score_millis),
        "ram": crate::rss::memory_report(),
        "families": families,
        "database": "temporary",
        "openedLiveDatabase": false
    }))
}

/// The lexical challenger's part of a baseline report.
struct ChallengerReport {
    families: Value,
    held_out: Value,
    admitted: bool,
    winner: &'static str,
    status: &'static str,
}

/// Scores the challenger on `fixture` for the report, and measures admission
/// on the held-out fixture built from `text`: hash-v1 and the challenger are
/// both scored there, the same rule [`challenger_admitted`] applies.
async fn evaluate_lexical_challenger(
    text: &str,
    fixture: &CodingFixture,
) -> Result<ChallengerReport, String> {
    if !crate::runtime_built() {
        return Ok(ChallengerReport {
            families: Value::Null,
            held_out: Value::Null,
            admitted: false,
            winner: "hash-v1",
            status: "not_built",
        });
    }
    let challenger = lexical_challenger_families(fixture);
    let held_out_fixture = admission_fixture(text, crate::PARAPHRASE_HELD_OUT)?;
    let held_out_baseline = hash_v1_families(&held_out_fixture).await?;
    let held_out_challenger = lexical_challenger_families(&held_out_fixture);
    let admitted = crate::lexical::beats_baseline(&held_out_baseline, &held_out_challenger);
    Ok(ChallengerReport {
        families: Value::Object(challenger.into_iter().collect()),
        held_out: json!({
            "fixture": "benchmarks/memory/paraphrase-held-out.json (built in) in place of the coding paraphrase question",
            "baseline": held_out_baseline,
            "challenger": Value::Object(held_out_challenger.into_iter().collect()),
            "challengerAdmitted": admitted
        }),
        admitted,
        winner: if admitted {
            crate::lexical::CHALLENGER_ID
        } else {
            "hash-v1"
        },
        status: "built",
    })
}

#[derive(Clone, Copy)]
enum RankSource {
    Ax,
    Bm25,
}

fn family_summary_rank(
    fixture: &CodingFixture,
    report: &CodingReport,
    family: &str,
    rule: &str,
    source: RankSource,
) -> Value {
    let relevant: HashMap<&str, &[String]> = fixture
        .questions
        .iter()
        .map(|question| (question.id.as_str(), question.relevant.as_slice()))
        .collect();
    let mut scored = 0;
    let mut hits = 0;
    let mut block_bytes = 0;
    for score in report
        .questions
        .iter()
        .filter(|score| score.family == family)
    {
        let expected = relevant.get(score.id.as_str()).copied().unwrap_or_default();
        scored += 1;
        block_bytes += score.block_bytes.unwrap_or(0);
        let ranked = match source {
            RankSource::Ax => score.ax.as_slice(),
            RankSource::Bm25 => score.bm25.as_slice(),
        };
        let abstained = match source {
            RankSource::Ax => score.abstained,
            RankSource::Bm25 => ranked.is_empty(),
        };
        let hit = match family {
            "named_trigger" => ranked
                .first()
                .is_some_and(|id| expected.first() == Some(id)),
            "abstention" => expected.is_empty() && abstained,
            "paraphrase" => expected
                .iter()
                .any(|id| ranked.iter().take(3).any(|got| got == id)),
            _ => expected.iter().any(|id| ranked.contains(id)),
        };
        if hit {
            hits += 1;
        }
    }
    let mut summary = json!({ "scored": scored, "hits": hits, "rule": rule, "measured": true });
    if family == "delivery_budget" {
        summary["blockBytes"] = json!(block_bytes);
    }
    summary
}

fn family_summary(
    fixture: &CodingFixture,
    report: &CodingReport,
    family: &str,
    rule: &str,
) -> Value {
    family_summary_rank(fixture, report, family, rule, RankSource::Ax)
}

fn query_latency(fixture: &CodingFixture, score_millis: f64) -> Value {
    let mut micros: Vec<f64> = fixture
        .questions
        .iter()
        .map(|question| {
            let started = Instant::now();
            std::hint::black_box(embed_text(&question.prompt));
            micros(started.elapsed())
        })
        .collect();
    json!({
        "kind": "measured",
        "samples": micros.len(),
        "embedMicrosMedian": crate::fixture::median(&mut micros),
        "scoreMillis": score_millis
    })
}

fn millis(elapsed: Duration) -> f64 {
    elapsed.as_secs_f64() * 1000.0
}

fn micros(elapsed: Duration) -> f64 {
    elapsed.as_secs_f64() * 1_000_000.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use ax_memory::bench::QuestionScore;

    #[test]
    fn a_failed_admission_is_not_cached_and_is_retried() {
        let cell = std::sync::OnceLock::new();
        let calls = std::sync::atomic::AtomicUsize::new(0);
        let compute = || {
            let call = calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if call == 0 {
                Err("temporary database failed".to_string())
            } else {
                Ok(true)
            }
        };
        assert!(!admitted_in(&cell, compute));
        assert_eq!(cell.get(), None);
        assert!(admitted_in(&cell, compute));
        assert!(admitted_in(&cell, compute));
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 2);
    }

    #[test]
    fn async_admission_leaves_a_current_thread_runtime_free() {
        static CELL: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let (sender, receiver) = std::sync::mpsc::channel::<()>();
        let admitted = runtime.block_on(async move {
            // This task can only run while the admission does not hold the
            // runtime's single thread.
            tokio::spawn(async move {
                sender.send(()).unwrap();
            });
            admitted_off_runtime(&CELL, move || {
                Ok(receiver
                    .recv_timeout(std::time::Duration::from_secs(10))
                    .is_ok())
            })
            .await
        });
        assert!(admitted, "the runtime thread was blocked during admission");
        assert_eq!(CELL.get(), Some(&true));
    }

    /// The coding fixture with its paraphrase question replaced by the
    /// held-out set, assembled here independently of the production code.
    fn held_out_fixture_for_test() -> CodingFixture {
        let mut coding: Value = serde_json::from_str(crate::CODING_FIXTURE).unwrap();
        let held_out: Value = serde_json::from_str(include_str!(
            "../../../benchmarks/memory/paraphrase-held-out.json"
        ))
        .unwrap();
        let questions = coding["questions"].as_array_mut().unwrap();
        questions.retain(|question| question["family"] != "paraphrase");
        questions.extend(held_out["questions"].as_array().unwrap().iter().cloned());
        load_coding_fixture(&coding.to_string()).unwrap()
    }

    #[test]
    fn admission_follows_the_measurement_on_held_out_paraphrase_questions() {
        let fixture = held_out_fixture_for_test();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let baseline = runtime.block_on(hash_v1_families(&fixture)).unwrap();
        let challenger = lexical_challenger_families(&fixture);
        let measured = crate::lexical::beats_baseline(&baseline, &challenger);
        println!(
            "held-out baseline {baseline}\nheld-out challenger {challenger:?}\nbeats: {measured}"
        );
        assert_eq!(challenger_admitted(), crate::runtime_built() && measured);
    }

    #[test]
    fn admission_fixture_swaps_only_the_paraphrase_questions() {
        let fixture = admission_fixture(crate::CODING_FIXTURE, crate::PARAPHRASE_HELD_OUT).unwrap();
        let ids = |fixture: &CodingFixture| {
            fixture
                .questions
                .iter()
                .map(|question| (question.id.clone(), question.prompt.clone()))
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(&fixture), ids(&held_out_fixture_for_test()));
        let coding = load_coding_fixture(crate::CODING_FIXTURE).unwrap();
        let keys = |fixture: &CodingFixture| {
            fixture
                .memories
                .iter()
                .map(|memory| memory.key.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(keys(&fixture), keys(&coding));
        let paraphrase: Vec<&str> = fixture
            .questions
            .iter()
            .filter(|question| question.family == "paraphrase")
            .map(|question| question.prompt.as_str())
            .collect();
        assert!(paraphrase.len() >= 5, "{paraphrase:?}");
        assert!(!paraphrase.contains(&"the representation chosen for similarity in all releases"));
        let others = |questions: &[ax_memory::bench::CodingQuestion]| {
            questions
                .iter()
                .filter(|question| question.family != "paraphrase")
                .map(|question| question.id.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(others(&fixture.questions), others(&coding.questions));
        for bad in [
            r#"{"questions":[]}"#,
            r#"{}"#,
            r#"{"questions":[{"id":"x","family":"named_trigger","prompt":"x","channel":"cue"}]}"#,
        ] {
            assert!(
                admission_fixture(crate::CODING_FIXTURE, bad).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn held_out_questions_use_no_word_of_the_synonym_table() {
        let fixture = held_out_fixture_for_test();
        for question in fixture
            .questions
            .iter()
            .filter(|q| q.family == "paraphrase")
        {
            for word in crate::lexical::tokens_for_test(&question.prompt) {
                assert!(
                    !crate::lexical::has_synonyms(&word),
                    "{word:?} in {:?} is in the synonym table",
                    question.prompt
                );
            }
        }
    }

    #[test]
    fn the_tuned_challenger_does_not_beat_hash_v1_on_held_out_questions() {
        // Measured, not a stored number: hash-v1 and the challenger are both
        // scored here. When this changes, review the synonym table edit that
        // changed it; the held-out set must not be fitted.
        let fixture = held_out_fixture_for_test();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let baseline = runtime.block_on(hash_v1_families(&fixture)).unwrap();
        let challenger = lexical_challenger_families(&fixture);
        assert!(
            !crate::lexical::beats_baseline(&baseline, &challenger),
            "{baseline} {challenger:?}"
        );
        assert_eq!(challenger_beats_measured_baseline(&fixture), Ok(false));
    }

    #[test]
    fn admission_compares_with_hash_v1_measured_on_the_same_fixture() {
        // On the coding fixture's own paraphrase question, which the synonym
        // table was written for, the challenger does beat hash-v1. That is why
        // admission does not use it.
        let tuned = load_coding_fixture(crate::CODING_FIXTURE).unwrap();
        assert_eq!(challenger_beats_measured_baseline(&tuned), Ok(true));
        // A paraphrase question that hash-v1 also answers: the measured
        // baseline now hits it, so the challenger no longer beats it.
        let paraphrase = "the representation chosen for similarity in all releases";
        assert!(crate::CODING_FIXTURE.contains(paraphrase));
        let easy = crate::CODING_FIXTURE.replace(paraphrase, "Hash vectors are the only embedding");
        let fixture = load_coding_fixture(&easy).unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let baseline = runtime.block_on(hash_v1_families(&fixture)).unwrap();
        assert_eq!(baseline["paraphrase"]["hits"], 1, "{baseline}");
        let challenger = lexical_challenger_families(&fixture);
        assert_eq!(challenger["paraphrase"]["hits"], 1, "{challenger:?}");
        assert_eq!(challenger_beats_measured_baseline(&fixture), Ok(false));
    }

    #[tokio::test]
    async fn admission_can_be_computed_inside_an_async_runtime() {
        let tuned = load_coding_fixture(crate::CODING_FIXTURE).unwrap();
        assert_eq!(challenger_beats_measured_baseline(&tuned), Ok(true));
    }

    #[test]
    fn challenger_admission_is_computed_once_per_process() {
        let first = challenger_admitted();
        for _ in 0..3 {
            assert_eq!(challenger_admitted(), first);
        }
        assert_eq!(
            ADMISSION_COMPUTATIONS.load(std::sync::atomic::Ordering::SeqCst),
            1
        );
    }

    #[tokio::test]
    async fn coding_fixture_keeps_hash_v1_and_admits_nobody() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../benchmarks/memory/coding.json");
        let text = std::fs::read_to_string(path).unwrap();
        let report = baseline_report(&text).await.unwrap();
        assert_eq!(report["candidates"]["onnx-runtime-cpu"], "not_built");
        assert_eq!(report["candidates"]["candle-cpu"], "not_built");
        assert_eq!(report["openedLiveDatabase"], false);
        assert!(
            report["families"]["named_trigger"]["scored"]
                .as_u64()
                .unwrap()
                >= 1
        );
        assert!(report["families"]["paraphrase"]["scored"].as_u64().unwrap() >= 1);
        assert!(report["families"]["abstention"]["scored"].as_u64().unwrap() >= 1);
        assert!(
            report["families"]["delivery_budget"]["scored"]
                .as_u64()
                .unwrap()
                >= 1
        );
        if crate::runtime_built() {
            assert_eq!(report["candidates"][crate::lexical::CHALLENGER_ID], "built");
            assert_eq!(report["candidates"]["cpu-blake3"], "built-not-admissible");
            // Tuned on the coding paraphrase question, the challenger beats
            // hash-v1 there, but admission is measured on the held-out set.
            assert!(
                report["challengerFamilies"]["paraphrase"]["hits"]
                    .as_u64()
                    .unwrap()
                    > report["families"]["paraphrase"]["hits"].as_u64().unwrap()
            );
            let held_out = &report["heldOut"];
            assert!(
                held_out["baseline"]["paraphrase"]["scored"]
                    .as_u64()
                    .unwrap()
                    >= 5
            );
            assert_eq!(report["challengerAdmitted"], held_out["challengerAdmitted"]);
            assert_eq!(report["challengerAdmitted"], challenger_admitted());
            assert_eq!(report["challengerAdmitted"], false);
            assert_eq!(report["winner"], "hash-v1");
        } else {
            assert_eq!(report["winner"], "hash-v1");
            assert_eq!(report["challengerAdmitted"], false);
            assert_eq!(
                report["candidates"][crate::lexical::CHALLENGER_ID],
                "not_built"
            );
        }
    }

    #[tokio::test]
    async fn baseline_report_includes_without_ax_bm25() {
        let report = baseline_report(crate::CODING_FIXTURE).await.unwrap();
        assert_eq!(
            report["withoutAx"]["method"],
            "bm25 rankings from the same coding fixture (no Ax fusion)"
        );
        assert!(
            report["withoutAx"]["families"]["paraphrase"]["scored"]
                .as_u64()
                .unwrap()
                >= 1
        );
        assert!(report["withoutAx"]["families"]["named_trigger"]["measured"]
            .as_bool()
            .unwrap());
    }

    #[tokio::test]
    async fn baseline_uses_the_fused_pipeline() {
        let report = baseline_report(crate::CODING_FIXTURE).await.unwrap();
        let families = &report["families"];
        assert_eq!(families["named_trigger"]["scored"], 1);
        assert_eq!(families["named_trigger"]["hits"], 1);
        assert_eq!(families["abstention"]["scored"], 1);
        assert_eq!(families["abstention"]["hits"], 1);
        assert_eq!(families["delivery_budget"]["scored"], 1);
        assert_eq!(families["delivery_budget"]["hits"], 1);
        assert!(families["delivery_budget"]["blockBytes"].as_u64().unwrap() > 0);
        assert_eq!(families["paraphrase"]["scored"], 1);
        assert_eq!(families["paraphrase"]["hits"], 0);
        assert_eq!(report["database"], "temporary");
        assert_eq!(report["openedLiveDatabase"], false);
        assert!(report["baseline"]
            .as_str()
            .unwrap()
            .contains("locked fusion"));
    }

    #[tokio::test]
    async fn baseline_latency_is_measured() {
        let report = baseline_report(crate::CODING_FIXTURE).await.unwrap();
        let latency = &report["queryLatency"];
        assert_eq!(latency["kind"], "measured");
        assert_eq!(latency["samples"], 19);
        assert!(latency["embedMicrosMedian"].as_f64().unwrap() > 0.0);
        assert!(latency["scoreMillis"].as_f64().unwrap() >= 0.0);
        // No constant is presented as a measurement.
        assert!(report.get("binarySizeDeltaBytes").is_none());
        if cfg!(any(target_os = "macos", target_os = "linux")) {
            assert_eq!(report["ram"]["kind"], "measured", "{}", report["ram"]);
            assert!(report["ram"]["rssBytes"].as_u64().unwrap() > 0);
        }
    }

    #[tokio::test]
    async fn baseline_timings_are_in_their_units() {
        let started = Instant::now();
        let report = baseline_report(crate::CODING_FIXTURE).await.unwrap();
        let wall_millis = started.elapsed().as_secs_f64() * 1000.0;
        let latency = &report["queryLatency"];
        let score = latency["scoreMillis"].as_f64().unwrap();
        assert!(
            (0.1..=wall_millis).contains(&score),
            "{score} ms of {wall_millis} ms"
        );
        let embed = latency["embedMicrosMedian"].as_f64().unwrap();
        assert!(
            (0.01..=wall_millis * 1000.0).contains(&embed),
            "{embed} µs of {wall_millis} ms"
        );
    }

    #[test]
    fn durations_convert_to_milliseconds_and_microseconds() {
        assert_eq!(millis(Duration::from_micros(1_500)), 1.5);
        assert_eq!(micros(Duration::from_nanos(2_500)), 2.5);
        assert_eq!(millis(Duration::from_secs(2)), 2000.0);
        assert_eq!(micros(Duration::from_millis(3)), 3000.0);
    }

    fn score(id: &str, family: &str, ax: &[&str], abstained: bool) -> QuestionScore {
        QuestionScore {
            id: id.into(),
            family: family.into(),
            channel: "recall".into(),
            recall_at_5: None,
            recall_at_10: None,
            ndcg_at_10: 0.0,
            forbidden_absent: true,
            latest_first: None,
            abstained,
            ax: ax.iter().map(|id| id.to_string()).collect(),
            bm25: Vec::new(),
            bm25_recall_at_5: None,
            block_bytes: None,
        }
    }

    #[test]
    fn family_rules_check_the_top_result_the_top_three_and_abstention() {
        let fixture: CodingFixture = serde_json::from_str(
            r#"{
                "memories": [],
                "questions": [
                    { "id": "named-hit", "family": "named_trigger", "prompt": "p", "channel": "recall", "relevant": ["m1"] },
                    { "id": "named-second", "family": "named_trigger", "prompt": "p", "channel": "recall", "relevant": ["m1"] },
                    { "id": "para-hit", "family": "paraphrase", "prompt": "p", "channel": "recall", "relevant": ["m1"] },
                    { "id": "para-fourth", "family": "paraphrase", "prompt": "p", "channel": "recall", "relevant": ["m1"] },
                    { "id": "quiet", "family": "abstention", "prompt": "p", "channel": "recall" },
                    { "id": "answered", "family": "abstention", "prompt": "p", "channel": "recall" },
                    { "id": "expected", "family": "abstention", "prompt": "p", "channel": "recall", "relevant": ["m1"] }
                ]
            }"#,
        )
        .unwrap();
        let report = CodingReport {
            inserted: Vec::new(),
            questions: vec![
                score("named-hit", "named_trigger", &["m1", "other"], false),
                score("named-second", "named_trigger", &["other", "m1"], false),
                score("para-hit", "paraphrase", &["a", "m1"], false),
                score("para-fourth", "paraphrase", &["a", "b", "c", "m1"], false),
                score("quiet", "abstention", &[], true),
                score("answered", "abstention", &["m2"], false),
                score("expected", "abstention", &[], true),
            ],
        };
        let hits = |family: &str| -> (u64, u64) {
            let summary = family_summary(&fixture, &report, family, "rule");
            (
                summary["hits"].as_u64().unwrap(),
                summary["scored"].as_u64().unwrap(),
            )
        };
        assert_eq!(hits("named_trigger"), (1, 2));
        assert_eq!(hits("paraphrase"), (1, 2));
        assert_eq!(hits("abstention"), (1, 3));
    }

    #[tokio::test]
    async fn production_recall_versus_bm25_on_non_locked_questions() {
        let fixture = ax_memory::bench::load_coding_fixture(crate::CODING_FIXTURE).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let database = ax_db::Database::open(&dir.path().join("recall-mrr.db"))
            .await
            .unwrap();
        let scored = ax_memory::bench::score_coding(database.pool(), &fixture)
            .await
            .unwrap();
        database.pool().close().await;
        let locked = crate::fixture::LOCKED;
        let mut questions = 0u32;
        let mut ax_mrr = 0.0;
        let mut bm25_mrr = 0.0;
        let mut ax_recall = 0.0;
        let mut bm25_recall = 0.0;
        for question in &fixture.questions {
            if locked.contains(&question.family.as_str()) || question.relevant.is_empty() {
                continue;
            }
            let score = scored
                .questions
                .iter()
                .find(|row| row.id == question.id)
                .unwrap();
            questions += 1;
            ax_mrr += reciprocal(&question.relevant, &score.ax);
            bm25_mrr += reciprocal(&question.relevant, &score.bm25);
            ax_recall += recall_at_3(&question.relevant, &score.ax);
            bm25_recall += recall_at_3(&question.relevant, &score.bm25);
        }
        let n = f64::from(questions);
        assert_eq!(questions, 12);
        assert!((ax_mrr / n - 2.0 / 3.0).abs() < 1e-12);
        assert!((bm25_mrr / n - 0.625).abs() < 1e-12);
        assert!(ax_mrr > bm25_mrr);
        assert!((ax_recall / n - 2.0 / 3.0).abs() < 1e-12);
        assert_eq!(bm25_recall, ax_recall);
    }

    fn reciprocal(relevant: &[String], ranked: &[String]) -> f64 {
        ranked
            .iter()
            .position(|key| relevant.iter().any(|want| want == key))
            .map(|index| 1.0 / (index as f64 + 1.0))
            .unwrap_or(0.0)
    }

    fn recall_at_3(relevant: &[String], ranked: &[String]) -> f64 {
        let hits = relevant
            .iter()
            .filter(|want| ranked.iter().take(3).any(|got| got == *want))
            .count();
        hits as f64 / relevant.len() as f64
    }
}
