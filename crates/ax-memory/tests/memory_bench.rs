//! Coding-memory benchmark. The default test does not write a results file.

use std::path::PathBuf;

use ax_memory::bench::{
    baseline_json, corpora, in_fixed_sample, load_coding_fixture, load_public_cases,
    missing_families, params_value, prepare_cases, score_coding, score_dataset_path,
    score_dataset_text_stack, score_prepared, score_shape_text, tune_half, tune_text_stack,
    EvidenceCase, PublicSummary, RecallRun, RecallScorer, QUESTION_FAMILIES, TEXT_STACK_LOCKED,
    TUNE_START,
};

fn fixture_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../benchmarks/memory/coding.json")
}

fn sample_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../benchmarks/memory/samples")
        .join(name)
}

async fn open_db(dir: &std::path::Path) -> ax_db::Database {
    ax_db::Database::open(&dir.join("ax.db")).await.unwrap()
}

async fn score_fixture() -> ax_memory::bench::CodingReport {
    let text = std::fs::read_to_string(fixture_path()).unwrap();
    let fixture = load_coding_fixture(&text).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    let report = score_coding(db.pool(), &fixture).await.unwrap();
    assert_databases_inside(db.pool(), dir.path()).await;
    report
}

/// Every database file the pool has open, attached ones included, lies under `root`.
async fn assert_databases_inside(pool: &sqlx::SqlitePool, root: &std::path::Path) {
    let root = root.canonicalize().unwrap();
    let files: Vec<String> =
        sqlx::query_scalar("SELECT file FROM pragma_database_list WHERE file <> ''")
            .fetch_all(pool)
            .await
            .unwrap();
    assert!(!files.is_empty(), "the bench pool has no database file");
    for file in files {
        let path = std::path::Path::new(&file).canonicalize().unwrap();
        assert!(
            path.starts_with(&root),
            "the bench database {file} is outside {}",
            root.display()
        );
    }
}

#[tokio::test]
async fn coding_fixture_covers_every_family_and_is_deterministic() {
    let once = score_fixture().await;
    let twice = score_fixture().await;
    assert_eq!(once, twice);
    assert_eq!(once.questions.len(), 19);
    let families = once.questions.iter().map(|score| score.family.as_str());
    assert_eq!(missing_families(families), Vec::<&str>::new());
    assert!(QUESTION_FAMILIES.len() == 16);
    assert!(
        !once.inserted.iter().any(|key| key == "backup-only"),
        "a backup-only memory is ground truth and is not written"
    );
    let named = once
        .questions
        .iter()
        .find(|score| score.id == "named-trigger")
        .unwrap();
    assert_eq!(named.ax.first().map(String::as_str), Some("hash-vectors"));
}

