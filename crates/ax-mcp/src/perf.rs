//! Request latency percentiles and repeated-warning aggregation for this process.
//!
//! [`record`] keeps the last [`WINDOW`] samples per operation (a tool call, a
//! policy refresh, an engine lock wait) and [`snapshot`] reports p50, p95, p99
//! and the maximum over them, with the total count. `ax_status` returns the
//! snapshot as `performance`, so an operator sees interactive latency without a
//! profiler.
//!
//! [`warn_repeated`] logs a warning the first time it occurs and then at most
//! once per [`WARN_WINDOW`] per key, each time with how often it occurred in
//! between. Every occurrence is counted in the snapshot (`warnings`), so a
//! recurring problem stays visible; it is never dropped silently.

use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

/// Samples kept per operation.
pub const WINDOW: usize = 2048;
/// Minimum time between two log lines of one repeated warning.
pub const WARN_WINDOW: Duration = Duration::from_secs(60);

#[derive(Default)]
struct Series {
    samples: VecDeque<f64>,
    count: u64,
}

#[derive(Default)]
struct Repeats {
    total: u64,
    since_logged: u64,
    logged_at: Option<Instant>,
    last: String,
}

#[derive(Default)]
struct Registry {
    series: HashMap<String, Series>,
    warnings: HashMap<String, Repeats>,
}

fn registry() -> &'static Mutex<Registry> {
    static REGISTRY: OnceLock<Mutex<Registry>> = OnceLock::new();
    REGISTRY.get_or_init(Default::default)
}

/// Records one duration of `op` in milliseconds.
pub fn record(op: &str, ms: f64) {
    let mut registry = registry().lock().unwrap_or_else(|e| e.into_inner());
    let series = registry.series.entry(op.to_string()).or_default();
    if series.samples.len() == WINDOW {
        series.samples.pop_front();
    }
    series.samples.push_back(ms);
    series.count += 1;
}

/// Records the time since `started` for `op`.
pub fn record_since(op: &str, started: Instant) {
    record(op, started.elapsed().as_secs_f64() * 1000.0);
}

/// Value at quantile `q` (0..=1) of sorted `values`, nearest rank.
fn quantile(sorted: &[f64], q: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let rank = (q * sorted.len() as f64).ceil() as usize;
    sorted[rank.clamp(1, sorted.len()) - 1]
}

fn round(ms: f64) -> f64 {
    (ms * 10.0).round() / 10.0
}

/// Percentiles per operation and repeated-warning counts, as JSON.
pub fn snapshot() -> Value {
    let registry = registry().lock().unwrap_or_else(|e| e.into_inner());
    let mut ops: Vec<_> = registry.series.iter().collect();
    ops.sort_by(|a, b| a.0.cmp(b.0));
    let mut latency = serde_json::Map::new();
    for (op, series) in ops {
        let mut sorted: Vec<f64> = series.samples.iter().copied().collect();
        sorted.sort_by(|a, b| a.total_cmp(b));
        latency.insert(
            op.clone(),
            json!({
                "count": series.count,
                "window": sorted.len(),
                "p50Ms": round(quantile(&sorted, 0.50)),
                "p95Ms": round(quantile(&sorted, 0.95)),
                "p99Ms": round(quantile(&sorted, 0.99)),
                "maxMs": round(sorted.last().copied().unwrap_or(0.0)),
            }),
        );
    }
    let mut warnings = serde_json::Map::new();
    for (key, repeats) in &registry.warnings {
        warnings.insert(
            key.clone(),
            json!({"count": repeats.total, "last": repeats.last}),
        );
    }
    json!({"latency": latency, "warnings": warnings})
}

/// A call slower than this logs which of its stages took the time
/// (aggregated per operation by [`warn_repeated`]).
pub const SLOW_CALL: Duration = Duration::from_millis(1000);

/// Times the consecutive stages of one call.
///
/// [`Stages::lap`] closes the stage that ran since the previous lap.
/// [`Stages::finish`] records every stage as `{op}.{stage}` and the whole
/// call as `{op}.total`, so [`snapshot`] reports percentiles per stage, and
/// returns the stage durations of this call as JSON. A call slower than
/// [`SLOW_CALL`] logs its three slowest stages.
pub struct Stages {
    op: &'static str,
    started: Instant,
    last: Instant,
    laps: Vec<(&'static str, f64)>,
}

impl Stages {
    pub fn new(op: &'static str) -> Self {
        let now = Instant::now();
        Self {
            op,
            started: now,
            last: now,
            laps: Vec::new(),
        }
    }

    /// Closes `stage`: the time since the previous lap (or the start).
    pub fn lap(&mut self, stage: &'static str) {
        let now = Instant::now();
        let ms = now.duration_since(self.last).as_secs_f64() * 1000.0;
        self.last = now;
        match self.laps.iter_mut().find(|(name, _)| *name == stage) {
            Some((_, total)) => *total += ms,
            None => self.laps.push((stage, ms)),
        }
    }

