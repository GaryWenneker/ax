//! Import jobs that run in the background of a long-lived ax process (the MCP
//! server, AX Admin's backend). `ax_history action=import` returns the job id
//! of a run that takes longer than a moment; `action=import_status` reads it.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use serde_json::{json, Value};

use super::{import_chats, ChatImportReport, ImportOptions, PlaceOf, SourceHome};

/// How far a running import is.
#[derive(Debug, Default)]
pub struct ImportProgress {
    vendor: Mutex<String>,
    sessions_total: AtomicUsize,
    sessions_done: AtomicUsize,
    new_turns: AtomicUsize,
}

impl ImportProgress {
    pub(crate) fn set_vendor(&self, vendor: &str) {
        if let Ok(mut v) = self.vendor.lock() {
            *v = vendor.to_string();
        }
    }

    pub(crate) fn add_total(&self, sessions: usize) {
        self.sessions_total.fetch_add(sessions, Ordering::Relaxed);
    }

    pub(crate) fn session_done(&self, new_turns: usize) {
        self.sessions_done.fetch_add(1, Ordering::Relaxed);
        self.new_turns.fetch_add(new_turns, Ordering::Relaxed);
    }

    pub fn to_json(&self) -> Value {
        json!({
            "vendor": self.vendor.lock().map(|v| v.clone()).unwrap_or_default(),
            "sessionsTotal": self.sessions_total.load(Ordering::Relaxed),
            "sessionsDone": self.sessions_done.load(Ordering::Relaxed),
            "newTurns": self.new_turns.load(Ordering::Relaxed),
        })
    }
}

struct Job {
    progress: Arc<ImportProgress>,
    started_ms: i64,
    result: Option<Result<ChatImportReport, String>>,
}

fn jobs() -> &'static Mutex<HashMap<String, Job>> {
    static JOBS: OnceLock<Mutex<HashMap<String, Job>>> = OnceLock::new();
    JOBS.get_or_init(Default::default)
}

/// Start an import in the background; returns its job id.
pub fn start_import_job(
    home: SourceHome,
    mut options: ImportOptions,
    place_of: PlaceOf<'static>,
) -> String {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let id = format!(
        "cij_{}",
        super::short_hash(&format!("{nanos}-{n}-{}", std::process::id()))
    );
    let progress = Arc::new(ImportProgress::default());
    options.progress = Some(progress.clone());
    if let Ok(mut all) = jobs().lock() {
        // Keep the last few finished jobs only.
        if all.len() > 32 {
            let mut done: Vec<(String, i64)> = all
                .iter()
                .filter(|(_, j)| j.result.is_some())
                .map(|(k, j)| (k.clone(), j.started_ms))
                .collect();
            done.sort_by_key(|(_, t)| *t);
            for (key, _) in done.into_iter().take(16) {
                all.remove(&key);
            }
        }
        all.insert(
            id.clone(),
            Job {
                progress,
                started_ms: chrono::Utc::now().timestamp_millis(),
                result: None,
            },
        );
    }
    let job = id.clone();
    tokio::spawn(async move {
        let result = import_chats(&home, &options, place_of).await;
        if let Ok(mut all) = jobs().lock() {
            if let Some(entry) = all.get_mut(&job) {
                entry.result = Some(result);
            }
        }
    });
    id
}

/// Most preview rows one `import_status` call returns.
pub const PREVIEW_PAGE_MAX: usize = 500;

/// The state of a job: `running` with its progress, or `done` with the report.
/// With `range` (offset, limit) a finished job also gives that range of its
/// preview rows (`preview: {offset, total, rows}`): the chats with new turns.
pub fn job_status(id: &str, range: Option<(usize, usize)>) -> Option<Value> {
    let all = jobs().lock().ok()?;
    let job = all.get(id)?;
    let mut out = json!({
        "jobId": id,
        "startedMs": job.started_ms,
        "progress": job.progress.to_json(),
    });
    match &job.result {
        None => out["status"] = json!("running"),
        Some(Ok(report)) => {
            out["status"] = json!("done");
            out["report"] = serde_json::to_value(report).unwrap_or(Value::Null);
            if let Some((offset, limit)) = range {
                let total = report.sessions.len();
                let from = offset.min(total);
                let to = from.saturating_add(limit.min(PREVIEW_PAGE_MAX)).min(total);
                out["preview"] = json!({
                    "offset": from,
                    "total": total,
                    "rows": report.sessions[from..to],
                });
            }
        }
        Some(Err(e)) => {
            out["status"] = json!("failed");
            out["error"] = json!(e);
        }
    }
    Some(out)
}
