//! Plan 18: versioned strategies, approval, activation, rollback, feedback.

use std::collections::BTreeMap;

use ax_intelligence::contract::{EvaluationResult, IntelligenceFeedback};
use ax_intelligence::evaluation::Comparison;
use ax_intelligence::learning::{self, Basis};
use ax_intelligence::proposals::{self, Decider};
use ax_intelligence::storage::{self, Scope};
use ax_intelligence::IntelligenceError;
use serde_json::json;
use sqlx::SqlitePool;

const NOW: i64 = 1_795_953_600_000;
const PROFILE: &str = "context.thresholds";

async fn db(dir: &tempfile::TempDir) -> SqlitePool {
    let pool = storage::open_user(&dir.path().join("ax.db")).await.unwrap();
    storage::migrate(&pool, Scope::Project).await.unwrap();
    pool
}

fn result(split: &str) -> EvaluationResult {
    EvaluationResult {
        schema_version: 1,
        evaluation_id: "ev-9".into(),
        capability: "context".into(),
        dataset_hash: "h".into(),
        split: split.into(),
        strategy_version: "context.thresholds@1".into(),
        provider: "mock".into(),
        model: "mock-1".into(),
        metrics: BTreeMap::new(),
        sample_count: 60,
        created_at_ms: NOW,
    }
}

fn comparison(verdict: &'static str) -> Comparison {
    Comparison {
        baseline: BTreeMap::new(),
        candidate: BTreeMap::new(),
        difference: 0.1,
        interval: (0.02, 0.2),
        verdict,
        samples: 60,
    }
}

fn admin() -> Decider<'static> {
    static SCOPES: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    Decider {
        principal: "gary",
        scopes: SCOPES.get_or_init(|| vec!["ax:admin".to_string()]),
    }
}
}

#[tokio::test]
async fn i11_a_strategy_becomes_active_only_when_measured_better_on_holdout_and_approved() {
    let dir = tempfile::tempdir().unwrap();
    let pool = db(&dir).await;
    assert_eq!(
        learning::active(&pool, "proj-a", PROFILE).await.unwrap(),
        None
    );

    for (params, reason, evidence) in [
        (json!([1]), "r", vec!["ev-1".to_string()]),
        (json!({"a": 1}), " ", vec!["ev-1".to_string()]),
        (json!({"a": 1}), "r", vec![]),
    ] {
        assert_eq!(
            learning::propose(&pool, "proj-a", PROFILE, &params, reason, &evidence, NOW)
                .await
                .unwrap_err()
                .code(),
            "config_invalid"
        );
    }
    let (candidate, proposal) = learning::propose(
        &pool,
        "proj-a",
        PROFILE,
        &json!({"uncertainGap": 0.2}),
        "Fewer model calls at equal completeness.",
        &["ev-9".to_string()],
        NOW,
    )
    .await
    .unwrap();
    assert_eq!((candidate.version, candidate.active), (1, false));
    assert_eq!(
        (
            proposal.target_kind.as_str(),
            proposal.target_id.as_str(),
            proposal.requires.as_str(),
            proposal.original.as_str()
        ),
        ("strategy", "context.thresholds@1", "ax:admin", "{}")
    );
    assert_eq!(proposal.evidence[0].source_id, "ev-9");

    let stored = || async {
        proposals::get(&pool, "proj-a", &proposal.proposal_id)
            .await
            .unwrap()
            .unwrap()
    };
    let try_activate = |proposal: ax_intelligence::contract::IntelligenceProposal,
                        split: &'static str,
                        verdict: &'static str,
                        generator: &'static str,
                        judge: &'static str| {
        let pool = &pool;
        async move {
            let (result, comparison) = (result(split), comparison(verdict));
            learning::activate(
                pool,
                "proj-a",
                PROFILE,
                1,
                &Basis {
                    proposal: &proposal,
                    result: &result,
                    comparison: &comparison,
                    generator,
                    judge,
                },
            )
            .await
        }
    };
    // Not approved yet.
    assert_eq!(
        try_activate(stored().await, "holdout", "better", "", "")
            .await
            .unwrap_err(),
        IntelligenceError::PermissionDenied
    );
    // A reader cannot approve it.
    let reader = Decider {
        principal: "agent",
        scopes: &["ax:write".to_string()],
    };
    assert_eq!(
        proposals::decide(
            &pool,
            "proj-a",
            &proposal.proposal_id,
            "approved",
            &reader,
            NOW
        )
        .await
        .unwrap_err(),
        IntelligenceError::PermissionDenied
    );
    proposals::decide(
        &pool,
        "proj-a",
        &proposal.proposal_id,
        "approved",
        &admin(),
        NOW,
    )
    .await
    .unwrap();

    assert_eq!(
        try_activate(stored().await, "development", "better", "", "")
            .await
            .unwrap_err()
            .code(),
        "config_invalid",
        "a development result is not enough"
    );
    for verdict in ["no measured difference", "worse"] {
        assert_eq!(
            try_activate(stored().await, "holdout", verdict, "", "")
                .await
                .unwrap_err()
                .code(),
            "config_invalid",
            "{verdict}"
        );
    }
    assert_eq!(
        try_activate(
            stored().await,
            "holdout",
            "better",
            "primary/big",
            "primary/big"
        )
        .await
        .unwrap_err()
        .code(),
        "config_invalid",
        "a model may not judge itself"
    );
    let mut other = stored().await;
    other.target_id = "context.thresholds@2".into();
    assert_eq!(
        try_activate(other, "holdout", "better", "", "")
            .await
            .unwrap_err()
            .code(),
        "config_invalid",
        "an approval for another version"
    );
    let mut self_approved = stored().await;
    self_approved.project_id = "proj-b".into();
    assert_eq!(
        try_activate(self_approved, "holdout", "better", "", "")
            .await
            .unwrap_err()
            .code(),
        "config_invalid"
    );
    assert_eq!(
        learning::active(&pool, "proj-a", PROFILE).await.unwrap(),
        None,
        "none of the refused attempts changed anything"
    );

    let activated = try_activate(
        stored().await,
        "holdout",
        "better",
        "primary/big",
        "other/judge",
    )
    .await
    .unwrap();
    assert_eq!(
        (
            activated.version,
            activated.active,
            activated.params.clone()
        ),
        (1, true, json!({"uncertainGap": 0.2}))
    );
    assert_eq!(
        learning::active(&pool, "proj-b", PROFILE).await.unwrap(),
        None,
        "another project is not affected"
    );
}

