//! The answer model's step in preflight: it turns the prompt into search terms in both
//! languages, so preflight finds memories the prompt's own words miss.
//!
//! A step is a job kept as a small file (`<models>/jobs/<id>.json`), so the process that
//! runs it (the MCP server, or a worker the CLI starts) and the ones that wait for it or
//! stop it (a later `ax preflight --model-job`, AX Admin) need not be the same.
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
    /// In the MCP server, where the model stays loaded (the default).
    Mcp,
    /// Also in `ax preflight` and the prompt hook: a worker process loads the model,
    /// which usually takes longer than the budget.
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
            mode: Mode::Mcp,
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
    /// The preflight arguments, to finish the preflight later.
    pub params: Value,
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

/// Finished records are kept this long, so a slow user still gets the result.
const KEEP_MS: i64 = 30 * 60 * 1000;
/// A running record this old is from a process that died.
const STALE_MS: i64 = 10 * 60 * 1000;

/// All model steps on this computer, newest first. Old ones are removed.
pub fn list() -> Vec<Record> {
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
        let Some(record) = std::fs::read(&path)
            .ok()
            .and_then(|raw| serde_json::from_slice::<Record>(&raw).ok())
        else {
            continue;
        };
        let old = match record.finished_ms {
            Some(f) => now - f > KEEP_MS,
            None => now - record.started_ms > STALE_MS,
        };
        if old {
            let _ = std::fs::remove_file(&path);
            continue;
        }
        out.push(record);
    }
    out.sort_by_key(|r| -r.started_ms);
    out
}

/// Records the user's choice. `skip` stops the step; `wait` lets it go on.
pub fn choose(job: &str, choice: &str) -> Result<Record, String> {
    if !matches!(choice, "wait" | "skip") {
        return Err(format!("choice must be wait or skip, not '{choice}'"));
    }
    let record = read(job).ok_or_else(|| format!("no model job '{job}'"))?;
    if record.state != State::Running {
        return Ok(record);
    }
    update(job, |r| {
        r.choice = Some(choice.to_string());
        if choice == "skip" {
            r.state = State::Cancelled;
            r.finished_ms = Some(now_ms());
        }
    })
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

fn cache_key(prompt: &str) -> String {
    prompt
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

pub fn cached_terms(prompt: &str) -> Option<String> {
    let guard = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    guard.as_ref()?.get(&cache_key(prompt)).cloned()
}

fn cache_terms(prompt: &str, terms: &str) {
    let mut guard = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let map = guard.get_or_insert_with(Default::default);
    if map.len() > 500 {
        map.clear();
    }
    map.insert(cache_key(prompt), terms.to_string());
}

/// Whether preflight should run the model step in this process now.
pub fn should_run(in_server: bool) -> bool {
    let s = settings();
    if available().is_none() {
        return false;
    }
    match s.mode {
        Mode::Off => false,
        // Never load the model inside preflight: the server warms it at start.
        Mode::Mcp => in_server && loaded(),
        Mode::All => true,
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
    in_process: bool,
    worker_exe: Option<&std::path::Path>,
) -> Result<String, String> {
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
        params,
    };
    write(&record)?;
    let job = record.job.clone();
    if in_process {
        let id = job.clone();
        std::thread::Builder::new()
            .name(format!("ax-preflight-{id}"))
            .spawn(move || run(&id))
            .map_err(|e| e.to_string())?;
    } else {
        let exe = worker_exe.ok_or("no worker program")?;
        std::process::Command::new(exe)
            .args(["model-job", &job])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map_err(|e| format!("cannot start the model worker: {e}"))?;
    }
    Ok(job)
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
        cache_terms(&record.prompt, &terms);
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
        };
        write(&r).unwrap();
        r
    }

    #[test]
    fn settings_default_to_the_server_and_a_quarter_second() {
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
            assert_eq!(read("pf_a").unwrap().state, State::Cancelled);
            assert_eq!(read("pf_b").unwrap().state, State::Running);
            let skipped = choose("pf_b", "skip").unwrap();
            assert_eq!(skipped.state, State::Cancelled);
            // A late writer does not undo the skip.
            update("pf_b", |r| r.state = State::Done);
            assert_eq!(read("pf_b").unwrap().state, State::Cancelled);
            assert!(choose("pf_b", "later").is_err());
            assert!(record_path("../x").is_err());
            assert_eq!(list().len(), 2);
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
        cache_terms("Waarom  faalt het?", "a, b");
        assert_eq!(cached_terms("waarom faalt het?").as_deref(), Some("a, b"));
    }
}