#[test]
fn shape_samples_are_not_reported_as_the_public_sets() {
    let longmem = score_shape_text(
        "longmemeval",
        &std::fs::read_to_string(sample_path("longmemeval-shape.json")).unwrap(),
    )
    .unwrap();
    let locomo = score_shape_text(
        "locomo",
        &std::fs::read_to_string(sample_path("locomo-shape.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(longmem.source.as_deref(), Some("shape-sample"));
    assert_eq!(locomo.source.as_deref(), Some("shape-sample"));
    assert!((longmem.summary.unwrap().recall_at_5 - 1.0).abs() < 1e-9);
    assert!((locomo.summary.unwrap().recall_at_5 - 1.0).abs() < 1e-9);
    let skipped = score_dataset_path("longmemeval", None).unwrap();
    assert_eq!(skipped.status, "skipped");
}

/// A public set, or one question in `one_in` of it, through `store::recall`:
/// one temporary vault per corpus, removed when its questions are ranked.
async fn recall_run(kind: &str, path: Option<&std::path::Path>, one_in: u64) -> Option<RecallRun> {
    recall_run_on(kind, path, one_in, None, usize::MAX)
        .await
        .map(|(run, _)| run)
}

/// [`recall_run`] over one half (`Some("tune")`, `Some("held_out")`) or the
/// whole set, and over at most `max_corpora` vaults. Also returns the time
/// spent writing and the time spent in `recall`.
async fn recall_run_on(
    kind: &str,
    path: Option<&std::path::Path>,
    one_in: u64,
    half: Option<&str>,
    max_corpora: usize,
) -> Option<(RecallRun, (std::time::Duration, std::time::Duration))> {
    let cases = load_public_cases(kind, path).unwrap()?;
    let tune = tune_half(&cases);
    let mut scorer = RecallScorer::with_tune_half(tune.clone());
    let mut vaults = 0;
    for corpus in corpora(&cases) {
        let picked: Vec<&EvidenceCase> = corpus
            .into_iter()
            .filter(|case| in_fixed_sample(&case.id, one_in))
            .filter(|case| match half {
                Some("tune") => tune.contains(&case.corpus),
                Some(_) => !tune.contains(&case.corpus),
                None => true,
            })
            .collect();
        if picked.is_empty() {
            continue;
        }
        if vaults == max_corpora {
            break;
        }
        vaults += 1;
        let dir = tempfile::tempdir().unwrap();
        let db = open_db(dir.path()).await;
        scorer.corpus(db.pool(), &picked).await.unwrap();
        assert_databases_inside(db.pool(), dir.path()).await;
        db.pool().close().await;
    }
    let sample = if one_in <= 1 {
        "all".to_string()
    } else {
        format!("1 in {one_in} by question id")
    };
    let timings = scorer.timings();
    scorer.finish(sample).map(|run| (run, timings))
}

/// `recall` on a part of a public set, for work on the ranking: it is quick
/// enough to repeat after every change, and on the tune half it keeps the
/// held-out half unseen.
///
/// `AX_RECALL_PROBE` is `<set>:<half>:<one in>:<vaults>`, for example
/// `locomo:tune:1:3` (three tune conversations) or `longmemeval:tune:5:1000`
/// (a fifth of the tune questions). The half is `tune`, `held_out` or `all`.
#[tokio::test]
#[ignore]
async fn recall_probe() {
    let spec = std::env::var("AX_RECALL_PROBE").expect("AX_RECALL_PROBE is not set");
    let parts: Vec<&str> = spec.split(':').collect();
    assert_eq!(
        parts.len(),
        4,
        "AX_RECALL_PROBE is <set>:<half>:<one in>:<vaults>"
    );
    let (kind, var) = match parts[0] {
        "locomo" => ("locomo", "AX_LOCOMO_PATH"),
        "longmemeval" => ("longmemeval", "AX_LONGMEMEVAL_PATH"),
        other => panic!("unknown set {other}"),
    };
    let half = match parts[1] {
        "all" => None,
        half @ ("tune" | "held_out") => Some(half),
        other => panic!("unknown half {other}"),
    };
    let one_in: u64 = parts[2].parse().expect("one in");
    let vaults: usize = parts[3].parse().expect("vaults");
    let path = std::env::var_os(var).map(PathBuf::from);
    let (run, (write, recall)) = recall_run_on(kind, path.as_deref(), one_in, half, vaults)
        .await
        .unwrap_or_else(|| panic!("{var} must name the {kind} file"));
    let mut value = ax_memory::bench::recall_run_value(&run);
    value["probe"] = serde_json::json!(spec);
    value["write_seconds"] = serde_json::json!(write.as_secs_f64());
    value["recall_seconds"] = serde_json::json!(recall.as_secs_f64());
    let body = format!("{}\n", serde_json::to_string_pretty(&value).unwrap());
    if let Some(out) = std::env::var_os("AX_RECALL_PROBE_OUT") {
        std::fs::write(out, &body).unwrap();
    } else {
        println!("{body}");
    }
}

#[tokio::test]
async fn the_shape_samples_rank_through_recall() {
    for (kind, file) in [
        ("longmemeval", "longmemeval-shape.json"),
        ("locomo", "locomo-shape.json"),
    ] {
        let run = recall_run(kind, Some(&sample_path(file)), 1).await.unwrap();
        assert_eq!(run.summary.questions, 1, "{kind}");
        assert_eq!(run.corpora, 1, "{kind}");
        assert_eq!(run.documents, 2, "{kind}");
        assert!((run.summary.hit_at_1 - 1.0).abs() < 1e-9, "{kind}");
    }
}

fn summary_value(summary: &PublicSummary) -> serde_json::Value {
    serde_json::json!({
        "questions": summary.questions,
        "recall_at_5": summary.recall_at_5,
        "recall_at_10": summary.recall_at_10,
        "ndcg_at_10": summary.ndcg_at_10,
        "hit_at_1": summary.hit_at_1,
        "hit_at_5": summary.hit_at_5,
        "hit_at_10": summary.hit_at_10,
        "mrr_at_10": summary.mrr_at_10,
    })
}

/// Chooses the constants of the text stack on the tune half of both public
/// sets and prints what they score on the held-out half. It writes nothing
/// into the source: `TEXT_STACK_LOCKED` is set by hand to what this prints,
/// and the run fails when the two differ, so a locked constant that the tune
/// half does not give is noticed.
///
/// Needs `AX_LONGMEMEVAL_PATH` and `AX_LOCOMO_PATH`; `AX_MEMORY_BENCH_SWEEP_OUT`
/// names a file for the report.
#[test]
#[ignore]
fn sweep_text_stack_constants() {
    let mut loaded = Vec::new();
    for (kind, var) in [
        ("longmemeval", "AX_LONGMEMEVAL_PATH"),
        ("locomo", "AX_LOCOMO_PATH"),
    ] {
        let path = std::env::var_os(var).map(PathBuf::from);
        let cases = load_public_cases(kind, path.as_deref())
            .unwrap()
            .unwrap_or_else(|| panic!("{var} must name the {kind} file"));
        loaded.push((kind, cases));
    }

    let mut tune_sets = Vec::new();
    let mut held_out_sets = Vec::new();
    for (kind, cases) in &loaded {
        let tune = tune_half(cases);
        let prepared = prepare_cases(cases);
        let (in_tune, held_out): (Vec<_>, Vec<_>) = prepared
            .into_iter()
            .partition(|(case, _)| tune.contains(&case.corpus));
        tune_sets.push((*kind, tune.len(), in_tune));
        held_out_sets.push((*kind, held_out));
    }

    let slices: Vec<&[_]> = tune_sets.iter().map(|(_, _, set)| set.as_slice()).collect();
    let outcome = tune_text_stack(&slices);

    let mut sets = serde_json::Map::new();
    for ((kind, tune_corpora, tune), (_, held_out)) in tune_sets.iter().zip(&held_out_sets) {
        sets.insert(
            (*kind).to_string(),
            serde_json::json!({
                "tune_corpora": tune_corpora,
                "tune": {
                    "start": summary_value(&score_prepared(tune, &TUNE_START)),
                    "chosen": summary_value(&score_prepared(tune, &outcome.params)),
                    "locked": summary_value(&score_prepared(tune, &TEXT_STACK_LOCKED)),
                },
                "held_out": {
                    "start": summary_value(&score_prepared(held_out, &TUNE_START)),
                    "chosen": summary_value(&score_prepared(held_out, &outcome.params)),
                    "locked": summary_value(&score_prepared(held_out, &TEXT_STACK_LOCKED)),
                },
            }),
        );
    }
    let steps: Vec<serde_json::Value> = outcome
        .steps
        .iter()
        .map(|step| {
            serde_json::json!({
                "pass": step.pass,
                "constant": step.constant,
                "value": step.value,
                "objective": step.objective,
            })
        })
        .collect();
    let report = serde_json::json!({
        "objective": "recall@5 on the tune half, averaged over the two sets",
        "start": params_value(&TUNE_START),
        "start_objective": outcome.start_objective,
        "chosen": params_value(&outcome.params),
        "chosen_objective": outcome.objective,
        "locked": params_value(&TEXT_STACK_LOCKED),
        "evaluations": outcome.evaluations,
        "steps": steps,
        "sets": sets,
    });
    let body = format!("{}\n", serde_json::to_string_pretty(&report).unwrap());
    println!("{body}");
    if let Some(out) = std::env::var_os("AX_MEMORY_BENCH_SWEEP_OUT") {
        std::fs::write(out, &body).unwrap();
    }
    assert_eq!(
        outcome.params, TEXT_STACK_LOCKED,
        "TEXT_STACK_LOCKED is not what the tune half gives"
    );
}

#[tokio::test]
#[ignore]
async fn write_coding_baseline() {
    let out = std::env::var("AX_MEMORY_BENCH_OUT")
        .expect("set AX_MEMORY_BENCH_OUT to the baseline file to write");
    let report = score_fixture().await;
    let longmem_sample = score_shape_text(
        "longmemeval",
        &std::fs::read_to_string(sample_path("longmemeval-shape.json")).unwrap(),
    )
    .unwrap();
    let locomo_sample = score_shape_text(
        "locomo",
        &std::fs::read_to_string(sample_path("locomo-shape.json")).unwrap(),
    )
    .unwrap();
    let longmem_path = std::env::var_os("AX_LONGMEMEVAL_PATH").map(PathBuf::from);
    let locomo_path = std::env::var_os("AX_LOCOMO_PATH").map(PathBuf::from);
    let mut longmem = score_dataset_text_stack("longmemeval", longmem_path.as_deref()).unwrap();
    let mut locomo = score_dataset_text_stack("locomo", locomo_path.as_deref()).unwrap();
    // LongMemEval-S gives every question its own 48 sessions, so a tenth of it
    // is 50 vaults; LoCoMo's ten conversations are ranked whole.
    longmem.recall = recall_run("longmemeval", longmem_path.as_deref(), 10).await;
    locomo.recall = recall_run("locomo", locomo_path.as_deref(), 1).await;
    let body = baseline_json(
        &report,
        &std::env::var("AX_MEMORY_BENCH_COMMIT").unwrap_or_else(|_| "unknown".into()),
        std::env::var("AX_MEMORY_BENCH_DIRTY").ok().as_deref() == Some("true"),
        &longmem,
        &locomo,
        &longmem_sample,
        &locomo_sample,
    )
    .unwrap();
    let path = PathBuf::from(out);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(&path, body).unwrap();
}
