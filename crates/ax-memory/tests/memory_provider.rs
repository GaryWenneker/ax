//! The hybrid memory provider returns exactly what public recall returns.

use ax_memory::provider::{
    HybridProvider, MemoryProvider, ProviderQuery, RecallScope, PROVIDER_SCHEMA_VERSION,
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
    for files in [vec![], vec!["crates/db/src/lib.rs".to_string()]] {
        let expected = search(
            db.pool(),
            &SearchRequest {
                query: "retry lock".into(),
                depth: Depth::Hot,
                files: files.clone(),
                limit: 5,
                ..SearchRequest::default()
            },
        )
        .await
        .unwrap();
        let query = ProviderQuery {
            files,
            ..ProviderQuery::new("retry lock", 5)
        };
        let got = HybridProvider::new(RecallScope::Injectable)
            .retrieve(db.pool(), &query)
            .await
            .unwrap();
        assert_eq!(got.schema_version, PROVIDER_SCHEMA_VERSION);
        assert_eq!(got.provider.id, "hybrid");
        let expected: Vec<(String, f64)> = expected
            .into_iter()
            .map(|m| (m.memory.id, m.score))
            .collect();
        let got: Vec<(String, f64)> = got
            .items
            .into_iter()
            .map(|i| (i.memory_id, i.score))
            .collect();
        assert_eq!(got, expected);
    }
}

#[tokio::test]
async fn hybrid_provider_with_all_scope_equals_recall() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    seed(db.pool()).await;
    let expected: Vec<String> = recall(db.pool(), "vault lock order", 5)
        .await
        .unwrap()
        .into_iter()
        .map(|m| m.memory.id)
        .collect();
    let got: Vec<String> = HybridProvider::new(RecallScope::All)
        .retrieve(db.pool(), &ProviderQuery::new("vault lock order", 5))
        .await
        .unwrap()
        .items
        .into_iter()
        .map(|i| i.memory_id)
        .collect();
    assert_eq!(got, expected);
}
