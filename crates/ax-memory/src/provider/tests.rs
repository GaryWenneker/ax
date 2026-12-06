//! Provider contract tests. They open real project databases in temp dirs.

use super::*;
use crate::types::RememberInput;

async fn open_db(dir: &std::path::Path) -> ax_db::Database {
    ax_db::Database::open(&dir.join("ax.db")).await.unwrap()
}

fn note(title: &str, body: &str, kind: &str, files: Vec<String>) -> RememberInput {
    RememberInput {
        title: title.into(),
        body: body.into(),
        kind: Some(kind.into()),
        tags: vec![],
        files,
        source: Some("test".into()),
    }
}

/// A few memories that share "retry" and "lock", so rankings have ties to break.
async fn seed(pool: &SqlitePool, tag: &str) -> Vec<String> {
    let mut ids = Vec::new();
    for (title, body, kind, files) in [
        (
            "Retry locked database writes",
            "Wrap every write in retry_locked so a busy lock does not fail the turn.",
            "decision",
            vec!["crates/db/src/lib.rs".to_string()],
        ),
        (
            "Lock order for the vault",
            "Take the vault lock before the index lock to avoid a retry storm.",
            "convention",
            vec![],
        ),
        (
            "Retry budget for sync",
            "Sync retries three times, then reports the lock holder.",
            "bug_fix",
            vec!["crates/sync/src/lib.rs".to_string()],
        ),
        (
            "Unrelated note about colours",
            "The theme uses tokens for every colour.",
            "decision",
            vec![],
        ),
    ] {
        let row = crate::store::remember(pool, note(&format!("{title} {tag}"), body, kind, files))
            .await
            .unwrap();
        ids.push(row.id);
    }
    ids
}

fn all_providers() -> Vec<Box<dyn MemoryProvider>> {
    vec![
        Box::new(LexicalProvider::default()),
        Box::new(SemanticProvider::default()),
        Box::new(StructuralProvider::default()),
        Box::new(HybridProvider::default()),
        Box::new(LearnedProvider::new()),
    ]
}

#[tokio::test]
async fn hybrid_matches_recall_scoped_ids_order_and_scores() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    seed(db.pool(), "alpha").await;

    let cases: Vec<(RecallScope, bool, Vec<String>)> = vec![
        (RecallScope::Injectable, false, vec![]),
        (RecallScope::All, true, vec![]),
        (
            RecallScope::Injectable,
            false,
            vec!["crates/sync/src/lib.rs".to_string()],
        ),
    ];
    for (scope, include_recall_only, files) in cases {
        for text in ["retry lock", "vault lock order", "nothing matches zzqx"] {
            let expected =
                crate::store::recall_scoped(db.pool(), text, 5, &files, false, include_recall_only)
                    .await
                    .unwrap();
            let query = ProviderQuery {
                text: text.into(),
                limit: 5,
                files: files.clone(),
                ..ProviderQuery::default()
            };
            let got = HybridProvider::new(scope)
                .retrieve(db.pool(), &query)
                .await
                .unwrap();
            let expected_ids: Vec<&str> = expected.iter().map(|m| m.memory.id.as_str()).collect();
            let got_ids: Vec<&str> = got.items.iter().map(|i| i.memory_id.as_str()).collect();
            assert_eq!(got_ids, expected_ids, "scope {scope:?} text {text:?}");
            let expected_scores: Vec<f64> = expected.iter().map(|m| m.score).collect();
            let got_scores: Vec<f64> = got.items.iter().map(|i| i.score).collect();
            assert_eq!(got_scores, expected_scores);
            for (rank, item) in got.items.iter().enumerate() {
                assert_eq!(item.rank, rank);
                assert_eq!(
                    item.evidence[0],
                    Evidence::memory_row(item.memory_id.clone())
                );
            }
            assert!(got.claims.is_empty());
            assert!(!got.degraded);
        }
    }
}

