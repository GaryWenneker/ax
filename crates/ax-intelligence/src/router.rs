//! Which model takes a request. Selection is a pure function of its inputs,
//! and the decision lists every candidate that was rejected with the reason,
//! so that a routing choice can be explained and replayed.

use std::collections::BTreeMap;
use std::sync::Mutex;

use crate::contract::{ExecutionProfile, ModelCapabilities};
use crate::policy::Target;

#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub target: Target,
    pub capabilities: ModelCapabilities,
    /// Lower is better. From configuration; never from a model's own claim.
    pub quality_rank: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Requirements {
    pub profile: ExecutionProfile,
    pub input_tokens: u64,
    pub max_output_tokens: u64,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Decision {
    /// Targets to try, in order.
    pub order: Vec<Target>,
    pub rejected: Vec<(Target, &'static str)>,
}

impl Decision {
    /// One line per candidate, for `execution.routing`.
    pub fn explain(&self) -> Vec<String> {
        let chosen = self.order.iter().enumerate().map(|(index, target)| {
            format!("{}: {}/{}", index + 1, target.provider_id, target.model_id)
        });
        let rejected = self.rejected.iter().map(|(target, reason)| {
            format!(
                "rejected {}/{}: {reason}",
                target.provider_id, target.model_id
            )
        });
        chosen.chain(rejected).collect()
    }
}

/// Cost of this request on a candidate, per its price. `None` when unknown.
fn cost(candidate: &Candidate, requirements: &Requirements) -> Option<f64> {
    let caps = &candidate.capabilities;
    Some(
        requirements.input_tokens as f64 * caps.input_price?
            + requirements.max_output_tokens as f64 * caps.output_price?,
    )
}

fn reject(
    candidate: &Candidate,
    requirements: &Requirements,
    health: &HealthBook,
    now_ms: i64,
) -> Option<&'static str> {
    let caps = &candidate.capabilities;
    match requirements.profile {
        ExecutionProfile::Deterministic => return Some("deterministic profile uses no model"),
        ExecutionProfile::Local if !candidate.target.local => return Some("profile is local"),
        ExecutionProfile::Reasoning if caps.reasoning != Some(true) => {
            return Some("no reasoning support")
        }
        ExecutionProfile::LongContext if caps.context_window.is_none() => {
            return Some("context window unknown")
        }
        _ => {}
    }
    // An embedding model answers embedding requests and nothing else.
    let embedding_model = caps.embeddings == Some(true);
    if requirements.profile == ExecutionProfile::Embedding && !embedding_model {
        return Some("no embedding support");
    }
    if requirements.profile != ExecutionProfile::Embedding && embedding_model {
        return Some("embedding model");
    }
    let needed = requirements.input_tokens + requirements.max_output_tokens;
    if caps.context_window.is_some_and(|window| window < needed) {
        return Some("context window too small");
    }
    if caps
        .max_output_tokens
        .is_some_and(|max| max < requirements.max_output_tokens)
    {
        return Some("output limit too small");
    }
    if health.state(&candidate.target.provider_id, now_ms) == Breaker::Open {
        return Some("circuit open");
    }
    None
}

/// Order the candidates for one request.
///
/// - `fast`: cheapest first; a model without a price goes last.
/// - `balanced`: best quality rank, then cheapest.
/// - `reasoning`: best quality rank.
/// - `longContext`: largest context window.
/// - `local`, `embedding`, `custom`: the configured order.
pub fn select(
    candidates: &[Candidate],
    requirements: &Requirements,
    health: &HealthBook,
    now_ms: i64,
) -> Decision {
    let mut decision = Decision::default();
    let mut kept: Vec<&Candidate> = Vec::new();
    for candidate in candidates {
        match reject(candidate, requirements, health, now_ms) {
            Some(reason) => decision.rejected.push((candidate.target.clone(), reason)),
            None => kept.push(candidate),
        }
    }
    let price = |candidate: &Candidate| cost(candidate, requirements).unwrap_or(f64::INFINITY);
    match requirements.profile {
        ExecutionProfile::Fast => kept.sort_by(|a, b| price(a).total_cmp(&price(b))),
        ExecutionProfile::Balanced => kept.sort_by(|a, b| {
            a.quality_rank
                .cmp(&b.quality_rank)
                .then(price(a).total_cmp(&price(b)))
        }),
        ExecutionProfile::Reasoning => kept.sort_by_key(|candidate| candidate.quality_rank),
        ExecutionProfile::LongContext => kept.sort_by_key(|candidate| {
            std::cmp::Reverse(candidate.capabilities.context_window.unwrap_or(0))
        }),
        _ => {}
    }
    decision.order = kept
        .into_iter()
        .map(|candidate| candidate.target.clone())
        .collect();
    decision
}

pub const FAILURES_TO_OPEN: u32 = 3;
pub const FIRST_BACKOFF_MS: i64 = 1_000;
pub const MAX_BACKOFF_MS: i64 = 300_000;

/// Wait before retry number `attempt` (1-based): doubles from one second and
/// stops growing at five minutes.
pub fn backoff_ms(attempt: u32) -> i64 {
    let doubled = FIRST_BACKOFF_MS.saturating_mul(1i64 << attempt.saturating_sub(1).min(30));
    doubled.min(MAX_BACKOFF_MS)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Breaker {
    Closed,
    /// No request is sent.
    Open,
    /// The open time passed: one probe is allowed.
    HalfOpen,
}

#[derive(Debug, Clone, Default)]
struct Health {
    consecutive_failures: u32,
    opened: u32,
    open_until_ms: i64,
    probing: bool,
}

/// Per-provider failure state for this process.
#[derive(Debug, Default)]
pub struct HealthBook(Mutex<BTreeMap<String, Health>>);

impl HealthBook {
    fn map(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, Health>> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn state(&self, provider: &str, now_ms: i64) -> Breaker {
        match self.map().get(provider) {
            Some(health) if health.open_until_ms > now_ms => Breaker::Open,
            Some(health) if health.open_until_ms > 0 && health.probing => Breaker::Open,
            Some(health) if health.open_until_ms > 0 => Breaker::HalfOpen,
            _ => Breaker::Closed,
        }
    }

    /// Call before sending. False when the breaker is open or another request
    /// already holds the half-open probe.
    pub fn admit(&self, provider: &str, now_ms: i64) -> bool {
        let mut map = self.map();
        let Some(health) = map.get_mut(provider) else {
            return true;
        };
        if health.open_until_ms == 0 {
            return true;
        }
        if health.open_until_ms > now_ms || health.probing {
            return false;
        }
        health.probing = true;
        true
    }

    pub fn success(&self, provider: &str) {
        self.map().remove(provider);
    }

    /// Three failures in a row open the breaker; a failed probe opens it
    /// again for twice as long.
    pub fn failure(&self, provider: &str, now_ms: i64) {
        let mut map = self.map();
        let health = map.entry(provider.to_string()).or_default();
        health.consecutive_failures += 1;
        let probe_failed = health.probing;
        health.probing = false;
        if health.consecutive_failures >= FAILURES_TO_OPEN || probe_failed {
            health.opened += 1;
            health.open_until_ms = now_ms + backoff_ms(health.opened);
        }
    }

    pub fn consecutive_failures(&self, provider: &str) -> u32 {
        self.map()
            .get(provider)
            .map_or(0, |health| health.consecutive_failures)
    }
}
