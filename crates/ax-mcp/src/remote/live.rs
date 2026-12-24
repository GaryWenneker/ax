//! Live changes: which parts of a project's data changed, pushed as they change.
//!
//! AX Admin keeps its pages current from this feed instead of asking again on a
//! timer. The feed watches the files ax writes (file-system events, no timer):
//! the usage database (calls, sessions, cost, plan readings), the project's
//! index and memory database, its history database, its topic notes and its
//! policy folder. A burst of writes becomes one event per `SETTLE`, naming the
//! topics that changed: `{"topics":["usage","history"],"at":1765...}`.
//!
//! Any process may be the writer (an agent's MCP server, the `ax` command line,
//! a hook): the files are what they share, so the files are what is watched.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use notify::{PathOp, Watcher};
use tokio::sync::broadcast;

/// Writes closer together than this become one event.
pub const SETTLE: Duration = Duration::from_millis(250);

/// One pushed change: the topics that changed and when (Unix ms).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Change {
    pub topics: Vec<&'static str>,
    pub at: i64,
}

/// The topics a changed file belongs to; empty for a file the feed ignores
/// (journals of a read, lock files, temporary files).
pub fn topics_of(path: &Path, project_root: &Path, ax_home: Option<&Path>) -> Vec<&'static str> {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    if name.ends_with("-shm")
        || name.ends_with(".lock")
        || name.ends_with(".tmp")
        || name.starts_with('.') && !path.starts_with(project_root.join(".agents"))
    {
        return Vec::new();
    }
    let base = name.trim_end_matches("-wal").trim_end_matches("-journal");
    if path.starts_with(project_root.join(".agents")) {
        return vec!["policy"];
    }
    let project_ax = project_root.join(".ax");
    if path.starts_with(project_ax.join("memory")) {
        return vec!["memory"];
    }
    if path.parent() == Some(project_ax.as_path()) {
        return match base {
            "ax.db" => vec!["graph", "memory"],
            "history.db" => vec!["history"],
            // Touched after every work tracker write (the tracker's rows may
            // live in the home usage database).
            "tracker.stamp" => vec!["tracker", "history"],
            "settings.json" => vec!["settings"],
            _ => Vec::new(),
        };
    }
    if let Some(home) = ax_home {
        // Personal and company policy (T-015): rules, skills and agents.
        if path.starts_with(home.join("private_policy"))
            || path.starts_with(home.join("global_policy"))
        {
            return vec!["policy"];
        }
        if path.parent() == Some(home) {
            return match base {
                "usage.db" | "vendor-plans.json" => vec!["usage"],
                "global.db" => vec!["global"],
                "config.json" => vec!["settings", "usage"],
                _ => Vec::new(),
            };
        }
    }
    Vec::new()
}

struct Feed {
    sender: broadcast::Sender<Change>,
    /// Kept alive while the feed exists; dropping it stops the watch.
    _watcher: notify::RecommendedWatcher,
}

/// One project's feed: empty until its watch has started. Its own lock, so a
/// slow start holds up only the subscribers of that project.
type Slot = Arc<Mutex<Option<Arc<Feed>>>>;

fn feeds() -> &'static Mutex<HashMap<PathBuf, Slot>> {
    static FEEDS: OnceLock<Mutex<HashMap<PathBuf, Slot>>> = OnceLock::new();
    FEEDS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// The slot of the project at `root`. The map lock is held for the lookup only.
fn slot_of(root: &Path) -> Slot {
    feeds()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .entry(root.to_path_buf())
        .or_default()
        .clone()
}

fn stop_signal() -> &'static tokio::sync::watch::Sender<bool> {
    static STOP: OnceLock<tokio::sync::watch::Sender<bool>> = OnceLock::new();
    STOP.get_or_init(|| tokio::sync::watch::channel(false).0)
}

/// Ends every open live stream: the server is shutting down, and a graceful
/// shutdown waits for open connections, which a stream never closes itself.
pub fn stop_all() {
    stop_signal().send_replace(true);
}

/// Resolves once [`stop_all`] was called (at once if it already was).
pub async fn stopped() {
    let mut rx = stop_signal().subscribe();
    let _ = rx.wait_for(|stop| *stop).await;
}

/// Subscribes to the changes of the project at `root`. The first subscriber
/// starts the watch; it runs while the server runs.
///
/// Starting a watch waits for the operating system: on macOS for `fseventsd`,
/// which can take seconds on a busy machine. That wait runs on a blocking
/// thread, never on a server worker thread: a held worker thread stops every
/// other request of the server until the watch is there.
pub async fn subscribe(root: &Path) -> Result<broadcast::Receiver<Change>, String> {
    subscribe_with(root, |root| {
        start(root, ax_utils::paths::home_dir().map(|h| h.join(".ax")))
    })
    .await
}

