//! One action table for every surface. `ax intelligence ...`, the
//! `ax_intelligence` MCP tool and the REST routes all end here and print the
//! same JSON.
//!
//! A credential value never passes through this function: `credential_set`
//! is done by the CLI, which reads the value from standard input on the
//! machine that stores it.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use sqlx::SqlitePool;

use crate::budget::{self, BudgetLimit, Ledger, Period, Price, SCOPES};
use crate::cache::Cache;
use crate::config::{self, Loaded, CAPABILITIES, PROVIDER_KINDS};
use crate::credentials::{
    CredentialRef, CredentialScope, Credentials, KeychainStore, MemoryStore, SecretStore,
};
use crate::engine::DEFAULT_CACHE_BYTES;
use crate::error::IntelligenceError;
use crate::storage::{self, Scope};

/// Actions that change something. A remote caller needs `ax:admin` for these;
/// every other action needs `ax:context`.
pub const WRITE_ACTIONS: &[&str] = &[
    "enable",
    "disable",
    "set_level",
    "set_offline",
    "provider_add",
    "provider_remove",
    "provider_enable",
    "provider_disable",
    "capability_enable",
    "capability_disable",
    "budget_set",
    "budget_remove",
    "credential_remove",
    "cache_clear",
    "schema_migrate",
    "schema_rollback",
];

pub const READ_ACTIONS: &[&str] = &[
    "status",
    "provider_list",
    "capability_list",
    "budget_status",
    "budget_simulate",
    "usage",
    "cache_status",
    "schema_status",
    "audit",
    "credential_list",
];

/// Where the user-wide files are. Tests point this at a temp directory.
#[derive(Debug, Clone)]
pub struct Paths {
    pub user_config: PathBuf,
    pub user_db: PathBuf,
}

impl Paths {
    /// `~/.ax/config.json` and `~/.ax/intelligence.db`, honouring `AX_HOME_DIR`
    /// and `AX_INTELLIGENCE_DB`.
    pub fn from_env() -> Option<Self> {
        let ax = ax_utils::paths::home_dir()?.join(".ax");
        let user_db = match std::env::var_os("AX_INTELLIGENCE_DB") {
            Some(path) if !path.is_empty() => PathBuf::from(path),
            _ => ax.join("intelligence.db"),
        };
        Some(Self {
            user_config: ax.join("config.json"),
            user_db,
        })
    }
}

pub struct Context<'a> {
    pub root: &'a Path,
    pub paths: &'a Paths,
    /// The project's `ax.db`, when the project has one.
    pub project_db: Option<&'a SqlitePool>,
    pub store: &'a dyn SecretStore,
    pub env: &'a (dyn Fn(&str) -> Option<String> + Send + Sync),
    pub now_ms: i64,
    /// Who acts. A local command acts as the machine's owner.
    pub principal: &'a str,
    pub scopes: &'a [String],
}

fn failure(error: &IntelligenceError) -> Value {
    json!({ "error": { "code": error.code(), "message": error.to_string() } })
}

/// The error body every surface prints.
pub fn error_json(error: &IntelligenceError) -> Value {
    failure(error)
}

fn bad(key: &str, reason: &str) -> IntelligenceError {
    IntelligenceError::ConfigInvalid {
        key: key.into(),
        reason: reason.into(),
    }
}

fn text<'a>(args: &'a Value, key: &str) -> Result<&'a str, IntelligenceError> {
    args.get(key)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| bad(key, "is required"))
}

fn optional<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
}

fn micros(amount: f64) -> i64 {
    (amount * budget::MICROS).round() as i64
}

fn money(micros: i64) -> f64 {
    micros as f64 / budget::MICROS
}

