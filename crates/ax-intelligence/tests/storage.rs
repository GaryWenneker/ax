//! Plan 08 of docs/specs/ax-intelligence: schema versions and the result cache.

use ax_intelligence::cache::{Cache, CacheHit, CacheKey};
use ax_intelligence::contract::{
    Execution, IntelligenceResponse, ResponseStatus, TaskKind, Usage, CONTRACT_VERSION,
};
use ax_intelligence::storage::{self, Scope, VERSIONS};
use sqlx::sqlite::SqlitePoolOptions;
use sqlx::{Row, SqlitePool};

const MB: u64 = 1024 * 1024;

/// A database that already holds another feature's table and row, the way a
/// project `ax.db` does.
async fn existing_db(dir: &tempfile::TempDir) -> SqlitePool {
    let pool = SqlitePoolOptions::new()
        .max_connections(2)
        .connect_with(ax_db::connect_options(&dir.path().join("ax.db"), true))
        .await
        .unwrap();
    sqlx::query("CREATE TABLE nodes (id INTEGER PRIMARY KEY, name TEXT NOT NULL)")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("CREATE INDEX idx_nodes_name ON nodes (name)")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO nodes (name) VALUES ('main'), ('parse')")
        .execute(&pool)
        .await
        .unwrap();
    pool
}

/// Every schema object and every `nodes` row, as text.
async fn snapshot(pool: &SqlitePool) -> Vec<String> {
    let mut lines: Vec<String> = sqlx::query(
        "SELECT type, name, COALESCE(sql, '') AS sql FROM sqlite_master ORDER BY type, name",
    )
    .fetch_all(pool)
    .await
    .unwrap()
    .iter()
    .filter(|row| !row.get::<String, _>("name").starts_with("sqlite_"))
    .map(|row| {
        format!(
            "{} {} {}",
            row.get::<String, _>("type"),
            row.get::<String, _>("name"),
            row.get::<String, _>("sql")
        )
    })
    .collect();
    for row in sqlx::query("SELECT id, name FROM nodes ORDER BY id")
        .fetch_all(pool)
        .await
        .unwrap()
    {
        lines.push(format!(
            "row {} {}",
            row.get::<i64, _>("id"),
            row.get::<String, _>("name")
        ));
    }
    lines
}

async fn intelligence_tables(pool: &SqlitePool) -> Vec<String> {
    sqlx::query("SELECT name FROM sqlite_master WHERE type = 'table' AND name LIKE 'intelligence_%' ORDER BY name")
        .fetch_all(pool)
        .await
        .unwrap()
        .iter()
        .map(|row| row.get::<String, _>("name"))
        .collect()
}

fn key() -> CacheKey {
    CacheKey {
        task_type: "context_validation".into(),
        project_id: "proj-a".into(),
        tenant_id: "tenant-1".into(),
        provider_id: "mock".into(),
        model_id: "mock-1".into(),
        model_version: "1".into(),
        prompt_version: "context/1".into(),
        policy_version: "p1".into(),
        context_hash: "c0ffee".into(),
        source_revision_hash: "5116d8f1".into(),
        schema_version: 1,
        generation_parameters: "{}".into(),
    }
}

fn response(status: ResponseStatus) -> IntelligenceResponse {
    IntelligenceResponse {
        schema_version: CONTRACT_VERSION,
        task: TaskKind::ContextValidation,
        request_id: "req-1".into(),
        project_id: "proj-a".into(),
        status,
        findings: Vec::new(),
        output: Some(serde_json::json!({"relevant_context_ids": ["mem_128"]})),
        usage: Usage {
            input_tokens: 100,
            output_tokens: 20,
            estimated_cost: 0.002,
            actual_cost: Some(0.0019),
            ..Usage::default()
        },
        execution: Execution {
            provider: "mock".into(),
            model: "mock-1".into(),
            latency_ms: 321,
            ..Execution::default()
        },
    }
}

// ---- H1 ----------------------------------------------------------------------

