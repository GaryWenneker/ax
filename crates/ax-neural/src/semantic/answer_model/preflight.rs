//! The answer model's step in preflight: it turns the prompt into search terms in both
//! languages, so preflight finds memories the prompt's own words miss.
//!
//! A step is a job kept as a small file (`<models>/jobs/<id>.json`), so the process that
//! runs it (the MCP server, or a worker the CLI starts) and the ones that wait for it or
//! stop it (a later `ax preflight --model-job`, AX Admin) need not be the same.
//!
//! The record holds the user's prompt, so it lives only as long as it is needed: it is
//! removed as soon as the step is skipped or cancelled, or its result is delivered to the
//! preflight that waits for it. A finished step nobody collected, and any record older
//! than an hour, is pruned by the next job call or worker start. `worker.info` stays.
//!
//! Preflight waits a short budget (default 250 ms). When the step is not done by then,
//! preflight answers with a pending reply; the agent asks the user to wait or skip.

use super::{available, generate_blocking, loaded, TERMS_PROMPT};
use crate::semantic::{models_dir, now_ms, write_atomic};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

/// The longest one `wait` call blocks.
pub const WAIT_MAX: Duration = Duration::from_secs(7);
/// The default quick budget inside preflight.
pub const DEFAULT_BUDGET_MS: u64 = 250;

/// Where the model step runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Never.
    Off,
    /// Only in the MCP server, where the model stays loaded.
    Mcp,
    /// In the MCP server and in `ax preflight` (the default). The CLI uses a warm worker
    /// process (`ax model-job --serve`); the first CLI preflight starts it and runs without
    /// the model, later ones use it while it lives (15 minutes after its last job).
    All,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub mode: Mode,
    pub budget_ms: u64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            mode: Mode::All,
            budget_ms: DEFAULT_BUDGET_MS,
        }
    }
}

fn settings_path() -> Result<PathBuf, String> {
    Ok(models_dir()?.join("preflight.json"))
}

pub fn settings() -> Settings {
    settings_path()
        .ok()
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|raw| serde_json::from_slice(&raw).ok())
        .unwrap_or_default()
}

pub fn set_settings(settings: &Settings) -> Result<(), String> {
    let mut s = settings.clone();
    s.budget_ms = s.budget_ms.min(WAIT_MAX.as_millis() as u64);
    write_atomic(
        &settings_path()?,
        &serde_json::to_vec_pretty(&s).map_err(|e| e.to_string())?,
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Running,
    Done,
    Cancelled,
    Failed,
}

/// One preflight model step, as kept on disk.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    pub job: String,
    pub prompt: String,
    pub session: Option<String>,
    pub state: State,
    /// The search terms the model wrote, comma separated.
    pub terms: Option<String>,
    pub error: Option<String>,
    /// `wait` or `skip`, from the agent or AX Admin.
    pub choice: Option<String>,
    pub started_ms: i64,
    pub finished_ms: Option<i64>,
    /// The preflight arguments, to finish the preflight later (no private `__ax` keys).
    pub params: Value,
    /// Waiting for the warm CLI worker to pick it up.
    #[serde(default)]
    pub queued: bool,
}

fn jobs_dir() -> Result<PathBuf, String> {
    Ok(models_dir()?.join("jobs"))
}

fn record_path(job: &str) -> Result<PathBuf, String> {
    if job.is_empty()
        || !job
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(format!("not a model job id: '{job}'"));
    }
    Ok(jobs_dir()?.join(format!("{job}.json")))
}

pub fn read(job: &str) -> Option<Record> {
    let raw = std::fs::read(record_path(job).ok()?).ok()?;
    serde_json::from_slice(&raw).ok()
}

fn write(record: &Record) -> Result<(), String> {
    write_atomic(
        &record_path(&record.job)?,
        &serde_json::to_vec_pretty(record).map_err(|e| e.to_string())?,
    )
}

/// Changes a record unless it is finished (a late writer never undoes a skip).
fn update(job: &str, f: impl FnOnce(&mut Record)) -> Option<Record> {
    let mut record = read(job)?;
    if record.state != State::Running {
        return Some(record);
    }
    f(&mut record);
    write(&record).ok()?;
    Some(record)
}

