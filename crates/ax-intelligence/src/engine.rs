//! One request, end to end: gate, cache, budget, provider, validation, audit.
//! Every capability goes through [`Engine::execute`]; nothing else talks to a
//! provider.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use sqlx::SqlitePool;
use tokio::sync::Semaphore;

use crate::budget::{self, BudgetLimit, Ledger, Period, Price, ReserveRequest};
use crate::cache::{Cache, CacheHit, CacheKey};
use crate::config::IntelligenceConfig;
use crate::contract::{
    ExecutionProfile, IntelligenceAuditEvent, IntelligencePolicy, IntelligenceRequest,
    IntelligenceResponse, ResponseStatus, CONTRACT_VERSION,
};
use crate::error::IntelligenceError;
use crate::policy::{self, Gate, Prepared, Step, Target};
use crate::privacy::ClassRules;
use crate::provider::IntelligenceProvider;
use crate::router::{self, Candidate, HealthBook, Requirements};
use crate::runtime::{self, CancelToken};

pub const NEGATIVE_TTL_MS: i64 = 60_000;
pub const DEFAULT_CACHE_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub struct ModelEntry {
    pub candidate: Candidate,
    /// `None`: unknown. A local model is free whatever this says.
    pub price: Option<Price>,
}

pub struct Engine<'a> {
    pub config: &'a IntelligenceConfig,
    pub policy: &'a IntelligencePolicy,
    pub rules: &'a ClassRules,
    pub providers: &'a BTreeMap<String, Arc<dyn IntelligenceProvider>>,
    pub models: &'a [ModelEntry],
    pub health: &'a HealthBook,
    /// Project database: result cache and audit. `None` keeps neither.
    pub project_db: Option<&'a SqlitePool>,
    /// User database: the budget ledger. External calls need it.
    pub user_db: Option<&'a SqlitePool>,
    pub limiter: &'a Semaphore,
    pub now_ms: &'a (dyn Fn() -> i64 + Send + Sync),
}

pub struct Call<'a> {
    pub request: IntelligenceRequest,
    /// Configuration name of the capability, e.g. `context`.
    pub capability: &'a str,
    /// What the deterministic fallback of the capability answers. Returned as
    /// it is for the deterministic profile, and as `degraded` when no model
    /// could be used.
    pub local_answer: Option<IntelligenceResponse>,
    pub source_revision_hash: &'a str,
    pub cache_ttl_ms: i64,
    pub max_task_micros: Option<i64>,
    /// Answer from the cache or not at all: on a miss the local answer comes
    /// back at once and no provider is called. For callers that may not wait.
    pub cache_only: bool,
    pub cancel: &'a CancelToken,
}

fn context_hash(prepared: &Prepared) -> String {
    let mut hasher = blake3::Hasher::new();
    let mut part = |bytes: &[u8]| {
        hasher.update(&(bytes.len() as u64).to_le_bytes());
        hasher.update(bytes);
    };
    part(prepared.request.instructions.as_bytes());
    for item in &prepared.request.input {
        part(item.id.as_bytes());
        part(item.text.as_bytes());
    }
    let schema = prepared
        .request
        .output_schema
        .as_ref()
        .map(|schema| schema.to_string())
        .unwrap_or_default();
    part(schema.as_bytes());
    part(&prepared.request.max_output_tokens.to_le_bytes());
    hasher.finalize().to_hex().to_string()
}

