//! `ax_offline`: the offline event spool over MCP. Same operations as
//! `ax offline` (crates/ax-offline/src/ops.rs and ax_usage::offline); one
//! recovery engine. Hidden from the default tool list (`AX_MCP_TOOLS=offline`
//! advertises it); always callable.

use std::time::SystemTime;

use ax_core::Ax;
use ax_offline::ops::{self, ListFilter, Resolution};
use ax_offline::{Spool, SpoolDir, Trigger};
use serde_json::{json, Value};

const MAX_LIMIT: usize = 500;

/// The caller of one remote request: its authority and, when known, its
/// stable principal name (`crate::remote::auth::Principal::offline_principal`).
#[derive(Clone)]
struct Caller {
    submitter: ax_offline::Submitter,
    principal: Option<String>,
}

tokio::task_local! {
    /// The caller of this request, set by the remote server around every
    /// request it handles.
    static CALLER: Caller;
}

/// Run `request` with `submitter` as the authority under which an
/// `ax_offline import` in it applies events (T12, OD-14). The remote server
/// wraps every request it handles ([`with_remote_caller`]); a call outside
/// such a scope is the local stdio server, whose caller owns the project.
pub async fn with_submitter<F: std::future::Future>(
    submitter: ax_offline::Submitter,
    request: F,
) -> F::Output {
    let caller = Caller {
        submitter,
        principal: None,
    };
    CALLER.scope(caller, request).await
}

/// [`with_submitter`] that also names the caller's `principal`. An
/// `ax_offline import` records it with every event it uploads, so an import
/// after the principal's revocation denies the event (P04-C01-F02).
pub async fn with_remote_caller<F: std::future::Future>(
    submitter: ax_offline::Submitter,
    principal: String,
    request: F,
) -> F::Output {
    let caller = Caller {
        submitter,
        principal: Some(principal),
    };
    CALLER.scope(caller, request).await
}

/// The authority of a remote caller: its project write and admin grants,
/// and the registry scopes its client token holds (`None` without a client
/// token). `client_allows` answers whether the token holds one scope.
pub fn remote_submitter(
    write: bool,
    admin: bool,
    client_allows: Option<&dyn Fn(&str) -> bool>,
) -> ax_offline::Submitter {
    ax_offline::Submitter::Remote(ax_offline::RemoteGrants {
        write,
        admin,
        client_scopes: client_allows.map(|allows| {
            ax_offline::authority::registry_client_scopes()
                .into_iter()
                .filter(|&scope| allows(scope))
                .map(str::to_string)
                .collect()
        }),
    })
}

/// The authority of the current request.
fn submitter() -> ax_offline::Submitter {
    CALLER
        .try_with(|caller| caller.submitter.clone())
        .unwrap_or(ax_offline::Submitter::Local)
}

/// The principal of the current request; `None` for the local server.
fn principal() -> Option<String> {
    CALLER
        .try_with(|caller| caller.principal.clone())
        .ok()
        .flatten()
}

/// [`principal`] for other tools (`ax_learned_memory`): the remote caller's
/// stable principal name, `None` for the local server.
pub(crate) fn current_principal() -> Option<String> {
    principal()
}

/// Whether the current request came through the remote server.
pub(crate) fn is_remote_call() -> bool {
    matches!(submitter(), ax_offline::Submitter::Remote(_))
}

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

/// `filter` of `list`; unknown keys are refused so a typo never shows "no events".
fn list_filter(params: &Value) -> Result<ListFilter, String> {
    let Some(filter) = params.get("filter") else {
        return Ok(ListFilter::default());
    };
    let Some(obj) = filter.as_object() else {
        return Err("filter is an object".into());
    };
    let mut out = ListFilter::default();
    for (key, value) in obj {
        let value = match value {
            Value::Null => continue,
            Value::String(s) if s.trim().is_empty() => continue,
            Value::String(s) => Some(s.trim().to_string()),
            _ => return Err(format!("filter.{key} is text")),
        };
        let slot = match key.as_str() {
            "projectId" => &mut out.project_id,
            "agent" => &mut out.agent,
            "sessionId" => &mut out.session_id,
            "turnId" => &mut out.turn_id,
            "specId" => &mut out.spec_id,
            "planId" => &mut out.plan_id,
            "stepId" => &mut out.step_id,
            "eventType" => &mut out.event_type,
            "receiptStatus" => &mut out.receipt_status,
            other => return Err(format!("unknown filter {other}")),
        };
        *slot = value;
    }
    Ok(out)
}