#[tokio::test]
async fn h1_reading_the_version_before_first_use_gives_0_and_creates_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let pool = existing_db(&dir).await;
    let before = snapshot(&pool).await;
    assert_eq!(storage::version(&pool, Scope::Project).await.unwrap(), 0);
    assert_eq!(storage::version(&pool, Scope::User).await.unwrap(), 0);
    assert_eq!(snapshot(&pool).await, before);
}

#[tokio::test]
async fn h1_first_use_creates_version_1_with_every_table() {
    let dir = tempfile::tempdir().unwrap();
    let pool = existing_db(&dir).await;
    assert_eq!(
        storage::migrate(&pool, Scope::Project).await.unwrap(),
        storage::current(Scope::Project)
    );
    assert_eq!(storage::version(&pool, Scope::Project).await.unwrap(), 1);
    assert_eq!(storage::version(&pool, Scope::User).await.unwrap(), 0);
    assert_eq!(
        intelligence_tables(&pool).await,
        [
            "intelligence_audit",
            "intelligence_cache_counters",
            "intelligence_evaluations",
            "intelligence_feedback",
            "intelligence_jobs",
            "intelligence_profiles",
            "intelligence_proposals",
            "intelligence_requests",
            "intelligence_results",
            "intelligence_schedules",
            "intelligence_schema_versions",
        ]
    );
    // A second call changes nothing.
    let after_first = snapshot(&pool).await;
    assert_eq!(storage::migrate(&pool, Scope::Project).await.unwrap(), 1);
    assert_eq!(snapshot(&pool).await, after_first);
}

#[tokio::test]
async fn h1_the_user_scope_has_its_own_tables() {
    let dir = tempfile::tempdir().unwrap();
    let pool = storage::open_user(&dir.path().join("nested").join("intelligence.db"))
        .await
        .unwrap();
    assert_eq!(storage::migrate(&pool, Scope::User).await.unwrap(), 2);
    assert_eq!(storage::current(Scope::User), 2);
    assert_eq!(
        intelligence_tables(&pool).await,
        [
            "intelligence_budgets",
            "intelligence_models",
            "intelligence_policies",
            "intelligence_providers",
            "intelligence_schema_versions",
            "intelligence_shared",
            "intelligence_shared_members",
            "intelligence_usage",
        ]
    );
}

#[tokio::test]
async fn h1_a_failure_at_any_statement_leaves_no_table() {
    for scope in [Scope::Project, Scope::User] {
        let statements = VERSIONS
            .iter()
            .find(|v| v.scope == scope && v.version == 1)
            .unwrap()
            .up
            .len();
        assert!(statements >= 5);
        for index in 0..statements {
            let dir = tempfile::tempdir().unwrap();
            let pool = existing_db(&dir).await;
            let before = snapshot(&pool).await;
            let error = storage::migrate_failing_at(&pool, scope, index)
                .await
                .unwrap_err();
            assert_eq!(error.code(), "storage");
            assert_eq!(
                snapshot(&pool).await,
                before,
                "{scope:?} statement {index} left something behind"
            );
            assert_eq!(storage::version(&pool, scope).await.unwrap(), 0);
            // The same database migrates cleanly afterwards.
            assert_eq!(
                storage::migrate(&pool, scope).await.unwrap(),
                storage::current(scope)
            );
        }
    }
}

// ---- H2 ----------------------------------------------------------------------

#[tokio::test]
async fn h2_up_then_down_gives_back_the_database_as_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let pool = existing_db(&dir).await;
    let before = snapshot(&pool).await;
    storage::migrate(&pool, Scope::Project).await.unwrap();
    storage::migrate(&pool, Scope::User).await.unwrap();
    let cache = Cache::new(&pool, MB);
    cache
        .put(&key(), &response(ResponseStatus::Completed), 60_000, 1_000)
        .await
        .unwrap();

    assert_eq!(
        storage::rollback(&pool, Scope::Project, 0).await.unwrap(),
        0
    );
    assert_eq!(storage::version(&pool, Scope::Project).await.unwrap(), 0);
    assert_eq!(
        storage::version(&pool, Scope::User).await.unwrap(),
        2,
        "the other scope is untouched"
    );
    assert!(intelligence_tables(&pool)
        .await
        .contains(&"intelligence_usage".to_string()));
    assert!(!intelligence_tables(&pool)
        .await
        .contains(&"intelligence_results".to_string()));

    assert_eq!(storage::rollback(&pool, Scope::User, 0).await.unwrap(), 0);
    assert_eq!(intelligence_tables(&pool).await, Vec::<String>::new());
    assert_eq!(snapshot(&pool).await, before);

    // And up again works.
    assert_eq!(storage::migrate(&pool, Scope::Project).await.unwrap(), 1);
}

