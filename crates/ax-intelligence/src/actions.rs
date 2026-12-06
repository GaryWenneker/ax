//! The capability actions of the dispatch table. The surface reads the data
//! (memories, specs, a session, graph facts) with the ax crates it already
//! has and passes it in as JSON; this crate analyses and answers. That keeps
//! the crate free of a dependency on the memory, graph and usage crates.

use std::collections::BTreeSet;

use serde_json::{json, Value};

use crate::capability::agents;
use crate::capability::code::{self, GraphFacts, Symbol};
use crate::capability::context::{self, BlockClass, Candidate};
use crate::capability::memory::{self, MemoryRecord};
use crate::capability::predictive::{self, History, Tracker};
use crate::capability::replay::{self, Entry, Reference, Session, Turn};
use crate::capability::specs::{self, Document, Inputs, PlanDocument};
use crate::contract::{Finding, IntelligenceFeedback, CONTRACT_VERSION};
use crate::dispatch::Context;
use crate::error::IntelligenceError;
use crate::evaluation::{self, Dataset, Example, ExampleKind, Outcome, Run};
use crate::jobs::{self, Missed, Schedule, When};
use crate::learning;
use crate::proposals::{self, Decider};
use crate::shared::{self, Actor};
use crate::storage::{self, Scope};

pub const READ_ACTIONS: &[&str] = &[
    "provider_test",
    "model_list",
    "context_analyse",
    "memory_analyse",
    "spec_validate",
    "plan_validate",
    "replay_validate",
    "code_analyse",
    "predict",
    "agent_match",
    "evaluate",
    "evaluation_list",
    "proposal_list",
    "proposal_inspect",
    "job_list",
    "schedule_list",
    "strategy_list",
    "signals",
    "shared_discover",
];

pub const WRITE_ACTIONS: &[&str] = &[
    "memory_propose",
    "benchmark",
    "proposal_approve",
    "proposal_reject",
    "proposal_request_revision",
    "proposal_rollback",
    "job_run",
    "job_cancel",
    "schedule_add",
    "schedule_remove",
    "feedback",
    "shared_share",
    "shared_grant",
    "shared_revoke",
    "shared_unshare",
];

/// The built-in context dataset.
pub const CONTEXT_DATASET: &str = include_str!("../fixtures/eval/context.json");
pub const HOLDOUT_SEED: u64 = 20_261_129;
pub const HOLDOUT_PERCENT: u8 = 34;

fn bad(key: &str, reason: &str) -> IntelligenceError {
    IntelligenceError::ConfigInvalid {
        key: key.into(),
        reason: reason.into(),
    }
}

fn text<'a>(value: &'a Value, key: &str) -> Result<&'a str, IntelligenceError> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .ok_or_else(|| bad(key, "is required"))
}

fn optional<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or("")
}

fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value
        .get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

fn strings(value: &Value, key: &str) -> Vec<String> {
    list(value, key)
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect()
}

fn string_set(value: &Value, key: &str) -> BTreeSet<String> {
    strings(value, key).into_iter().collect()
}

fn findings_json(findings: &[Finding]) -> Value {
    serde_json::to_value(findings).unwrap_or_else(|_| json!([]))
}

/// The project database with the intelligence tables in place. Called only
/// by an action that stores or reads rows.
async fn project_db<'a>(context: &Context<'a>) -> Result<&'a sqlx::SqlitePool, IntelligenceError> {
    let pool = context.project_db.ok_or_else(|| {
        IntelligenceError::Storage("this project has no ax database; run `ax init` first".into())
    })?;
    storage::migrate(pool, Scope::Project).await?;
    Ok(pool)
}

fn project_id(context: &Context<'_>) -> String {
    context.root.to_string_lossy().into_owned()
}

fn candidates(value: &Value) -> Result<Vec<Candidate>, IntelligenceError> {
    list(value, "blocks")
        .iter()
        .map(|block| {
            Ok(Candidate {
                id: text(block, "id")?.to_string(),
                kind: optional(block, "kind").to_string(),
                class: match optional(block, "class") {
                    "mandatory" => BlockClass::Mandatory,
                    "high" => BlockClass::HighValue,
                    "optional" | "" => BlockClass::Optional,
                    _ => return Err(bad("class", "must be mandatory, high or optional")),
                },
                data_class: block
                    .get("dataClass")
                    .and_then(|class| serde_json::from_value(class.clone()).ok()),
                path: block
                    .get("path")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                text: optional(block, "text").to_string(),
            })
        })
        .collect()
}