/// No record outlives this: it holds the user's prompt. A finished step that was never
/// collected is removed this long after it started.
const KEEP_MS: i64 = 60 * 60 * 1000;
/// A running record this old is from a process that died.
const STALE_MS: i64 = 10 * 60 * 1000;

/// Removes a step's record: it was delivered, skipped or cancelled. A missing record is
/// fine (another process removed it first).
pub fn remove(job: &str) {
    if let Ok(path) = record_path(job) {
        let _ = std::fs::remove_file(path);
    }
}

/// The preflight that waited for this step has its result: the record goes.
pub fn delivered(job: &str) {
    remove(job);
}

/// Whether a record is past its keep time at `now`.
fn expired(record: &Record, now: i64) -> bool {
    now - record.started_ms > KEEP_MS
        || match record.finished_ms {
            Some(f) => now - f > KEEP_MS,
            None => now - record.started_ms > STALE_MS,
        }
}

/// Reads every record, removing expired ones and files that are not a record.
fn sweep() -> Vec<Record> {
    let Ok(dir) = jobs_dir() else {
        return Vec::new();
    };
    let now = now_ms();
    let mut out = Vec::new();
    for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let record = std::fs::read(&path)
            .ok()
            .and_then(|raw| serde_json::from_slice::<Record>(&raw).ok());
        match record {
            Some(record) if !expired(&record, now) => out.push(record),
            // An unreadable record may be mid-write by another process: leave young ones.
            None if !file_older_than(&path, KEEP_MS) => {}
            _ => {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
    out
}

fn file_older_than(path: &std::path::Path, ms: i64) -> bool {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age.as_millis() as i64 > ms)
}

/// Removes stale records (older than an hour, or running without a live process).
pub fn prune() {
    sweep();
}

/// All model steps on this computer, newest first. Old ones are removed.
pub fn list() -> Vec<Record> {
    let mut out = sweep();
    out.sort_by_key(|r| -r.started_ms);
    out
}

/// Records the user's choice. `skip` stops the step and removes its record (the
/// returned copy is the last state); `wait` lets it go on.
pub fn choose(job: &str, choice: &str) -> Result<Record, String> {
    if !matches!(choice, "wait" | "skip") {
        return Err(format!("choice must be wait or skip, not '{choice}'"));
    }
    let mut record = read(job).ok_or_else(|| format!("no model job '{job}'"))?;
    if choice == "skip" {
        if record.state == State::Running {
            record.choice = Some("skip".into());
            record.state = State::Cancelled;
            record.finished_ms = Some(now_ms());
        }
        // A running step sees its record gone and stops within a few tokens.
        remove(job);
        return Ok(record);
    }
    if record.state != State::Running {
        return Ok(record);
    }
    update(job, |r| r.choice = Some(choice.to_string()))
        .ok_or_else(|| format!("cannot write model job '{job}'"))
}

/// Stops the running steps of a chat: a new prompt there makes them stale.
pub fn cancel_session(session: &str) -> Vec<String> {
    let mut out = Vec::new();
    for record in list() {
        if record.state == State::Running
            && record.session.as_deref() == Some(session)
            && choose(&record.job, "skip").is_ok()
        {
            out.push(record.job);
        }
    }
    out
}

fn new_job() -> String {
    format!("pf_{}", &uuid::Uuid::new_v4().simple().to_string()[..12])
}

/// Search terms already found for this prompt in this process.
static CACHE: std::sync::Mutex<Option<std::collections::HashMap<String, String>>> =
    std::sync::Mutex::new(None);

/// The cache key: the model and the prompt, so another model asks again.
fn cache_key(model: &str, prompt: &str) -> String {
    let prompt = prompt
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    format!("{model}\n{prompt}")
}

fn current_model() -> &'static str {
    available().map_or("", |m| m.id)
}

pub fn cached_terms(prompt: &str) -> Option<String> {
    let guard = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    guard
        .as_ref()?
        .get(&cache_key(current_model(), prompt))
        .cloned()
}

