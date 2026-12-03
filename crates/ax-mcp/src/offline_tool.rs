//! `ax_offline`: the offline event spool over MCP. Same operations as
//! `ax offline` (crates/ax-offline/src/ops.rs and ax_usage::offline); one
//! recovery engine. Hidden from the default tool list (`AX_MCP_TOOLS=offline`
//! advertises it); always callable.

use std::time::SystemTime;

use ax_core::Ax;
use ax_offline::ops::{self, Resolution};
use ax_offline::{Spool, SpoolDir, Trigger};
use serde_json::{json, Value};

const MAX_LIMIT: usize = 500;

fn limit(params: &Value) -> usize {
    params
        .get("limit")
        .and_then(Value::as_u64)
        .map_or(50, |n| (n as usize).clamp(1, MAX_LIMIT))
}

fn event_id(params: &Value) -> Result<String, String> {
    params
        .get("eventId")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| "eventId is required".to_string())
}

fn spool(ax: &Ax) -> Result<Spool, String> {
    let config = ax_offline::config::load(ax.project_root()).config;
    Spool::open(ax.project_root(), config.limits())
        .map_err(|e| format!("no offline spool: {e}"))
}

fn to_value<T: serde::Serialize>(v: &T) -> Value {
    serde_json::to_value(v).unwrap_or(Value::Null)
}

pub async fn offline_tool(ax: &Ax, params: Value) -> Result<Value, String> {
    let root = ax.project_root();
    match params.get("action").and_then(Value::as_str).unwrap_or("status") {
        "status" => Ok(ax_usage::offline::status_json(root, Some(ax.db_pool())).await),
        "list" => {
            let name = params.get("folder").and_then(Value::as_str).unwrap_or("pending");
            let folder = ops::parse_folder(name).ok_or_else(|| format!("unknown folder {name}"))?;
            ops::list(&spool(ax)?, folder, limit(&params), SystemTime::now())
                .map(|l| to_value(&l))
                .map_err(|e| e.to_string())
        }
        "inspect" => {
            let id = event_id(&params)?;
            ops::inspect(&spool(ax)?, &id)
                .map_err(|e| e.to_string())?
                .map(|i| to_value(&i))
                .ok_or_else(|| format!("no event {id}"))
        }
        "validate" => {
            let results = ops::validate_pending(&spool(ax)?, limit(&params)).map_err(|e| e.to_string())?;
            let invalid = results.iter().filter(|r| !r.valid).count();
            Ok(json!({ "checked": results.len(), "invalid": invalid, "results": results }))
        }
        "conflicts" => {
            let spool = spool(ax)?;
            let listing = ops::list(&spool, SpoolDir::Conflicts, limit(&params), SystemTime::now())
                .map_err(|e| e.to_string())?;
            Ok(json!({ "conflicts": listing, "resolutions": ops::audit_trail(&spool, 20) }))
        }
        "doctor" => {
            let spool = spool(ax)?;
            let database = ax_memory::offline::project_identity(ax.db_pool()).await.ok();
            let mut findings = ops::doctor(&spool, database.as_deref(), SystemTime::now());
            for warning in ax_offline::config::load(root).warnings {
                findings.push(ops::Finding {
                    level: "warn",
                    code: "config",
                    detail: warning,
                });
            }
            Ok(json!({ "findings": findings }))
        }
        "sync" => {
            let result = ax_usage::offline::sync_for(root, ax.db_pool(), Trigger::Manual)
                .await
                .ok_or("offline import is disabled in ax.json")?;
            Ok(ax_usage::offline::result_json(&result))
        }
        "import" => {
            let events = params
                .get("events")
                .and_then(Value::as_array)
                .ok_or("events is required")?;
            let mut pairs = Vec::with_capacity(events.len());
            for e in events {
                let id = e.get("eventId").and_then(Value::as_str).ok_or("every event needs eventId")?;
                let body = e.get("body").and_then(Value::as_str).ok_or("every event needs body")?;
                pairs.push((id.to_string(), body.to_string()));
            }
            let receipts = ax_usage::offline::import_submitted(root, ax.db_pool(), &pairs).await?;
            Ok(json!({ "receipts": receipts }))
        }
        "retry" => {
            let spool = spool(ax)?;
            let id = event_id(&params)?;
            let resolved = ops::resolve(&spool, &id, Resolution::Retry, "mcp", None).map_err(|e| e.to_string())?;
            Ok(json!({ "retried": [resolved] }))
        }
        "resolve" => {
            let id = event_id(&params)?;
            let resolution = match params.get("resolution").and_then(Value::as_str) {
                Some("apply") => {
                    return Err(format!(
                        "applying a destructive event needs a person: run `ax offline resolve {id} --apply --yes`"
                    ))
                }
                Some(r) => Resolution::parse(r).ok_or("resolution is retry or dismiss")?,
                None => return Err("resolution is retry or dismiss".into()),
            };
            let note = params.get("note").and_then(Value::as_str);
            ops::resolve(&spool(ax)?, &id, resolution, "mcp", note)
                .map(|r| to_value(&r))
                .map_err(|e| e.to_string())
        }
        "prune" => {
            let dry_run = params.get("dryRun").and_then(Value::as_bool).unwrap_or(false);
            let config = ax_offline::config::load(root).config;
            let ids = spool(ax)?
                .prune_with(SystemTime::now(), config.limits().retention, dry_run)
                .map_err(|e| e.to_string())?;
            Ok(json!({ "dryRun": dry_run, "pruned": ids }))
        }
        other => Err(format!(
            "unknown action {other}: status, list, inspect, validate, conflicts, doctor, sync, import, retry, resolve or prune"
        )),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    #[test]
    fn ax_offline_is_opt_in_and_its_schema_stays_small() {
        let tool = crate::tool_schemas::extra_tools()
            .into_iter()
            .find(|t| t["name"] == "ax_offline")
            .expect("ax_offline is in the catalog");
        // Context overhead when a client opts in (AX_MCP_TOOLS=offline).
        let size = tool.to_string().len();
        assert!(size < 3_000, "ax_offline schema is {size} bytes");
        assert!(crate::tool_filter::GATED_BY_DESIGN.contains(&"ax_offline"));
        assert!(!crate::tool_filter::is_core_tool("ax_offline"));
    }

    #[test]
    fn remotely_a_writer_may_only_learn_the_project_and_upload() {
        use crate::event_source::read_only_call;
        use crate::remote::server::tool_permitted;
        let call = |action: &str| json!({ "action": action });
        assert!(tool_permitted("ax_offline", &call("import"), true));
        assert!(tool_permitted("ax_offline", &call("status"), true));
        assert!(!tool_permitted("ax_offline", &call("import"), false));
        for admin_only in ["resolve", "retry", "prune", "sync", "list", "inspect"] {
            assert!(!tool_permitted("ax_offline", &call(admin_only), true), "{admin_only}");
        }
        assert!(read_only_call("ax_offline", &call("status")));
        assert!(read_only_call("ax_offline", &json!({})));
        assert!(!read_only_call("ax_offline", &call("import")));
        assert!(!read_only_call("ax_offline", &call("resolve")));
    }
}