/// Read the whole user configuration file as JSON; an absent file is `{}`.
fn read_user_file(path: &Path) -> Result<Value, IntelligenceError> {
    match std::fs::read_to_string(path) {
        Ok(text) => {
            serde_json::from_str(&text).map_err(|_| bad("config.json", "is not valid JSON"))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(json!({})),
        Err(_) => Err(bad("config.json", "could not be read")),
    }
}

/// Change the `"intelligence"` key of the user's configuration file. The new
/// object is validated first; an invalid result is not written. Every other
/// key of the file is kept as it is. The write is a rename of a temp file.
fn edit_user_config(paths: &Paths, edit: impl FnOnce(&mut Value)) -> Result<(), IntelligenceError> {
    let mut file = read_user_file(&paths.user_config)?;
    if !file.is_object() {
        return Err(bad("config.json", "is not a JSON object"));
    }
    let mut section = file
        .get("intelligence")
        .cloned()
        .unwrap_or_else(|| json!({}));
    if !section.is_object() {
        return Err(bad("intelligence", "must be an object"));
    }
    edit(&mut section);
    config::parse(&section)?;
    file["intelligence"] = section;
    let parent = paths
        .user_config
        .parent()
        .ok_or_else(|| bad("config.json", "has no directory"))?;
    std::fs::create_dir_all(parent)
        .map_err(|_| bad("config.json", "its directory could not be created"))?;
    let temp = parent.join(format!(".config.json.{}.tmp", std::process::id()));
    let text = serde_json::to_string_pretty(&file)
        .map_err(|_| bad("config.json", "could not be written"))?;
    std::fs::write(&temp, format!("{text}\n"))
        .map_err(|_| bad("config.json", "could not be written"))?;
    std::fs::rename(&temp, &paths.user_config).map_err(|_| {
        let _ = std::fs::remove_file(&temp);
        bad("config.json", "could not be written")
    })
}

fn loaded(context: &Context<'_>) -> Loaded {
    config::load(Some(&context.paths.user_config), context.root)
}

/// The user database, opened and migrated. Only called by an action that
/// needs it, so that `status` on an unused installation creates nothing.
async fn user_db(context: &Context<'_>) -> Result<SqlitePool, IntelligenceError> {
    let pool = storage::open_user(&context.paths.user_db).await?;
    storage::migrate(&pool, Scope::User).await?;
    Ok(pool)
}

async fn user_db_if_present(
    context: &Context<'_>,
) -> Result<Option<SqlitePool>, IntelligenceError> {
    if !context.paths.user_db.is_file() {
        return Ok(None);
    }
    user_db(context).await.map(Some)
}

fn project_db<'a>(context: &Context<'a>) -> Result<&'a SqlitePool, IntelligenceError> {
    context.project_db.ok_or_else(|| {
        IntelligenceError::Storage("this project has no ax database; run `ax init` first".into())
    })
}

async fn budget_rows(pool: &SqlitePool, now_ms: i64) -> Result<Vec<Value>, IntelligenceError> {
    Ok(Ledger::new(pool)
        .status(now_ms)
        .await?
        .into_iter()
        .map(|status| {
            json!({
                "scope": status.limit.scope,
                "scopeId": status.limit.scope_id,
                "period": status.limit.period.name(),
                "limit": money(status.limit.limit_micros),
                "committed": money(status.committed_micros),
                "remaining": money(status.remaining_micros),
                "currency": status.limit.currency,
                "hard": status.limit.hard,
            })
        })
        .collect())
}

async fn status(context: &Context<'_>) -> Result<Value, IntelligenceError> {
    let loaded = loaded(context);
    let mut out = config::status(&loaded);
    let project_version = match context.project_db {
        Some(pool) => storage::version(pool, Scope::Project).await?,
        None => 0,
    };
    let user = user_db_if_present(context).await?;
    let user_version = match &user {
        Some(pool) => storage::version(pool, Scope::User).await?,
        None => 0,
    };
    out["schema"] = json!({ "project": project_version, "user": user_version, "current": { "project": storage::current(Scope::Project), "user": storage::current(Scope::User) } });
    out["budgets"] = match &user {
        Some(pool) => Value::Array(budget_rows(pool, context.now_ms).await?),
        None => json!([]),
    };
    out["note"] = json!("Costs are ax's own estimate, not a provider invoice.");
    Ok(out)
}

fn provider_list(context: &Context<'_>) -> Result<Value, IntelligenceError> {
    let loaded = loaded(context);
    let credentials = Credentials {
        store: context.store,
        env: context.env,
        project_root: Some(context.root),
        project_id: None,
    };
    let providers: Vec<Value> = loaded
        .config
        .providers
        .iter()
        .map(|(name, provider)| {
            let reference = provider
                .credential_ref
                .as_deref()
                .and_then(|text| CredentialRef::parse(text).ok());
            let present = reference
                .as_ref()
                .map(|reference| credentials.present(reference).unwrap_or(false));
            json!({
                "name": name,
                "type": provider.kind,
                "enabled": provider.enabled,
                "local": provider.local,
                "endpoint": provider.endpoint,
                "credential": reference.as_ref().map(CredentialRef::kind).unwrap_or("none"),
                "credentialPresent": present,
            })
        })
        .collect();
    Ok(json!({ "providers": providers, "types": PROVIDER_KINDS }))
}