fn cache_terms(model: &str, prompt: &str, terms: &str) {
    let mut guard = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let map = guard.get_or_insert_with(Default::default);
    if map.len() > 500 {
        map.clear();
    }
    map.insert(cache_key(model, prompt), terms.to_string());
}

/// Where a model step runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Runner {
    /// A thread of this process, where the model is loaded (the MCP server).
    InProcess,
    /// The warm CLI worker (`ax model-job --serve`).
    Worker,
}

/// Where preflight should run the model step now, or `None`. Preflight never loads the
/// model itself: the server warms it at start, and the CLI starts its warm worker here
/// (with `worker_exe`) when none lives, running without the model this once.
pub fn runner(in_server: bool, worker_exe: Option<&std::path::Path>) -> Option<Runner> {
    let s = settings();
    let model = available()?;
    match (s.mode, in_server) {
        (Mode::Off, _) => None,
        (_, true) => loaded().then_some(Runner::InProcess),
        (Mode::Mcp, false) => None,
        (Mode::All, false) => {
            if worker_alive(model.id) {
                return Some(Runner::Worker);
            }
            if let Some(exe) = worker_exe {
                let _ = start_worker(exe);
            }
            None
        }
    }
}

/// Whether preflight should run the model step in this process now (no worker started).
pub fn should_run(in_server: bool) -> bool {
    runner(in_server, None).is_some()
}

// ---------------------------------------------------------------------------------------
// The warm CLI worker

/// The worker stops this long after its last job.
pub const WORKER_IDLE: Duration = Duration::from_secs(15 * 60);
/// A heartbeat older than this means the worker is gone.
const WORKER_STALE_MS: i64 = 3_000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WorkerInfo {
    pub pid: u32,
    /// The loaded model; `None` while it loads.
    pub model: Option<String>,
    pub heartbeat_ms: i64,
    pub started_ms: i64,
}

fn worker_path() -> Result<PathBuf, String> {
    Ok(jobs_dir()?.join("worker.info"))
}

pub fn worker_info() -> Option<WorkerInfo> {
    let raw = std::fs::read(worker_path().ok()?).ok()?;
    serde_json::from_slice(&raw).ok()
}

fn write_worker(info: &WorkerInfo) -> Result<(), String> {
    write_atomic(
        &worker_path()?,
        &serde_json::to_vec(info).map_err(|e| e.to_string())?,
    )
}

/// A worker that beat recently and has `model` loaded.
pub fn worker_alive(model: &str) -> bool {
    worker_info().is_some_and(|w| {
        now_ms() - w.heartbeat_ms < WORKER_STALE_MS && w.model.as_deref() == Some(model)
    })
}

/// A worker that beat recently, loading or loaded.
fn worker_running() -> bool {
    worker_info().is_some_and(|w| now_ms() - w.heartbeat_ms < WORKER_STALE_MS)
}