#[tokio::test]
async fn hybrid_archive_matches_recall_scoped_archive() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    seed(db.pool(), "alpha").await;
    let expected = crate::store::recall_scoped(db.pool(), "retry lock", 5, &[], true, false)
        .await
        .unwrap();
    let query = ProviderQuery {
        text: "retry lock".into(),
        limit: 5,
        freshness: Freshness {
            as_of_ms: None,
            include_archive: true,
        },
        ..ProviderQuery::default()
    };
    let got = HybridProvider::default()
        .retrieve(db.pool(), &query)
        .await
        .unwrap();
    let expected_ids: Vec<String> = expected.into_iter().map(|m| m.memory.id).collect();
    let got_ids: Vec<String> = got.items.into_iter().map(|i| i.memory_id).collect();
    assert_eq!(got_ids, expected_ids);
}

/// P02-R05-F12: a limit of 0 is clamped to 1 exactly like `search`, so the
/// hybrid answer still equals free-text recall.
#[tokio::test]
async fn hybrid_clamps_limit_zero_like_search() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    seed(db.pool(), "alpha").await;
    let expected: Vec<(String, f64)> = crate::brain::search(
        db.pool(),
        &crate::brain::SearchRequest {
            query: "retry lock".into(),
            depth: crate::brain::Depth::Hot,
            limit: 0,
            ..crate::brain::SearchRequest::default()
        },
    )
    .await
    .unwrap()
    .into_iter()
    .map(|m| (m.memory.id, m.score))
    .collect();
    assert_eq!(expected.len(), 1);
    let query = ProviderQuery {
        text: "retry lock".into(),
        limit: 0,
        ..ProviderQuery::default()
    };
    let got: Vec<(String, f64)> = HybridProvider::new(RecallScope::Injectable)
        .retrieve(db.pool(), &query)
        .await
        .unwrap()
        .items
        .into_iter()
        .map(|item| (item.memory_id, item.score))
        .collect();
    assert_eq!(got, expected);
}

#[tokio::test]
async fn learned_stub_is_unimplemented_and_never_returns_items() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    seed(db.pool(), "alpha").await;
    let learned = LearnedProvider::new();
    assert_eq!(learned.availability(), Availability::Unimplemented);
    assert!(learned.is_advisory());
    assert_eq!(learned.info().kind, ProviderKind::Learned);
    for purpose in [
        QueryPurpose::Recall,
        QueryPurpose::Preflight,
        QueryPurpose::Explore,
        QueryPurpose::Verification,
        QueryPurpose::Other,
    ] {
        let query = ProviderQuery {
            purpose,
            ..ProviderQuery::new("retry lock", 5)
        };
        let error = learned.retrieve(db.pool(), &query).await.unwrap_err();
        assert_eq!(error.code(), "unsupported");
    }
}

#[tokio::test]
async fn only_learned_is_advisory_and_claims_start_as_hypotheses() {
    for provider in all_providers() {
        let advisory = provider.info().kind == ProviderKind::Learned;
        assert_eq!(provider.is_advisory(), advisory, "{:?}", provider.info());
    }
    let claim = Claim::hypothesis("x calls y", vec![Evidence::memory_row("m1")]);
    assert_eq!(claim.status, ClaimStatus::Hypothesis);
}

#[tokio::test]
async fn providers_report_their_identity_and_elapsed_time() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    seed(db.pool(), "alpha").await;
    let query = ProviderQuery {
        files: vec!["crates/db/src/lib.rs".to_string()],
        ..ProviderQuery::new("retry lock", 5)
    };
    let expected_ids = ["lexical", "semantic", "structural", "hybrid", "learned"];
    for (provider, id) in all_providers().into_iter().zip(expected_ids) {
        let info = provider.info();
        assert_eq!(info.id, id);
        assert_eq!(info.version, PROVIDER_VERSION);
        if info.kind == ProviderKind::Learned {
            continue;
        }
        assert_eq!(provider.availability(), Availability::Available);
        let result = provider.retrieve(db.pool(), &query).await.unwrap();
        assert_eq!(result.provider, info);
        assert_eq!(result.schema_version, PROVIDER_SCHEMA_VERSION);
        assert_eq!(result.availability, Availability::Available);
        assert!(result.items.len() <= query.limit);
        assert!(result.claims.is_empty());
        // Set from a real clock; a local query on a tiny DB stays far below a minute.
        assert!(result.elapsed_ms < 60_000, "{}", result.elapsed_ms);
    }
}