fn capability_list(context: &Context<'_>) -> Value {
    let loaded = loaded(context);
    let capabilities: Vec<Value> = CAPABILITIES
        .iter()
        .map(|name| match loaded.config.capabilities.get(*name) {
            Some(capability) => json!({
                "name": name,
                "enabled": capability.enabled,
                "profile": capability.profile,
                "fallback": capability.fallback,
                "requireApproval": capability.require_approval,
                "timeoutMs": capability.timeout_ms,
            }),
            None => json!({ "name": name, "enabled": false, "profile": "balanced", "fallback": "deterministic", "requireApproval": true, "timeoutMs": 30_000 }),
        })
        .collect();
    json!({ "capabilities": capabilities })
}

fn credential_list(context: &Context<'_>) -> Result<Value, IntelligenceError> {
    let loaded = loaded(context);
    let credentials = Credentials {
        store: context.store,
        env: context.env,
        project_root: Some(context.root),
        project_id: None,
    };
    let mut rows = Vec::new();
    for (name, provider) in &loaded.config.providers {
        let Some(text) = provider.credential_ref.as_deref() else {
            continue;
        };
        let Ok(reference) = CredentialRef::parse(text) else {
            continue;
        };
        let state = match credentials.present(&reference) {
            Ok(true) => "present",
            Ok(false) => "missing",
            Err(IntelligenceError::CredentialUnsafe(_)) => "unsafe",
            Err(_) => "store_unavailable",
        };
        // The reference kind and the provider are shown; the value never is,
        // and neither is the name of an environment variable or a file.
        rows.push(json!({ "provider": name, "kind": reference.kind(), "state": state }));
    }
    Ok(json!({ "credentials": rows }))
}

fn period(args: &Value) -> Result<Period, IntelligenceError> {
    match optional(args, "period").unwrap_or("month") {
        "day" => Ok(Period::Day),
        "month" => Ok(Period::Month),
        _ => Err(bad("period", "must be day or month")),
    }
}

async fn budget_set(context: &Context<'_>, args: &Value) -> Result<Value, IntelligenceError> {
    let scope = optional(args, "scope").unwrap_or("user");
    if !SCOPES.contains(&scope) {
        return Err(bad(
            "scope",
            "must be user, project, provider, model or capability",
        ));
    }
    let scope_id = if scope == "user" {
        "*"
    } else {
        text(args, "id")?
    };
    let limit = args
        .get("limit")
        .and_then(Value::as_f64)
        .filter(|limit| limit.is_finite() && *limit >= 0.0)
        .ok_or_else(|| bad("limit", "must be a number of 0 or more"))?;
    let loaded = loaded(context);
    let pool = user_db(context).await?;
    let limit = BudgetLimit {
        scope: scope.into(),
        scope_id: scope_id.into(),
        period: period(args)?,
        limit_micros: micros(limit),
        currency: loaded.config.budget.currency.clone(),
        hard: args.get("hard").and_then(Value::as_bool).unwrap_or(true),
    };
    Ledger::new(&pool).set_limit(&limit).await?;
    Ok(json!({ "budgets": budget_rows(&pool, context.now_ms).await? }))
}

async fn budget_remove(context: &Context<'_>, args: &Value) -> Result<Value, IntelligenceError> {
    let scope = optional(args, "scope").unwrap_or("user");
    let scope_id = if scope == "user" {
        "*"
    } else {
        text(args, "id")?
    };
    let pool = user_db(context).await?;
    let removed = sqlx::query(
        "DELETE FROM intelligence_budgets WHERE scope = ? AND scope_id = ? AND period = ?",
    )
    .bind(scope)
    .bind(scope_id)
    .bind(period(args)?.name())
    .execute(&pool)
    .await
    .map_err(|error| IntelligenceError::Storage(error.to_string()))?
    .rows_affected();
    Ok(json!({ "removed": removed, "budgets": budget_rows(&pool, context.now_ms).await? }))
}