#[tokio::test]
async fn h2_rollback_to_the_current_version_is_a_no_op_and_above_it_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let pool = existing_db(&dir).await;
    storage::migrate(&pool, Scope::Project).await.unwrap();
    let at_one = snapshot(&pool).await;
    assert_eq!(
        storage::rollback(&pool, Scope::Project, 1).await.unwrap(),
        1
    );
    assert_eq!(snapshot(&pool).await, at_one);
    assert_eq!(
        storage::rollback(&pool, Scope::Project, 2)
            .await
            .unwrap_err()
            .code(),
        "storage"
    );
    assert_eq!(snapshot(&pool).await, at_one);
}

#[test]
fn h2_every_version_drops_exactly_the_tables_it_creates() {
    for step in VERSIONS {
        let created: std::collections::BTreeSet<&str> = step
            .up
            .iter()
            .filter_map(|sql| sql.strip_prefix("CREATE TABLE "))
            .map(|rest| rest.split_whitespace().next().unwrap())
            .collect();
        let dropped: std::collections::BTreeSet<&str> = step
            .down
            .iter()
            .map(|sql| {
                sql.strip_prefix("DROP TABLE IF EXISTS ")
                    .expect("down scripts only drop tables")
            })
            .collect();
        assert_eq!(
            created, dropped,
            "{:?} version {}",
            step.scope, step.version
        );
        assert!(created.iter().all(|name| name.starts_with("intelligence_")));
        for sql in step.up {
            assert!(
                sql.starts_with("CREATE TABLE intelligence_")
                    || sql.starts_with("CREATE INDEX idx_intelligence_"),
                "{sql}"
            );
        }
    }
    assert_eq!(
        VERSIONS.iter().map(|v| v.version).max(),
        Some(storage::current(Scope::User))
    );
    assert_eq!(
        (
            storage::current(Scope::Project),
            storage::current(Scope::User)
        ),
        (1, 2)
    );
}

// ---- H3 ----------------------------------------------------------------------

fn variants() -> Vec<(&'static str, CacheKey)> {
    let base = key();
    let mut out = Vec::new();
    macro_rules! vary {
        ($field:ident) => {{
            let mut k = base.clone();
            k.$field.push('x');
            out.push((stringify!($field), k));
        }};
    }
    vary!(task_type);
    vary!(project_id);
    vary!(tenant_id);
    vary!(provider_id);
    vary!(model_id);
    vary!(model_version);
    vary!(prompt_version);
    vary!(policy_version);
    vary!(context_hash);
    vary!(source_revision_hash);
    vary!(generation_parameters);
    let mut k = base.clone();
    k.schema_version += 1;
    out.push(("schema_version", k));
    out
}

#[tokio::test]
async fn h3_changing_any_one_of_the_twelve_parts_is_a_miss() {
    let dir = tempfile::tempdir().unwrap();
    let pool = existing_db(&dir).await;
    storage::migrate(&pool, Scope::Project).await.unwrap();
    let cache = Cache::new(&pool, MB);
    assert!(cache
        .put(&key(), &response(ResponseStatus::Completed), 60_000, 1_000)
        .await
        .unwrap());
    assert!(cache.get(&key(), 2_000).await.unwrap().is_some());

    let all = variants();
    assert_eq!(all.len(), 12);
    let mut identities = std::collections::BTreeSet::from([key().identity()]);
    for (field, changed) in &all {
        assert!(
            identities.insert(changed.identity()),
            "{field} does not change the identity"
        );
        assert_eq!(cache.get(changed, 2_000).await.unwrap(), None, "{field}");
    }
    assert_eq!(key().identity().len(), 64);
    assert_eq!(key().identity(), key().identity());
}

