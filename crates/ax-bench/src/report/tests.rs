//! R09 report tests: pure, on hand-built run outputs; no fixture, no I/O.

use std::collections::BTreeMap;

use ax_training::evaluation::{
    compute_retrieval_metrics, AbstentionOutcome, BootstrapConfig, Interval, ItemCounts,
    MetricValue, RankingOutcome, SystemResult, SystemStatus,
};
use serde_json::json;

use super::*;
use crate::retrieval::{learned_result, CaseScore, RunOutput, RUN_SCHEMA_VERSION};

fn score(case: &str, arm: ArmId, category: Category, rr: f64) -> CaseScore {
    CaseScore {
        case_id: case.to_string(),
        arm,
        category,
        expect_abstain: false,
        abstained: false,
        covered: Some(rr > 0.0),
        reciprocal_rank: Some(rr),
        code_only_evidence: false,
        forbidden_hits: 0,
    }
}

fn measured(arm: ArmId, rrs: &[f64]) -> SystemResult {
    let ranking: Vec<RankingOutcome> = rrs
        .iter()
        .map(|rr| RankingOutcome {
            first_relevant_rank: (*rr > 0.0).then(|| (1.0 / rr).round() as u32),
            evidence_with_source: 1,
            evidence_covered: u32::from(*rr > 0.0),
        })
        .collect();
    let abstention: Vec<AbstentionOutcome> = rrs
        .iter()
        .map(|_| AbstentionOutcome {
            expected: false,
            predicted: false,
        })
        .collect();
    SystemResult {
        system: arm.system_name().to_string(),
        status: SystemStatus::Measured,
        metrics: Some(compute_retrieval_metrics(
            &ranking,
            &abstention,
            BootstrapConfig::default(),
        )),
        counts: Some(ItemCounts {
            total: rrs.len() as u64,
            answer: rrs.len() as u64,
            answer_applicable: rrs.len() as u64,
            abstention_evaluated: rrs.len() as u64,
            ..ItemCounts::default()
        }),
        latency: None,
        config: BTreeMap::new(),
    }
}

fn run(arms: Vec<ArmResult>, scores: Vec<CaseScore>) -> RunOutput {
    let mut config = BTreeMap::new();
    config.insert("seed".to_string(), "7".to_string());
    config.insert(
        "cases_path".to_string(),
        "benchmarks/intelligence/cases-dev-v1.json".to_string(),
    );
    config.insert(
        "fixture_path".to_string(),
        "benchmarks/intelligence/fixture-v1".to_string(),
    );
    let mut dataset_hashes = BTreeMap::new();
    dataset_hashes.insert("manifest".to_string(), "blake3:aa".to_string());
    dataset_hashes.insert("cases".to_string(), "blake3:bb".to_string());
    RunOutput {
        schema_version: RUN_SCHEMA_VERSION,
        split: Split::Dev,
        set_id: "dev-v1".to_string(),
        fixture_version: "fixture-v1".to_string(),
        synthetic: true,
        dataset_hashes,
        config,
        outcomes: Vec::new(),
        arms,
        learned: learned_result(),
        access: Vec::new(),
        diagnostics: Vec::new(),
        materialisations: Vec::new(),
        nondeterminism: Vec::new(),
        warnings: Vec::new(),
        case_resources: Vec::new(),
        case_scores: scores,
        answers: Vec::new(),
        run_resources: None,
        commit: None,
        dirty: None,
        build_commit: None,
        record_index: BTreeMap::new(),
    }
}

fn arm_result(arm: ArmId, category: Option<Category>, rrs: &[f64]) -> ArmResult {
    ArmResult {
        arm,
        split: Split::Dev,
        category,
        result: measured(arm, rrs),
    }
}

fn inputs(run_output: RunOutput) -> ReportInputs {
    ReportInputs {
        run_dir: "/tmp/run".to_string(),
        run: Some(run_output),
        ..ReportInputs::default()
    }
}

fn row(arm: ArmId, category: Category, mrr: f64, applicable: bool) -> TableRow {
    TableRow {
        arm,
        category: Some(category),
        applicable,
        note: None,
        status: "measured".to_string(),
        n: 10,
        answer_n: 10,
        mrr: Some(MetricValue {
            value: Some(mrr),
            n: 10,
            ci95: None,
        }),
        recall_at_5: None,
        evidence_recall_at_10: None,
        abstention_precision: None,
        abstention_recall: None,
        latency_p50_ms: None,
        latency_p95_ms: None,
    }
}

