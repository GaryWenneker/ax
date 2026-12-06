//! The hybrid memory provider returns exactly what public recall returns.

use ax_memory::provider::{
    HybridProvider, MemoryProvider, ProviderQuery, QueryPurpose, RecallScope,
    PROVIDER_SCHEMA_VERSION,
};
use ax_memory::{recall, remember, search, Depth, RememberInput, SearchRequest};

async fn open_db(dir: &std::path::Path) -> ax_db::Database {
    ax_db::Database::open(&dir.join("ax.db")).await.unwrap()
}

fn note(title: &str, body: &str, files: Vec<String>) -> RememberInput {
    RememberInput {
        title: title.into(),
        body: body.into(),
        kind: Some("decision".into()),
        tags: vec![],
        files,
        source: Some("test".into()),
    }
}

async fn seed(pool: &sqlx::SqlitePool) {
    for (title, body, files) in [
        (
            "Retry locked database writes",
            "Wrap every write in retry_locked so a busy lock does not fail the turn.",
            vec!["crates/db/src/lib.rs".to_string()],
        ),
        (
            "Lock order for the vault",
            "Take the vault lock before the index lock to avoid a retry storm.",
            vec![],
        ),
        (
            "Retry budget for sync",
            "Sync retries three times, then reports the lock holder.",
            vec!["crates/sync/src/lib.rs".to_string()],
        ),
    ] {
        remember(pool, note(title, body, files)).await.unwrap();
    }
}

#[tokio::test]
async fn hybrid_provider_equals_hot_search() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    seed(db.pool()).await;
    // P02-R04 (backwards compatibility): several texts, including one that
    // matches nothing, several limits, and both purposes that rank the
    // injectable set.
    let cases = [
        ("retry lock", 5),
        ("retry lock", 1),
        ("vault lock order", 3),
        ("nothing matches zzqx", 5),
    ];
    for files in [vec![], vec!["crates/db/src/lib.rs".to_string()]] {
        for (text, limit) in cases {
            let expected = search(
                db.pool(),
                &SearchRequest {
                    query: text.into(),
                    depth: Depth::Hot,
                    files: files.clone(),
                    limit,
                    ..SearchRequest::default()
                },
            )
            .await
            .unwrap();
            let expected: Vec<(String, f64)> = expected
                .into_iter()
                .map(|m| (m.memory.id, m.score))
                .collect();
            for purpose in [QueryPurpose::Recall, QueryPurpose::Preflight] {
                let query = ProviderQuery {
                    files: files.clone(),
                    purpose,
                    ..ProviderQuery::new(text, limit)
                };
                let got = HybridProvider::new(RecallScope::Injectable)
                    .retrieve(db.pool(), &query)
                    .await
                    .unwrap();
                assert_eq!(got.schema_version, PROVIDER_SCHEMA_VERSION);
                assert_eq!(got.provider.id, "hybrid");
                let got: Vec<(String, f64)> = got
                    .items
                    .into_iter()
                    .map(|i| (i.memory_id, i.score))
                    .collect();
                assert_eq!(got, expected, "{text:?} limit {limit} {purpose:?}");
            }
        }
    }
}

#[tokio::test]
async fn hybrid_provider_with_all_scope_equals_recall() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    seed(db.pool()).await;
    for text in ["vault lock order", "retry lock", "nothing matches zzqx"] {
        let expected: Vec<String> = recall(db.pool(), text, 5)
            .await
            .unwrap()
            .into_iter()
            .map(|m| m.memory.id)
            .collect();
        let got: Vec<String> = HybridProvider::new(RecallScope::All)
            .retrieve(db.pool(), &ProviderQuery::new(text, 5))
            .await
            .unwrap()
            .items
            .into_iter()
            .map(|i| i.memory_id)
            .collect();
        assert_eq!(got, expected, "{text:?}");
    }
}
