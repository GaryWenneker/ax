//! File watcher with debounce and pending file tracking.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, Ordering};
use std::sync::Arc;

use ax_types::PendingFile;
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use tokio::sync::{mpsc, Mutex};

pub const WATCH_DEBOUNCE_ENV: &str = "AX_WATCH_DEBOUNCE_MS";
const DEFAULT_WATCH_DEBOUNCE_MS: u64 = 2000;
/// Longest wait between two failed catch-up syncs.
const RESCAN_BACKOFF_MAX_MS: i64 = 5 * 60 * 1000;
const MIN_WATCH_DEBOUNCE_MS: u64 = 100;
const MAX_WATCH_DEBOUNCE_MS: u64 = 60_000;

pub struct WatcherOptions {
    /// How long a file must stay quiet before it is ready to index.
    pub debounce_ms: u64,
}

impl Default for WatcherOptions {
    fn default() -> Self {
        Self {
            debounce_ms: resolve_watch_debounce_ms(),
        }
    }
}

/// Debounce window for file-watcher auto-sync (`AX_WATCH_DEBOUNCE_MS`, default 2000ms).
pub fn resolve_watch_debounce_ms() -> u64 {
    parse_watch_debounce_ms(std::env::var(WATCH_DEBOUNCE_ENV).ok().as_deref())
}

/// The debounce for a raw `AX_WATCH_DEBOUNCE_MS` value: the default when it
/// is unset, empty or not a number, else clamped to 100..=60000 ms.
pub fn parse_watch_debounce_ms(raw: Option<&str>) -> u64 {
    match raw.map(str::trim) {
        Some(s) if !s.is_empty() => s
            .parse::<u64>()
            .unwrap_or(DEFAULT_WATCH_DEBOUNCE_MS)
            .clamp(MIN_WATCH_DEBOUNCE_MS, MAX_WATCH_DEBOUNCE_MS),
        _ => DEFAULT_WATCH_DEBOUNCE_MS,
    }
}

/// What the notify callback hands to the event task.
enum WatchMsg {
    Event(Event),
    /// The OS dropped events (queue overflow, FSEvents MustScanSubDirs) or
    /// the backend failed: changes may have been missed.
    Lost(String),
}

/// Degraded state shared by the watcher and its event task.
#[derive(Default)]
struct Health {
    degraded: AtomicBool,
    rescan: AtomicBool,
    /// Catch-up syncs that failed in a row.
    rescan_failures: AtomicU32,
    /// No rescan is handed out before this time (ms since the epoch).
    retry_at_ms: AtomicI64,
    reason: std::sync::Mutex<Option<String>>,
}

impl Health {
    fn lost_events(&self, reason: String) {
        if let Ok(mut r) = self.reason.lock() {
            *r = Some(reason);
        }
        self.degraded.store(true, Ordering::SeqCst);
        self.rescan.store(true, Ordering::SeqCst);
    }
}

pub struct FileWatcher {
    project_root: PathBuf,
    pending: Arc<Mutex<HashMap<String, PendingFile>>>,
    active: Arc<Mutex<bool>>,
    health: Arc<Health>,
    debounce_ms: u64,
    watcher: Option<RecommendedWatcher>,
}

impl FileWatcher {
    pub fn new(project_root: PathBuf) -> Self {
        Self {
            project_root,
            pending: Arc::new(Mutex::new(HashMap::new())),
            active: Arc::new(Mutex::new(false)),
            health: Arc::new(Health::default()),
            debounce_ms: DEFAULT_WATCH_DEBOUNCE_MS,
            watcher: None,
        }
    }

