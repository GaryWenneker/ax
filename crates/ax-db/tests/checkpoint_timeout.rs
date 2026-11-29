//! A cancelled checkpoint must not hand a zero busy_timeout back to the pool.

use std::time::Duration;

use ax_db::{checkpoint_truncate_nowait, Database};

#[tokio::test]
async fn cancelled_checkpoints_leave_pooled_connections_waiting_for_locks() {
    let dir = tempfile::tempdir().unwrap();
    let db = Database::open(&dir.path().join("ax.db")).await.unwrap();
    let pool = db.pool().clone();
    let expected: i64 = sqlx::query_scalar("PRAGMA busy_timeout")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(expected > 0);
    // Cut checkpoints off at many points, then look at every pooled
    // connection's timeout.
    for micros in [1u64, 5, 20, 50, 100, 200, 500, 1000, 2000] {
        for _ in 0..5 {
            let _ = tokio::time::timeout(
                Duration::from_micros(micros),
                checkpoint_truncate_nowait(&pool),
            )
            .await;
        }
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    let mut held = Vec::new();
    for _ in 0..pool.size() {
        let mut conn = pool.acquire().await.unwrap();
        let t: i64 = sqlx::query_scalar("PRAGMA busy_timeout")
            .fetch_one(&mut *conn)
            .await
            .unwrap();
        assert_eq!(t, expected, "a pooled connection lost its busy_timeout");
        held.push(conn);
    }
}