#[tokio::test]
async fn i11_rollback_puts_the_previous_version_back_exactly() {
    let dir = tempfile::tempdir().unwrap();
    let pool = db(&dir).await;
    let mut ids = Vec::new();
    for (version, params) in [
        (1, json!({"gap": 0.15})),
        (2, json!({"gap": 0.2})),
        (3, json!({"gap": 0.3})),
    ] {
        let (candidate, proposal) = learning::propose(
            &pool,
            "proj-a",
            PROFILE,
            &params,
            "reason",
            &["ev".to_string()],
            NOW + version,
        )
        .await
        .unwrap();
        assert_eq!(candidate.version, version as u32);
        proposals::decide(
            &pool,
            "proj-a",
            &proposal.proposal_id,
            "approved",
            &admin(),
            NOW,
        )
        .await
        .unwrap();
        ids.push(proposal.proposal_id);
    }
    assert_eq!(
        proposals::get(&pool, "proj-a", &ids[1])
            .await
            .unwrap()
            .unwrap()
            .original,
        "{}",
        "nothing was active when version 2 was proposed"
    );
    for version in [1u32, 3] {
        let proposal = proposals::get(&pool, "proj-a", &ids[version as usize - 1])
            .await
            .unwrap()
            .unwrap();
        learning::activate(
            &pool,
            "proj-a",
            PROFILE,
            version,
            &Basis {
                proposal: &proposal,
                result: &result("holdout"),
                comparison: &comparison("better"),
                generator: "",
                judge: "",
            },
        )
        .await
        .unwrap();
    }
    let all = learning::versions(&pool, "proj-a", PROFILE).await.unwrap();
    assert_eq!(
        all.iter()
            .map(|s| (s.version, s.active))
            .collect::<Vec<_>>(),
        [(1, false), (2, false), (3, true)],
        "exactly one version is active"
    );

    let back = learning::rollback(&pool, "proj-a", PROFILE)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (back.version, back.params.clone()),
        (2, json!({"gap": 0.2})),
        "the version before, with its own parameters"
    );
    assert_eq!(
        learning::rollback(&pool, "proj-a", PROFILE)
            .await
            .unwrap()
            .unwrap()
            .version,
        1
    );
    assert_eq!(
        learning::rollback(&pool, "proj-a", PROFILE).await.unwrap(),
        None,
        "before the first version there is the built-in behaviour"
    );
    assert_eq!(
        learning::rollback(&pool, "proj-a", PROFILE)
            .await
            .unwrap_err()
            .code(),
        "config_invalid"
    );
    assert_eq!(
        learning::versions(&pool, "proj-a", PROFILE)
            .await
            .unwrap()
            .len(),
        3,
        "rollback deletes nothing"
    );

    let no_such = proposals::get(&pool, "proj-a", &ids[0])
        .await
        .unwrap()
        .unwrap();
    let mut ghost = no_such.clone();
    ghost.target_id = "context.thresholds@9".into();
    let error = learning::activate(
        &pool,
        "proj-a",
        PROFILE,
        9,
        &Basis {
            proposal: &ghost,
            result: &result("holdout"),
            comparison: &comparison("better"),
            generator: "",
            judge: "",
        },
    )
    .await
    .unwrap_err();
    assert_eq!(error.code(), "config_invalid");
}

#[tokio::test]
async fn i11_feedback_is_counted_and_reported_as_counts() {
    let dir = tempfile::tempdir().unwrap();
    let pool = db(&dir).await;
    let item = |kind: &str, ids: &[&str], project: &str| IntelligenceFeedback {
        schema_version: 1,
        request_id: "r".into(),
        project_id: project.into(),
        kind: kind.into(),
        item_ids: ids.iter().map(|s| s.to_string()).collect(),
        note: String::new(),
        at_ms: NOW,
    };
    for entry in [
        item("accepted", &["m1"], "proj-a"),
        item("rejected", &["m2", "m3"], "proj-a"),
        item("corrected", &["m2"], "proj-a"),
        item("outcome", &[], "proj-a"),
        item("rejected", &["x"], "proj-b"),
    ] {
        learning::feedback(&pool, &entry).await.unwrap();
    }
    assert_eq!(
        learning::feedback(&pool, &item("liked", &[], "proj-a"))
            .await
            .unwrap_err()
            .code(),
        "config_invalid"
    );
    let signals = learning::signals(&pool, "proj-a").await.unwrap();
    assert_eq!(
        (
            signals.accepted,
            signals.rejected,
            signals.corrected,
            signals.outcomes
        ),
        (1, 1, 1, 1)
    );
    assert_eq!(
        signals.weak_items,
        [("m2".to_string(), 2), ("m3".to_string(), 1)],
        "another project's feedback is not counted"
    );
    assert!(signals.note.contains("do not show why"));
    assert_eq!(
        learning::signals(&pool, "proj-c").await.unwrap().weak_items,
        vec![]
    );
}
