//! Phase H.6: offline performance (PERF-001 to PERF-012 in
//! docs/specs/resilient-memory). Ignored by default; run with
//! `cargo test -p ax-usage --test offline_perf -- --ignored --nocapture`.
//! Each measurement prints one `PERF {json}` line. The profile (debug or
//! release) is printed too, because debug numbers are not release numbers.

use std::time::{Duration, Instant, SystemTime};

use ax_memory::offline::{project_identity, SyncBudget, SyncOutcome};
use ax_offline::ops::ListFilter;
use ax_offline::{Event, EventType, Limits, Spool, SpoolDir, Trigger};
use serde_json::json;

fn usage_db_once() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let dir = tempfile::tempdir().unwrap().keep();
        std::env::set_var("AX_USAGE_DB", dir.join("usage.db").display().to_string());
    });
}

fn profile() -> &'static str {
    if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    }
}

/// Resident set size of this process in KiB, from `ps` (not a peak).
fn rss_kib() -> Option<u64> {
    let out = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout).trim().parse().ok()
}

fn report(id: &str, what: &str, mut samples: Vec<Duration>, extra: serde_json::Value) {
    samples.sort();
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    let at = |q: f64| ms(samples[((samples.len() as f64 - 1.0) * q).round() as usize]);
    let line = json!({
        "id": id,
        "what": what,
        "samples": samples.len(),
        "median_ms": at(0.5),
        "p95_ms": at(0.95),
        "p99_ms": at(0.99),
        "max_ms": ms(*samples.last().unwrap()),
        "rss_kib": rss_kib(),
        "profile": profile(),
        "platform": format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
        "extra": extra,
    });
    println!("PERF {line}");
}

async fn setup() -> (
    tempfile::TempDir,
    std::path::PathBuf,
    ax_db::Database,
    String,
) {
    usage_db_once();
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    std::fs::create_dir_all(root.join(".ax")).unwrap();
    let db = ax_db::Database::open(&root.join(".ax/ax.db"))
        .await
        .unwrap();
    let project = project_identity(db.pool()).await.unwrap();
    (tmp, root, db, project)
}

fn publish(spool: &Spool, project: &str, n: u64) -> Vec<Duration> {
    (0..n)
        .map(|i| {
            let mut e = Event::new(
                EventType::DecisionRecorded,
                project,
                format!("offline:agent-{}", i % 4),
                i / 4,
                "agent",
                json!({"title": format!("Decision {i}"), "body": format!("Offline decision number {i}")}),
            );
            e.session_id = Some(format!("sess-{}", i % 10));
            let t = Instant::now();
            spool.publish(&e).unwrap();
            t.elapsed()
        })
        .collect()
}

#[tokio::test]
#[ignore = "benchmark; run with --ignored --nocapture"]
async fn offline_benchmarks() {
    let (_tmp, root, db, project) = setup().await;
    let pool = db.pool();

    // PERF-001: preflight's check on a project whose spool is empty.
    let spool = Spool::init(&root, Some(&project), Limits::default())
        .unwrap()
        .0;
    let mut empty = Vec::new();
    for _ in 0..500 {
        let t = Instant::now();
        let r = ax_usage::offline::sync_for(&root, pool, Trigger::Preflight).await;
        empty.push(t.elapsed());
        assert!(matches!(
            r.map(|r| r.outcome),
            Some(SyncOutcome::Idle) | None
        ));
    }
    report("PERF-001", "preflight sync, empty spool", empty, json!({}));

    // PERF-002: status, empty spool.
    let mut status = Vec::new();
    for _ in 0..200 {
        let t = Instant::now();
        let _ = ax_usage::offline::status_json(&root, Some(pool)).await;
        status.push(t.elapsed());
    }
    report("PERF-002", "status, empty spool", status, json!({}));

    // PERF-003: publishing (what an agent without ax pays per event).
    const QUEUE: u64 = 2000;
    let pub_times = publish(&spool, &project, QUEUE);
    report(
        "PERF-003",
        "publish one event",
        pub_times,
        json!({"queue_after": QUEUE}),
    );
    let disk = spool.storage_bytes().unwrap();

    // PERF-004: status and PERF-005: a filtered listing with a large queue.
    let mut status = Vec::new();
    for _ in 0..50 {
        let t = Instant::now();
        let _ = ax_usage::offline::status_json(&root, Some(pool)).await;
        status.push(t.elapsed());
    }
    report(
        "PERF-004",
        "status, large queue",
        status,
        json!({"queue": QUEUE, "spool_bytes": disk}),
    );
    let filter = ListFilter {
        session_id: Some("sess-3".into()),
        ..ListFilter::default()
    };
    let mut listing = Vec::new();
    for _ in 0..20 {
        let t = Instant::now();
        let l = ax_offline::ops::list_filtered(
            &spool,
            SpoolDir::Pending,
            50,
            SystemTime::now(),
            &filter,
        )
        .unwrap();
        listing.push(t.elapsed());
        assert_eq!(l.matched, (QUEUE / 10) as usize);
    }
    report(
        "PERF-005",
        "filtered listing, large queue",
        listing,
        json!({"queue": QUEUE}),
    );

    // PERF-006: one preflight with a large queue stays within its budget.
    let t = Instant::now();
    let r = ax_usage::offline::sync_for(&root, pool, Trigger::Preflight)
        .await
        .unwrap();
    let pre = t.elapsed();
    let SyncOutcome::Ran(run) = r.outcome else {
        panic!("{:?}", r.outcome)
    };
    report(
        "PERF-006",
        "preflight sync, large queue (budgeted)",
        vec![pre],
        json!({"queue": QUEUE, "imported": run.accepted, "budget_exhausted": run.budget_exhausted}),
    );

    // PERF-007: full import throughput of what is left.
    let left = spool.status(SystemTime::now()).unwrap().pending as f64;
    let t = Instant::now();
    loop {
        let r = ax_usage::offline::sync(&root, pool, "bench", SyncBudget::FULL).await;
        if !matches!(r.outcome, SyncOutcome::Ran(_))
            || spool.status(SystemTime::now()).unwrap().pending == 0
        {
            break;
        }
    }
    let full = t.elapsed();
    assert_eq!(spool.status(SystemTime::now()).unwrap().pending, 0);
    report(
        "PERF-007",
        "full import",
        vec![full],
        json!({"events": left, "events_per_second": left / full.as_secs_f64()}),
    );

    // PERF-008: preflight after the queue is drained (synced/ is full).
    let mut after = Vec::new();
    for _ in 0..200 {
        let t = Instant::now();
        let _ = ax_usage::offline::sync_for(&root, pool, Trigger::Preflight).await;
        after.push(t.elapsed());
    }
    report(
        "PERF-008",
        "preflight sync, drained spool with 2000 synced",
        after,
        json!({}),
    );
}