fn memory_records(args: &Value) -> Result<Vec<MemoryRecord>, IntelligenceError> {
    list(args, "records")
        .iter()
        .map(|record| {
            Ok(MemoryRecord {
                id: text(record, "id")?.to_string(),
                kind: optional(record, "kind").to_string(),
                title: optional(record, "title").to_string(),
                body: optional(record, "body").to_string(),
                files: strings(record, "files"),
                confidence: record
                    .get("confidence")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.5),
                created_at_ms: record
                    .get("createdAtMs")
                    .and_then(Value::as_i64)
                    .unwrap_or(0),
                access_count: record
                    .get("accessCount")
                    .and_then(Value::as_u64)
                    .unwrap_or(0) as u32,
                status: match optional(record, "status") {
                    "" => "active".to_string(),
                    status => status.to_string(),
                },
            })
        })
        .collect()
}

fn document(value: &Value) -> Result<Document, IntelligenceError> {
    Ok(Document {
        id: text(value, "id")?.to_string(),
        path: text(value, "path")?.to_string(),
        text: optional(value, "text").to_string(),
    })
}

fn session(value: &Value) -> Result<Session, IntelligenceError> {
    let parse = |key: &str| -> Result<Value, IntelligenceError> {
        Ok(value.get(key).cloned().unwrap_or_else(|| json!([])))
    };
    let wrong = |key: &'static str| move |_| bad(key, "does not have the documented shape");
    Ok(Session {
        session_id: text(value, "sessionId")?.to_string(),
        chat_id: optional(value, "chatId").to_string(),
        agent: optional(value, "agent").to_string(),
        objective: value
            .get("objective")
            .and_then(Value::as_str)
            .map(str::to_string),
        turns: serde_json::from_value::<Vec<Turn>>(parse("turns")?).map_err(wrong("turns"))?,
        entries: serde_json::from_value::<Vec<Entry>>(parse("entries")?)
            .map_err(wrong("entries"))?,
        references: serde_json::from_value::<Vec<Reference>>(parse("references")?)
            .map_err(wrong("references"))?,
    })
}

fn symbol(value: &Value) -> Symbol {
    Symbol {
        name: optional(value, "name").to_string(),
        file: optional(value, "file").to_string(),
    }
}