/// [`subscribe`] with the function that starts the watch, so a test can hand
/// in a slow one.
async fn subscribe_with<F>(root: &Path, start: F) -> Result<broadcast::Receiver<Change>, String>
where
    F: FnOnce(&Path) -> Result<Feed, String> + Send + 'static,
{
    let slot = slot_of(root);
    // A running feed answers at once. A slot that is locked is starting.
    if let Ok(feed) = slot.try_lock() {
        if let Some(feed) = feed.as_ref() {
            return Ok(feed.sender.subscribe());
        }
    }
    let root = root.to_path_buf();
    tokio::task::spawn_blocking(move || {
        // Subscribers of one project wait here for the one start.
        let mut feed = slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(feed) = feed.as_ref() {
            return Ok(feed.sender.subscribe());
        }
        // A failed start leaves the slot empty: the next subscriber tries again.
        let started = Arc::new(start(&root)?);
        let rx = started.sender.subscribe();
        *feed = Some(started);
        Ok(rx)
    })
    .await
    .map_err(|_| "the live feed stopped while it started".to_string())?
}

fn start(root: &Path, ax_home: Option<PathBuf>) -> Result<Feed, String> {
    let (sender, _) = broadcast::channel(64);
    let (raw_tx, mut raw_rx) = tokio::sync::mpsc::unbounded_channel::<&'static str>();
    let project_root = root.to_path_buf();
    let (watch_root, watch_home) = (project_root.clone(), ax_home.clone());
    let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        let Ok(event) = res else { return };
        if matches!(event.kind, notify::EventKind::Access(_)) {
            return;
        }
        for path in &event.paths {
            for topic in topics_of(path, &watch_root, watch_home.as_deref()) {
                let _ = raw_tx.send(topic);
            }
        }
    })
    .map_err(|e| format!("cannot watch {}: {e}", root.display()))?;
    let mut paths: Vec<PathOp> = vec![
        PathOp::watch_non_recursive(project_root.join(".ax")),
        PathOp::watch_recursive(project_root.join(".ax").join("memory")),
        PathOp::watch_recursive(project_root.join(".agents")),
    ];
    if let Some(home) = &ax_home {
        paths.push(PathOp::watch_non_recursive(home.clone()));
        // The personal and company policy folders, agents included (T-015).
        // A folder made later shows up as a change in the home folder above;
        // the personal one is made here so its agents are watched from the start.
        let private = home.join("private_policy");
        if home.is_dir() {
            let _ = std::fs::create_dir_all(private.join("agents"));
        }
        paths.push(PathOp::watch_recursive(private));
        paths.push(PathOp::watch_recursive(home.join("global_policy")));
    }
    paths.retain(|op| op.as_path().exists());
    // One batch: on macOS every path added by itself rebuilds the FSEvents
    // stream, and every rebuild waits for `fseventsd` again.
    while !paths.is_empty() {
        let Err(problem) = watcher.update_paths(std::mem::take(&mut paths)) else {
            break;
        };
        match &problem.origin {
            Some(op) => {
                tracing::warn!(target: "ax_mcp::live", path = %op.as_path().display(), "cannot watch: {}", problem.source)
            }
            None => tracing::warn!(target: "ax_mcp::live", "cannot watch: {}", problem.source),
        }
        // The paths after the one that failed are still to be watched.
        paths = problem.remaining;
    }
    let out = sender.clone();
    tokio::spawn(async move {
        while let Some(first) = raw_rx.recv().await {
            let mut topics: BTreeSet<&'static str> = BTreeSet::from([first]);
            let deadline = tokio::time::Instant::now() + SETTLE;
            while let Ok(Some(topic)) = tokio::time::timeout_at(deadline, raw_rx.recv()).await {
                topics.insert(topic);
            }
            let change = Change {
                topics: topics.into_iter().collect(),
                at: std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0),
            };
            // No subscriber is not an error: the next one starts from fresh reads.
            let _ = out.send(change);
        }
    });
    Ok(Feed {
        sender,
        _watcher: watcher,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_file_ax_writes_names_its_topics() {
        let root = Path::new("/p");
        let home = Path::new("/h/.ax");
        let t = |p: &str| topics_of(Path::new(p), root, Some(home));
        assert_eq!(t("/h/.ax/usage.db-wal"), vec!["usage"]);
        assert_eq!(t("/h/.ax/usage.db"), vec!["usage"]);
        assert_eq!(t("/h/.ax/usage.db-shm"), Vec::<&str>::new());
        assert_eq!(t("/p/.ax/history.db-wal"), vec!["history"]);
        assert_eq!(t("/p/.ax/ax.db-wal"), vec!["graph", "memory"]);
        assert_eq!(t("/p/.ax/tracker.stamp"), vec!["tracker", "history"]);
        assert_eq!(t("/p/.ax/memory/gary/budget.md"), vec!["memory"]);
        assert_eq!(t("/p/.agents/rules/slim.md"), vec!["policy"]);
        assert_eq!(t("/h/.ax/private_policy/agents/vlk-rfr.md"), vec!["policy"]);
        assert_eq!(t("/h/.ax/private_policy"), vec!["policy"]);
        assert_eq!(t("/h/.ax/global_policy/rules/a.mdc"), vec!["policy"]);
        assert_eq!(t("/p/src/main.rs"), Vec::<&str>::new());
        assert_eq!(t("/h/.ax/models/x.onnx"), Vec::<&str>::new());
    }

    #[tokio::test]
    async fn stop_all_ends_the_streams() {
        let waiting = tokio::spawn(stopped());
        tokio::task::yield_now().await;
        assert!(!waiting.is_finished());
        stop_all();
        tokio::time::timeout(std::time::Duration::from_secs(1), waiting)
            .await
            .expect("a stream still waited after stop_all")
            .unwrap();
    }

    /// A feed that watches nothing, for tests of the start itself.
    fn idle_feed() -> Result<Feed, String> {
        let watcher = notify::recommended_watcher(|_: notify::Result<notify::Event>| {})
            .map_err(|e| e.to_string())?;
        Ok(Feed {
            sender: broadcast::channel(4).0,
            _watcher: watcher,
        })
    }

    // The start of a watch can take seconds (macOS waits for `fseventsd`). On
    // this one-thread runtime a start that held the thread would stop the test.
    #[tokio::test]
    async fn a_slow_watch_start_holds_no_server_thread_and_runs_once() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let wait = Duration::from_secs(10);
        let slow_root = PathBuf::from(format!("/live-test/{}/slow", std::process::id()));
        let other_root = PathBuf::from(format!("/live-test/{}/other", std::process::id()));
        let starts = Arc::new(AtomicUsize::new(0));
        let (running_tx, running_rx) = tokio::sync::oneshot::channel::<()>();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();

        let (root, count) = (slow_root.clone(), starts.clone());
        let first = tokio::spawn(async move {
            subscribe_with(&root, move |_| {
                count.fetch_add(1, Ordering::SeqCst);
                let _ = running_tx.send(());
                let _ = release_rx.recv();
                idle_feed()
            })
            .await
        });
        tokio::time::timeout(wait, running_rx)
            .await
            .expect("the slow start never ran")
            .unwrap();

        // Another project gets its feed while the slow start still runs.
        tokio::time::timeout(wait, subscribe_with(&other_root, |_| idle_feed()))
            .await
            .expect("another project waited for the slow start")
            .unwrap();

        // A second subscriber of the slow project waits for that same start.
        let (root, count) = (slow_root.clone(), starts.clone());
        let second = tokio::spawn(async move {
            subscribe_with(&root, move |_| {
                count.fetch_add(1, Ordering::SeqCst);
                idle_feed()
            })
            .await
        });
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!first.is_finished() && !second.is_finished());

        release_tx.send(()).unwrap();
        for subscriber in [first, second] {
            tokio::time::timeout(wait, subscriber)
                .await
                .expect("a subscriber still waited after the start")
                .unwrap()
                .unwrap();
        }
        assert_eq!(
            starts.load(Ordering::SeqCst),
            1,
            "one start for one project"
        );
        // The feed runs now: the next subscriber starts nothing.
        subscribe_with(&slow_root, |_| {
            Err("a running feed was started again".into())
        })
        .await
        .unwrap();
    }

    // FSEvents sometimes delivers nothing for a fresh temp folder on a busy
    // Mac, so this runs on request: `cargo test -p ax-mcp --lib remote::live -- --ignored`.
    #[tokio::test]
    #[ignore = "FSEvents delivery for temp folders is unreliable under load"]
    async fn a_write_reaches_a_subscriber_as_one_event() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".ax")).unwrap();
        let root = dir.path().canonicalize().unwrap();
        let feed = start(&root, None).unwrap();
        let mut rx = feed.sender.subscribe();
        // FSEvents can miss writes made while its stream is still starting:
        // write until the first event comes (as ax keeps writing in use).
        let wal = root.join(".ax").join("history.db-wal");
        let writer = tokio::spawn(async move {
            for n in 0..150u32 {
                std::fs::write(&wal, n.to_string()).unwrap();
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        });
        let change = tokio::time::timeout(Duration::from_secs(15), rx.recv())
            .await
            .expect("an event within 15 s")
            .unwrap();
        writer.abort();
        assert_eq!(change.topics, vec!["history"]);
    }
}