#[test]
fn report_lists_every_not_measured_item_with_reason() {
    // A run directory with run.json only: every other artefact is absent.
    let report = build_report(&inputs(run(Vec::new(), Vec::new())));
    let items = &report.not_measured;
    assert!(items
        .iter()
        .all(|i| !i.reason.trim().is_empty() && !i.status.is_empty()));
    let find = |needle: &str| items.iter().find(|i| i.item.contains(needle));

    let p15d = find("P15.D").expect("P15.D listed");
    assert_eq!(p15d.status, "DEFERRED");
    assert!(p15d.deferred);
    assert_eq!(p15d.decided_by.as_deref(), Some("OD-26"));
    for metric in EXECUTIVE_METRICS {
        let item = find(metric).unwrap_or_else(|| panic!("{metric} listed"));
        assert_eq!(item.status, "NOT_MEASURED");
        assert_eq!(item.reason, EXECUTIVE_NOT_MEASURED_REASON);
    }
    assert!(find("model approval").is_some());
    assert!(find("public sets").is_some());
    for absent in [
        "transport parity",
        "REST forbidden",
        "overhead A/B",
        "fallback under injected faults",
        "leakage counts",
        "gate verdicts",
        "previously-seen set coding.json",
        "previously-seen set graph-discovery",
        "environment at run time",
        "run resources",
        "strongest baseline on held-out MRR",
    ] {
        assert!(find(absent).is_some(), "{absent} missing from not_measured");
    }
    // Every category without a case is listed too.
    for category in Category::ALL {
        assert!(find(&format!("category {category}")).is_some());
    }
    // SV-F04: the section 7 metrics this baseline does not measure.
    for metric in [
        "GPU use",
        "model loading and training time",
        "dataset and artefact sizes for learned models",
        "cache tokens",
        "total operating cost",
        "seeding-failure rate",
    ] {
        assert!(find(metric).is_some(), "{metric} missing from not_measured");
    }
    // SV-F06: an empty category names its reason and covering gate.
    let offline = find("category offline").expect("offline listed");
    assert!(offline.reason.contains("G3"), "{}", offline.reason);
    let recovery = find("category failure_recovery").expect("failure_recovery listed");
    assert!(recovery.reason.contains("fallback"), "{}", recovery.reason);
    let switching = find("category interface_switching").expect("interface_switching listed");
    assert!(switching.reason.contains("G1"), "{}", switching.reason);
    // The caveats name OD-39, the S03 limit and the learned A/B label.
    let caveats = report.caveats.join("\n");
    for needle in [
        "OD-39",
        "by construction",
        "OD-37 answer 11",
        "disabled-path identity check, no model, expected delta 0 within noise",
    ] {
        assert!(
            caveats.contains(needle),
            "{needle} missing from the caveats"
        );
    }
    // The agreement table is always there; frozen hashes only with FROZEN.json.
    assert_eq!(report.label_agreement.len(), 16);
    assert!(report.frozen_hashes.is_empty());
    assert!(find("frozen dataset hashes").is_some());

    let markdown = markdown::to_markdown(&report);
    assert!(markdown.contains("## Not measured and why"));
    for item in items {
        assert!(
            markdown.contains(&item.reason),
            "{} not in REPORT.md",
            item.item
        );
    }
}