impl Engine<'_> {
    async fn audit(
        &self,
        request: &IntelligenceRequest,
        step: Step,
        outcome: &str,
        response: Option<&IntelligenceResponse>,
        dropped: u32,
    ) {
        let Some(pool) = self.project_db else { return };
        if !self.config.security.audit_enabled {
            return;
        }
        let event = IntelligenceAuditEvent {
            schema_version: CONTRACT_VERSION,
            request_id: request.request_id.clone(),
            project_id: request.context.project_id.clone(),
            principal: request.context.principal.clone(),
            task: request.task,
            ended_at_step: step.name().into(),
            outcome: outcome.into(),
            provider: response
                .map(|r| r.execution.provider.clone())
                .unwrap_or_default(),
            model: response
                .map(|r| r.execution.model.clone())
                .unwrap_or_default(),
            cached: response.is_some_and(|r| r.execution.cached),
            dropped_evidence_ids: dropped,
            at_ms: (self.now_ms)(),
        };
        let Ok(json) = serde_json::to_string(&event) else {
            return;
        };
        // An audit row that cannot be written does not fail the request; the
        // request itself already succeeded or failed on its own terms.
        let _ = sqlx::query("INSERT INTO intelligence_audit (request_id, project_id, event_json, at_ms) VALUES (?, ?, ?, ?)")
            .bind(&event.request_id)
            .bind(&event.project_id)
            .bind(json)
            .bind(event.at_ms)
            .execute(pool)
            .await;
    }

    /// Give a reservation back when its call was never made or never answered.
    async fn release(&self, ledger_id: &str, reserved: bool) {
        if let (true, Some(user_db)) = (reserved, self.user_db) {
            let _ = Ledger::new(user_db)
                .release(ledger_id, (self.now_ms)())
                .await;
        }
    }

    fn entry(&self, target: &Target) -> Option<&ModelEntry> {
        self.models
            .iter()
            .find(|entry| entry.candidate.target == *target)
    }

    /// Run one request. See the module comment for the order of steps.
    pub async fn execute(&self, call: Call<'_>) -> Result<IntelligenceResponse, IntelligenceError> {
        let started = Instant::now();
        let request = &call.request;
        let gate = Gate {
            config: self.config,
            policy: self.policy,
            rules: self.rules,
            capability: call.capability,
        };
        if !self.config.enabled {
            return Err(IntelligenceError::Disabled);
        }
        if request.profile == ExecutionProfile::Deterministic {
            self.audit(
                request,
                Step::Audit,
                "deterministic",
                call.local_answer.as_ref(),
                0,
            )
            .await;
            return call.local_answer.ok_or(IntelligenceError::NoProvider);
        }
        let input_bytes: usize = request.instructions.len()
            + request
                .input
                .iter()
                .map(|item| item.text.len())
                .sum::<usize>();
        let requirements = Requirements {
            profile: request.profile,
            input_tokens: (input_bytes as u64).div_ceil(3),
            max_output_tokens: u64::from(request.max_output_tokens),
        };
        let candidates: Vec<Candidate> = self
            .models
            .iter()
            .map(|entry| entry.candidate.clone())
            .collect();
        let decision = router::select(&candidates, &requirements, self.health, (self.now_ms)());
        let mut routing = decision.explain();
        let mut last_error = IntelligenceError::NoProvider;
        let mut last_step = Step::ProviderPolicy;
        let mut budget_blocked = false;

        'targets: for target in &decision.order {
            let Some(provider) = self.providers.get(&target.provider_id) else {
                routing.push(format!(
                    "skipped {}/{}: provider not configured",
                    target.provider_id, target.model_id
                ));
                continue;
            };
            let prepared = match gate.prepare(request, target) {
                Ok(prepared) => prepared,
                Err(blocked) => {
                    routing.push(format!(
                        "skipped {}/{}: {}",
                        target.provider_id,
                        target.model_id,
                        blocked.error.code()
                    ));
                    if matches!(
                        blocked.step,
                        Step::Authentication | Step::CapabilityAuthorisation
                    ) {
                        self.audit(request, blocked.step, blocked.error.code(), None, 0)
                            .await;
                        return Err(blocked.error);
                    }
                    last_error = blocked.error;
                    last_step = blocked.step;
                    continue;
                }
            };
            let entry = self.entry(target);
            let key = CacheKey {
                task_type: format!("{:?}", request.task),
                project_id: request.context.project_id.clone(),
                tenant_id: request.context.tenant_id.clone(),
                provider_id: target.provider_id.clone(),
                model_id: target.model_id.clone(),
                model_version: String::new(),
                prompt_version: request.prompt_version.clone(),
                policy_version: self.policy.policy_version.clone(),
                context_hash: context_hash(&prepared),
                source_revision_hash: call.source_revision_hash.to_string(),
                schema_version: CONTRACT_VERSION,
                generation_parameters: serde_json::to_string(&request.generation)
                    .unwrap_or_default(),
            };
            let cache = self
                .project_db
                .map(|pool| Cache::new(pool, DEFAULT_CACHE_BYTES));
            if let Some(cache) = &cache {
                match cache.get(&key, (self.now_ms)()).await? {
                    Some(CacheHit::Response(mut hit)) => {
                        hit.request_id = request.request_id.clone();
                        hit.execution.routing = routing;
                        self.audit(request, Step::Audit, "completed", Some(&hit), 0)
                            .await;
                        return Ok(*hit);
                    }
                    Some(CacheHit::Negative(code)) => {
                        routing.push(format!(
                            "skipped {}/{}: recent {code}",
                            target.provider_id, target.model_id
                        ));
                        continue;
                    }
                    None => {}
                }
            }
            if call.cache_only {
                routing.push(format!(
                    "skipped {}/{}: cache miss, not waiting",
                    target.provider_id, target.model_id
                ));
                last_error = IntelligenceError::NoProvider;
                last_step = Step::Execution;
                continue;
            }
            // Budget. A model on this machine costs nothing and needs no ledger.
            let price = entry.and_then(|entry| entry.price.as_ref());
            let mut reserved = false;
            if !target.local {
                let estimate = match budget::estimate(
                    requirements.input_tokens,
                    requirements.max_output_tokens,
                    price,
                    &self.config.budget,
                ) {
                    Ok(estimate) => estimate,
                    Err(error) => {
                        routing.push(format!(
                            "skipped {}/{}: {}",
                            target.provider_id,
                            target.model_id,
                            error.code()
                        ));
                        last_error = error;
                        last_step = Step::Budget;
                        continue;
                    }
                };
                // A Replica cannot see what the Primary and the other
                // Replicas spent. It spends only from a quota that was set
                // aside for it, kept as a hard budget in its own ledger.
                if request.context.node_role == "replica" {
                    let Some(quota) = self
                        .config
                        .budget
                        .offline_quota
                        .filter(|quota| *quota > 0.0)
                    else {
                        routing.push(format!(
                            "skipped {}/{}: budget_coordination_unavailable",
                            target.provider_id, target.model_id
                        ));
                        last_error = IntelligenceError::BudgetCoordinationUnavailable;
                        last_step = Step::Budget;
                        continue;
                    };
                    if let Some(user_db) = self.user_db {
                        Ledger::new(user_db)
                            .set_limit(&BudgetLimit {
                                scope: "user".into(),
                                scope_id: "*".into(),
                                period: Period::Month,
                                limit_micros: (quota * budget::MICROS).round() as i64,
                                currency: self.config.budget.currency.clone(),
                                hard: true,
                            })
                            .await?;
                    }
                }
                let Some(user_db) = self.user_db else {
                    last_error = IntelligenceError::BudgetCoordinationUnavailable;
                    last_step = Step::Budget;
                    continue;
                };
                let reservation = ReserveRequest {
                    request_id: format!(
                        "{}#{}/{}",
                        request.request_id, target.provider_id, target.model_id
                    ),
                    project_id: request.context.project_id.clone(),
                    capability: call.capability.to_string(),
                    provider_id: target.provider_id.clone(),
                    model_id: target.model_id.clone(),
                    micros: estimate,
                    currency: self.config.budget.currency.clone(),
                    pricing_version: price.map(|price| price.version.clone()).unwrap_or_default(),
                    max_task_micros: call.max_task_micros,
                    now_ms: (self.now_ms)(),
                };
                match Ledger::new(user_db).reserve(&reservation).await {
                    Ok(_) => reserved = true,
                    Err(error) => {
                        routing.push(format!(
                            "skipped {}/{}: {}",
                            target.provider_id,
                            target.model_id,
                            error.code()
                        ));
                        budget_blocked |= error == IntelligenceError::BudgetExceeded;
                        last_error = error;
                        last_step = Step::Budget;
                        continue;
                    }
                }
            }
            let ledger_id = format!(
                "{}#{}/{}",
                request.request_id, target.provider_id, target.model_id
            );
            let mut attempts = 0;
            loop {
                attempts += 1;
                let remaining = request
                    .deadline_ms
                    .saturating_sub(started.elapsed().as_millis() as u64);
                if remaining == 0 || !self.health.admit(&target.provider_id, (self.now_ms)()) {
                    self.release(&ledger_id, reserved).await;
                    if remaining == 0 {
                        self.audit(request, Step::Execution, "timeout", None, 0)
                            .await;
                        return Err(IntelligenceError::Timeout);
                    }
                    routing.push(format!(
                        "skipped {}/{}: circuit open",
                        target.provider_id, target.model_id
                    ));
                    continue 'targets;
                }
                let permit = tokio::select! {
                    biased;
                    _ = call.cancel.cancelled() => None,
                    permit = tokio::time::timeout(Duration::from_millis(remaining), self.limiter.acquire()) => permit.ok().and_then(Result::ok),
                };
                let Some(_permit) = permit else {
                    self.release(&ledger_id, reserved).await;
                    let error = if call.cancel.is_cancelled() {
                        IntelligenceError::Cancelled
                    } else {
                        IntelligenceError::Timeout
                    };
                    self.audit(request, Step::Execution, error.code(), None, 0)
                        .await;
                    return Err(error);
                };
                let mut outbound = prepared.request.clone();
                outbound.model = target.model_id.clone();
                outbound.deadline_ms = request
                    .deadline_ms
                    .saturating_sub(started.elapsed().as_millis() as u64);
                match runtime::run(provider.as_ref(), outbound, call.cancel).await {
                    Ok(mut response) => {
                        self.health.success(&target.provider_id);
                        let validated = policy::validate_response(
                            &mut response,
                            &prepared,
                            self.policy.max_response_bytes,
                        );
                        // The provider answered, so the tokens are spent whatever the answer is worth.
                        let usage = (
                            response.usage.input_tokens,
                            response.usage.output_tokens,
                            response.usage.reasoning_tokens,
                        );
                        let actual = if target.local {
                            Some(0)
                        } else if usage.0 + usage.1 > 0 {
                            budget::actual(usage.0, usage.1, price, &self.config.budget).ok()
                        } else {
                            None
                        };
                        if let (true, Some(user_db)) = (reserved, self.user_db) {
                            Ledger::new(user_db)
                                .reconcile(&ledger_id, usage, actual, (self.now_ms)())
                                .await?;
                        }
                        let dropped = match validated {
                            Ok(dropped) => dropped,
                            Err(blocked) => {
                                if let Some(cache) = &cache {
                                    cache
                                        .put_negative(
                                            &key,
                                            blocked.error.code(),
                                            NEGATIVE_TTL_MS,
                                            (self.now_ms)(),
                                        )
                                        .await?;
                                }
                                routing.push(format!(
                                    "failed {}/{}: {}",
                                    target.provider_id,
                                    target.model_id,
                                    blocked.error.code()
                                ));
                                last_error = blocked.error;
                                last_step = Step::ResponseValidation;
                                continue 'targets;
                            }
                        };
                        let estimate = if target.local {
                            0
                        } else {
                            budget::estimate(
                                requirements.input_tokens,
                                requirements.max_output_tokens,
                                price,
                                &self.config.budget,
                            )
                            .unwrap_or(0)
                        };
                        response.usage.estimated_cost = estimate as f64 / budget::MICROS;
                        response.usage.actual_cost =
                            actual.map(|micros| micros as f64 / budget::MICROS);
                        response.usage.currency = self.config.budget.currency.clone();
                        response.execution.provider = target.provider_id.clone();
                        response.execution.model = target.model_id.clone();
                        response.execution.profile = format!("{:?}", request.profile);
                        response.execution.cached = false;
                        response.execution.routing = routing;
                        if let Some(cache) = &cache {
                            cache
                                .put(&key, &response, call.cache_ttl_ms, (self.now_ms)())
                                .await?;
                        }
                        self.audit(request, Step::Audit, "completed", Some(&response), dropped)
                            .await;
                        return Ok(response);
                    }
                    Err(error @ (IntelligenceError::Timeout | IntelligenceError::Cancelled)) => {
                        self.release(&ledger_id, reserved).await;
                        self.audit(request, Step::Execution, error.code(), None, 0)
                            .await;
                        return Err(error);
                    }
                    Err(IntelligenceError::RateLimited {
                        retry_after_ms: Some(wait),
                    }) if attempts == 1
                        && wait
                            < request
                                .deadline_ms
                                .saturating_sub(started.elapsed().as_millis() as u64) =>
                    {
                        routing.push(format!(
                            "waited {wait} ms for {}/{}: rate_limited",
                            target.provider_id, target.model_id
                        ));
                        tokio::time::sleep(Duration::from_millis(wait)).await;
                    }
                    Err(error) => {
                        self.release(&ledger_id, reserved).await;
                        self.health.failure(&target.provider_id, (self.now_ms)());
                        routing.push(format!(
                            "failed {}/{}: {}",
                            target.provider_id,
                            target.model_id,
                            error.code()
                        ));
                        last_error = error;
                        last_step = Step::Execution;
                        continue 'targets;
                    }
                }
            }
        }

        // No model answered.
        let may_degrade = !budget_blocked || self.config.budget.fallback_to_local;
        if let (true, Some(mut local)) = (may_degrade, call.local_answer) {
            local.status = ResponseStatus::Degraded;
            routing.push(format!(
                "degraded: {}",
                if budget_blocked {
                    "budget"
                } else {
                    last_error.code()
                }
            ));
            local.execution.routing = routing;
            self.audit(request, last_step, "degraded", Some(&local), 0)
                .await;
            return Ok(local);
        }
        let error = if budget_blocked {
            IntelligenceError::BudgetExceeded
        } else {
            last_error
        };
        self.audit(request, last_step, error.code(), None, 0).await;
        Err(error)
    }
}