fn budget_simulate(context: &Context<'_>, args: &Value) -> Result<Value, IntelligenceError> {
    let loaded = loaded(context);
    let number = |key: &str, default: f64| args.get(key).and_then(Value::as_f64).unwrap_or(default);
    let currency = optional(args, "currency")
        .unwrap_or(&loaded.config.budget.currency)
        .to_string();
    let price = match (
        args.get("inputPrice").and_then(Value::as_f64),
        args.get("outputPrice").and_then(Value::as_f64),
    ) {
        (Some(input), Some(output)) => Some(Price {
            input,
            output,
            currency,
            version: "simulation".into(),
        }),
        _ => None,
    };
    let rows = budget::simulate(
        number("inputTokens", 2_000.0) as u64,
        number("outputTokens", 300.0) as u64,
        price.as_ref(),
        &loaded.config.budget,
    )?;
    Ok(json!({
        "currency": loaded.config.budget.currency,
        "monthlyBudget": loaded.config.budget.monthly_limit,
        "note": "An estimate by ax for a 30 day month. Not a provider invoice.",
        "rows": rows.iter().map(|row| json!({
            "cyclesPerDay": row.cycles_per_day,
            "externalPercent": row.external_percent,
            "externalCallsPerMonth": row.external_calls_per_month,
            "monthlyCost": money(row.monthly_micros),
            "withinBudget": money(row.monthly_micros) <= loaded.config.budget.monthly_limit,
        })).collect::<Vec<_>>(),
    }))
}

async fn usage(context: &Context<'_>, args: &Value) -> Result<Value, IntelligenceError> {
    let Some(pool) = user_db_if_present(context).await? else {
        return Ok(json!({ "rows": [], "csv": budget::to_csv(&[]) }));
    };
    let from = args.get("fromMs").and_then(Value::as_i64).unwrap_or(0);
    let to = args.get("toMs").and_then(Value::as_i64).unwrap_or(i64::MAX);
    let rows = Ledger::new(&pool).export(from, to).await?;
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(200)
        .clamp(1, 1_000) as usize;
    let cursor = args.get("cursor").and_then(Value::as_u64).unwrap_or(0) as usize;
    let page: Vec<Value> = rows
        .iter()
        .skip(cursor)
        .take(limit)
        .map(|row| {
            json!({
                "day": row.day, "project": row.project_id, "capability": row.capability,
                "provider": row.provider_id, "model": row.model_id,
                "inputTokens": row.input_tokens, "outputTokens": row.output_tokens, "reasoningTokens": row.reasoning_tokens,
                "estimatedCost": money(row.estimated_micros),
                "actualCost": row.actual_micros.map(money),
                "currency": row.currency, "state": row.state, "requestId": row.request_id,
            })
        })
        .collect();
    let next = (cursor + page.len() < rows.len()).then_some(cursor + page.len());
    let mut out = json!({ "rows": page, "total": rows.len(), "nextCursor": next });
    if optional(args, "format") == Some("csv") {
        out["csv"] = json!(budget::to_csv(&rows));
    }
    Ok(out)
}

async fn cache_status(context: &Context<'_>) -> Result<Value, IntelligenceError> {
    let Some(pool) = context.project_db else {
        return Ok(
            json!({ "entries": 0, "negativeEntries": 0, "bytes": 0, "hits": 0, "misses": 0, "maxBytes": DEFAULT_CACHE_BYTES }),
        );
    };
    if storage::version(pool, Scope::Project).await? == 0 {
        return Ok(
            json!({ "entries": 0, "negativeEntries": 0, "bytes": 0, "hits": 0, "misses": 0, "maxBytes": DEFAULT_CACHE_BYTES }),
        );
    }
    let project = context.root.to_string_lossy();
    let stats = Cache::new(pool, DEFAULT_CACHE_BYTES)
        .stats(&project)
        .await?;
    let total = stats.hits + stats.misses;
    Ok(json!({
        "entries": stats.entries, "negativeEntries": stats.negative_entries, "bytes": stats.bytes,
        "hits": stats.hits, "misses": stats.misses,
        "hitRate": if total == 0 { Value::Null } else { json!(stats.hits as f64 / total as f64) },
        "maxBytes": DEFAULT_CACHE_BYTES,
    }))
}