fn spool(ax: &Ax) -> Result<Spool, String> {
    let config = ax_offline::config::load(ax.project_root()).config;
    Spool::open(ax.project_root(), config.limits()).map_err(|e| format!("no offline spool: {e}"))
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
            let filter = list_filter(&params)?;
            ops::list_filtered(&spool(ax)?, folder, limit(&params), SystemTime::now(), &filter)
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
            let client = match params.get("client") {
                None | Some(Value::Null) => None,
                Some(v) => Some(ax_offline::clients::parse_report(v)?),
            };
            let receipts = ax_usage::offline::import_submitted_as(
                root,
                ax.db_pool(),
                &pairs,
                client,
                &submitter(),
                principal().as_deref(),
            )
            .await?;
            Ok(json!({ "receipts": receipts }))
        }
        "clients" => {
            // No spool yet means no client ever uploaded: an empty list, not an error.
            let clients = if Spool::root_for(root).exists() {
                ax_offline::clients::list(&spool(ax)?, SystemTime::now())
            } else {
                Vec::new()
            };
            Ok(json!({
                "clients": clients,
                // A client that never uploaded is not in the list: its state is unknown, not zero.
                "unlisted": "UNKNOWN",
            }))
        }
        "settings" => Ok(ax_usage::offline::settings_json(root)),
        "configure" => {
            let values = params
                .get("values")
                .and_then(Value::as_object)
                .ok_or("values is required: offline keys to set")?;
            let path = ax_offline::config::save_project(root, values)?;
            let mut answer = ax_usage::offline::settings_json(root);
            answer["saved"] = json!(path.display().to_string());
            Ok(answer)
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
            "unknown action {other}: status, list, inspect, validate, conflicts, doctor, clients, settings, sync, import, retry, resolve, prune or configure"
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
        assert!(crate::tool_filter::gated_by_design().contains(&"ax_offline"));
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
        for admin_only in [
            "resolve",
            "retry",
            "prune",
            "sync",
            "list",
            "inspect",
            "clients",
            "settings",
            "configure",
        ] {
            assert!(
                !tool_permitted("ax_offline", &call(admin_only), true),
                "{admin_only}"
            );
        }
        assert!(read_only_call("ax_offline", &call("status")));
        assert!(read_only_call("ax_offline", &json!({})));
        assert!(!read_only_call("ax_offline", &call("import")));
        assert!(!read_only_call("ax_offline", &call("resolve")));
        assert!(read_only_call("ax_offline", &call("clients")));
        assert!(read_only_call("ax_offline", &call("settings")));
        assert!(!read_only_call("ax_offline", &call("configure")));
    }

    /// P04-R05-F01: a remote request imports under its caller's grants; a
    /// call outside the remote server's scope is the local stdio server.
    #[tokio::test]
    async fn a_remote_request_imports_under_its_callers_grants() {
        use ax_offline::{RemoteGrants, Submitter};
        assert_eq!(super::submitter(), Submitter::Local);
        let only_memory_write = |scope: &str| scope == "memory:write";
        let remote = super::remote_submitter(true, false, Some(&only_memory_write));
        assert_eq!(
            remote,
            Submitter::Remote(RemoteGrants {
                write: true,
                admin: false,
                client_scopes: Some(vec!["memory:write".to_string()]),
            })
        );
        let seen = super::with_submitter(remote.clone(), async { super::submitter() }).await;
        assert_eq!(seen, remote);
        assert_eq!(super::submitter(), Submitter::Local);
        // P04-C01-F02: the remote server also names its caller, and an
        // import records that principal; the local server names none.
        assert_eq!(super::principal(), None);
        let (seen, principal) =
            super::with_remote_caller(remote.clone(), "client:c1".to_string(), async {
                (super::submitter(), super::principal())
            })
            .await;
        assert_eq!(seen, remote);
        assert_eq!(principal.as_deref(), Some("client:c1"));
        let unnamed = super::with_submitter(remote.clone(), async { super::principal() }).await;
        assert_eq!(unnamed, None);
        assert_eq!(super::principal(), None);
        // A credential without a client token: only the project grants count.
        assert_eq!(
            super::remote_submitter(true, true, None),
            Submitter::Remote(RemoteGrants {
                write: true,
                admin: true,
                client_scopes: None,
            })
        );
    }

    #[test]
    fn a_list_filter_refuses_unknown_keys_and_skips_empty_ones() {
        let f = super::list_filter(
            &json!({"filter": {"sessionId": " s1 ", "planId": "", "agent": null}}),
        )
        .unwrap();
        assert_eq!(f.session_id.as_deref(), Some("s1"));
        assert!(f.plan_id.is_none() && f.agent.is_none());
        assert!(super::list_filter(&json!({"filter": {"sesion": "x"}})).is_err());
        assert!(super::list_filter(&json!({"filter": {"stepId": 3}})).is_err());
        assert!(super::list_filter(&json!({})).unwrap().is_empty());
    }
}