#[test]
fn h3_the_identity_keeps_field_boundaries() {
    let mut a = key();
    a.provider_id = "ab".into();
    a.model_id = "c".into();
    let mut b = key();
    b.provider_id = "a".into();
    b.model_id = "bc".into();
    assert_ne!(a.identity(), b.identity());
}

// ---- H4, H5, H6 ----------------------------------------------------------------

#[tokio::test]
async fn h4_a_response_that_is_not_completed_is_not_stored() {
    let dir = tempfile::tempdir().unwrap();
    let pool = existing_db(&dir).await;
    storage::migrate(&pool, Scope::Project).await.unwrap();
    let cache = Cache::new(&pool, MB);
    for status in [
        ResponseStatus::Failed,
        ResponseStatus::Blocked,
        ResponseStatus::Degraded,
    ] {
        assert!(!cache
            .put(&key(), &response(status), 60_000, 1_000)
            .await
            .unwrap());
        assert_eq!(cache.get(&key(), 2_000).await.unwrap(), None);
    }
    assert_eq!(cache.stats("proj-a").await.unwrap().entries, 0);
}

#[tokio::test]
async fn h4_a_negative_entry_gives_its_code_until_it_expires() {
    let dir = tempfile::tempdir().unwrap();
    let pool = existing_db(&dir).await;
    storage::migrate(&pool, Scope::Project).await.unwrap();
    let cache = Cache::new(&pool, MB);
    cache
        .put_negative(&key(), "malformed_response", 500, 1_000)
        .await
        .unwrap();
    assert_eq!(
        cache.get(&key(), 1_400).await.unwrap(),
        Some(CacheHit::Negative("malformed_response".into()))
    );
    assert_eq!(cache.stats("proj-a").await.unwrap().negative_entries, 1);
    assert_eq!(
        cache.get(&key(), 1_500).await.unwrap(),
        None,
        "expired exactly at created + ttl"
    );
    // A later success replaces it.
    cache
        .put_negative(&key(), "timeout", 60_000, 2_000)
        .await
        .unwrap();
    assert!(cache
        .put(&key(), &response(ResponseStatus::Completed), 60_000, 2_100)
        .await
        .unwrap());
    assert!(matches!(
        cache.get(&key(), 2_200).await.unwrap(),
        Some(CacheHit::Response(_))
    ));
}

#[tokio::test]
async fn h5_expired_entries_are_removed_by_cleanup() {
    let dir = tempfile::tempdir().unwrap();
    let pool = existing_db(&dir).await;
    storage::migrate(&pool, Scope::Project).await.unwrap();
    let cache = Cache::new(&pool, MB);
    let mut other = key();
    other.context_hash = "beef".into();
    cache
        .put(&key(), &response(ResponseStatus::Completed), 100, 1_000)
        .await
        .unwrap();
    cache
        .put(&other, &response(ResponseStatus::Completed), 10_000, 1_000)
        .await
        .unwrap();
    assert_eq!(cache.stats("proj-a").await.unwrap().entries, 2);
    assert_eq!(cache.cleanup(5_000).await.unwrap(), 1);
    assert_eq!(cache.stats("proj-a").await.unwrap().entries, 1);
    assert!(cache.get(&other, 5_000).await.unwrap().is_some());
}

#[tokio::test]
async fn h5_above_the_size_cap_the_oldest_entries_go_first() {
    let dir = tempfile::tempdir().unwrap();
    let pool = existing_db(&dir).await;
    storage::migrate(&pool, Scope::Project).await.unwrap();
    let one = serde_json::to_string(&response(ResponseStatus::Completed))
        .unwrap()
        .len() as u64;
    // Room for two entries with their provenance, not three.
    let cache = Cache::new(&pool, (one + 200) * 2 + 100);
    let keys: Vec<CacheKey> = (0..4)
        .map(|i| {
            let mut k = key();
            k.context_hash = format!("hash-{i}");
            k
        })
        .collect();
    for (i, k) in keys.iter().enumerate() {
        assert!(cache
            .put(
                k,
                &response(ResponseStatus::Completed),
                60_000,
                1_000 + i as i64
            )
            .await
            .unwrap());
    }
    let stats = cache.stats("proj-a").await.unwrap();
    assert_eq!(stats.entries, 2);
    assert!(stats.bytes <= (one + 200) * 2 + 100);
    assert_eq!(cache.get(&keys[0], 2_000).await.unwrap(), None);
    assert_eq!(cache.get(&keys[1], 2_000).await.unwrap(), None);
    assert!(cache.get(&keys[2], 2_000).await.unwrap().is_some());
    assert!(cache.get(&keys[3], 2_000).await.unwrap().is_some());

    // One response larger than the whole cache is not stored at all.
    let tiny = Cache::new(&pool, 10);
    assert!(!tiny
        .put(&key(), &response(ResponseStatus::Completed), 60_000, 3_000)
        .await
        .unwrap());
}