#[test]
fn ci_including_zero_is_inconclusive() {
    let interval = |low, high| Some(Interval { low, high });
    assert_eq!(
        verdict_for(interval(-0.1, 0.2)),
        DifferenceVerdict::Inconclusive
    );
    assert_eq!(
        verdict_for(interval(0.0, 0.2)),
        DifferenceVerdict::Inconclusive
    );
    assert_eq!(
        verdict_for(interval(-0.2, 0.0)),
        DifferenceVerdict::Inconclusive
    );
    assert_eq!(verdict_for(None), DifferenceVerdict::Inconclusive);
    assert_eq!(verdict_for(interval(0.05, 0.2)), DifferenceVerdict::ABetter);
    assert_eq!(
        verdict_for(interval(-0.3, -0.01)),
        DifferenceVerdict::BBetter
    );
    assert!(is_inconclusive(interval(-0.1, 0.1)));
    assert!(!is_inconclusive(interval(0.1, 0.3)));

    // Equal arms: every paired delta is 0, so the CI is [0, 0].
    let mut scores = Vec::new();
    for i in 0..12 {
        let rr = if i % 2 == 0 { 1.0 } else { 0.5 };
        let case = format!("c{i}");
        scores.push(score(&case, ArmId::Hybrid, Category::SingleFact, rr));
        scores.push(score(&case, ArmId::Lexical, Category::SingleFact, rr));
    }
    let d = difference(
        "equal",
        None,
        ArmId::Hybrid,
        ArmId::Lexical,
        &scores,
        BootstrapConfig::default(),
    );
    assert_eq!(d.n, 12);
    assert_eq!(d.delta, Some(0.0));
    assert_eq!(d.verdict, DifferenceVerdict::Inconclusive);

    // Mixed signs: the CI straddles 0.
    let mut mixed = Vec::new();
    for i in 0..12 {
        let case = format!("m{i}");
        let (a, b) = if i % 2 == 0 { (1.0, 0.0) } else { (0.0, 1.0) };
        mixed.push(score(&case, ArmId::Hybrid, Category::SingleFact, a));
        mixed.push(score(&case, ArmId::Lexical, Category::SingleFact, b));
    }
    let d = difference(
        "mixed",
        None,
        ArmId::Hybrid,
        ArmId::Lexical,
        &mixed,
        BootstrapConfig::default(),
    );
    assert_eq!(d.verdict, DifferenceVerdict::Inconclusive);
    let ci = d.ci95.expect("a CI");
    assert!(ci.low <= 0.0 && ci.high >= 0.0);

    // A uniform lead is not inconclusive.
    let mut lead = Vec::new();
    for i in 0..12 {
        let case = format!("l{i}");
        lead.push(score(&case, ArmId::Hybrid, Category::SingleFact, 1.0));
        lead.push(score(&case, ArmId::Lexical, Category::SingleFact, 0.5));
    }
    let d = difference(
        "lead",
        None,
        ArmId::Hybrid,
        ArmId::Lexical,
        &lead,
        BootstrapConfig::default(),
    );
    assert_eq!(d.verdict, DifferenceVerdict::ABetter);
}

#[test]
fn strongest_baseline_is_per_category_max_of_preregistered_arms() {
    let table = vec![
        row(ArmId::Lexical, Category::SingleFact, 0.40, true),
        row(ArmId::Hybrid, Category::SingleFact, 0.70, true),
        row(ArmId::Semantic, Category::SingleFact, 0.55, true),
        // Not applicable: never competes, whatever its value.
        row(ArmId::Routed, Category::SingleFact, 0.99, false),
        // A tie on another category: pre-registered order wins (lexical
        // before semantic).
        row(ArmId::Semantic, Category::Architecture, 0.50, true),
        row(ArmId::Lexical, Category::Architecture, 0.50, true),
        row(ArmId::CodeGraph, Category::FreshCode, 0.30, true),
    ];
    let best = strongest_baselines(&table, &[], Split::Heldout, BootstrapConfig::default());
    let get = |c: Category| best.iter().find(|b| b.category == c).expect("category");

    let single = get(Category::SingleFact);
    assert_eq!(single.arm, ArmId::Hybrid);
    assert_eq!(single.mrr, 0.70);
    assert_eq!(single.runner_up, Some(ArmId::Semantic));
    assert_eq!(single.split, Split::Heldout);

    let architecture = get(Category::Architecture);
    assert_eq!(architecture.arm, ArmId::Lexical);
    assert_eq!(architecture.runner_up, Some(ArmId::Semantic));
    // No paired scores: the lead has no CI, so nothing is claimed.
    assert!(architecture.inconclusive);

    let fresh = get(Category::FreshCode);
    assert_eq!(fresh.arm, ArmId::CodeGraph);
    assert!(fresh.runner_up.is_none());
    assert!(fresh.inconclusive);

    // One entry per category with a candidate, none for the others.
    assert_eq!(best.len(), 3);
    for b in &best {
        assert!(PREREGISTERED_ARMS.iter().any(|spec| spec.id == b.arm));
        let max = table
            .iter()
            .filter(|r| r.category == Some(b.category) && r.applicable)
            .filter_map(|r| r.mrr.and_then(|m| m.value))
            .fold(f64::MIN, f64::max);
        assert_eq!(b.mrr, max);
    }

    // Through build_report: a memory arm on code-only evidence is not
    // applicable (no metrics, never 0) and cannot be the strongest arm.
    let mut scores = Vec::new();
    for i in 0..4 {
        let case = format!("f{i}");
        let mut s = score(&case, ArmId::Lexical, Category::FreshCode, 0.0);
        s.code_only_evidence = true;
        scores.push(s);
        let mut s = score(&case, ArmId::CodeGraph, Category::FreshCode, 0.5);
        s.code_only_evidence = true;
        scores.push(s);
    }
    let output = run(
        vec![
            arm_result(ArmId::Lexical, Some(Category::FreshCode), &[0.0; 4]),
            arm_result(ArmId::CodeGraph, Some(Category::FreshCode), &[0.5; 4]),
        ],
        scores,
    );
    let report = build_report(&inputs(output));
    let lexical = report
        .table
        .iter()
        .find(|r| r.arm == ArmId::Lexical)
        .expect("lexical row");
    assert!(!lexical.applicable);
    assert!(lexical.mrr.is_none());
    assert!(markdown::to_markdown(&report).contains("not applicable"));
    let fresh = report
        .strongest_baseline
        .iter()
        .find(|b| b.category == Category::FreshCode)
        .expect("fresh_code");
    assert_eq!(fresh.arm, ArmId::CodeGraph);
}