    pub async fn start(&mut self, opts: WatcherOptions) -> Result<(), ax_utils::errors::AxError> {
        let (tx, mut rx) = mpsc::channel(256);
        self.debounce_ms = opts.debounce_ms;

        // Starting a watch waits for the operating system (on macOS for
        // `fseventsd`, which can take seconds on a busy machine). On a blocking
        // thread that wait holds no worker thread of the runtime.
        let root = self.project_root.clone();
        let watcher = tokio::task::spawn_blocking(move || {
            let mut watcher =
                notify::recommended_watcher(move |res: Result<Event, notify::Error>| {
                    let msg = match res {
                        Ok(event) if event.need_rescan() => WatchMsg::Lost(
                            "the OS dropped file events; a full sync is needed".into(),
                        ),
                        Ok(event) if !reports_change(&event.kind) => return,
                        Ok(event) => WatchMsg::Event(event),
                        Err(e) => WatchMsg::Lost(format!("file watcher error: {e}")),
                    };
                    let _ = tx.blocking_send(msg);
                })?;
            watcher.watch(&root, RecursiveMode::Recursive)?;
            Ok::<RecommendedWatcher, notify::Error>(watcher)
        })
        .await
        .map_err(|_| {
            ax_utils::errors::AxError::Other("the file watcher stopped while it started".into())
        })?
        .map_err(|e| ax_utils::errors::AxError::Other(e.to_string()))?;

        self.watcher = Some(watcher);
        *self.active.lock().await = true;

        let pending = self.pending.clone();
        let health = self.health.clone();
        let root = self.project_root.clone();
        tokio::spawn(async move {
            let mut ignores = IgnoreMatcher::new(&root);
            while let Some(msg) = rx.recv().await {
                let event = match msg {
                    WatchMsg::Lost(reason) => {
                        health.lost_events(reason);
                        continue;
                    }
                    WatchMsg::Event(event) => event,
                };
                let rels: Vec<String> = event
                    .paths
                    .iter()
                    .filter_map(|path| relative(&root, path))
                    .collect();
                if rels.iter().any(|r| is_ignore_file(r)) {
                    ignores = IgnoreMatcher::new(&root);
                }
                // Filter before taking the lock that the sync loop waits on.
                let kept: Vec<String> = rels.into_iter().filter(|r| ignores.is_kept(r)).collect();
                if kept.is_empty() {
                    continue;
                }
                let now = now_ms();
                let mut map = pending.lock().await;
                for rel in &kept {
                    record_seen(&mut map, rel, now);
                }
                let snapshot: Vec<PendingFile> = map.values().cloned().collect();
                drop(map);
                crate::pending_registry::publish(&root, &snapshot);
            }
        });

        Ok(())
    }

    pub async fn stop(&mut self) {
        self.watcher = None;
        *self.active.lock().await = false;
        crate::pending_registry::clear_project(&self.project_root);
    }

    async fn publish_pending(&self) {
        let snapshot = self
            .pending
            .lock()
            .await
            .values()
            .cloned()
            .collect::<Vec<_>>();
        crate::pending_registry::publish(&self.project_root, &snapshot);
    }

    pub async fn is_active(&self) -> bool {
        *self.active.lock().await
    }

    /// True once the OS dropped events or the backend failed; cleared by
    /// [`Self::rescan_done`] after a full sync caught up.
    pub async fn is_degraded(&self) -> bool {
        self.health.degraded.load(Ordering::SeqCst)
    }

    pub async fn get_degraded_reason(&self) -> Option<String> {
        self.health.reason.lock().ok().and_then(|r| r.clone())
    }

    /// The debounce window this watcher was started with.
    pub fn debounce_ms(&self) -> u64 {
        self.debounce_ms
    }

    /// True (once) when events were lost and the caller must run a full
    /// sync, because the pending list cannot name the files that changed.
    pub fn take_rescan_request(&self) -> bool {
        self.take_rescan_request_at(now_ms())
    }

    fn take_rescan_request_at(&self, now: i64) -> bool {
        if now < self.health.retry_at_ms.load(Ordering::SeqCst) {
            return false;
        }
        self.health.rescan.swap(false, Ordering::SeqCst)
    }

    /// Call after the full sync that a rescan request asked for. A failed
    /// sync keeps the degraded state and asks again after a backoff: the
    /// debounce window, doubled after each failure in a row, at most
    /// [`RESCAN_BACKOFF_MAX_MS`].
    pub fn rescan_done(&self, succeeded: bool) {
        self.rescan_done_at(succeeded, now_ms())
    }

    fn rescan_done_at(&self, succeeded: bool, now: i64) {
        if succeeded {
            self.health.rescan_failures.store(0, Ordering::SeqCst);
            self.health.retry_at_ms.store(0, Ordering::SeqCst);
            self.health.degraded.store(false, Ordering::SeqCst);
            if let Ok(mut r) = self.health.reason.lock() {
                *r = None;
            }
        } else {
            let failures = self.health.rescan_failures.fetch_add(1, Ordering::SeqCst);
            let base = (self.debounce_ms as i64).max(1);
            let wait = base
                .saturating_mul(1i64 << failures.min(30))
                .min(RESCAN_BACKOFF_MAX_MS);
            self.health
                .retry_at_ms
                .store(now.saturating_add(wait), Ordering::SeqCst);
            self.health.rescan.store(true, Ordering::SeqCst);
        }
    }