#[tokio::test]
async fn h6_a_hit_is_marked_cached_costs_nothing_and_is_counted() {
    let dir = tempfile::tempdir().unwrap();
    let pool = existing_db(&dir).await;
    storage::migrate(&pool, Scope::Project).await.unwrap();
    let cache = Cache::new(&pool, MB);
    assert_eq!(cache.get(&key(), 1_000).await.unwrap(), None);
    cache
        .put(&key(), &response(ResponseStatus::Completed), 60_000, 1_000)
        .await
        .unwrap();
    let Some(CacheHit::Response(hit)) = cache.get(&key(), 2_000).await.unwrap() else {
        panic!("expected a response hit");
    };
    assert!(hit.execution.cached);
    assert_eq!(hit.execution.latency_ms, 0);
    assert_eq!(hit.usage.estimated_cost, 0.0);
    assert_eq!(hit.usage.actual_cost, Some(0.0));
    assert_eq!(
        hit.usage.input_tokens, 100,
        "token counts of the original call are kept"
    );
    assert_eq!(hit.output, response(ResponseStatus::Completed).output);
    assert_eq!(hit.execution.provider, "mock");

    let stats = cache.stats("proj-a").await.unwrap();
    assert_eq!((stats.hits, stats.misses, stats.entries), (1, 1, 1));
    assert_eq!(cache.stats("proj-b").await.unwrap(), Default::default());
    let provenance: String = sqlx::query("SELECT provenance FROM intelligence_results")
        .fetch_one(&pool)
        .await
        .unwrap()
        .get("provenance");
    let provenance: serde_json::Value = serde_json::from_str(&provenance).unwrap();
    assert_eq!(provenance["model"], "mock-1");
    assert_eq!(provenance["sourceRevision"], "5116d8f1");
}

#[tokio::test]
async fn e13_another_project_cannot_read_an_entry() {
    let dir = tempfile::tempdir().unwrap();
    let pool = existing_db(&dir).await;
    storage::migrate(&pool, Scope::Project).await.unwrap();
    let cache = Cache::new(&pool, MB);
    cache
        .put(&key(), &response(ResponseStatus::Completed), 60_000, 1_000)
        .await
        .unwrap();
    let mut other = key();
    other.project_id = "proj-b".into();
    assert_eq!(cache.get(&other, 2_000).await.unwrap(), None);
    // Even a row forged under project B with project A's identity is not served to B's key.
    sqlx::query("UPDATE intelligence_results SET identity = ? WHERE project_id = 'proj-a'")
        .bind(other.identity())
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(cache.get(&other, 2_000).await.unwrap(), None);
    assert_eq!(cache.stats("proj-b").await.unwrap().entries, 0);
}

#[tokio::test]
async fn a_row_this_build_cannot_read_is_a_miss() {
    let dir = tempfile::tempdir().unwrap();
    let pool = existing_db(&dir).await;
    storage::migrate(&pool, Scope::Project).await.unwrap();
    let cache = Cache::new(&pool, MB);
    cache
        .put(&key(), &response(ResponseStatus::Completed), 60_000, 1_000)
        .await
        .unwrap();
    sqlx::query("UPDATE intelligence_results SET response_json = '{broken'")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(cache.get(&key(), 2_000).await.unwrap(), None);
}