    /// Records the stages and returns `{"totalMs": .., "stages": {stage: ms}}`.
    pub fn finish(self) -> Value {
        let total = self.started.elapsed();
        let total_ms = total.as_secs_f64() * 1000.0;
        let mut stages = serde_json::Map::new();
        for (stage, ms) in &self.laps {
            record(&format!("{}.{stage}", self.op), *ms);
            stages.insert((*stage).to_string(), json!(round(*ms)));
        }
        record(&format!("{}.total", self.op), total_ms);
        if total >= SLOW_CALL {
            let mut slowest = self.laps.clone();
            slowest.sort_by(|a, b| b.1.total_cmp(&a.1));
            let top: Vec<String> = slowest
                .iter()
                .take(3)
                .map(|(stage, ms)| format!("{stage} {}ms", round(*ms)))
                .collect();
            warn_repeated(
                &format!("slow.{}", self.op),
                &format!(
                    "{} took {}ms; slowest stages: {}",
                    self.op,
                    round(total_ms),
                    top.join(", ")
                ),
            );
        }
        json!({"totalMs": round(total_ms), "stages": stages})
    }
}

/// What [`warn_repeated`] should log for one occurrence, if anything.
fn note_warning(key: &str, message: &str, now: Instant) -> Option<String> {
    let mut registry = registry().lock().unwrap_or_else(|e| e.into_inner());
    let repeats = registry.warnings.entry(key.to_string()).or_default();
    repeats.total += 1;
    repeats.last = message.to_string();
    let due = repeats
        .logged_at
        .is_none_or(|at| now.duration_since(at) >= WARN_WINDOW);
    if !due {
        repeats.since_logged += 1;
        return None;
    }
    let line = if repeats.since_logged > 0 {
        format!(
            "{message} (occurred {} more time(s) since the last report; {} in total)",
            repeats.since_logged, repeats.total
        )
    } else {
        message.to_string()
    };
    repeats.since_logged = 0;
    repeats.logged_at = Some(now);
    Some(line)
}

/// Logs `message` as a warning, aggregating repeats of `key` (see the module docs).
pub fn warn_repeated(key: &str, message: &str) {
    if let Some(line) = note_warning(key, message, Instant::now()) {
        tracing::warn!("{line}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentiles_use_nearest_rank() {
        let sorted: Vec<f64> = (1..=100).map(f64::from).collect();
        assert_eq!(quantile(&sorted, 0.50), 50.0);
        assert_eq!(quantile(&sorted, 0.95), 95.0);
        assert_eq!(quantile(&sorted, 0.99), 99.0);
        assert_eq!(quantile(&[], 0.5), 0.0);
        assert_eq!(quantile(&[7.0], 0.99), 7.0);
    }

    #[test]
    fn snapshot_reports_each_operation() {
        for ms in 1..=10 {
            record("perf_test_op", f64::from(ms));
        }
        let snap = snapshot();
        let op = &snap["latency"]["perf_test_op"];
        assert!(op["count"].as_u64().unwrap() >= 10);
        assert!(op["maxMs"].as_f64().unwrap() >= 10.0);
    }

    #[test]
    fn stages_sum_repeated_laps_and_record_each_stage() {
        let mut stages = Stages::new("perf_test_stages");
        stages.lap("a");
        std::thread::sleep(Duration::from_millis(5));
        stages.lap("b");
        stages.lap("a");
        let out = stages.finish();
        let names: Vec<&String> = out["stages"].as_object().unwrap().keys().collect();
        assert!(names.contains(&&"a".to_string()) && names.contains(&&"b".to_string()));
        assert!(out["stages"]["b"].as_f64().unwrap() >= 4.0, "{out}");
        assert!(out["totalMs"].as_f64().unwrap() >= out["stages"]["b"].as_f64().unwrap());
        let snap = snapshot();
        assert!(
            snap["latency"]["perf_test_stages.b"]["count"]
                .as_u64()
                .unwrap()
                >= 1
        );
        assert!(
            snap["latency"]["perf_test_stages.total"]["count"]
                .as_u64()
                .unwrap()
                >= 1
        );
    }

    #[test]
    fn repeated_warnings_are_counted_and_reported_once_per_window() {
        let key = "perf_test_warning";
        let start = Instant::now();
        assert_eq!(
            note_warning(key, "locked", start).as_deref(),
            Some("locked")
        );
        for i in 1..=5 {
            assert!(note_warning(key, "locked", start + Duration::from_secs(i)).is_none());
        }
        let later = note_warning(key, "locked", start + WARN_WINDOW + Duration::from_secs(1))
            .expect("reported after the window");
        assert!(later.contains("5 more time(s)"), "{later}");
        assert!(later.contains("7 in total"), "{later}");
        assert_eq!(snapshot()["warnings"][key]["count"], 7);
    }
}