    pub async fn get_pending_files(&self) -> Vec<PendingFile> {
        self.pending.lock().await.values().cloned().collect()
    }

    pub async fn clear_pending(&self, paths: &[String]) {
        let mut map = self.pending.lock().await;
        for p in paths {
            map.remove(p);
        }
        drop(map);
        self.publish_pending().await;
    }

    /// Paths quiet for at least `debounce_ms` and not currently indexing.
    pub async fn get_ready_files(&self, debounce_ms: u64) -> Vec<String> {
        let now = now_ms();
        let debounce = debounce_ms as i64;
        self.pending
            .lock()
            .await
            .values()
            .filter(|p| !p.indexing && now - p.last_seen_ms >= debounce)
            .map(|p| p.path.clone())
            .collect()
    }

    /// Marks `paths` as being indexed and returns each one's `last_seen_ms`
    /// at that moment. Pass the result to [`Self::finish_indexing`].
    pub async fn mark_indexing(&self, paths: &[String]) -> Vec<(String, i64)> {
        let mut map = self.pending.lock().await;
        let mut taken = Vec::with_capacity(paths.len());
        for p in paths {
            if let Some(entry) = map.get_mut(p) {
                entry.indexing = true;
                taken.push((p.clone(), entry.last_seen_ms));
            }
        }
        drop(map);
        self.publish_pending().await;
        taken
    }

    /// Ends a batch started with [`Self::mark_indexing`].
    ///
    /// On success an entry is removed only when it was not seen again while
    /// the batch ran; a newer save stays pending so it is indexed next. On
    /// failure every entry stays pending and becomes ready again after one
    /// more debounce window.
    pub async fn finish_indexing(&self, taken: &[(String, i64)], succeeded: bool) {
        let now = now_ms();
        let mut map = self.pending.lock().await;
        for (path, seen_at_start) in taken {
            let Some(entry) = map.get_mut(path) else {
                continue;
            };
            if succeeded && entry.last_seen_ms <= *seen_at_start {
                map.remove(path);
            } else {
                entry.indexing = false;
                if !succeeded {
                    entry.last_seen_ms = entry.last_seen_ms.max(now);
                }
            }
        }
        drop(map);
        self.publish_pending().await;
    }
}

/// The project-relative path of an event path, or `None` when the path is
/// not under the root. The root is tried as given and then canonicalized,
/// because a backend may report the real path of a symlinked root.
fn relative(root: &Path, path: &Path) -> Option<String> {
    let rel = path
        .strip_prefix(root)
        .ok()
        .map(Path::to_path_buf)
        .or_else(|| {
            let canonical = root.canonicalize().ok()?;
            path.strip_prefix(&canonical).ok().map(Path::to_path_buf)
        })?;
    Some(rel.to_string_lossy().replace('\\', "/"))
}

/// Whether an event of this kind can mean that a file changed. Opening,
/// reading and closing a file do not change it. Linux reports each of them,
/// also for the read the sync itself does: counted as a change, every indexed
/// file would be indexed again after each sync, without end.
fn reports_change(kind: &EventKind) -> bool {
    !matches!(kind, EventKind::Access(_))
}

fn is_ignore_file(rel: &str) -> bool {
    rel == ".gitignore" || rel.ends_with("/.gitignore") || rel == ".git/info/exclude"
}

