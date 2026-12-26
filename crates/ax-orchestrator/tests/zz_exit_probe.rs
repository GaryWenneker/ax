//! EXPERIMENT ONLY, not for `main`: test processes that end in different
//! states, run many times by `scripts/windows_exit_probe.py` on a Windows
//! runner to find why a passed test's process sometimes does not exit there.

use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::SqlitePool;
use std::path::Path;
use std::time::Duration;

async fn open(path: &Path, max: u32, wal: bool) -> SqlitePool {
    let mut options = SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true);
    if wal {
        options = options
            .journal_mode(SqliteJournalMode::Wal)
            .busy_timeout(Duration::from_secs(10));
    }
    SqlitePoolOptions::new()
        .max_connections(max)
        .connect_with(options)
        .await
        .unwrap()
}

/// Hold `n` connections at the same time, so the pool has `n` threads, and
/// write through one of them.
async fn use_all(pool: &SqlitePool, n: usize) {
    sqlx::query("CREATE TABLE IF NOT EXISTS t (id INTEGER PRIMARY KEY, v TEXT)")
        .execute(pool)
        .await
        .unwrap();
    let mut held = Vec::new();
    for _ in 0..n {
        held.push(pool.acquire().await.unwrap());
    }
    for conn in &mut held {
        sqlx::query("SELECT COUNT(*) FROM t")
            .execute(&mut **conn)
            .await
            .unwrap();
    }
    drop(held);
    sqlx::query("INSERT INTO t (v) VALUES ('x')")
        .execute(pool)
        .await
        .unwrap();
}

/// The capture check: a process that stays, so the harness can show that its
/// thread list and stacks are readable before the long run starts.
#[test]
fn p0_stays_for_the_capture_check() {
    std::thread::sleep(Duration::from_secs(600));
}

/// The watcher rehearsal: a test that nextest runs for 150 s, with a second
/// thread that waits on a lock, so the watcher's two captures have something
/// to show. EXPERIMENT ONLY.
#[test]
fn p9_stays_for_the_watcher() {
    let held = std::sync::Arc::new(std::sync::Mutex::new(()));
    let guard = held.lock().unwrap();
    let other = held.clone();
    let waiter = std::thread::spawn(move || drop(other.lock().unwrap()));
    std::thread::sleep(Duration::from_secs(150));
    drop(guard);
    waiter.join().unwrap();
}

/// As the schema tests end: one small pool, not closed, its folder removed.
#[tokio::test]
async fn p1_small_pool_left_open() {
    let dir = tempfile::tempdir().unwrap();
    let pool = open(&dir.path().join("a.db"), 4, false).await;
    use_all(&pool, 1).await;
}

#[tokio::test]
async fn p2_small_pool_closed() {
    let dir = tempfile::tempdir().unwrap();
    let pool = open(&dir.path().join("a.db"), 4, false).await;
    use_all(&pool, 1).await;
    pool.close().await;
}

/// As the workflow fixtures end: two WAL pools with every connection used.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn p3_two_wal_pools_left_open() {
    let dir = tempfile::tempdir().unwrap();
    let pool = open(&dir.path().join("ax.db"), 4, true).await;
    let global = open(&dir.path().join("global.db"), 4, true).await;
    use_all(&pool, 4).await;
    use_all(&global, 4).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn p4_two_wal_pools_closed() {
    let dir = tempfile::tempdir().unwrap();
    let pool = open(&dir.path().join("ax.db"), 4, true).await;
    let global = open(&dir.path().join("global.db"), 4, true).await;
    use_all(&pool, 4).await;
    use_all(&global, 4).await;
    pool.close().await;
    global.close().await;
}

/// No database: sixteen threads that end when the test returns.
#[test]
fn p5_sixteen_threads_end_with_the_test() {
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    let rx = std::sync::Arc::new(std::sync::Mutex::new(rx));
    for _ in 0..16 {
        let rx = rx.clone();
        std::thread::spawn(move || {
            let _ = rx.lock().map(|rx| rx.recv());
        });
    }
    std::thread::sleep(Duration::from_millis(20));
    drop(tx);
}

#[tokio::test]
async fn p6_nothing() {}

/// The amplified case: sixteen connection threads ending at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn p7_sixteen_connections_left_open() {
    let dir = tempfile::tempdir().unwrap();
    let pool = open(&dir.path().join("a.db"), 16, true).await;
    use_all(&pool, 16).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn p8_sixteen_connections_closed() {
    let dir = tempfile::tempdir().unwrap();
    let pool = open(&dir.path().join("a.db"), 16, true).await;
    use_all(&pool, 16).await;
    pool.close().await;
}

/// Whether the process list still holds a process that has ended while its
/// handle is open, and one that was killed and not waited for.
#[cfg(windows)]
#[test]
fn w1_what_the_process_list_holds_after_a_process_ended() {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    fn listed(marker: &str) -> Vec<(u32, String)> {
        let mut system = System::new().unwrap();
        system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().with_cmd(UpdateKind::Always),
        );
        system
            .processes()
            .iter()
            .filter(|(_, process)| {
                process
                    .cmd()
                    .iter()
                    .any(|part| part.to_string_lossy().contains(marker))
            })
            .map(|(pid, process)| {
                (
                    pid.as_u32(),
                    format!("{:?}:{:?}", process.name(), process.cmd()),
                )
            })
            .collect()
    }
    // Ended by itself, handle still open.
    let mut ended = std::process::Command::new("cmd")
        .args(["/C", "rem 58.321"])
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    println!("PROBE ended_handle_open listed={:?}", listed("58.321"));
    ended.wait().unwrap();
    println!("PROBE ended_waited listed={:?}", listed("58.321"));

    // Killed, not waited for: read the list at once and a little later.
    let mut killed = std::process::Command::new("sh")
        .args(["-c", "sleep 58.654"])
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_millis(1500));
    println!("PROBE running listed={:?}", listed("58.654"));
    killed.kill().unwrap();
    for wait in [0u64, 5, 20, 100, 500] {
        std::thread::sleep(Duration::from_millis(wait));
        println!(
            "PROBE killed_not_waited after_ms={wait} listed={:?}",
            listed("58.654")
        );
    }
    killed.wait().unwrap();
    println!("PROBE killed_waited listed={:?}", listed("58.654"));
    // The grandchild of `sh`, if it was left: show it, then end it.
    let left = listed("58.654");
    println!("PROBE left_after_kill={left:?}");
    for (pid, _) in left {
        let _ = std::process::Command::new("taskkill")
            .args(["/F", "/PID", &pid.to_string()])
            .output();
    }
}