async fn audit(context: &Context<'_>, args: &Value) -> Result<Value, IntelligenceError> {
    let Some(pool) = context.project_db else {
        return Ok(json!({ "events": [], "nextCursor": null }));
    };
    if storage::version(pool, Scope::Project).await? == 0 {
        return Ok(json!({ "events": [], "nextCursor": null }));
    }
    use sqlx::Row;
    let limit = args
        .get("limit")
        .and_then(Value::as_i64)
        .unwrap_or(100)
        .clamp(1, 500);
    let before = args
        .get("cursor")
        .and_then(Value::as_i64)
        .unwrap_or(i64::MAX);
    let rows = sqlx::query(
        "SELECT id, event_json FROM intelligence_audit WHERE id < ? ORDER BY id DESC LIMIT ?",
    )
    .bind(before)
    .bind(limit)
    .fetch_all(pool)
    .await
    .map_err(|error| IntelligenceError::Storage(error.to_string()))?;
    let events: Vec<Value> = rows
        .iter()
        .filter_map(|row| serde_json::from_str(&row.get::<String, _>("event_json")).ok())
        .collect();
    let next = (rows.len() as i64 == limit)
        .then(|| rows.last().map(|row| row.get::<i64, _>("id")))
        .flatten();
    Ok(json!({ "events": events, "nextCursor": next }))
}

fn set_in(section: &mut Value, path: &[&str], value: Value) {
    let mut at = section;
    for key in &path[..path.len() - 1] {
        if !at.get(*key).is_some_and(Value::is_object) {
            at[*key] = json!({});
        }
        at = &mut at[*key];
    }
    at[path[path.len() - 1]] = value;
}

fn config_write(
    context: &Context<'_>,
    action: &str,
    args: &Value,
) -> Result<Value, IntelligenceError> {
    match action {
        "enable" => edit_user_config(context.paths, |section| {
            section["enabled"] = json!(true);
            if section.get("level").and_then(Value::as_u64).unwrap_or(0) == 0 {
                section["level"] = json!(1);
            }
        })?,
        "disable" => edit_user_config(context.paths, |section| section["enabled"] = json!(false))?,
        "set_level" => {
            let level = args
                .get("level")
                .cloned()
                .ok_or_else(|| bad("level", "is required"))?;
            edit_user_config(context.paths, |section| section["level"] = level)?
        }
        "set_offline" => {
            let offline = args
                .get("offline")
                .and_then(Value::as_bool)
                .ok_or_else(|| bad("offline", "must be true or false"))?;
            edit_user_config(context.paths, |section| section["offline"] = json!(offline))?
        }
        "provider_add" => {
            let name = text(args, "name")?.to_string();
            if !name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "_-".contains(c))
            {
                return Err(bad("name", "is letters, digits, '_' or '-'"));
            }
            let mut provider = json!({ "type": text(args, "type")?, "enabled": args.get("enabled").and_then(Value::as_bool).unwrap_or(false) });
            for key in ["endpoint", "credentialRef"] {
                if let Some(value) = optional(args, key) {
                    provider[key] = json!(value);
                }
            }
            if let Some(local) = args.get("local").and_then(Value::as_bool) {
                provider["local"] = json!(local);
            }
            edit_user_config(context.paths, |section| {
                set_in(section, &["providers", &name], provider)
            })?
        }
        "provider_remove" => {
            let name = text(args, "name")?.to_string();
            edit_user_config(context.paths, |section| {
                if let Some(providers) = section.get_mut("providers").and_then(Value::as_object_mut)
                {
                    providers.remove(&name);
                }
            })?
        }
        "provider_enable" | "provider_disable" => {
            let name = text(args, "name")?.to_string();
            if !loaded(context).config.providers.contains_key(&name) {
                return Err(bad("name", "is not a configured provider"));
            }
            let enabled = action == "provider_enable";
            edit_user_config(context.paths, |section| {
                set_in(section, &["providers", &name, "enabled"], json!(enabled))
            })?
        }
        "capability_enable" | "capability_disable" => {
            let name = text(args, "name")?.to_string();
            let enabled = action == "capability_enable";
            let profile = optional(args, "profile").map(str::to_string);
            edit_user_config(context.paths, |section| {
                set_in(section, &["capabilities", &name, "enabled"], json!(enabled));
                if let Some(profile) = profile {
                    set_in(section, &["capabilities", &name, "profile"], json!(profile));
                }
            })?
        }
        _ => return Err(bad("action", "is not an action")),
    }
    Ok(config::status(&loaded(context)))
}