#[test]
fn report_records_env_config_and_hashes() {
    let environment = Environment {
        os: "linux".to_string(),
        arch: "x86_64".to_string(),
        commit: Some("0123abcd".to_string()),
        rustc: Some("rustc 1.0.0".to_string()),
        ..Environment::default()
    };
    let mut input = inputs(run(Vec::new(), Vec::new()));
    input.environment = Some(environment.clone());
    input
        .extra_hashes
        .insert("gates:gates-v1.json".to_string(), "blake3:cc".to_string());
    let report = build_report(&input);

    assert_eq!(report.environment, environment);
    assert_eq!(report.environment_source, "run");
    assert_eq!(report.config.get("seed").map(String::as_str), Some("7"));
    assert_eq!(
        report.dataset_hashes.get("manifest").map(String::as_str),
        Some("blake3:aa")
    );
    assert_eq!(
        report.dataset_hashes.get("cases").map(String::as_str),
        Some("blake3:bb")
    );
    assert!(report.dataset_hashes.contains_key("gates:gates-v1.json"));
    assert!(report.synthetic_data);
    assert_eq!(report.resources.external_spend_usd, 0.0);
    assert!(!report
        .not_measured
        .iter()
        .any(|i| i.item == "environment at run time"));
    assert!(report
        .reproduction
        .iter()
        .any(|c| c == "git checkout 0123abcd"));
    assert!(report.reproduction.iter().any(|c| c
        .contains("ax-bench run --split dev --cases benchmarks/intelligence/cases-dev-v1.json")));

    let markdown = markdown::to_markdown(&report);
    for needle in [
        "0123abcd",
        "x86_64",
        "blake3:aa",
        "blake3:bb",
        "| seed | 7 |",
    ] {
        assert!(markdown.contains(needle), "{needle} not in REPORT.md");
    }
    let back = json::from_json(&json::to_json(&report).expect("json")).expect("parse");
    assert_eq!(back, report);

    // Without environment.json, the report-time capture is used and said so.
    let mut input = inputs(run(Vec::new(), Vec::new()));
    input.report_environment = Some(environment);
    let report = build_report(&input);
    assert_eq!(report.environment_source, "report");
    assert!(report
        .not_measured
        .iter()
        .any(|i| i.item == "environment at run time"));
}

