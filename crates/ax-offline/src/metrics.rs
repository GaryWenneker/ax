//! Sync metrics of one spool (Phase G): when imports ran, how long they took,
//! how they ended, and whether a repeated failure is worth another log line.
//!
//! `sync-state.json` in the spool root is observability only. It is never
//! read to decide what to import; losing it loses nothing but history.

use std::fs;
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use crate::spool::{Spool, SpoolError};

/// `.ax/offline/sync-state.json`.
pub const SYNC_STATE_FILE: &str = "sync-state.json";

/// Counts of the last import that ran.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunCounts {
    pub accepted: usize,
    pub already_imported: usize,
    pub deferred: usize,
    pub conflicts: usize,
    pub rejected: usize,
}

/// One finished import, as the caller saw it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncRun {
    pub trigger: String,
    /// `done`, `partial`, `idle`, `store_unavailable`, `project_mismatch`.
    pub outcome: String,
    pub duration_ms: u64,
    /// Set when the run failed; the text that is logged.
    pub error: Option<String>,
    pub counts: Option<RunCounts>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncState {
    pub runs: u64,
    pub failures: u64,
    pub consecutive_failures: u64,
    pub last_attempt_at: Option<String>,
    pub last_success_at: Option<String>,
    pub last_failure_at: Option<String>,
    pub last_duration_ms: Option<u64>,
    pub last_trigger: Option<String>,
    pub last_outcome: Option<String>,
    pub last_error: Option<String>,
    pub last_counts: Option<RunCounts>,
    /// Repeats of the current failure not written to the log yet.
    #[serde(default)]
    pub suppressed: u64,
}

/// What the caller should write to the log for a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogLine {
    /// Nothing: a success after successes, or a repeat of a logged failure.
    Quiet,
    /// A failure worth a line; `repeats` earlier identical ones were held back.
    Failure {
        error: String,
        consecutive: u64,
        repeats: u64,
    },
    /// The first success after `failures` failures.
    Recovered { failures: u64 },
}

/// Most characters of an error kept in the state file and the log.
const MAX_ERROR_CHARS: usize = 300;

fn short(error: &str) -> String {
    error.chars().take(MAX_ERROR_CHARS).collect()
}

/// A failure is logged the first time, when its text changes, and then at
/// 2, 4, 8, … repeats: one stuck store never floods the log.
fn worth_logging(consecutive: u64, changed: bool) -> bool {
    changed || consecutive.is_power_of_two()
}

/// Fold `run` into `state` and say what to log.
pub fn fold(state: &mut SyncState, run: &SyncRun, at: &str) -> LogLine {
    state.runs += 1;
    state.last_attempt_at = Some(at.to_string());
    state.last_duration_ms = Some(run.duration_ms);
    state.last_trigger = Some(run.trigger.clone());
    state.last_outcome = Some(run.outcome.clone());
    if run.counts.is_some() {
        state.last_counts = run.counts.clone();
    }
    match &run.error {
        Some(error) => {
            let error = short(error);
            let changed = state.last_error.as_deref() != Some(error.as_str());
            state.failures += 1;
            state.consecutive_failures = if changed {
                1
            } else {
                state.consecutive_failures + 1
            };
            state.last_failure_at = Some(at.to_string());
            state.last_error = Some(error.clone());
            if worth_logging(state.consecutive_failures, changed) {
                let repeats = std::mem::take(&mut state.suppressed);
                LogLine::Failure {
                    error,
                    consecutive: state.consecutive_failures,
                    repeats,
                }
            } else {
                state.suppressed += 1;
                LogLine::Quiet
            }
        }
        None => {
            let failures = std::mem::take(&mut state.consecutive_failures);
            state.suppressed = 0;
            state.last_error = None;
            state.last_success_at = Some(at.to_string());
            if failures > 0 {
                LogLine::Recovered { failures }
            } else {
                LogLine::Quiet
            }
        }
    }
}

/// The recorded state; default when there is none or it does not parse.
pub fn load(spool: &Spool) -> SyncState {
    fs::read(spool.root().join(SYNC_STATE_FILE))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// Record `run` and return what to log. A write failure loses only history.
pub fn record(spool: &Spool, run: &SyncRun, now: SystemTime) -> Result<LogLine, SpoolError> {
    let mut state = load(spool);
    let at = chrono::DateTime::<chrono::Utc>::from(now)
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let line = fold(&mut state, run, &at);
    let bytes = serde_json::to_vec_pretty(&state).map_err(SpoolError::Json)?;
    spool.write_atomic(&spool.root().join(SYNC_STATE_FILE), &bytes)?;
    Ok(line)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Limits;

    fn run(error: Option<&str>) -> SyncRun {
        SyncRun {
            trigger: "periodic".into(),
            outcome: if error.is_some() {
                "store_unavailable"
            } else {
                "done"
            }
            .into(),
            duration_ms: 7,
            error: error.map(str::to_string),
            counts: Some(RunCounts {
                accepted: 1,
                ..Default::default()
            }),
        }
    }

    #[test]
    fn a_repeated_failure_is_logged_rarely_and_recovery_once() {
        let mut state = SyncState::default();
        let mut logged = Vec::new();
        for n in 1..=9 {
            if let LogLine::Failure {
                consecutive,
                repeats,
                ..
            } = fold(&mut state, &run(Some("database is locked")), "t")
            {
                logged.push((n, consecutive, repeats));
            }
        }
        // 1, 2, 4 and 8; the lines say how many were held back in between.
        assert_eq!(logged, vec![(1, 1, 0), (2, 2, 0), (4, 4, 1), (8, 8, 3)]);
        assert_eq!(state.failures, 9);
        // A different error is logged at once.
        assert!(matches!(
            fold(&mut state, &run(Some("disk full")), "t"),
            LogLine::Failure { consecutive: 1, .. }
        ));
        assert_eq!(
            fold(&mut state, &run(None), "t2"),
            LogLine::Recovered { failures: 1 }
        );
        assert_eq!(fold(&mut state, &run(None), "t3"), LogLine::Quiet);
        assert_eq!(state.last_success_at.as_deref(), Some("t3"));
        assert_eq!(state.last_failure_at.as_deref(), Some("t"));
        assert_eq!(
            (
                state.runs,
                state.consecutive_failures,
                state.last_error.clone()
            ),
            (12, 0, None)
        );
    }

    #[test]
    fn the_state_survives_on_disk_and_a_broken_file_starts_over() {
        let dir = tempfile::tempdir().unwrap();
        let (spool, _) = Spool::init(dir.path(), Some("p"), Limits::default()).unwrap();
        assert_eq!(load(&spool), SyncState::default());
        record(&spool, &run(None), SystemTime::now()).unwrap();
        let state = load(&spool);
        assert_eq!((state.runs, state.last_duration_ms), (1, Some(7)));
        assert!(state.last_success_at.is_some());
        std::fs::write(spool.root().join(SYNC_STATE_FILE), b"{not json").unwrap();
        assert_eq!(load(&spool), SyncState::default());
        let long = "x".repeat(1_000);
        record(&spool, &run(Some(&long)), SystemTime::now()).unwrap();
        assert_eq!(load(&spool).last_error.unwrap().len(), MAX_ERROR_CHARS);
    }
}
