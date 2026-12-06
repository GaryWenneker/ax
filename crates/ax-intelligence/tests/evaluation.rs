//! Plan 20: datasets, metrics, comparison.

use ax_intelligence::evaluation::{self, Dataset, Example, ExampleKind, Outcome, Run};
use ax_intelligence::storage::{self, Scope};
use serde_json::json;

fn example(id: &str, kind: ExampleKind, relevant: &[&str]) -> Example {
    Example {
        id: id.into(),
        kind,
        query: format!("query {id}"),
        relevant: relevant.iter().map(|s| s.to_string()).collect(),
        input: json!(null),
    }
}

fn outcome(id: &str, ranked: &[&str]) -> Outcome {
    Outcome {
        example_id: id.into(),
        ranked: ranked.iter().map(|s| s.to_string()).collect(),
        tokens: 100,
        cost_micros: 2_500,
        latency_ms: 40,
    }
}

fn dataset(n: usize) -> Dataset {
    Dataset {
        name: "t".into(),
        capability: "context".into(),
        provenance: "written for this test".into(),
        examples: (0..n)
            .map(|i| example(&format!("e{i:03}"), ExampleKind::Positive, &["a"]))
            .collect(),
    }
}

#[test]
fn j1_a_dataset_is_checked_hashed_and_split_once_by_its_seed() {
    let data = dataset(200);
    let dev = data.development(7, 25);
    let holdout = data.holdout_for_final(7, 25);
    assert_eq!(dev.len() + holdout.len(), 200);
    assert!(
        dev.iter().all(|d| !holdout.iter().any(|h| h.id == d.id)),
        "the two parts share nothing"
    );
    assert!(
        (30..=70).contains(&holdout.len()),
        "about a quarter: {}",
        holdout.len()
    );
    assert_eq!(
        data.holdout_for_final(7, 25)
            .iter()
            .map(|e| &e.id)
            .collect::<Vec<_>>(),
        holdout.iter().map(|e| &e.id).collect::<Vec<_>>(),
        "the same seed gives the same split"
    );
    assert_ne!(
        data.holdout_for_final(8, 25)
            .iter()
            .map(|e| &e.id)
            .collect::<Vec<_>>(),
        holdout.iter().map(|e| &e.id).collect::<Vec<_>>()
    );
    assert_eq!(data.holdout_for_final(7, 0).len(), 0);
    assert_eq!(data.development(7, 100).len(), 0);

    let mut reordered = data.clone();
    reordered.examples.reverse();
    assert_eq!(
        reordered.hash(),
        data.hash(),
        "order in the file does not change the hash"
    );
    let mut changed = data.clone();
    changed.examples[3].relevant = vec!["b".into()];
    assert_ne!(changed.hash(), data.hash());
    assert_eq!(data.hash().len(), 64);

    let text = serde_json::to_string(&data).unwrap();
    assert_eq!(Dataset::parse(&text).unwrap(), data);
    let twice = json!({"name": "t", "capability": "c", "provenance": "p", "examples": [{"id": "x", "kind": "positive", "query": "q", "relevant": ["a"]}, {"id": "x", "kind": "positive", "query": "q", "relevant": ["a"]}]});
    assert!(Dataset::parse(&twice.to_string()).is_err());
    let negative_with_answer = json!({"name": "t", "capability": "c", "provenance": "p", "examples": [{"id": "x", "kind": "negative", "query": "q", "relevant": ["a"]}]});
    assert!(Dataset::parse(&negative_with_answer.to_string()).is_err());
    let positive_without = json!({"name": "t", "capability": "c", "provenance": "p", "examples": [{"id": "x", "kind": "ambiguous", "query": "q"}]});
    assert!(Dataset::parse(&positive_without.to_string()).is_err());
    assert!(Dataset::parse("{").is_err());
}

#[test]
fn j2_the_metrics_have_their_textbook_values() {
    let examples = [
        example("p1", ExampleKind::Positive, &["a", "b"]),
        example("p2", ExampleKind::Ambiguous, &["c"]),
        example("p3", ExampleKind::Security, &["d"]),
        example("n1", ExampleKind::Negative, &[]),
        example("n2", ExampleKind::Negative, &[]),
    ];
    let refs: Vec<&Example> = examples.iter().collect();
    let outcomes = [
        outcome("p1", &["x", "a", "b", "y"]), // first hit at rank 2
        outcome("p2", &["c"]),                // rank 1
        // p3: no outcome at all, counted as an abstention
        outcome("n1", &[]),    // right to abstain
        outcome("n2", &["z"]), // a false positive
    ];
    let score = evaluation::score(&refs, &outcomes);
    let m = |name: &str| score.metrics[name];
    let close = |a: f64, b: f64| (a - b).abs() < 1e-9;
    assert!(close(m("mrr"), (0.5 + 1.0 + 0.0) / 3.0), "{}", m("mrr"));
    assert!(close(m("recall_at_1"), (0.0 + 1.0 + 0.0) / 3.0));
    assert!(close(m("recall_at_3"), (1.0 + 1.0 + 0.0) / 3.0));
    assert!(close(m("recall_at_10"), 2.0 / 3.0));
    assert!(close(m("precision_at_3"), (2.0 / 3.0 + 1.0 + 0.0) / 3.0));
    // p1: DCG = 1/log2(3) + 1/log2(4); ideal = 1/log2(2) + 1/log2(3).
    let p1 = (1.0 / 3f64.log2() + 0.5) / (1.0 + 1.0 / 3f64.log2());
    assert!(
        close(m("ndcg_at_10"), (p1 + 1.0 + 0.0) / 3.0),
        "{}",
        m("ndcg_at_10")
    );
    assert!(close(m("false_positive_rate"), 0.5));
    assert!(
        close(m("abstention_accuracy"), 3.0 / 5.0),
        "two answered positives and one right abstention of five"
    );
    assert!(
        close(m("tokens"), 400.0) && close(m("cost"), 0.01) && close(m("mean_latency_ms"), 32.0)
    );
    assert_eq!(score.per_example, [0.5, 1.0, 0.0, 1.0, 0.0]);
    assert_eq!(score.samples, 5);

    let nothing = evaluation::score(&[], &[]);
    assert!(nothing.metrics.values().all(|v| *v == 0.0));
}