/// Starts the warm worker unless one runs.
pub fn start_worker(exe: &std::path::Path) -> Result<(), String> {
    if worker_running() {
        return Ok(());
    }
    // Claim the start first, so two CLI calls at once start one worker.
    write_worker(&WorkerInfo {
        pid: 0,
        model: None,
        heartbeat_ms: now_ms(),
        started_ms: now_ms(),
    })?;
    std::process::Command::new(exe)
        .args(["model-job", "--serve"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("cannot start the model worker: {e}"))
}

/// The warm worker: loads the model, then runs queued steps until `idle` passes without
/// one, or another worker took over, or the model choice changed.
pub fn serve_worker(idle: Duration) -> Result<(), String> {
    let pid = std::process::id();
    let started = now_ms();
    let beat = |model: Option<&str>| {
        write_worker(&WorkerInfo {
            pid,
            model: model.map(str::to_string),
            heartbeat_ms: now_ms(),
            started_ms: started,
        })
    };
    beat(None)?;
    prune();
    // Heartbeats while the model loads (a load can take seconds).
    let loading = std::sync::Arc::new(AtomicBool::new(true));
    let flag = loading.clone();
    let beater = std::thread::spawn(move || {
        while flag.load(std::sync::atomic::Ordering::SeqCst) {
            let _ = write_worker(&WorkerInfo {
                pid,
                model: None,
                heartbeat_ms: now_ms(),
                started_ms: started,
            });
            std::thread::sleep(Duration::from_millis(500));
        }
    });
    let loaded = super::load_now();
    loading.store(false, std::sync::atomic::Ordering::SeqCst);
    let _ = beater.join();
    if !loaded? {
        let _ = std::fs::remove_file(worker_path()?);
        return Err("no answer model is on".into());
    }
    let model = current_model().to_string();
    let mut last_job = Instant::now();
    loop {
        // Another worker took over, or the choice changed: stop.
        if worker_info().is_some_and(|w| w.pid != pid) || current_model() != model {
            return Ok(());
        }
        beat(Some(&model))?;
        let mut queued: Vec<Record> = list()
            .into_iter()
            .filter(|r| r.queued && r.state == State::Running)
            .collect();
        queued.sort_by_key(|r| r.started_ms);
        if queued.is_empty() {
            if last_job.elapsed() > idle {
                let _ = std::fs::remove_file(worker_path()?);
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(15));
            continue;
        }
        for record in queued {
            update(&record.job, |r| r.queued = false);
            run(&record.job);
            last_job = Instant::now();
            beat(Some(&model))?;
        }
    }
}

/// Cleans the model's line into at most 10 short terms.
pub fn clean_terms(raw: &str) -> String {
    let line = raw
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    let line = line
        .trim_start_matches(|c: char| !c.is_alphanumeric())
        .split_once(':')
        .filter(|(head, _)| head.split_whitespace().count() <= 2 && head.len() < 20)
        .map_or(line, |(_, rest)| rest);
    let mut seen = Vec::<String>::new();
    for term in line.split([',', ';']) {
        let term = term
            .trim()
            .trim_matches(|c: char| !c.is_alphanumeric() && c != '_' && c != '.' && c != '/')
            .to_lowercase();
        if term.is_empty() || term.len() > 40 || seen.contains(&term) {
            continue;
        }
        seen.push(term);
        if seen.len() == 10 {
            break;
        }
    }
    seen.join(", ")
}

/// Starts a step: in a thread of this process (`in_process`), or in a worker process
/// (`ax model-job <id>`) started from `worker_exe`.
pub fn start(
    prompt: &str,
    session: Option<&str>,
    params: Value,
    runner: Runner,
) -> Result<String, String> {
    prune();
    let record = Record {
        job: new_job(),
        prompt: prompt.chars().take(300).collect(),
        session: session.map(str::to_string),
        state: State::Running,
        terms: None,
        error: None,
        choice: None,
        started_ms: now_ms(),
        finished_ms: None,
        params: without_private_keys(params),
        queued: runner == Runner::Worker,
    };
    write(&record)?;
    let job = record.job.clone();
    if runner == Runner::InProcess {
        let id = job.clone();
        std::thread::Builder::new()
            .name(format!("ax-preflight-{id}"))
            .spawn(move || run(&id))
            .map_err(|e| e.to_string())?;
    }
    Ok(job)
}

/// The arguments without the server's private keys (`__ax…`): they belong to one call.
pub fn without_private_keys(mut params: Value) -> Value {
    if let Some(map) = params.as_object_mut() {
        map.retain(|k, _| !k.starts_with("__ax"));
    }
    params
}

/// Runs a step to its end and writes the result. The worker and the in-process thread
/// both call this. A skip (from any process) stops it within a few tokens.
pub fn run(job: &str) {
    let Some(record) = read(job) else {
        return;
    };
    if record.state != State::Running {
        return;
    }
    let stop = AtomicBool::new(false);
    let mut text = String::new();
    let mut checked = Instant::now();
    let user = super::user_block(&format!("Prompt: {}", record.prompt));
    let mut on_text = |piece: &str| {
        text.push_str(piece);
        if checked.elapsed() > Duration::from_millis(40) {
            checked = Instant::now();
            if read(job).is_none_or(|r| r.state != State::Running) {
                stop.store(true, std::sync::atomic::Ordering::SeqCst);
            }
        }
        if text.contains('\n') && !text.trim().is_empty() {
            stop.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    };
    let result = generate_blocking(TERMS_PROMPT, &user, 48, &mut on_text, &stop);
    let terms = clean_terms(&text);
    if result.is_ok() && !terms.is_empty() {
        cache_terms(current_model(), &record.prompt, &terms);
    }
    update(job, |r| {
        r.finished_ms = Some(now_ms());
        match result {
            Ok(()) => {
                r.state = State::Done;
                r.terms = Some(terms);
            }
            Err(e) => {
                r.state = State::Failed;
                r.error = Some(e);
            }
        }
    });
}

/// Waits until the step is finished or `max` passed. Returns the last record.
pub async fn wait(job: &str, max: Duration) -> Option<Record> {
    let until = Instant::now() + max;
    loop {
        let record = read(job)?;
        if record.state != State::Running || Instant::now() >= until {
            return Some(record);
        }
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::semantic::MODELS_ENV;

    fn with_dir<T>(f: impl FnOnce() -> T) -> T {
        let _guard = MODELS_ENV.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        std::env::set_var(crate::semantic::MODELS_DIR_ENV, dir.path());
        let out = f();
        std::env::remove_var(crate::semantic::MODELS_DIR_ENV);
        out
    }

    fn fake(job: &str, session: &str) -> Record {
        let r = Record {
            job: job.into(),
            prompt: "p".into(),
            session: Some(session.into()),
            state: State::Running,
            terms: None,
            error: None,
            choice: None,
            started_ms: now_ms(),
            finished_ms: None,
            params: serde_json::json!({"prompt": "p"}),
            queued: false,
        };
        write(&r).unwrap();
        r
    }

    #[test]
    fn settings_default_to_server_and_cli_and_a_quarter_second() {
        with_dir(|| {
            assert_eq!(settings(), Settings::default());
            assert_eq!(settings().budget_ms, 250);
            set_settings(&Settings {
                mode: Mode::Off,
                budget_ms: 60_000,
            })
            .unwrap();
            assert_eq!(settings().mode, Mode::Off);
            assert_eq!(settings().budget_ms, 7_000, "capped at the longest wait");
            assert!(!should_run(true));
        });
    }

    #[test]
    fn skip_stops_wait_keeps_and_a_new_prompt_cancels_the_old_step() {
        with_dir(|| {
            fake("pf_a", "s1");
            fake("pf_b", "s2");
            assert_eq!(choose("pf_a", "wait").unwrap().state, State::Running);
            assert_eq!(read("pf_a").unwrap().choice.as_deref(), Some("wait"));
            assert_eq!(cancel_session("s1"), vec!["pf_a".to_string()]);
            assert!(read("pf_a").is_none(), "a cancelled step keeps no prompt");
            assert_eq!(read("pf_b").unwrap().state, State::Running);
            let skipped = choose("pf_b", "skip").unwrap();
            assert_eq!(skipped.state, State::Cancelled);
            // A late writer does not bring the skipped step back.
            update("pf_b", |r| r.state = State::Done);
            assert!(read("pf_b").is_none());
            assert!(choose("pf_b", "later").is_err());
            assert!(record_path("../x").is_err());
            assert!(
                list().is_empty(),
                "skipped and cancelled records are removed"
            );
        });
    }

    #[test]
    fn delivered_and_stale_records_are_removed_and_worker_info_stays() {
        with_dir(|| {
            fake("pf_d", "s");
            update("pf_d", |r| {
                r.state = State::Done;
                r.finished_ms = Some(now_ms());
            });
            assert_eq!(read("pf_d").unwrap().state, State::Done);
            delivered("pf_d");
            assert!(read("pf_d").is_none());

            let mut old = fake("pf_old", "s");
            old.state = State::Done;
            old.started_ms = now_ms() - KEEP_MS - 1_000;
            old.finished_ms = Some(now_ms() - 1_000);
            write(&old).unwrap();
            let mut dead = fake("pf_dead", "s");
            dead.started_ms = now_ms() - STALE_MS - 1_000;
            write(&dead).unwrap();
            fake("pf_live", "s");
            write_worker(&WorkerInfo {
                pid: 1,
                model: Some("m".into()),
                heartbeat_ms: now_ms(),
                started_ms: now_ms(),
            })
            .unwrap();
            prune();
            assert!(read("pf_old").is_none(), "older than an hour");
            assert!(read("pf_dead").is_none(), "running without a process");
            assert!(read("pf_live").is_some());
            assert!(worker_info().is_some(), "worker.info is not a job record");
            assert_eq!(list().len(), 1);
        });
    }

    #[tokio::test]
    #[allow(clippy::await_holding_lock)] // The lock only serialises tests on the env var.
    async fn wait_returns_when_done_or_after_the_limit() {
        let _guard = MODELS_ENV.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        std::env::set_var(crate::semantic::MODELS_DIR_ENV, dir.path());
        fake("pf_w", "s");
        let started = Instant::now();
        let r = wait("pf_w", Duration::from_millis(60)).await.unwrap();
        assert_eq!(r.state, State::Running);
        assert!(started.elapsed() >= Duration::from_millis(60));
        update("pf_w", |r| {
            r.state = State::Done;
            r.terms = Some("login, inloggen".into());
        });
        let r = wait("pf_w", Duration::from_secs(5)).await.unwrap();
        assert_eq!(r.terms.as_deref(), Some("login, inloggen"));
        assert!(wait("pf_none", Duration::from_millis(1)).await.is_none());
        std::env::remove_var(crate::semantic::MODELS_DIR_ENV);
    }

    #[test]
    fn the_cache_is_per_model_and_private_keys_are_not_stored() {
        cache_terms("model-a", "Hoe  werkt Login?", "login, inloggen");
        let guard = CACHE.lock().unwrap();
        let map = guard.as_ref().unwrap();
        assert!(map.contains_key(&cache_key("model-a", "hoe werkt login?")));
        assert!(!map.contains_key(&cache_key("model-b", "hoe werkt login?")));
        drop(guard);
        let stored = without_private_keys(serde_json::json!({
            "prompt": "p", "session": "s", "__axSession": {"x": 1}, "__axDelivered": []
        }));
        assert_eq!(stored, serde_json::json!({ "prompt": "p", "session": "s" }));
    }

    #[test]
    fn the_cli_runs_the_step_only_on_a_warm_worker() {
        with_dir(|| {
            assert_eq!(settings().mode, Mode::All, "on for the CLI by default");
            // No model chosen: nothing runs and no worker is started.
            assert_eq!(runner(false, None), None);
            assert_eq!(runner(true, None), None);
            assert!(!worker_alive("m"));
            write_worker(&WorkerInfo {
                pid: 1,
                model: Some("m".into()),
                heartbeat_ms: now_ms(),
                started_ms: now_ms(),
            })
            .unwrap();
            assert!(worker_alive("m"));
            assert!(!worker_alive("other"), "a worker with another model");
            write_worker(&WorkerInfo {
                pid: 1,
                model: Some("m".into()),
                heartbeat_ms: now_ms() - 10_000,
                started_ms: now_ms(),
            })
            .unwrap();
            assert!(!worker_alive("m"), "a stale heartbeat");
            assert!(!worker_running());
        });
    }

    #[test]
    fn terms_are_cleaned() {
        assert_eq!(
            clean_terms("Terms: Login, test,  falen, login, \"inloggen\"\nmore"),
            "login, test, falen, inloggen"
        );
        assert_eq!(clean_terms(""), "");
        assert_eq!(
            clean_terms("history page, zoekvak"),
            "history page, zoekvak"
        );
        // Without a model on, the cache key holds an empty model id.
        cache_terms("", "Waarom  faalt het?", "a, b");
        assert_eq!(cached_terms("waarom faalt het?").as_deref(), Some("a, b"));
    }
}
