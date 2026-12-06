//! `ax offline`: inspect and recover the offline event spool
//! (`.ax/offline/`, AX Resilient Memory). The same operations back the
//! `ax_offline` MCP tool. Output names event ids, types and reason codes;
//! payload text only through `inspect`, and never when it holds a credential.

use std::path::Path;
use std::time::SystemTime;

use ax_offline::ops::{self, Resolution};
use ax_offline::{Receipt, Spool, SpoolDir, Trigger};
use clap::Subcommand;
use serde_json::{json, Value};

use super::resolve_project_root;

#[derive(Subcommand)]
pub enum OfflineCommand {
    /// Counts per folder, storage, snapshot age and configuration warnings
    Status {
        /// The status of one write by its operation id (also the event id of
        /// its offline copy): committed, pending, conflict, rejected or
        /// unknown. Check it before retrying a write that timed out.
        #[arg(long, value_name = "ID")]
        operation: Option<String>,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Events of one folder, oldest first (metadata only, no payload)
    List {
        /// pending, processing, conflicts, rejected or synced
        #[arg(default_value = "pending")]
        folder: String,
        #[arg(long, default_value_t = 50)]
        limit: usize,
        /// Only events of this project id
        #[arg(long)]
        project: Option<String>,
        /// Only events of this agent
        #[arg(long)]
        agent: Option<String>,
        #[arg(long)]
        session: Option<String>,
        #[arg(long)]
        turn: Option<String>,
        #[arg(long)]
        spec: Option<String>,
        #[arg(long)]
        plan: Option<String>,
        #[arg(long)]
        step: Option<String>,
        /// Event type, e.g. memory.deleted
        #[arg(long = "type", value_name = "TYPE")]
        event_type: Option<String>,
        /// Receipt status, e.g. conflict or deferred
        #[arg(long)]
        status: Option<String>,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// One event: envelope, payload (withheld when it holds a credential), receipt, reason
    Inspect {
        event_id: String,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Check pending events without importing or moving them
    Validate {
        #[arg(long, default_value_t = 1000)]
        limit: usize,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Import pending events now; with --remote, upload them to a remote ax
    Sync {
        /// Remote MCP endpoint of this project, e.g. https://host/mcp/<project>
        #[arg(long, value_name = "URL")]
        remote: Option<String>,
        /// Environment variable that holds the remote API key
        #[arg(long, value_name = "VAR", default_value = "AX_REMOTE_KEY")]
        key_env: String,
        /// Most events to send in this run (remote only)
        #[arg(long, default_value_t = 10_000)]
        max: usize,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Send rejected or conflicting events back to pending for another attempt
    Retry {
        /// One event; omit with --all
        event_id: Option<String>,
        /// Every event of --from
        #[arg(long)]
        all: bool,
        /// rejected or conflicts (with --all)
        #[arg(long, default_value = "rejected")]
        from: String,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Problems with the spool and what to do about them
    Doctor {
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Conflicts waiting for a person, with the latest resolutions
    Conflicts {
        #[arg(long, default_value_t = 50)]
        limit: usize,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Decide a conflict: retry it, dismiss it (keep ax as it is), or apply a destructive event
    Resolve {
        event_id: String,
        #[arg(long, conflicts_with_all = ["dismiss", "apply"])]
        retry: bool,
        #[arg(long, conflicts_with_all = ["retry", "apply"])]
        dismiss: bool,
        /// Authorize a destructive event (memory.deleted) and queue it; needs --yes
        #[arg(long, conflicts_with_all = ["retry", "dismiss"])]
        apply: bool,
        /// Why, recorded in .ax/offline/resolutions.jsonl
        #[arg(long)]
        note: Option<String>,
        /// Confirm --apply
        #[arg(long)]
        yes: bool,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Last known state of the clients that uploaded to this project (server side)
    Clients {
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Show the offline settings in force, or change the project's
    Config {
        /// Set a key of the project's "offline" section, e.g. retention_days=30
        #[arg(long, value_name = "KEY=VALUE")]
        set: Vec<String>,
        /// Remove a key from the project's section (the user file or default applies)
        #[arg(long, value_name = "KEY")]
        unset: Vec<String>,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Delete imported events past retention (only acknowledged ones)
    Prune {
        /// Show what would be deleted
        #[arg(long)]
        dry_run: bool,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
}

fn print(json: bool, value: &Value, text: impl FnOnce() -> String) {
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(value).unwrap_or_default()
        );
    } else {
        println!("{}", text());
    }
}

fn open_spool(root: &Path) -> Result<Spool, String> {
    let config = ax_offline::config::load(root).config;
    Spool::open(root, config.limits()).map_err(|e| match e {
        ax_offline::SpoolError::Io { source, .. }
            if source.kind() == std::io::ErrorKind::NotFound =>
        {
            format!(
                "no offline spool in {} (it is created on the next preflight)",
                root.display()
            )
        }
        other => other.to_string(),
    })
}

async fn open_ax(root: &Path) -> Result<ax_core::Ax, String> {
    ax_core::Ax::open(root).await.map_err(|e| e.to_string())
}

fn folder(name: &str) -> Result<SpoolDir, String> {
    ops::parse_folder(name).ok_or_else(|| {
        format!("unknown folder {name}: use pending, processing, conflicts, rejected or synced")
    })
}

pub async fn run(command: OfflineCommand) -> Result<(), String> {
    // An import here re-checks the principal a remote event was uploaded by
    // against this computer's clients, sign-ins and announced API keys; an
    // uploader that cannot be checked is denied, never trusted (P05-R06-F02).
    ax_mcp::remote::auth::register_local_principal_check();
    let root = resolve_project_root(None);
    match command {
        OfflineCommand::Status {
            json,
            operation: Some(operation),
        } => {
            let value = operation_status(&root, &operation).await?;
            print(json, &value, || {
                value["text"].as_str().unwrap_or_default().to_string()
            });
        }
        OfflineCommand::Status {
            json,
            operation: None,
        } => {
            let ax = open_ax(&root).await.ok();
            let value =
                ax_usage::offline::status_json(&root, ax.as_ref().map(|a| a.db_pool())).await;
            print(json, &value, || status_text(&value));
        }
        OfflineCommand::List {
            folder: name,
            limit,
            project,
            agent,
            session,
            turn,
            spec,
            plan,
            step,
            event_type,
            status,
            json,
        } => {
            let spool = open_spool(&root)?;
            let filter = ops::ListFilter {
                project_id: project,
                agent,
                session_id: session,
                turn_id: turn,
                spec_id: spec,
                plan_id: plan,
                step_id: step,
                event_type,
                receipt_status: status,
            };
            let listing =
                ops::list_filtered(&spool, folder(&name)?, limit, SystemTime::now(), &filter)
                    .map_err(|e| e.to_string())?;
            let value = serde_json::to_value(&listing).unwrap_or_default();
            print(json, &value, || {
                let mut out = if filter.is_empty() {
                    format!("{}: {} events", listing.folder, listing.total)
                } else {
                    format!(
                        "{}: {} of {} events match{}",
                        listing.folder,
                        listing.matched,
                        listing.total,
                        if listing.scan_truncated {
                            " (only the oldest 5000 were read)"
                        } else {
                            ""
                        }
                    )
                };
                for e in &listing.events {
                    out.push_str(&format!(
                        "\n  {}  {}  {}s old{}",
                        e.event_id,
                        e.event_type.as_deref().unwrap_or("(unreadable)"),
                        e.age_seconds,
                        e.reason
                            .as_deref()
                            .map(|r| format!("  {r}"))
                            .unwrap_or_default()
                    ));
                }
                out
            });
        }
        OfflineCommand::Inspect { event_id, json } => {
            let spool = open_spool(&root)?;
            let found = ops::inspect(&spool, &event_id)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| format!("no event {event_id}"))?;
            let value = serde_json::to_value(&found).unwrap_or_default();
            print(json, &value, || {
                serde_json::to_string_pretty(&value).unwrap_or_default()
            });
        }
        OfflineCommand::Validate { limit, json } => {
            let spool = open_spool(&root)?;
            let results = ops::validate_pending(&spool, limit).map_err(|e| e.to_string())?;
            let invalid = results.iter().filter(|r| !r.valid).count();
            let value = json!({ "checked": results.len(), "invalid": invalid, "results": results });
            print(json, &value, || {
                let mut out = format!("{} checked, {invalid} invalid", results.len());
                for r in results.iter().filter(|r| !r.valid) {
                    out.push_str(&format!(
                        "\n  {}  {}: {}",
                        r.event_id,
                        r.code.unwrap_or(""),
                        r.detail.as_deref().unwrap_or("")
                    ));
                }
                out
            });
            if invalid > 0 {
                super::exit_with_status(1);
            }
        }
        OfflineCommand::Sync {
            remote,
            key_env,
            max,
            json,
        } => {
            match remote {
                None => {
                    let ax = open_ax(&root).await?;
                    let result = ax_usage::offline::sync_for(&root, ax.db_pool(), Trigger::Manual)
                    .await
                    .ok_or("offline import is disabled in ax.json (\"offline\": {\"enabled\": false})")?;
                    let value = ax_usage::offline::result_json(&result);
                    print(json, &value, || {
                        serde_json::to_string_pretty(&value).unwrap_or_default()
                    });
                }
                Some(url) => {
                    let key = std::env::var(&key_env)
                        .map_err(|_| format!("set the remote API key in ${key_env}"))?;
                    let report = upload(&root, &url, &key, max).await?;
                    let value = serde_json::to_value(&report).unwrap_or_default();
                    print(json, &value, || {
                        serde_json::to_string_pretty(&value).unwrap_or_default()
                    });
                    if report.failed.is_some() {
                        super::exit_with_status(1);
                    }
                }
            }
        }
        OfflineCommand::Retry {
            event_id,
            all,
            from,
            json,
        } => {
            let spool = open_spool(&root)?;
            let resolved = match (event_id, all) {
                (Some(id), false) => {
                    vec![ops::resolve(&spool, &id, Resolution::Retry, "cli", None)
                        .map_err(|e| e.to_string())?]
                }
                (None, true) => {
                    let from = folder(&from)?;
                    if !matches!(from, SpoolDir::Rejected | SpoolDir::Conflicts) {
                        return Err("--from is rejected or conflicts".into());
                    }
                    ops::retry_all(&spool, from, usize::MAX, "cli").map_err(|e| e.to_string())?
                }
                _ => return Err("give one event id, or --all".into()),
            };
            let value = json!({ "retried": resolved });
            print(json, &value, || {
                format!("{} events back in pending/", resolved.len())
            });
        }
        OfflineCommand::Doctor { json } => {
            let spool = open_spool(&root)?;
            let database = match open_ax(&root).await {
                Ok(ax) => ax_memory::offline::project_identity(ax.db_pool())
                    .await
                    .ok(),
                Err(_) => None,
            };
            let mut findings = ops::doctor(&spool, database.as_deref(), SystemTime::now());
            for warning in ax_offline::config::load(&root).warnings {
                findings.push(ops::Finding {
                    level: "warn",
                    code: "config",
                    detail: warning,
                });
            }
            let errors = findings.iter().filter(|f| f.level == "error").count();
            let value = json!({ "findings": findings });
            print(json, &value, || {
                findings
                    .iter()
                    .map(|f| format!("{:5}  {}  {}", f.level, f.code, f.detail))
                    .collect::<Vec<_>>()
                    .join("\n")
            });
            if errors > 0 {
                super::exit_with_status(1);
            }
        }
        OfflineCommand::Conflicts { limit, json } => {
            let spool = open_spool(&root)?;
            let listing = ops::list(&spool, SpoolDir::Conflicts, limit, SystemTime::now())
                .map_err(|e| e.to_string())?;
            let trail = ops::audit_trail(&spool, 20);
            let value = json!({ "conflicts": listing, "resolutions": trail });
            print(json, &value, || {
                let mut out = format!("{} conflicts", listing.total);
                for e in &listing.events {
                    out.push_str(&format!(
                        "\n  {}  {}  {}",
                        e.event_id,
                        e.event_type.as_deref().unwrap_or("?"),
                        e.reason.as_deref().unwrap_or("")
                    ));
                }
                if listing.total > 0 {
                    out.push_str("\nDecide with: ax offline resolve <id> --retry | --dismiss | --apply --yes");
                }
                out
            });
        }
        OfflineCommand::Resolve {
            event_id,
            retry,
            dismiss,
            apply,
            note,
            yes,
            json,
        } => {
            let resolved = if apply {
                if !yes {
                    return Err(format!(
                        "--apply authorizes a destructive change for {event_id}; add --yes to confirm"
                    ));
                }
                let ax = open_ax(&root).await?;
                ax_usage::offline::authorize_destructive(
                    &root,
                    ax.db_pool(),
                    &event_id,
                    "cli",
                    note.as_deref(),
                )
                .await?
            } else {
                let resolution = match (retry, dismiss) {
                    (true, false) => Resolution::Retry,
                    (false, true) => Resolution::Dismiss,
                    _ => return Err("choose --retry, --dismiss or --apply".into()),
                };
                let spool = open_spool(&root)?;
                ops::resolve(&spool, &event_id, resolution, "cli", note.as_deref())
                    .map_err(|e| e.to_string())?
            };
            let value = serde_json::to_value(&resolved).unwrap_or_default();
            print(json, &value, || {
                format!(
                    "{}: {} -> {}",
                    resolved.event_id, resolved.from, resolved.to
                )
            });
        }
        OfflineCommand::Clients { json } => {
            // No spool yet means no client ever uploaded: an empty list, not an error.
            let clients = if Spool::root_for(&root).exists() {
                ax_offline::clients::list(&open_spool(&root)?, SystemTime::now())
            } else {
                Vec::new()
            };
            let value = json!({ "clients": clients, "unlisted": "UNKNOWN" });
            print(json, &value, || {
                if clients.is_empty() {
                    return "No client has uploaded to this project. Clients that never uploaded are UNKNOWN, not empty.".into();
                }
                let shown = |n: Option<u64>| n.map_or("UNKNOWN".to_string(), |n| n.to_string());
                let mut out = format!(
                    "{} clients (last known state; others are UNKNOWN)",
                    clients.len()
                );
                for c in &clients {
                    out.push_str(&format!(
                        "\n  {}  {}  {}  {}s ago  pending {}  conflicts {}  rejected {}",
                        c.report.client_id,
                        c.report.label.as_deref().unwrap_or("-"),
                        c.state,
                        c.age_seconds,
                        shown(c.report.pending),
                        shown(c.report.conflicts),
                        shown(c.report.rejected),
                    ));
                }
                out
            });
        }
        OfflineCommand::Config { set, unset, json } => {
            let mut changes = serde_json::Map::new();
            for pair in &set {
                let (key, raw) = pair
                    .split_once('=')
                    .ok_or_else(|| format!("--set {pair}: use KEY=VALUE"))?;
                // true, false and numbers as JSON; anything else as text.
                let value = serde_json::from_str::<Value>(raw.trim())
                    .unwrap_or_else(|_| Value::String(raw.trim().into()));
                changes.insert(key.trim().to_string(), value);
            }
            for key in &unset {
                changes.insert(key.trim().to_string(), Value::Null);
            }
            if !changes.is_empty() {
                ax_offline::config::save_project(&root, &changes)?;
            }
            let value = ax_usage::offline::settings_json(&root);
            print(json, &value, || {
                serde_json::to_string_pretty(&value).unwrap_or_default()
            });
        }
        OfflineCommand::Prune { dry_run, json } => {
            let spool = open_spool(&root)?;
            let config = ax_offline::config::load(&root).config;
            let ids = spool
                .prune_with(SystemTime::now(), config.limits().retention, dry_run)
                .map_err(|e| e.to_string())?;
            let value = json!({ "dryRun": dry_run, "pruned": ids });
            print(json, &value, || {
                format!(
                    "{} {} acknowledged events older than {} days",
                    if dry_run { "Would delete" } else { "Deleted" },
                    ids.len(),
                    config.retention_days
                )
            });
        }
    }
    Ok(())
}

/// `ax offline status --operation`: the same lookup as `ax_remember
/// action=status`. An id that is not valid is `invalid` (exit 9); a database
/// that cannot be opened is `unavailable` (exit 5), since the status is then
/// not known.
async fn operation_status(root: &Path, operation: &str) -> Result<Value, String> {
    use ax_mcp::tools::ErrorCode;
    if !ax_offline::ids::is_valid_event_id(operation.trim()) {
        return Err(crate::coded_error(
            ErrorCode::Invalid,
            format!(
                "invalid operation id {operation:?}: use letters, digits, '.', '_' or '-', at most 128"
            ),
        ));
    }
    let ax = open_ax(root)
        .await
        .map_err(|e| crate::coded_error(ErrorCode::Unavailable, e))?;
    ax_mcp::tools::operation_status(root, ax.db_pool(), operation)
        .await
        .map_err(|e| match ax_mcp::tools::error_code_for("ax_remember", &e) {
            Some(code) => crate::coded_error(code, e),
            None => e,
        })
}

fn status_text(value: &Value) -> String {
    let Some(status) = value.get("status").filter(|s| !s.is_null()) else {
        return format!(
            "No offline spool: {}",
            value["error"].as_str().unwrap_or("not created yet")
        );
    };
    let n = |k: &str| status[k].as_u64().unwrap_or(0);
    let mut out = format!(
        "Spool {}\npending {} ({} incomplete), processing {}, conflicts {}, rejected {}, synced {}\nstorage {} of {} bytes",
        value["spool"].as_str().unwrap_or(""),
        n("pending"),
        n("pending_incomplete"),
        n("processing"),
        n("conflicts"),
        n("rejected"),
        n("synced"),
        n("storage_bytes"),
        n("storage_limit_bytes"),
    );
    out.push_str(&lifecycle_text(value));
    if value["enabled"] == false {
        out.push_str("\noffline import is disabled in ax.json");
    }
    if let Some(snapshot) = value.get("snapshot").filter(|s| !s.is_null()) {
        out.push_str(if snapshot["present"] == false {
            "\nno context snapshot yet"
        } else if snapshot["stale"] == true {
            "\ncontext snapshot is stale"
        } else {
            "\ncontext snapshot is current"
        });
    }
    let sync = &value["sync"];
    match sync["last_attempt_at"].as_str() {
        None => out.push_str("\nno import has run yet"),
        Some(at) => {
            out.push_str(&format!(
                "\nlast import {at} ({}, {} ms, {}); last success {}",
                sync["last_outcome"].as_str().unwrap_or("?"),
                sync["last_duration_ms"].as_u64().unwrap_or(0),
                sync["last_trigger"].as_str().unwrap_or("?"),
                sync["last_success_at"].as_str().unwrap_or("never"),
            ));
            if let Some(error) = sync["last_error"].as_str() {
                out.push_str(&format!(
                    "\nfailing {} times in a row: {error}",
                    sync["consecutive_failures"].as_u64().unwrap_or(0)
                ));
            }
        }
    }
    for w in value["configWarnings"].as_array().into_iter().flatten() {
        out.push_str(&format!("\nwarning: {}", w.as_str().unwrap_or("")));
    }
    out
}

/// Where the events stand (the `lifecycle` of `status_json`): `committed`
/// is applied to ax, `pending` is spooled and not applied yet, and
/// `unauthorized` was denied by the permissions in force at import (never
/// applied, never retried automatically). Empty without a lifecycle.
fn lifecycle_text(value: &Value) -> String {
    let Some(lifecycle) = value.get("lifecycle").filter(|l| l.is_object()) else {
        return String::new();
    };
    let n = |k: &str| lifecycle[k].as_u64().unwrap_or(0);
    let mut out = format!(
        "\ncommitted {}, not yet applied {}, unauthorized {}",
        n("committed"),
        n("pending"),
        n("unauthorized"),
    );
    if n("unauthorized") > 0 {
        out.push_str(
            "\nunauthorized events were denied by current permissions at import; they wait in conflicts/ for review and are not applied or retried automatically",
        );
    }
    out
}

/// A minimal MCP Streamable HTTP client for one tool: `ax_offline` on a
/// remote ax. JSON answers only; the remote server answers tool calls as JSON.
struct Remote {
    http: reqwest::Client,
    url: String,
    key: String,
    session: Option<String>,
    version: String,
}

const PROTOCOL_VERSION: &str = "2025-06-18";

impl Remote {
    async fn post(&mut self, body: &Value) -> Result<Option<Value>, String> {
        let mut request = self
            .http
            .post(&self.url)
            .bearer_auth(&self.key)
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .header("mcp-protocol-version", &self.version)
            .body(body.to_string());
        if let Some(id) = &self.session {
            request = request.header("mcp-session-id", id);
        }
        let response = request
            .send()
            .await
            .map_err(|e| format!("remote unreachable: {e}"))?;
        if let Some(id) = response
            .headers()
            .get("mcp-session-id")
            .and_then(|v| v.to_str().ok())
        {
            self.session = Some(id.to_string());
        }
        let status = response.status();
        if status.as_u16() == 202 || status.as_u16() == 204 {
            return Ok(None);
        }
        if status.as_u16() == 401 || status.as_u16() == 403 {
            return Err(format!("the remote refused the key ({status})"));
        }
        if !status.is_success() {
            return Err(format!("remote answered {status}"));
        }
        let bytes = response
            .bytes()
            .await
            .map_err(|e| format!("remote unreachable: {e}"))?;
        if bytes.len() > 16 * 1024 * 1024 {
            return Err("remote answer too large".into());
        }
        serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|_| "remote answer is not JSON".to_string())
    }

    async fn connect(url: &str, key: &str) -> Result<Self, String> {
        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(130))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| e.to_string())?;
        let mut remote = Self {
            http,
            url: url.to_string(),
            key: key.to_string(),
            session: None,
            version: PROTOCOL_VERSION.into(),
        };
        let init = remote
            .post(&json!({
                "jsonrpc": "2.0", "id": 1, "method": "initialize",
                "params": {
                    "protocolVersion": PROTOCOL_VERSION,
                    "capabilities": {},
                    "clientInfo": {"name": "ax-offline-upload", "version": env!("CARGO_PKG_VERSION")}
                }
            }))
            .await?
            .ok_or("remote did not answer initialize")?;
        if let Some(v) = init
            .pointer("/result/protocolVersion")
            .and_then(Value::as_str)
        {
            remote.version = v.to_string();
        } else {
            return Err(format!("remote initialize failed: {}", init["error"]));
        }
        remote
            .post(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
            .await?;
        Ok(remote)
    }

    async fn call(&mut self, arguments: Value) -> Result<Value, String> {
        let reply = self
            .post(&json!({
                "jsonrpc": "2.0", "id": 2, "method": "tools/call",
                "params": {"name": "ax_offline", "arguments": arguments}
            }))
            .await?
            .ok_or("remote gave no answer")?;
        if let Some(error) = reply.get("error") {
            // An older ax has no ax_offline tool: nothing is lost, events stay pending.
            return Err(format!(
                "remote error: {}",
                error["message"].as_str().unwrap_or("unknown")
            ));
        }
        let result = &reply["result"];
        let structured = result
            .get("structuredContent")
            .cloned()
            .or_else(|| {
                result["content"][0]["text"]
                    .as_str()
                    .and_then(|t| serde_json::from_str(t).ok())
            })
            .ok_or("remote answer has no content")?;
        if result["isError"] == true {
            return Err(format!(
                "remote refused: {}",
                result["content"][0]["text"]
                    .as_str()
                    .unwrap_or("no reason given")
            ));
        }
        Ok(structured)
    }
}

/// What this client tells the remote about its own spool (SPEC.md section
/// 5.5): counts as they were before this upload, and a label only when
/// `AX_CLIENT_NAME` sets one. No host name or path leaves the machine.
fn client_report(spool: &Spool) -> Value {
    let status = spool.status(SystemTime::now()).ok();
    let label = std::env::var("AX_CLIENT_NAME")
        .ok()
        .filter(|l| !l.trim().is_empty());
    json!({
        "client_id": ax_offline::clients::client_id(spool),
        "label": label,
        "pending": status.as_ref().map(|s| s.pending),
        "processing": status.as_ref().map(|s| s.processing),
        "conflicts": status.as_ref().map(|s| s.conflicts),
        "rejected": status.as_ref().map(|s| s.rejected),
        "oldest_pending_age_seconds": status.as_ref().and_then(|s| s.oldest_pending_age_seconds),
    })
}

async fn upload(
    root: &Path,
    url: &str,
    key: &str,
    max: usize,
) -> Result<ops::UploadReport, String> {
    let spool = open_spool(root)?;
    let mut remote = Remote::connect(url, key).await?;
    let status = remote.call(json!({"action": "status"})).await?;
    let project = status["databaseProject"]
        .as_str()
        .ok_or("the remote did not say its project id")?
        .to_string();
    // Events must name the remote project; a spool of another project is
    // never uploaded. A spool a file-only agent started may hold only
    // `pending/`: init adds the missing folders and manifest, keeps every
    // existing file, and stamps the remote's project on it.
    let limits = spool.limits().clone();
    drop(spool);
    let spool = Spool::init(root, Some(&project), limits)
        .map(|(s, _)| s)
        .map_err(|e| match e {
            ax_offline::SpoolError::ProjectMismatch => format!(
            "this spool belongs to another project than the remote ({project}); nothing was sent"
        ),
            other => other.to_string(),
        })?;
    let remote = std::sync::Arc::new(tokio::sync::Mutex::new(remote));
    let client = client_report(&spool);
    ops::upload(&spool, "cli-upload", max, |batch| {
        let remote = remote.clone();
        let client = client.clone();
        async move {
            let events: Vec<Value> = batch
                .into_iter()
                .map(|(id, body)| json!({"eventId": id, "body": body}))
                .collect();
            let answer = remote
                .lock()
                .await
                .call(json!({"action": "import", "events": events, "client": client}))
                .await?;
            serde_json::from_value::<Vec<Receipt>>(answer["receipts"].clone())
                .map_err(|e| format!("remote receipts unreadable: {e}"))
        }
    })
    .await
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(lifecycle: Value) -> Value {
        json!({
            "spool": "/p/.ax/offline",
            "enabled": true,
            "status": {"pending": 2, "pending_incomplete": 0, "processing": 0,
                       "conflicts": 3, "unauthorized": 1, "committed": 4,
                       "rejected": 0, "synced": 4},
            "lifecycle": lifecycle,
            "sync": {},
            "configWarnings": [],
        })
    }

    /// P04-R04: the status text shows the R03 lifecycle counts, so a person
    /// sees what is applied, what still waits and what permissions denied.
    #[test]
    fn status_text_shows_committed_pending_and_unauthorized() {
        let text = status_text(&value(json!({
            "pending": 2, "committed": 4, "unauthorized": 1, "conflicts": 2, "rejected": 0
        })));
        assert!(
            text.contains("committed 4, not yet applied 2, unauthorized 1"),
            "{text}"
        );
        assert!(text.contains("denied by current permissions"), "{text}");
        let quiet = status_text(&value(json!({
            "pending": 0, "committed": 1, "unauthorized": 0, "conflicts": 0, "rejected": 0
        })));
        assert!(quiet.contains("committed 1, not yet applied 0, unauthorized 0"));
        assert!(!quiet.contains("denied by current permissions"));
        // An older status without a lifecycle still renders.
        let old = status_text(&value(Value::Null));
        assert!(!old.contains("committed"), "{old}");
        assert!(old.contains("pending 2 (0 incomplete)"), "{old}");
    }
}
