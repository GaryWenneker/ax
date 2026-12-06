//! Predictive Context Intelligence: what the agent will probably need next,
//! so that it can be fetched into the cache ahead of time. A prediction never
//! adds to what is delivered; it only warms. Every prediction is scored
//! afterwards against what was actually used, and one that keeps missing is
//! no longer made.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::capability::context::EXPECTED;
use crate::capability::terms;

/// What the caller knows about the work so far.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct History {
    /// Files touched in this session, oldest first.
    pub recent_files: Vec<String>,
    /// How often two files changed in the same turn or commit.
    pub co_changes: Vec<(String, String, u32)>,
    /// File to the files its symbols call or are called by.
    pub neighbours: BTreeMap<String, Vec<String>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Prediction {
    /// A file path, or a context topic such as `authentication_policy`.
    pub id: String,
    /// `file` or `topic`.
    pub kind: &'static str,
    pub score: f64,
    pub reason: String,
}

/// Hit and miss counts per predicted id, kept between sessions.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Tracker {
    #[serde(default)]
    pub hits: BTreeMap<String, u32>,
    #[serde(default)]
    pub misses: BTreeMap<String, u32>,
    /// Misses since the last hit.
    #[serde(default)]
    pub streak: BTreeMap<String, u32>,
}

pub const SUPPRESS_AFTER: u32 = 3;

impl Tracker {
    /// Score a round: which of the predicted ids were used.
    pub fn record(&mut self, predicted: &[String], used: &BTreeSet<String>) {
        for id in predicted {
            if used.contains(id) {
                *self.hits.entry(id.clone()).or_default() += 1;
                self.streak.remove(id);
            } else {
                *self.misses.entry(id.clone()).or_default() += 1;
                *self.streak.entry(id.clone()).or_default() += 1;
            }
        }
    }

    /// True for an id that missed three times in a row.
    pub fn suppressed(&self, id: &str) -> bool {
        self.streak
            .get(id)
            .is_some_and(|streak| *streak >= SUPPRESS_AFTER)
    }

    /// Share of predictions that were used. `None` before any was scored.
    pub fn hit_rate(&self) -> Option<f64> {
        let hits: u32 = self.hits.values().sum();
        let total = hits + self.misses.values().sum::<u32>();
        (total > 0).then(|| f64::from(hits) / f64::from(total))
    }
}

/// Up to `limit` predictions, best first. Files already touched are not
/// predicted, and neither is anything the tracker suppresses.
pub fn predict(task: &str, history: &History, tracker: &Tracker, limit: usize) -> Vec<Prediction> {
    let recent: BTreeSet<&str> = history.recent_files.iter().map(String::as_str).collect();
    let mut scores: BTreeMap<String, (f64, Vec<String>)> = BTreeMap::new();
    // The later a file was touched, the more its companions count.
    let weight = |file: &str| -> f64 {
        history
            .recent_files
            .iter()
            .rposition(|recent| recent == file)
            .map_or(0.0, |index| {
                (index + 1) as f64 / history.recent_files.len() as f64
            })
    };
    for (a, b, count) in &history.co_changes {
        for (seen, other) in [(a, b), (b, a)] {
            if recent.contains(seen.as_str()) && !recent.contains(other.as_str()) {
                let entry = scores.entry(other.clone()).or_default();
                entry.0 += f64::from(*count) * weight(seen);
                entry
                    .1
                    .push(format!("changed {count} times together with {seen}"));
            }
        }
    }
    for file in &history.recent_files {
        for neighbour in history
            .neighbours
            .get(file)
            .into_iter()
            .flatten()
            .filter(|n| !recent.contains(n.as_str()))
        {
            let entry = scores.entry(neighbour.clone()).or_default();
            entry.0 += 0.5 * weight(file);
            entry.1.push(format!("called from or calling {file}"));
        }
    }
    let mut out: Vec<Prediction> = scores
        .into_iter()
        .map(|(id, (score, mut reasons))| {
            reasons.dedup();
            Prediction {
                id,
                kind: "file",
                score,
                reason: reasons.join("; "),
            }
        })
        .collect();
    let task_terms: BTreeSet<String> = terms(task).into_iter().collect();
    for (topic, triggers, _) in EXPECTED {
        if let Some(trigger) = triggers
            .iter()
            .find(|trigger| task_terms.contains(**trigger))
        {
            out.push(Prediction {
                id: (*topic).to_string(),
                kind: "topic",
                score: 1.0,
                reason: format!("the task mentions \"{trigger}\""),
            });
        }
    }
    out.retain(|prediction| !tracker.suppressed(&prediction.id));
    out.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.id.cmp(&b.id)));
    out.truncate(limit);
    out
}