#[test]
fn j2_a_difference_inside_the_interval_is_no_measured_difference() {
    let data = dataset(60);
    let refs: Vec<&Example> = data.examples.iter().collect();
    let hit: Vec<Outcome> = refs.iter().map(|e| outcome(&e.id, &["a"])).collect();
    let miss: Vec<Outcome> = refs.iter().map(|e| outcome(&e.id, &["x"])).collect();
    // The candidate is right on two more examples of sixty than the baseline, and wrong on two others.
    let mixed = |flip: &[usize]| -> Vec<Outcome> {
        refs.iter()
            .enumerate()
            .map(|(i, e)| {
                outcome(
                    &e.id,
                    if (i % 2 == 0) != flip.contains(&i) {
                        &["a"]
                    } else {
                        &["x"]
                    },
                )
            })
            .collect()
    };
    let all = evaluation::score(&refs, &hit);
    let none = evaluation::score(&refs, &miss);
    let half = evaluation::score(&refs, &mixed(&[]));
    let half_other = evaluation::score(&refs, &mixed(&[0, 1, 2, 3]));

    let better = evaluation::compare(&none, &all, 1);
    assert_eq!(
        (better.verdict, better.difference, better.samples),
        ("better", 1.0, 60)
    );
    assert!(better.interval.0 > 0.0);
    assert_eq!(evaluation::compare(&all, &none, 1).verdict, "worse");
    let same = evaluation::compare(&half, &half, 1);
    assert_eq!(
        (same.verdict, same.difference),
        ("no measured difference", 0.0)
    );
    let noise = evaluation::compare(&half, &half_other, 1);
    assert_eq!(
        noise.verdict, "no measured difference",
        "{:?}",
        noise.interval
    );
    assert!(noise.interval.0 <= 0.0 && noise.interval.1 >= 0.0);
    assert_eq!(
        evaluation::compare(&half, &half_other, 1).interval,
        noise.interval,
        "the same seed gives the same interval"
    );

    // One example proves nothing, even when it flips.
    let one = dataset(1);
    let one_ref: Vec<&Example> = one.examples.iter().collect();
    let single = evaluation::compare(
        &evaluation::score(&one_ref, &[outcome("e000", &["x"])]),
        &evaluation::score(&one_ref, &[outcome("e000", &["a"])]),
        1,
    );
    assert_eq!(
        (single.verdict, single.difference),
        ("no measured difference", 1.0)
    );
}

#[tokio::test]
async fn j4_a_result_is_stored_with_its_dataset_hash_and_listed_newest_first() {
    let dir = tempfile::tempdir().unwrap();
    let pool = storage::open_user(&dir.path().join("ax.db")).await.unwrap();
    storage::migrate(&pool, Scope::Project).await.unwrap();
    let data = dataset(4);
    let refs: Vec<&Example> = data.examples.iter().collect();
    let score = evaluation::score(&refs, &[outcome("e000", &["a"])]);
    for (id, at, strategy) in [
        ("ev-1", 100, "deterministic/1"),
        ("ev-2", 200, "assisted/1"),
    ] {
        let stored = evaluation::store(
            &pool,
            &Run {
                evaluation_id: id,
                project_id: "proj-a",
                dataset: &data,
                split: "development",
                strategy_version: strategy,
                provider: "mock",
                model: "mock-1",
                now_ms: at,
            },
            &score,
        )
        .await
        .unwrap();
        assert_eq!(
            (stored.dataset_hash.clone(), stored.sample_count),
            (data.hash(), 4)
        );
    }
    let listed = evaluation::list(&pool, "proj-a", Some("context"))
        .await
        .unwrap();
    assert_eq!(
        listed
            .iter()
            .map(|r| r.evaluation_id.as_str())
            .collect::<Vec<_>>(),
        ["ev-2", "ev-1"]
    );
    assert_eq!(
        (
            listed[0].strategy_version.as_str(),
            listed[0].split.as_str(),
            listed[0].metrics["mrr"]
        ),
        ("assisted/1", "development", 0.25)
    );
    assert!(evaluation::list(&pool, "proj-a", Some("memory"))
        .await
        .unwrap()
        .is_empty());
    assert!(
        evaluation::list(&pool, "proj-b", None)
            .await
            .unwrap()
            .is_empty(),
        "another project sees nothing"
    );
    assert_eq!(
        evaluation::list(&pool, "proj-a", None).await.unwrap().len(),
        2
    );
}