fn graph_facts(args: &Value) -> GraphFacts {
    let facts = args.get("facts").unwrap_or(args);
    GraphFacts {
        cycles: list(facts, "cycles")
            .iter()
            .map(|cycle| cycle.as_array().into_iter().flatten().map(symbol).collect())
            .collect(),
        unreferenced: list(facts, "unreferenced").iter().map(symbol).collect(),
        degrees: list(facts, "degrees")
            .iter()
            .map(|row| {
                (
                    symbol(row),
                    row.get("degree").and_then(Value::as_u64).unwrap_or(0) as u32,
                )
            })
            .collect(),
        changed_without_test: list(facts, "changedWithoutTest")
            .iter()
            .map(symbol)
            .collect(),
        alike: list(facts, "alike")
            .iter()
            .map(|row| {
                (
                    symbol(&row["first"]),
                    symbol(&row["second"]),
                    row.get("share").and_then(Value::as_f64).unwrap_or(0.0),
                )
            })
            .collect(),
        specs_by_file: facts
            .get("specsByFile")
            .and_then(Value::as_object)
            .map(|map| {
                map.iter()
                    .map(|(file, ids)| {
                        (
                            file.clone(),
                            ids.as_array()
                                .into_iter()
                                .flatten()
                                .filter_map(Value::as_str)
                                .map(str::to_string)
                                .collect(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default(),
    }
}

fn spec_report(args: &Value) -> Result<Value, IntelligenceError> {
    let spec = document(args.get("spec").ok_or_else(|| bad("spec", "is required"))?)?;
    let plans: Vec<PlanDocument> = list(args, "plans")
        .iter()
        .map(|plan| {
            Ok(PlanDocument {
                document: document(plan)?,
                pinned_spec_version: plan
                    .get("pinnedSpecVersion")
                    .and_then(Value::as_u64)
                    .unwrap_or(0) as u32,
            })
        })
        .collect::<Result<_, IntelligenceError>>()?;
    let existing = string_set(args, "existingFiles");
    let changed = string_set(args, "changedSinceApproval");
    let tests = strings(args, "testNames");
    let report = specs::validate(&Inputs {
        spec: &spec,
        spec_version: args.get("specVersion").and_then(Value::as_u64).unwrap_or(0) as u32,
        plans: &plans,
        existing_files: &existing,
        changed_since_approval: &changed,
        test_names: &tests,
    });
    Ok(json!({
        "schemaVersion": CONTRACT_VERSION,
        "task": "specification_validation",
        "status": "completed",
        "findings": findings_json(&report.findings),
        "traces": report.traces.iter().map(|trace| json!({"requirement": trace.requirement, "plans": trace.plans, "tests": trace.tests})).collect::<Vec<_>>(),
        "progress": report.progress.iter().map(|(plan, (done, all))| json!({"plan": plan, "checked": done, "total": all})).collect::<Vec<_>>(),
    }))
}

/// Run the context dataset: the baseline delivers every block, the candidate
/// delivers the deterministic plan. Completeness is the share of needed
/// blocks delivered; reduction is the share of tokens not delivered.
fn context_evaluation(
    dataset: &Dataset,
    examples: &[&Example],
) -> (Vec<Outcome>, Vec<Outcome>, Value) {
    let (mut baseline, mut candidate) = (Vec::new(), Vec::new());
    let (
        mut needed,
        mut kept_needed,
        mut tokens_all,
        mut tokens_plan,
        mut mandatory,
        mut mandatory_kept,
    ) = (0u64, 0u64, 0u64, 0u64, 0u64, 0u64);
    for example in examples {
        let Ok(blocks) = candidates(&example.input) else {
            continue;
        };
        let plan = context::plan(&example.query, &blocks, u64::MAX / 4);
        // A negative example has nothing relevant: delivering only mandatory
        // blocks, or nothing, is the abstention.
        let optional_kept: Vec<String> = plan
            .keep
            .iter()
            .filter(|id| {
                blocks
                    .iter()
                    .any(|block| &block.id == *id && block.class != BlockClass::Mandatory)
            })
            .cloned()
            .collect();
        let ranked = if example.kind == ExampleKind::Negative {
            optional_kept
        } else {
            plan.keep.clone()
        };
        tokens_all += plan.tokens_before;
        tokens_plan += plan.tokens_after;
        needed += example.relevant.len() as u64;
        kept_needed += example
            .relevant
            .iter()
            .filter(|id| plan.keep.contains(id))
            .count() as u64;
        for block in blocks
            .iter()
            .filter(|block| block.class == BlockClass::Mandatory)
        {
            mandatory += 1;
            mandatory_kept += u64::from(plan.keep.contains(&block.id));
        }
        baseline.push(Outcome {
            example_id: example.id.clone(),
            ranked: blocks.iter().map(|block| block.id.clone()).collect(),
            tokens: plan.tokens_before,
            ..Outcome::default()
        });
        candidate.push(Outcome {
            example_id: example.id.clone(),
            ranked,
            tokens: plan.tokens_after,
            ..Outcome::default()
        });
    }
    let share = |part: u64, whole: u64| {
        if whole == 0 {
            Value::Null
        } else {
            json!(part as f64 / whole as f64)
        }
    };
    let summary = json!({
        "dataset": dataset.name,
        "datasetHash": dataset.hash(),
        "provenance": dataset.provenance,
        "examples": examples.len(),
        "completeness": share(kept_needed, needed),
        "mandatoryKept": share(mandatory_kept, mandatory),
        "tokensBaseline": tokens_all,
        "tokensCandidate": tokens_plan,
        "tokenReduction": share(tokens_all.saturating_sub(tokens_plan), tokens_all),
    });
    (baseline, candidate, summary)
}

async fn evaluate(
    context: &Context<'_>,
    args: &Value,
    final_run: bool,
) -> Result<Value, IntelligenceError> {
    if optional(args, "capability") != "context" && !optional(args, "capability").is_empty() {
        return Err(bad(
            "capability",
            "only the context capability has a built-in dataset in this build",
        ));
    }
    let dataset = Dataset::parse(CONTEXT_DATASET)?;
    let examples = if final_run {
        dataset.holdout_for_final(HOLDOUT_SEED, HOLDOUT_PERCENT)
    } else {
        dataset.development(HOLDOUT_SEED, HOLDOUT_PERCENT)
    };
    let (baseline, candidate, summary) = context_evaluation(&dataset, &examples);
    let baseline_score = evaluation::score(&examples, &baseline);
    let candidate_score = evaluation::score(&examples, &candidate);
    let comparison = evaluation::compare(&baseline_score, &candidate_score, HOLDOUT_SEED);
    let split = if final_run { "holdout" } else { "development" };
    let mut stored = Value::Null;
    if final_run {
        let pool = project_db(context).await?;
        let id = format!("ev-{}-{}", context.now_ms, &dataset.hash()[..8]);
        let result = evaluation::store(
            pool,
            &Run {
                evaluation_id: &id,
                project_id: &project_id(context),
                dataset: &dataset,
                split,
                strategy_version: "context.deterministic@1",
                provider: "none",
                model: "none",
                now_ms: context.now_ms,
            },
            &candidate_score,
        )
        .await?;
        stored = json!(result.evaluation_id);
    }
    Ok(json!({
        "schemaVersion": CONTRACT_VERSION,
        "capability": "context",
        "split": split,
        "summary": summary,
        "baseline": baseline_score.metrics,
        "candidate": candidate_score.metrics,
        "comparison": {
            "difference": comparison.difference,
            "interval": [comparison.interval.0.max(-1e9), comparison.interval.1.min(1e9)],
            "verdict": comparison.verdict,
            "samples": comparison.samples,
        },
        "stored": stored,
        "note": "The baseline delivers every block. Numbers come from this run on the named dataset; read its provenance before drawing a conclusion.",
    }))
}

fn decider<'a>(context: &'a Context<'a>) -> Decider<'a> {
    Decider {
        principal: context.principal,
        scopes: context.scopes,
    }
}

fn schedule_from(context: &Context<'_>, args: &Value) -> Result<Schedule, IntelligenceError> {
    let when = if let Some(expression) = args.get("cron").and_then(Value::as_str) {
        When::Cron {
            expression: expression.to_string(),
            utc_offset_minutes: args
                .get("utcOffsetMinutes")
                .and_then(Value::as_i64)
                .unwrap_or(0) as i32,
        }
    } else if let Some(minutes) = args.get("everyMinutes").and_then(Value::as_i64) {
        When::Every {
            interval_ms: minutes.saturating_mul(60_000),
        }
    } else if let Some(at_ms) = args.get("atMs").and_then(Value::as_i64) {
        When::Once { at_ms }
    } else if let Some(event) = args.get("event").and_then(Value::as_str) {
        When::Event {
            name: event.to_string(),
        }
    } else {
        return Err(bad(
            "schedule",
            "needs one of cron, everyMinutes, atMs or event",
        ));
    };
    Ok(Schedule {
        schedule_id: text(args, "id")?.to_string(),
        project_id: project_id(context),
        capability: text(args, "capability")?.to_string(),
        enabled: args.get("enabled").and_then(Value::as_bool).unwrap_or(true),
        when,
        missed: match optional(args, "missed") {
            "runOnce" => Missed::RunOnce,
            "catchUp" => Missed::CatchUp,
            "" | "skip" => Missed::Skip,
            _ => return Err(bad("missed", "must be skip, runOnce or catchUp")),
        },
        max_attempts: args.get("maxAttempts").and_then(Value::as_u64).unwrap_or(3) as u32,
        args: args.get("args").cloned().unwrap_or(Value::Null),
    })
}

fn schedule_json(schedule: &Schedule, now_ms: i64) -> Value {
    let when = match &schedule.when {
        When::Once { at_ms } => json!({"atMs": at_ms}),
        When::Every { interval_ms } => json!({"everyMinutes": interval_ms / 60_000}),
        When::Cron {
            expression,
            utc_offset_minutes,
        } => json!({"cron": expression, "utcOffsetMinutes": utc_offset_minutes}),
        When::Event { name } => json!({"event": name}),
    };
    json!({
        "id": schedule.schedule_id, "capability": schedule.capability, "enabled": schedule.enabled, "when": when,
        "missed": match schedule.missed { Missed::Skip => "skip", Missed::RunOnce => "runOnce", Missed::CatchUp => "catchUp" },
        "maxAttempts": schedule.max_attempts,
        "nextRunMs": schedule.next_after(now_ms).ok().flatten(),
    })
}

async fn user_db(context: &Context<'_>) -> Result<sqlx::SqlitePool, IntelligenceError> {
    let pool = storage::open_user(&context.paths.user_db).await?;
    storage::migrate(&pool, Scope::User).await?;
    Ok(pool)
}

fn cross_project(context: &Context<'_>) -> bool {
    crate::config::load(Some(&context.paths.user_config), context.root)
        .config
        .security
        .cross_project_access
}

/// Run a capability action. `None` when `action` is not one of these.
pub async fn handle(
    context: &Context<'_>,
    action: &str,
    args: &Value,
) -> Option<Result<Value, IntelligenceError>> {
    if !READ_ACTIONS.contains(&action) && !WRITE_ACTIONS.contains(&action) {
        return None;
    }
    Some(run(context, action, args).await)
}

/// One configured provider, built for a test call. The credential is read
/// now, the endpoint is checked as for any request, and redirects are not
/// followed.
fn provider_for(
    context: &Context<'_>,
    name: &str,
) -> Result<crate::provider::remote::RemoteProvider, IntelligenceError> {
    use crate::credentials::{CredentialRef, Credentials, Secret};
    use crate::provider::dialect::Dialect;
    let loaded = crate::config::load(Some(&context.paths.user_config), context.root);
    if let Some(error) = loaded.config_error {
        return Err(error);
    }
    let config = loaded.config;
    if config.offline {
        return Err(IntelligenceError::OfflineMode);
    }
    let provider = config
        .providers
        .get(name)
        .ok_or_else(|| bad("name", "is not a configured provider"))?;
    let dialect = Dialect::from_kind(&provider.kind)
        .ok_or_else(|| bad("type", "this provider type cannot be tested"))?;
    let url = provider
        .endpoint
        .as_deref()
        .or(dialect.default_endpoint())
        .ok_or_else(|| bad("endpoint", "is required for this provider type"))?;
    let pinned = crate::endpoint::validate(
        url,
        provider.local,
        config.security.allow_loopback,
        &crate::endpoint::SystemResolver,
    )?;
    let key = match provider.credential_ref.as_deref() {
        None => None,
        Some(reference) => {
            let credentials = Credentials {
                store: context.store,
                env: context.env,
                project_root: Some(context.root),
                project_id: None,
            };
            Some(zeroize::Zeroizing::new(
                credentials
                    .resolve(&CredentialRef::parse(reference)?)?
                    .expose()
                    .to_string(),
            ))
        }
    };
    let key = std::sync::Arc::new(key);
    Ok(crate::provider::remote::RemoteProvider {
        id: name.to_string(),
        dialect,
        pinned,
        local: provider.local,
        transport: std::sync::Arc::new(crate::provider::http::ReqwestTransport),
        key: std::sync::Arc::new(move || {
            Ok(key
                .as_ref()
                .as_ref()
                .map(|value| Secret::new(value.as_str())))
        }),
        overrides: Vec::new(),
        max_response_bytes: config.limits.max_response_bytes,
    })
}

async fn run(
    context: &Context<'_>,
    action: &str,
    args: &Value,
) -> Result<Value, IntelligenceError> {
    let project = project_id(context);
    match action {
        "provider_test" => {
            use crate::provider::IntelligenceProvider;
            let provider = provider_for(context, text(args, "name")?)?;
            let health = provider.health().await?;
            Ok(
                json!({"provider": health.provider_id, "reachable": health.reachable, "latencyMs": health.latency_ms, "errorCode": health.error_code}),
            )
        }
        "model_list" => {
            use crate::provider::IntelligenceProvider;
            let provider = provider_for(context, text(args, "name")?)?;
            let models = provider.models().await?;
            Ok(json!({
                "models": models.iter().map(|m| json!({
                    "model": m.model_id,
                    "contextWindow": m.capabilities.context_window,
                    "maxOutputTokens": m.capabilities.max_output_tokens,
                    "jsonSchema": m.capabilities.json_schema,
                })).collect::<Vec<_>>(),
                "note": "A listed model is used only after it is added under \"models\" in the configuration, with a price.",
            }))
        }
        "context_analyse" => {
            let blocks = candidates(args)?;
            let budget = args
                .get("budgetTokens")
                .and_then(Value::as_u64)
                .unwrap_or(u64::MAX / 4);
            Ok(context::to_json(&context::plan(
                text(args, "task")?,
                &blocks,
                budget,
            )))
        }
        "memory_analyse" | "memory_propose" => {
            let records = memory_records(args)?;
            let report = memory::analyse(
                &project,
                &records,
                &string_set(args, "existingFiles"),
                context.now_ms,
            );
            let mut stored = 0;
            if action == "memory_propose" {
                let pool = project_db(context).await?;
                for proposal in &report.proposals {
                    stored += u32::from(proposals::create(pool, proposal).await?);
                }
            }
            Ok(json!({
                "schemaVersion": CONTRACT_VERSION,
                "task": "memory_analysis",
                "status": "completed",
                "findings": findings_json(&report.findings),
                "proposals": serde_json::to_value(&report.proposals).unwrap_or_else(|_| json!([])),
                "proposalsStored": stored,
                "importance": report.importance.iter().map(|item| json!({"id": item.id, "score": item.score})).collect::<Vec<_>>(),
                "suggestedKinds": report.suggested_kinds,
            }))
        }
        "spec_validate" | "plan_validate" => spec_report(args),
        "replay_validate" => {
            let recorded = session(
                args.get("session")
                    .ok_or_else(|| bad("session", "is required"))?,
            )?;
            let package = replay::build(
                &recorded,
                args.get("budgetTokens")
                    .and_then(Value::as_u64)
                    .unwrap_or(8_000),
            );
            let check = replay::verify(&recorded, &package);
            let unsupported = args
                .get("summary")
                .and_then(Value::as_str)
                .map(|summary| replay::unsupported_statements(summary, &recorded));
            Ok(json!({
                "schemaVersion": CONTRACT_VERSION,
                "task": "replay_validation",
                "status": "completed",
                "package": serde_json::to_value(&package).unwrap_or(Value::Null),
                "markdown": replay::render(&package),
                "verification": {"expected": check.expected, "preserved": check.preserved, "exact": check.exact(), "lost": check.lost},
                "unsupportedStatements": unsupported,
            }))
        }
        "code_analyse" => {
            let found = code::findings(&graph_facts(args));
            Ok(json!({
                "schemaVersion": CONTRACT_VERSION,
                "task": "code_analysis",
                "status": "completed",
                "findings": found.iter().map(|item| {
                    let mut value = serde_json::to_value(&item.finding).unwrap_or(Value::Null);
                    value["files"] = json!(item.files);
                    value["symbols"] = json!(item.symbols);
                    value["specifications"] = json!(item.specifications);
                    value["limitations"] = json!(item.limitations);
                    value
                }).collect::<Vec<_>>(),
            }))
        }
        "predict" => {
            let history = args.get("history").cloned().unwrap_or(Value::Null);
            let history = History {
                recent_files: strings(&history, "recentFiles"),
                co_changes: list(&history, "coChanges")
                    .iter()
                    .filter_map(|row| {
                        Some((
                            row.get(0)?.as_str()?.to_string(),
                            row.get(1)?.as_str()?.to_string(),
                            row.get(2)?.as_u64()? as u32,
                        ))
                    })
                    .collect(),
                neighbours: history
                    .get("neighbours")
                    .and_then(Value::as_object)
                    .map(|map| {
                        map.iter()
                            .map(|(file, others)| {
                                (
                                    file.clone(),
                                    others
                                        .as_array()
                                        .into_iter()
                                        .flatten()
                                        .filter_map(Value::as_str)
                                        .map(str::to_string)
                                        .collect(),
                                )
                            })
                            .collect()
                    })
                    .unwrap_or_default(),
            };
            let tracker: Tracker = args
                .get("tracker")
                .cloned()
                .and_then(|value| serde_json::from_value(value).ok())
                .unwrap_or_default();
            let limit = args
                .get("limit")
                .and_then(Value::as_u64)
                .unwrap_or(10)
                .clamp(1, 50) as usize;
            let predictions =
                predictive::predict(optional(args, "task"), &history, &tracker, limit);
            Ok(json!({
                "predictions": predictions.iter().map(|p| json!({"id": p.id, "kind": p.kind, "score": p.score, "reason": p.reason})).collect::<Vec<_>>(),
                "hitRate": tracker.hit_rate(),
            }))
        }
        "agent_match" => {
            let needs = strings(args, "needs");
            let installed = strings(args, "installed");
            let matches = agents::match_task(
                &needs.iter().map(String::as_str).collect::<Vec<_>>(),
                &installed.iter().map(String::as_str).collect::<Vec<_>>(),
                &agents::builtin_matrix(),
            );
            Ok(json!({
                "matches": matches.iter().map(|m| json!({"target": m.target, "confirmed": m.confirmed, "unverified": m.unverified, "reason": m.reason})).collect::<Vec<_>>(),
                "note": "A capability is listed as confirmed only where this repository can vouch for it. Everything else is not verified.",
            }))
        }
        "evaluate" => evaluate(context, args, false).await,
        "benchmark" => evaluate(context, args, true).await,
        "evaluation_list" => {
            let pool = project_db(context).await?;
            let capability = args.get("capability").and_then(Value::as_str);
            Ok(
                json!({"evaluations": serde_json::to_value(evaluation::list(pool, &project, capability).await?).unwrap_or_else(|_| json!([]))}),
            )
        }
        "proposal_list" => {
            let pool = project_db(context).await?;
            let status = args.get("status").and_then(Value::as_str);
            Ok(
                json!({"proposals": serde_json::to_value(proposals::list(pool, &project, status).await?).unwrap_or_else(|_| json!([]))}),
            )
        }
        "proposal_inspect" => {
            let pool = project_db(context).await?;
            match proposals::get(pool, &project, text(args, "id")?).await? {
                Some(proposal) => Ok(serde_json::to_value(proposal).unwrap_or(Value::Null)),
                None => Err(IntelligenceError::Storage("no such proposal".into())),
            }
        }
        "proposal_approve"
        | "proposal_reject"
        | "proposal_request_revision"
        | "proposal_rollback" => {
            let pool = project_db(context).await?;
            let to = match action {
                "proposal_approve" => proposals::APPROVED,
                "proposal_reject" => proposals::REJECTED,
                "proposal_request_revision" => proposals::REVISION_REQUESTED,
                _ => proposals::ROLLED_BACK,
            };
            let decided = proposals::decide(
                pool,
                &project,
                text(args, "id")?,
                to,
                &decider(context),
                context.now_ms,
            )
            .await?;
            Ok(json!({
                "proposal": serde_json::to_value(&decided).unwrap_or(Value::Null),
                "note": "The decision is recorded. Applying it to the target is done through that target's own command, by the person who approved.",
            }))
        }
        "job_list" => {
            let pool = project_db(context).await?;
            let limit = args.get("limit").and_then(Value::as_i64).unwrap_or(100);
            let found = jobs::jobs(pool, &project, limit).await?;
            Ok(
                json!({"jobs": found.iter().map(|job| json!({"id": job.job_id, "capability": job.capability, "state": job.state, "attempt": job.attempt, "owner": job.owner})).collect::<Vec<_>>()}),
            )
        }
        "job_run" => {
            let pool = project_db(context).await?;
            let capability = text(args, "capability")?;
            let key = format!("manual#{capability}#{}", context.now_ms);
            let queued = jobs::enqueue(
                pool,
                &project,
                capability,
                &key,
                args.get("args").unwrap_or(&Value::Null),
                1,
                context.now_ms,
            )
            .await?;
            Ok(json!({"queued": queued}))
        }
        "job_cancel" => {
            let pool = project_db(context).await?;
            Ok(
                json!({"cancelled": jobs::cancel(pool, &project, text(args, "id")?, context.now_ms).await?}),
            )
        }
        "schedule_list" => {
            let pool = project_db(context).await?;
            let found = jobs::schedules(pool, &project).await?;
            Ok(
                json!({"schedules": found.iter().map(|schedule| schedule_json(schedule, context.now_ms)).collect::<Vec<_>>(), "note": "Times are UTC with a fixed offset per schedule; daylight saving changes are not followed."}),
            )
        }
        "schedule_add" => {
            let pool = project_db(context).await?;
            let schedule = schedule_from(context, args)?;
            let next = jobs::save_schedule(pool, &schedule, context.now_ms).await?;
            Ok(json!({"schedule": schedule_json(&schedule, context.now_ms), "nextRunMs": next}))
        }
        "schedule_remove" => {
            let pool = project_db(context).await?;
            let removed = sqlx::query(
                "DELETE FROM intelligence_schedules WHERE project_id = ? AND schedule_id = ?",
            )
            .bind(&project)
            .bind(text(args, "id")?)
            .execute(pool)
            .await
            .map_err(|error| IntelligenceError::Storage(error.to_string()))?
            .rows_affected();
            Ok(json!({"removed": removed}))
        }
        "strategy_list" => {
            let pool = project_db(context).await?;
            let found = learning::versions(pool, &project, text(args, "profile")?).await?;
            Ok(
                json!({"strategies": found.iter().map(|s| json!({"profile": s.profile_id, "version": s.version, "active": s.active, "params": s.params})).collect::<Vec<_>>()}),
            )
        }
        "signals" => {
            let pool = project_db(context).await?;
            let signals = learning::signals(pool, &project).await?;
            Ok(json!({
                "accepted": signals.accepted, "rejected": signals.rejected, "corrected": signals.corrected, "outcomes": signals.outcomes,
                "weakItems": signals.weak_items.iter().map(|(id, count)| json!({"id": id, "count": count})).collect::<Vec<_>>(),
                "note": signals.note,
            }))
        }
        "feedback" => {
            let pool = project_db(context).await?;
            learning::feedback(
                pool,
                &IntelligenceFeedback {
                    schema_version: CONTRACT_VERSION,
                    request_id: optional(args, "requestId").to_string(),
                    project_id: project,
                    kind: text(args, "kind")?.to_string(),
                    item_ids: strings(args, "itemIds"),
                    note: optional(args, "note").chars().take(500).collect(),
                    at_ms: context.now_ms,
                },
            )
            .await?;
            Ok(json!({"recorded": true}))
        }
        "shared_discover" => {
            let pool = user_db(context).await?;
            let items = shared::discover(
                &pool,
                &project,
                cross_project(context),
                args.get("kind").and_then(Value::as_str),
            )
            .await?;
            Ok(
                json!({"items": items.iter().map(|item| json!({"collection": item.collection, "kind": item.kind, "id": item.id, "ownerProject": item.owner_project, "body": item.body, "sharedBy": item.shared_by, "sharedAtMs": item.shared_at_ms})).collect::<Vec<_>>()}),
            )
        }
        "shared_share" | "shared_grant" | "shared_revoke" | "shared_unshare" => {
            let pool = user_db(context).await?;
            let actor = Actor {
                principal: context.principal,
                project_id: &project,
                scopes: context.scopes,
                cross_project_access: cross_project(context),
            };
            let collection = text(args, "collection")?;
            match action {
                "shared_share" => shared::share(
                    &pool,
                    &actor,
                    collection,
                    text(args, "kind")?,
                    text(args, "id")?,
                    args.get("body").unwrap_or(&Value::Null),
                    context.now_ms,
                )
                .await
                .map(|()| json!({"shared": true})),
                "shared_grant" => shared::grant(
                    &pool,
                    &actor,
                    collection,
                    text(args, "project")?,
                    context.now_ms,
                )
                .await
                .map(|()| json!({"granted": true})),
                "shared_revoke" => {
                    shared::revoke(&pool, &actor, collection, text(args, "project")?)
                        .await
                        .map(|removed| json!({"revoked": removed}))
                }
                _ => shared::unshare(
                    &pool,
                    &actor,
                    collection,
                    text(args, "kind")?,
                    text(args, "id")?,
                )
                .await
                .map(|removed| json!({"removed": removed})),
            }
        }
        _ => Err(bad("action", "is not an action of ax_intelligence")),
    }
}