async fn schema(
    context: &Context<'_>,
    action: &str,
    args: &Value,
) -> Result<Value, IntelligenceError> {
    let scope = match optional(args, "scope").unwrap_or("project") {
        "project" => Scope::Project,
        "user" => Scope::User,
        _ => return Err(bad("scope", "must be project or user")),
    };
    let user;
    let pool = match scope {
        Scope::Project => project_db(context)?,
        Scope::User => {
            user = user_db(context).await?;
            &user
        }
    };
    let version = match action {
        "schema_migrate" => storage::migrate(pool, scope).await?,
        "schema_rollback" => {
            let to = args
                .get("to")
                .and_then(Value::as_u64)
                .ok_or_else(|| bad("to", "is the version to roll back to"))?;
            storage::rollback(pool, scope, to as u32).await?
        }
        _ => storage::version(pool, scope).await?,
    };
    Ok(json!({ "scope": scope.name(), "version": version, "current": storage::current(scope) }))
}

/// Run one action. `Err` carries the same error body a surface prints.
pub async fn handle(
    context: &Context<'_>,
    action: &str,
    args: &Value,
) -> Result<Value, IntelligenceError> {
    match action {
        "status" => status(context).await,
        "provider_list" => provider_list(context),
        "capability_list" => Ok(capability_list(context)),
        "credential_list" => credential_list(context),
        "credential_remove" => {
            let scope = match optional(args, "project") {
                Some(project) => CredentialScope::Project(project),
                None => CredentialScope::User,
            };
            let credentials = Credentials { store: context.store, env: context.env, project_root: Some(context.root), project_id: None };
            let removed = credentials.remove(text(args, "name")?, scope)?;
            Ok(json!({ "removed": removed }))
        }
        "credential_set" => Err(bad(
            "action",
            "a credential value is never passed through a tool call; run `ax intelligence credential set <name>` on the machine that stores it",
        )),
        "budget_status" => match user_db_if_present(context).await? {
            Some(pool) => Ok(json!({ "budgets": budget_rows(&pool, context.now_ms).await?, "note": "Costs are ax's own estimate, not a provider invoice." })),
            None => Ok(json!({ "budgets": [], "note": "No budget is set. Without one, the first external call creates the default monthly budget." })),
        },
        "budget_set" => budget_set(context, args).await,
        "budget_remove" => budget_remove(context, args).await,
        "budget_simulate" => budget_simulate(context, args),
        "usage" => usage(context, args).await,
        "cache_status" => cache_status(context).await,
        "cache_clear" => {
            let pool = project_db(context)?;
            if storage::version(pool, Scope::Project).await? == 0 {
                return Ok(json!({ "removed": 0 }));
            }
            let removed = sqlx::query("DELETE FROM intelligence_results")
                .execute(pool)
                .await
                .map_err(|error| IntelligenceError::Storage(error.to_string()))?
                .rows_affected();
            Ok(json!({ "removed": removed }))
        }
        "audit" => audit(context, args).await,
        "schema_status" | "schema_migrate" | "schema_rollback" => schema(context, action, args).await,
        "enable" | "disable" | "set_level" | "set_offline" | "provider_add" | "provider_remove" | "provider_enable"
        | "provider_disable" | "capability_enable" | "capability_disable" => config_write(context, action, args),
        _ => match crate::actions::handle(context, action, args).await {
            Some(result) => result,
            None => Err(bad("action", "is not an action of ax_intelligence")),
        },
    }
}

/// The store a process uses: the OS credential store, or memory when
/// `AX_INTELLIGENCE_SECRET_STORE=memory` (automated tests of the surfaces).
pub fn default_store() -> Box<dyn SecretStore> {
    match std::env::var("AX_INTELLIGENCE_SECRET_STORE").as_deref() {
        Ok("memory") => Box::new(MemoryStore::default()),
        _ => Box::new(KeychainStore),
    }
}

/// Entry point for a surface that has only a project root and an optional
/// pool, in the shape `ax_neural::dispatch::handle` has.
pub async fn handle_for_root(
    root: &Path,
    action: &str,
    args: &Value,
    pool: Option<&SqlitePool>,
) -> Result<Value, String> {
    let paths =
        Paths::from_env().ok_or_else(|| failure(&bad("home", "no home directory")).to_string())?;
    let store = default_store();
    let env = |name: &str| std::env::var(name).ok();
    // A command typed on this machine is the owner acting.
    let scopes = [
        "ax:context".to_string(),
        "ax:write".to_string(),
        "ax:admin".to_string(),
    ];
    let context = Context {
        root,
        paths: &paths,
        project_db: pool,
        store: store.as_ref(),
        env: &env,
        now_ms: storage::now_ms(),
        principal: "local",
        scopes: &scopes,
    };
    handle(&context, action, args)
        .await
        .map_err(|error| failure(&error).to_string())
}
