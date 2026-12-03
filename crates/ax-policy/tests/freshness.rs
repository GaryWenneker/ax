//! Policy freshness: cache hits, change detection, single-flight refresh, and
//! an import that never fails with "database is locked" (see
//! `docs/specs/db-contention-and-preflight-latency/SPEC.md`).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ax_policy::freshness::{ensure_policy_fresh, invalidate, PolicyFreshness};
use sqlx::SqlitePool;

/// A private home folder for this test process, so the developer's real
/// `~/.ax/global_policy` never becomes a policy layer here.
fn isolated_home() {
    static HOME: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    HOME.get_or_init(|| {
        let home = tempfile::tempdir().expect("test home");
        std::env::set_var("AX_HOME_DIR", home.path());
        home
    });
}

async fn project() -> (tempfile::TempDir, SqlitePool, PathBuf) {
    isolated_home();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(root.join(".ax")).unwrap();
    let db = ax_db::Database::open(&root.join(".ax").join("ax.db"))
        .await
        .unwrap();
    let pool = db.pool().clone();
    (dir, pool, root.canonicalize().unwrap())
}

fn write_rule(root: &Path, id: &str, body: &str) {
    let dir = ax_policy::agents_share::agents_dir(root).join(ax_policy::paths::RULES_DIR);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join(format!("{id}.mdc")),
        format!("---\nid: {id}\nlevel: CRITICAL\nalwaysApply: true\n---\n{body}\n"),
    )
    .unwrap();
}

async fn stored_body(pool: &SqlitePool, id: &str) -> Option<String> {
    sqlx::query_scalar("SELECT body FROM policy_rules WHERE id = ?")
        .bind(id)
        .fetch_optional(pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn an_unchanged_policy_is_a_cache_hit_and_a_change_refreshes() {
    let (_dir, pool, root) = project().await;
    write_rule(&root, "first", "one");
    let first = ensure_policy_fresh(&pool, &root).await.unwrap();
    assert!(first.refreshed);
    assert!(stored_body(&pool, "first").await.unwrap().contains("one"));

    let second = ensure_policy_fresh(&pool, &root).await.unwrap();
    assert!(second.cache_hit, "{second:?}");

    // A different size changes the fingerprint.
    write_rule(&root, "first", "one, changed");
    let third = ensure_policy_fresh(&pool, &root).await.unwrap();
    assert!(third.refreshed, "{third:?}");
    assert!(stored_body(&pool, "first")
        .await
        .unwrap()
        .contains("one, changed"));
}

#[tokio::test]
async fn a_row_changed_by_another_writer_refreshes() {
    let (_dir, pool, root) = project().await;
    write_rule(&root, "kept", "body");
    ensure_policy_fresh(&pool, &root).await.unwrap();
    // Another process deletes the row (a replaced or repaired database).
    sqlx::query("DELETE FROM policy_rules WHERE id = 'kept'")
        .execute(&pool)
        .await
        .unwrap();
    let again = ensure_policy_fresh(&pool, &root).await.unwrap();
    assert!(again.refreshed, "{again:?}");
    assert!(stored_body(&pool, "kept").await.is_some());
}

#[tokio::test]
async fn invalidate_forces_the_next_refresh() {
    let (_dir, pool, root) = project().await;
    write_rule(&root, "r", "b");
    ensure_policy_fresh(&pool, &root).await.unwrap();
    invalidate(&root);
    assert!(ensure_policy_fresh(&pool, &root).await.unwrap().refreshed);
}

#[tokio::test]
async fn concurrent_callers_coalesce_into_one_refresh() {
    let (_dir, pool, root) = project().await;
    write_rule(&root, "r", "b");
    let calls = (0..16).map(|_| {
        let pool = pool.clone();
        let root = root.clone();
        tokio::spawn(async move { ensure_policy_fresh(&pool, &root).await.unwrap() })
    });
    let results = futures_join_all(calls).await;
    let refreshed = results.iter().filter(|r| r.refreshed).count();
    assert_eq!(refreshed, 1, "{results:?}");
}

async fn futures_join_all(
    handles: impl Iterator<Item = tokio::task::JoinHandle<PolicyFreshness>>,
) -> Vec<PolicyFreshness> {
    let mut out = Vec::new();
    for handle in handles {
        out.push(handle.await.unwrap());
    }
    out
}

#[tokio::test]
async fn an_unchanged_import_does_not_wait_for_another_writer() {
    let (_dir, pool, root) = project().await;
    write_rule(&root, "r", "b");
    ax_policy::index::ensure_policy_ready(&pool, &root)
        .await
        .unwrap();
    // Another connection holds the write lock, like a sync or a usage write.
    let mut writer = pool.acquire().await.unwrap();
    sqlx::query("BEGIN IMMEDIATE")
        .execute(&mut *writer)
        .await
        .unwrap();
    let started = Instant::now();
    // An unchanged policy needs no write, so it neither fails with
    // "database is locked" nor waits for the writer.
    ax_policy::index::ensure_policy_ready(&pool, &root)
        .await
        .expect("an unchanged import failed while another connection wrote");
    assert!(started.elapsed() < Duration::from_secs(2));
    sqlx::query("ROLLBACK").execute(&mut *writer).await.unwrap();
}

#[tokio::test]
async fn a_changed_import_waits_for_another_writer_instead_of_failing() {
    let (_dir, pool, root) = project().await;
    write_rule(&root, "r", "b");
    ax_policy::index::ensure_policy_ready(&pool, &root)
        .await
        .unwrap();
    write_rule(&root, "r", "b, changed");
    let mut writer = pool.acquire().await.unwrap();
    sqlx::query("BEGIN IMMEDIATE")
        .execute(&mut *writer)
        .await
        .unwrap();
    let import = {
        let pool = pool.clone();
        let root = root.clone();
        tokio::spawn(async move { ax_policy::index::ensure_policy_ready(&pool, &root).await })
    };
    tokio::time::sleep(Duration::from_millis(300)).await;
    sqlx::query("COMMIT").execute(&mut *writer).await.unwrap();
    drop(writer);
    import
        .await
        .unwrap()
        .expect("the import failed instead of waiting for the writer");
    assert!(stored_body(&pool, "r").await.unwrap().contains("changed"));
}