#[tokio::test]
async fn lexical_and_semantic_find_the_seeded_memories() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    let ids = seed(db.pool(), "alpha").await;
    let query = ProviderQuery::new("retry locked database writes", 5);
    let lexical = LexicalProvider::default()
        .retrieve(db.pool(), &query)
        .await
        .unwrap();
    assert!(lexical.items.iter().any(|i| i.memory_id == ids[0]));
    let semantic = SemanticProvider::default()
        .retrieve(db.pool(), &query)
        .await
        .unwrap();
    assert!(semantic.items.iter().any(|i| i.memory_id == ids[0]));
    for result in [&lexical, &semantic] {
        for pair in result.items.windows(2) {
            assert!(pair[0].score >= pair[1].score);
            assert_eq!(pair[0].rank + 1, pair[1].rank);
        }
    }
}

#[tokio::test]
async fn a_query_on_one_project_never_sees_another_projects_rows() {
    let dir_a = tempfile::tempdir().unwrap();
    let dir_b = tempfile::tempdir().unwrap();
    let db_a = open_db(dir_a.path()).await;
    let db_b = open_db(dir_b.path()).await;
    let ids_a: std::collections::HashSet<String> =
        seed(db_a.pool(), "alpha").await.into_iter().collect();
    let ids_b: std::collections::HashSet<String> =
        seed(db_b.pool(), "beta").await.into_iter().collect();
    assert!(ids_a.is_disjoint(&ids_b));

    let query = ProviderQuery {
        project: ProjectRef {
            id: Some("project-a".into()),
            root_alias: Some(dir_a.path().display().to_string()),
        },
        files: vec!["crates/db/src/lib.rs".to_string()],
        ..ProviderQuery::new("retry lock beta alpha", 10)
    };
    let mut seen_any = false;
    for provider in all_providers() {
        if provider.info().kind == ProviderKind::Learned {
            continue;
        }
        let result = provider.retrieve(db_a.pool(), &query).await.unwrap();
        for item in &result.items {
            seen_any = true;
            assert!(
                ids_a.contains(&item.memory_id),
                "{} returned a row outside project A",
                provider.info().id
            );
            assert!(!ids_b.contains(&item.memory_id));
        }
    }
    assert!(seen_any, "project A's own rows should be found");
}

#[tokio::test]
async fn point_in_time_and_structural_archive_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    let query = ProviderQuery {
        freshness: Freshness {
            as_of_ms: Some(1),
            include_archive: false,
        },
        ..ProviderQuery::new("retry", 5)
    };
    for provider in all_providers() {
        let error = provider.retrieve(db.pool(), &query).await.unwrap_err();
        assert_eq!(error.code(), "unsupported", "{}", provider.info().id);
    }
    let archive = ProviderQuery {
        freshness: Freshness {
            as_of_ms: None,
            include_archive: true,
        },
        ..ProviderQuery::new("retry", 5)
    };
    let error = StructuralProvider::default()
        .retrieve(db.pool(), &archive)
        .await
        .unwrap_err();
    assert_eq!(error.code(), "unsupported");
}

#[tokio::test]
async fn structural_without_files_is_empty() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    seed(db.pool(), "alpha").await;
    let result = StructuralProvider::default()
        .retrieve(db.pool(), &ProviderQuery::new("retry lock", 5))
        .await
        .unwrap();
    assert!(result.items.is_empty());
}

#[tokio::test]
async fn semantic_archive_probe_sees_sqlite_vec_through_ax_db() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    // `ax_db::Database::open` registers sqlite-vec, so the archive is available.
    assert_eq!(
        SemanticProvider::probe_archive(db.pool()).await,
        Availability::Available
    );
}