#[test]
fn previously_seen_sets_never_pooled() {
    let coding = json!({
        "questions": [
            {"id": "q1", "relevant": ["m1"]},
            {"id": "q2", "relevant": ["m2", "m3"]},
            {"id": "q3", "relevant": []}
        ]
    });
    let memory_bench = json!({
        "coding": {"questions": [
            {"id": "q1", "ax": ["m1", "x"], "bm25": ["x", "m1"], "abstained": false},
            {"id": "q2", "ax": ["x"], "bm25": ["m3"], "abstained": false},
            {"id": "q3", "ax": [], "bm25": ["x"], "abstained": true}
        ]}
    });
    let fixture_scores: Vec<CaseScore> = (0..3)
        .map(|i| score(&format!("c{i}"), ArmId::Hybrid, Category::SingleFact, 1.0))
        .collect();
    let output = run(
        vec![
            arm_result(ArmId::Hybrid, None, &[1.0; 3]),
            arm_result(ArmId::Hybrid, Some(Category::SingleFact), &[1.0; 3]),
        ],
        fixture_scores,
    );
    let mut input = inputs(output);
    input.coding = Some(coding);
    input.memory_bench = Some(memory_bench);
    let report = build_report(&input);

    // The fixture's table holds the fixture cases only.
    let hybrid = report
        .table
        .iter()
        .find(|r| r.arm == ArmId::Hybrid && r.category.is_none())
        .expect("hybrid overall");
    assert_eq!(hybrid.n, 3);
    assert_eq!(hybrid.mrr.and_then(|m| m.value), Some(1.0));
    // No arm result is a previously-seen system.
    assert!(report
        .arms
        .iter()
        .all(|a| !a.result.system.starts_with("memory_bench")));

    let coding = report
        .previously_seen
        .iter()
        .find(|s| s.set == "coding.json")
        .expect("coding.json reported");
    assert_eq!(coding.results.len(), 2);
    let ax = coding
        .results
        .iter()
        .find(|r| r.system == "memory_bench_ax")
        .expect("ax");
    let counts = ax.counts.expect("counts");
    assert_eq!((counts.total, counts.answer, counts.abstain), (3, 2, 1));
    // q1 rank 1, q2 miss: MRR 0.5 over the set's own two answer items.
    let mrr = ax.metrics.as_ref().and_then(|m| m.mrr.value);
    assert_eq!(mrr, Some(0.5));
    let bm25 = coding
        .results
        .iter()
        .find(|r| r.system == "memory_bench_bm25")
        .expect("bm25");
    // bm25: q1 rank 2, q2 rank 1.
    assert_eq!(bm25.metrics.as_ref().and_then(|m| m.mrr.value), Some(0.75));
    assert!(report
        .previously_seen
        .iter()
        .any(|s| s.set == "graph-discovery-independent.json"));

    // REPORT.md keeps them in their own section, after the fixture tables.
    let markdown = markdown::to_markdown(&report);
    let fixture_at = markdown
        .find("## Results per arm and category")
        .expect("table");
    let seen_at = markdown
        .find("## Previously-seen sets (never pooled)")
        .expect("section");
    assert!(seen_at > fixture_at);
    let fixture_section = &markdown[fixture_at..seen_at];
    assert!(!fixture_section.contains("memory_bench"));
    assert!(markdown[seen_at..].contains("memory_bench_ax"));
}

#[test]
fn report_prints_frozen_and_computed_hashes_side_by_side() {
    let frozen: crate::frozen::Frozen = serde_json::from_str(include_str!(
        "../../../../benchmarks/intelligence/FROZEN.json"
    ))
    .expect("FROZEN.json parses");
    let mut inputs = inputs(run(Vec::new(), Vec::new()));
    inputs.frozen = Some(frozen);
    let report = build_report(&inputs);
    assert_eq!(report.frozen_hashes.len(), 4);
    // The test run's made-up hashes do not match the freeze.
    let manifest = &report.frozen_hashes[0];
    assert_eq!(manifest.computed.as_deref(), Some("blake3:aa"));
    assert_eq!(manifest.matches, Some(false));
    // A dev run computes no held-out hash.
    assert_eq!(report.frozen_hashes[2].computed, None);
    assert!(report.caveats.iter().any(|c| c.contains("FROZEN.json")));
    let markdown = markdown::to_markdown(&report);
    assert!(markdown.contains("## Frozen dataset (FROZEN.json)"));
    assert!(markdown.contains("Label agreement"));
    assert!(markdown.contains("disabled-path identity check, no model, expected delta 0"));
}