/// Records a file-system event for `rel` at `now`.
fn record_seen(map: &mut HashMap<String, PendingFile>, rel: &str, now: i64) {
    let entry = map.entry(rel.to_string()).or_insert_with(|| PendingFile {
        path: rel.to_string(),
        first_seen_ms: now,
        last_seen_ms: now,
        indexing: false,
    });
    entry.last_seen_ms = now;
    entry.indexing = false;
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Git's ignore rules for watcher events: every `.gitignore` from the root
/// down to the file's folder (deeper files win), `.git/info/exclude` and the
/// user's global excludes. Each folder's file is read once and kept until a
/// `.gitignore` changes, when the event task builds a new matcher.
pub(crate) struct IgnoreMatcher {
    root: PathBuf,
    /// `.git/info/exclude` plus the root `.gitignore` are folded into the
    /// root folder's entry; `None` means the folder has no ignore file.
    per_dir: HashMap<String, Option<Gitignore>>,
    global: Gitignore,
}

impl IgnoreMatcher {
    pub(crate) fn new(root: &Path) -> Self {
        let (global, _) = Gitignore::global();
        Self {
            root: root.to_path_buf(),
            per_dir: HashMap::new(),
            global,
        }
    }

    fn rules_for(&mut self, dir: &str) -> Option<&Gitignore> {
        if !self.per_dir.contains_key(dir) {
            let abs = if dir.is_empty() {
                self.root.clone()
            } else {
                self.root.join(dir)
            };
            let mut builder = GitignoreBuilder::new(&abs);
            let mut any = false;
            if dir.is_empty() {
                let exclude = self.root.join(".git").join("info").join("exclude");
                any |= exclude.is_file() && builder.add(exclude).is_none();
            }
            let file = abs.join(".gitignore");
            any |= file.is_file() && builder.add(file).is_none();
            let rules = if any { builder.build().ok() } else { None };
            self.per_dir.insert(dir.to_string(), rules);
        }
        self.per_dir.get(dir).and_then(Option::as_ref)
    }

    pub(crate) fn is_kept(&mut self, rel: &str) -> bool {
        if rel.is_empty() || rel.contains("/.ax/") || rel.starts_with(".ax/") || rel == ".ax" {
            return false;
        }
        // The gitignore matcher asserts that a path is under its root; a path
        // that is not relative to the project is never pending.
        if Path::new(rel).has_root() || rel.split('/').any(|s| s == "..") {
            return false;
        }
        for segment in rel.split('/') {
            if matches!(
                segment,
                "target" | "target-dev" | "node_modules" | "dist" | ".git"
            ) {
                return false;
            }
        }
        // Git never reads the .gitignore files under an excluded folder, so a
        // deeper `!rule` cannot bring a file back once an ancestor is ignored.
        // Check the ancestors from the root down before the path itself.
        let parts: Vec<&str> = rel.split('/').collect();
        for depth in 1..parts.len() {
            if self.is_ignored(&parts[..depth].join("/"), true) {
                return false;
            }
        }
        let is_dir = self.root.join(rel).is_dir();
        !self.is_ignored(rel, is_dir)
    }

    /// Whether the rules of the folders above `rel` ignore it: folders from
    /// the deepest up, the first rule that matches decides, and the user's
    /// global excludes apply only when no project rule matched.
    fn is_ignored(&mut self, rel: &str, is_dir: bool) -> bool {
        let abs = self.root.join(rel);
        let mut dirs: Vec<String> = Vec::new();
        let mut parts: Vec<&str> = rel.split('/').collect();
        parts.pop();
        while !parts.is_empty() {
            dirs.push(parts.join("/"));
            parts.pop();
        }
        dirs.push(String::new());
        for dir in dirs {
            if let Some(rules) = self.rules_for(&dir) {
                let m = rules.matched_path_or_any_parents(&abs, is_dir);
                if m.is_ignore() {
                    return true;
                }
                if m.is_whitelist() {
                    return false;
                }
            }
        }
        self.global
            .matched_path_or_any_parents(rel, is_dir)
            .is_ignore()
    }
}

/// Whether an event for `rel` should make the file pending.
#[cfg(test)]
pub(crate) fn pending_path_is_kept(root: &Path, rel: &str) -> bool {
    IgnoreMatcher::new(root).is_kept(rel)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    async fn insert_pending(watcher: &FileWatcher, path: &str, last_seen_ms: i64) {
        watcher.pending.lock().await.insert(
            path.to_string(),
            PendingFile {
                path: path.to_string(),
                first_seen_ms: last_seen_ms,
                last_seen_ms,
                indexing: false,
            },
        );
    }

    #[tokio::test]
    async fn ready_files_respect_debounce() {
        let w = FileWatcher::new(PathBuf::from("."));
        insert_pending(&w, "old.ts", now_ms() - 10_000).await;
        insert_pending(&w, "fresh.ts", now_ms()).await;

        let ready = w.get_ready_files(500).await;
        assert_eq!(ready, vec!["old.ts".to_string()]);
    }

    #[tokio::test]
    async fn marked_indexing_files_are_not_ready() {
        let w = FileWatcher::new(PathBuf::from("."));
        insert_pending(&w, "a.ts", now_ms() - 10_000).await;
        w.mark_indexing(&["a.ts".to_string()]).await;

        assert!(w.get_ready_files(500).await.is_empty());
    }

    #[tokio::test]
    async fn clear_pending_removes_entries() {
        let w = FileWatcher::new(PathBuf::from("."));
        insert_pending(&w, "a.ts", now_ms() - 10_000).await;
        insert_pending(&w, "b.ts", now_ms() - 10_000).await;
        w.clear_pending(&["a.ts".to_string()]).await;

        let pending = w.get_pending_files().await;
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].path, "b.ts");
    }

    #[tokio::test]
    async fn a_save_during_indexing_stays_pending_after_success() {
        let w = FileWatcher::new(PathBuf::from("."));
        insert_pending(&w, "a.ts", now_ms() - 10_000).await;
        insert_pending(&w, "b.ts", now_ms() - 10_000).await;
        let batch = vec!["a.ts".to_string(), "b.ts".to_string()];
        let taken = w.mark_indexing(&batch).await;

        // a.ts is saved again while the batch is being indexed.
        record_seen(&mut *w.pending.lock().await, "a.ts", now_ms() + 1);
        w.finish_indexing(&taken, true).await;

        let pending = w.get_pending_files().await;
        assert_eq!(pending.len(), 1, "{pending:?}");
        assert_eq!(pending[0].path, "a.ts");
        assert!(!pending[0].indexing);
    }

    #[tokio::test]
    async fn a_failed_batch_stays_pending_and_retries_after_debounce() {
        let w = FileWatcher::new(PathBuf::from("."));
        insert_pending(&w, "a.ts", now_ms() - 10_000).await;
        let batch = vec!["a.ts".to_string()];
        let taken = w.mark_indexing(&batch).await;
        w.finish_indexing(&taken, false).await;

        let pending = w.get_pending_files().await;
        assert_eq!(pending.len(), 1);
        assert!(!pending[0].indexing);
        assert!(
            w.get_ready_files(500).await.is_empty(),
            "a failed file waits one more debounce window"
        );
        tokio::time::sleep(Duration::from_millis(30)).await;
        assert_eq!(w.get_ready_files(10).await, batch);
    }

    #[tokio::test]
    async fn a_successful_batch_clears_its_entries() {
        let w = FileWatcher::new(PathBuf::from("."));
        insert_pending(&w, "a.ts", now_ms() - 10_000).await;
        let taken = w.mark_indexing(&["a.ts".to_string()]).await;
        w.finish_indexing(&taken, true).await;
        assert!(w.get_pending_files().await.is_empty());
    }

    #[tokio::test]
    async fn live_watcher_picks_up_file_writes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let mut w = FileWatcher::new(root.clone());
        w.start(WatcherOptions::default()).await.unwrap();
        assert!(w.is_active().await);

        std::fs::write(root.join("hello.ts"), "export const x = 1;\n").unwrap();

        let mut found = false;
        for _ in 0..50 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            if w.get_pending_files()
                .await
                .iter()
                .any(|p| p.path == "hello.ts")
            {
                found = true;
                break;
            }
        }
        w.stop().await;
        assert!(found, "watcher should record the new file as pending");
    }

    #[test]
    fn opening_reading_and_closing_a_file_is_not_a_change() {
        use notify::event::{
            AccessKind, AccessMode, CreateKind, DataChange, ModifyKind, RemoveKind,
        };
        for kind in [
            EventKind::Access(AccessKind::Open(AccessMode::Any)),
            EventKind::Access(AccessKind::Read),
            EventKind::Access(AccessKind::Close(AccessMode::Read)),
            EventKind::Access(AccessKind::Close(AccessMode::Write)),
        ] {
            assert!(!reports_change(&kind), "{kind:?}");
        }
        for kind in [
            EventKind::Create(CreateKind::File),
            EventKind::Modify(ModifyKind::Data(DataChange::Content)),
            EventKind::Remove(RemoveKind::File),
            EventKind::Any,
        ] {
            assert!(reports_change(&kind), "{kind:?}");
        }
    }

    /// Linux reports every read of a watched file, and the sync reads each
    /// file it indexes. A read that counted as a change kept every indexed
    /// file pending, so it was indexed again after each sync.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn live_watcher_ignores_a_file_that_is_only_read() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::write(root.join("read.ts"), "export const x = 1;\n").unwrap();
        let mut w = FileWatcher::new(root.clone());
        w.start(WatcherOptions::default()).await.unwrap();

        std::fs::read(root.join("read.ts")).unwrap();
        // Events arrive in order: once this later write is pending, the
        // events of the read above have been handled.
        std::fs::write(root.join("written.ts"), "export const y = 2;\n").unwrap();
        let mut pending = Vec::new();
        for _ in 0..50 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            pending = w.get_pending_files().await;
            if pending.iter().any(|p| p.path == "written.ts") {
                break;
            }
        }
        w.stop().await;
        let paths: Vec<&str> = pending.iter().map(|p| p.path.as_str()).collect();
        assert_eq!(paths, ["written.ts"], "only the written file is pending");
    }

    #[test]
    fn watch_debounce_value_is_clamped() {
        assert_eq!(parse_watch_debounce_ms(Some("50")), MIN_WATCH_DEBOUNCE_MS);
        assert_eq!(
            parse_watch_debounce_ms(Some("999999")),
            MAX_WATCH_DEBOUNCE_MS
        );
        assert_eq!(parse_watch_debounce_ms(Some(" 3000 ")), 3000);
        assert_eq!(
            parse_watch_debounce_ms(Some("soon")),
            DEFAULT_WATCH_DEBOUNCE_MS
        );
        assert_eq!(parse_watch_debounce_ms(Some("")), DEFAULT_WATCH_DEBOUNCE_MS);
        assert_eq!(parse_watch_debounce_ms(None), DEFAULT_WATCH_DEBOUNCE_MS);
    }

    #[tokio::test]
    async fn lost_events_degrade_the_watcher_and_ask_for_one_rescan() {
        let w = FileWatcher::new(PathBuf::from("."));
        assert!(!w.is_degraded().await);
        assert!(!w.take_rescan_request());
        w.health.lost_events("queue overflow".into());
        assert!(w.is_degraded().await);
        assert_eq!(
            w.get_degraded_reason().await.as_deref(),
            Some("queue overflow")
        );
        assert!(w.take_rescan_request());
        assert!(!w.take_rescan_request(), "one request per loss");
        w.rescan_done(false);
        assert!(w.is_degraded().await, "a failed rescan stays degraded");
        w.health.retry_at_ms.store(0, Ordering::SeqCst);
        assert!(w.take_rescan_request(), "a failed rescan asks again");
        w.rescan_done(true);
        assert!(!w.is_degraded().await);
        assert_eq!(w.get_degraded_reason().await, None);
    }

    #[test]
    fn a_failed_rescan_waits_with_backoff_before_asking_again() {
        let w = FileWatcher::new(PathBuf::from("."));
        let base = w.debounce_ms() as i64;
        w.health.lost_events("overflow".into());
        assert!(w.take_rescan_request_at(1_000));
        w.rescan_done_at(false, 1_000);
        assert!(!w.take_rescan_request_at(1_200), "retried on the next poll");
        assert!(!w.take_rescan_request_at(1_000 + base - 1));
        assert!(w.take_rescan_request_at(1_000 + base));
        // A second failure waits twice as long.
        w.rescan_done_at(false, 10_000);
        assert!(!w.take_rescan_request_at(10_000 + 2 * base - 1));
        assert!(w.take_rescan_request_at(10_000 + 2 * base));
        // Many failures stop at the cap.
        for _ in 0..20 {
            w.rescan_done_at(false, 0);
        }
        assert!(!w.take_rescan_request_at(RESCAN_BACKOFF_MAX_MS - 1));
        assert!(w.take_rescan_request_at(RESCAN_BACKOFF_MAX_MS));
        // Success resets the backoff.
        w.rescan_done_at(true, 0);
        w.health.lost_events("overflow".into());
        assert!(w.take_rescan_request_at(1));
    }

    #[tokio::test]
    async fn start_uses_the_given_debounce() {
        let dir = tempfile::tempdir().unwrap();
        let mut w = FileWatcher::new(dir.path().canonicalize().unwrap());
        w.start(WatcherOptions { debounce_ms: 321 }).await.unwrap();
        assert_eq!(w.debounce_ms(), 321);
        w.stop().await;
    }

    #[tokio::test]
    async fn events_under_ax_dir_are_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::create_dir_all(root.join(".ax")).unwrap();
        let mut w = FileWatcher::new(root.clone());
        w.start(WatcherOptions::default()).await.unwrap();

        std::fs::write(root.join(".ax/ax.db"), "not really a db").unwrap();
        // A normal file written after it proves events are flowing, so the
        // .ax check below is not passing on an idle watcher.
        std::fs::write(root.join("seen.ts"), "x").unwrap();

        let mut pending = Vec::new();
        for _ in 0..50 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            pending = w.get_pending_files().await;
            if pending.iter().any(|p| p.path == "seen.ts") {
                break;
            }
        }
        w.stop().await;
        assert!(
            pending.iter().any(|p| p.path == "seen.ts"),
            "the watcher delivered no events: {pending:?}"
        );
        assert!(
            pending.iter().all(|p| !p.path.starts_with(".ax/")),
            "files under .ax/ must not become pending: {pending:?}"
        );
    }

    #[test]
    fn a_gitignored_path_is_not_pending() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(".gitignore"), "secret.rs\ntarget-dev/\n").unwrap();
        assert!(!pending_path_is_kept(dir.path(), "secret.rs"));
        assert!(!pending_path_is_kept(dir.path(), "target-dev/out.rs"));
        assert!(pending_path_is_kept(dir.path(), "src/keep.rs"));
    }

    #[test]
    fn nested_gitignore_and_info_exclude_are_respected() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("packages/web")).unwrap();
        std::fs::create_dir_all(root.join(".git/info")).unwrap();
        std::fs::write(root.join("packages/web/.gitignore"), "gen.ts\n").unwrap();
        std::fs::write(root.join(".git/info/exclude"), "local.rs\n").unwrap();
        assert!(!pending_path_is_kept(root, "packages/web/gen.ts"));
        assert!(!pending_path_is_kept(root, "local.rs"));
        assert!(pending_path_is_kept(root, "packages/web/app.ts"));
        assert!(pending_path_is_kept(root, "gen.ts"));
    }

    #[test]
    fn a_path_outside_the_root_is_dropped_without_a_panic() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(root.join(".gitignore"), "*.log\n").unwrap();
        // `relative` used to hand back the absolute path for an event outside
        // the root; the gitignore matcher asserts on such a path.
        assert!(!pending_path_is_kept(root, "/elsewhere/src/main.rs"));
    }

    #[test]
    fn relative_maps_a_differently_spelled_root_and_drops_outside_paths() {
        let dir = tempfile::tempdir().unwrap();
        let canonical = dir.path().canonicalize().unwrap();
        std::fs::create_dir_all(canonical.join("src")).unwrap();
        let file = canonical.join("src/a.rs");
        // The watcher root may be spelled through a symlink (for example
        // /var vs /private/var on macOS) while events carry the real path.
        let link_parent = tempfile::tempdir().unwrap();
        let link = link_parent.path().join("proj");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&canonical, &link).unwrap();
        #[cfg(unix)]
        assert_eq!(relative(&link, &file).as_deref(), Some("src/a.rs"));
        assert_eq!(relative(&canonical, &file).as_deref(), Some("src/a.rs"));
        assert_eq!(relative(&canonical, Path::new("/elsewhere/a.rs")), None);
    }

    #[test]
    fn a_negated_nested_rule_overrides_the_root_rule() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("logs")).unwrap();
        std::fs::write(root.join(".gitignore"), "*.log\n").unwrap();
        std::fs::write(root.join("logs/.gitignore"), "!keep.log\n").unwrap();
        assert!(!pending_path_is_kept(root, "a.log"));
        assert!(pending_path_is_kept(root, "logs/keep.log"));
    }

    #[test]
    fn a_nested_whitelist_does_not_reinclude_a_file_under_an_ignored_folder() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("generated/deep")).unwrap();
        std::fs::write(root.join(".gitignore"), "generated/\n").unwrap();
        std::fs::write(root.join("generated/.gitignore"), "!keep.ts\n").unwrap();
        std::fs::write(root.join("generated/deep/.gitignore"), "!*.ts\n").unwrap();
        // Git never reads .gitignore files under an excluded folder, so their
        // `!` rules cannot bring a file back.
        assert!(!pending_path_is_kept(root, "generated/keep.ts"));
        assert!(!pending_path_is_kept(root, "generated/deep/a.ts"));
        assert!(pending_path_is_kept(root, "src/keep.ts"));
    }
}