#[tokio::test]
async fn h1_h2_an_installation_at_version_1_moves_to_2_and_back_without_losing_version_1_data() {
    let dir = tempfile::tempdir().unwrap();
    let pool = existing_db(&dir).await;
    // Bring the user scope to version 1 only, as an earlier build left it.
    let v1 = VERSIONS
        .iter()
        .find(|v| v.scope == Scope::User && v.version == 1)
        .unwrap();
    sqlx::query("CREATE TABLE intelligence_schema_versions (scope TEXT NOT NULL, version INTEGER NOT NULL, applied_at_ms INTEGER NOT NULL, PRIMARY KEY (scope, version))").execute(&pool).await.unwrap();
    for statement in v1.up {
        sqlx::query(*statement).execute(&pool).await.unwrap();
    }
    sqlx::query("INSERT INTO intelligence_schema_versions VALUES ('user', 1, 0)")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO intelligence_budgets (scope, scope_id, period, limit_micros, currency) VALUES ('user', '*', 'month', 10000000, 'EUR')").execute(&pool).await.unwrap();
    let at_one = snapshot(&pool).await;
    assert_eq!(storage::version(&pool, Scope::User).await.unwrap(), 1);

    // A failure inside version 2 leaves version 1 exactly as it was.
    for index in 0..2 {
        assert_eq!(
            storage::migrate_failing_at(&pool, Scope::User, index)
                .await
                .unwrap_err()
                .code(),
            "storage"
        );
        assert_eq!(snapshot(&pool).await, at_one);
        assert_eq!(storage::version(&pool, Scope::User).await.unwrap(), 1);
    }
    assert_eq!(storage::migrate(&pool, Scope::User).await.unwrap(), 2);
    assert!(intelligence_tables(&pool)
        .await
        .contains(&"intelligence_shared".to_string()));
    let kept: i64 = sqlx::query("SELECT limit_micros FROM intelligence_budgets")
        .fetch_one(&pool)
        .await
        .unwrap()
        .get("limit_micros");
    assert_eq!(kept, 10_000_000, "version 1 data survives the upgrade");

    // Down one version: back to the version 1 schema, budget row still there.
    assert_eq!(storage::rollback(&pool, Scope::User, 1).await.unwrap(), 1);
    assert_eq!(snapshot(&pool).await, at_one);
    let kept: i64 = sqlx::query("SELECT COUNT(*) AS n FROM intelligence_budgets")
        .fetch_one(&pool)
        .await
        .unwrap()
        .get("n");
    assert_eq!(kept, 1);
}

/// Two first uses at the same moment, from separate connection pools as two
/// processes would have: both succeed and the schema is created once.
#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn h1_concurrent_first_use_migrates_once() {
    for round in 0..40 {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("intelligence.db");
        let mut tasks = Vec::new();
        for _ in 0..8 {
            let path = path.clone();
            tasks.push(tokio::spawn(async move {
                let pool = storage::open_user(&path).await.unwrap();
                storage::migrate(&pool, Scope::User).await
            }));
        }
        for task in tasks {
            assert_eq!(
                task.await
                    .unwrap()
                    .unwrap_or_else(|e| panic!("round {round}: {e}")),
                storage::current(Scope::User)
            );
        }
        let pool = storage::open_user(&path).await.unwrap();
        let rows: i64 = sqlx::query("SELECT COUNT(*) AS n FROM intelligence_schema_versions")
            .fetch_one(&pool)
            .await
            .unwrap()
            .get("n");
        assert_eq!(
            rows,
            i64::from(storage::current(Scope::User)),
            "round {round}: each version recorded once"
        );
    }
}

/// ADR-006 (AX-SPEC-INTELLIGENCE-001): trained models, adapters and weights
/// live only in the `ax-neural` registry. Intelligence versions settings
/// profiles and keeps no model artifact, so no table here may grow a column
/// for one.
#[test]
fn adr_006_no_intelligence_table_records_a_model_artifact() {
    for version in VERSIONS {
        for statement in version.up {
            let lower = statement.to_lowercase();
            for word in ["checksum", "adapter", "weights", "artifact", "base_model"] {
                assert!(
                    !lower.contains(word),
                    "schema version {} would store a model artifact ({word}): {statement}",
                    version.version
                );
            }
        }
    }
}