#[test]
fn query_and_result_round_trip_json_with_schema_version() {
    let query = ProviderQuery {
        project: ProjectRef {
            id: Some("repl-123".into()),
            root_alias: Some("/work/app".into()),
        },
        session: Some("s1".into()),
        purpose: QueryPurpose::Verification,
        text: "retry lock".into(),
        files: vec!["src/lib.rs".into()],
        freshness: Freshness {
            as_of_ms: None,
            include_archive: true,
        },
        limit: 7,
        ..ProviderQuery::default()
    };
    let json = serde_json::to_value(&query).unwrap();
    assert_eq!(json["schemaVersion"], 1);
    assert_eq!(json["purpose"], "verification");
    assert_eq!(json["project"]["rootAlias"], "/work/app");
    assert_eq!(json["freshness"]["includeArchive"], true);
    let back: ProviderQuery = serde_json::from_value(json).unwrap();
    assert_eq!(back, query);

    let result = ProviderResult {
        schema_version: PROVIDER_SCHEMA_VERSION,
        provider: LearnedProvider::new().info(),
        availability: Availability::Unavailable {
            reason: "not loaded".into(),
        },
        items: vec![ProviderItem {
            memory_id: "m1".into(),
            score: 0.5,
            rank: 0,
            evidence: vec![Evidence::memory_row("m1"), Evidence::file("src/lib.rs")],
        }],
        claims: vec![Claim::hypothesis("m1 is current", vec![])],
        degraded: true,
        elapsed_ms: 3,
    };
    let json = serde_json::to_value(&result).unwrap();
    assert_eq!(json["schemaVersion"], 1);
    assert_eq!(json["provider"]["kind"], "learned");
    assert_eq!(json["availability"]["state"], "unavailable");
    assert_eq!(json["availability"]["reason"], "not loaded");
    assert_eq!(json["items"][0]["memoryId"], "m1");
    assert_eq!(json["items"][0]["evidence"][1]["source"], "file");
    assert_eq!(json["claims"][0]["status"], "hypothesis");
    assert_eq!(json["elapsedMs"], 3);
    let back: ProviderResult = serde_json::from_value(json).unwrap();
    assert_eq!(back, result);

    // A document without schemaVersion reads as version 1.
    let bare: ProviderQuery = serde_json::from_str(r#"{"text":"x","limit":1}"#).unwrap();
    assert_eq!(bare.schema_version, PROVIDER_SCHEMA_VERSION);
}

#[test]
fn error_codes_are_stable() {
    let cases = [
        (
            ProviderError::Unsupported { reason: "r".into() },
            "unsupported",
        ),
        (ProviderError::Disabled { reason: "r".into() }, "disabled"),
        (
            ProviderError::Unavailable { reason: "r".into() },
            "unavailable",
        ),
        (ProviderError::Invalid { reason: "r".into() }, "invalid"),
        (
            ProviderError::Unauthenticated { reason: "r".into() },
            "unauthenticated",
        ),
        (
            ProviderError::Unauthorised { reason: "r".into() },
            "unauthorised",
        ),
        (
            ProviderError::Prohibited { reason: "r".into() },
            "prohibited",
        ),
        (ProviderError::Conflict { reason: "r".into() }, "conflict"),
        (
            ProviderError::TimeoutUncertain { reason: "r".into() },
            "timeout_uncertain",
        ),
        (
            ProviderError::Internal {
                message: "m".into(),
            },
            "internal",
        ),
    ];
    for (error, code) in cases {
        assert_eq!(error.code(), code);
        assert!(error.to_string().starts_with(code));
    }
}

#[test]
fn preflight_purpose_always_ranks_the_injectable_set() {
    assert_eq!(
        RecallScope::All.hot_set(QueryPurpose::Preflight),
        HotSet::Injectable
    );
    assert_eq!(RecallScope::All.hot_set(QueryPurpose::Recall), HotSet::All);
    assert_eq!(
        RecallScope::Injectable.hot_set(QueryPurpose::Recall),
        HotSet::Injectable
    );
}
