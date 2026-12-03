//! `ax offline`: inspect and recover the offline event spool
//! (`.ax/offline/`, AX Resilient Memory). The same operations back the
//! `ax_offline` MCP tool. Output names event ids, types and reason codes;
//! payload text only through `inspect`, and never when it holds a credential.

use std::path::{Path, PathBuf};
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
        println!("{}", serde_json::to_string_pretty(value).unwrap_or_default());
    } else {
        println!("{}", text());
    }
}

fn open_spool(root: &Path) -> Result<Spool, String> {
    let config = ax_offline::config::load(root).config;
    Spool::open(root, config.limits()).map_err(|e| match e {
        ax_offline::SpoolError::Io { source, .. } if source.kind() == std::io::ErrorKind::NotFound => {
            format!("no offline spool in {} (it is created on the next preflight)", root.display())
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
    let root = resolve_project_root(None);
    match command {
        OfflineCommand::Status { json } => {
            let ax = open_ax(&root).await.ok();
            let value = ax_usage::offline::status_json(&root, ax.as_ref().map(|a| a.db_pool())).await;
            print(json, &value, || status_text(&value));
        }
        OfflineCommand::List { folder: name, limit, json } => {
            let spool = open_spool(&root)?;
            let listing = ops::list(&spool, folder(&name)?, limit, SystemTime::now())
                .map_err(|e| e.to_string())?;
            let value = serde_json::to_value(&listing).unwrap_or_default();
            print(json, &value, || {
                let mut out = format!("{}: {} events", listing.folder, listing.total);
                for e in &listing.events {
                    out.push_str(&format!(
                        "\n  {}  {}  {}s old{}",
                        e.event_id,
                        e.event_type.as_deref().unwrap_or("(unreadable)"),
                        e.age_seconds,
                        e.reason.as_deref().map(|r| format!("  {r}")).unwrap_or_default()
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
            print(json, &value, || serde_json::to_string_pretty(&value).unwrap_or_default());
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
        OfflineCommand::Sync { remote, key_env, max, json } => match remote {
            None => {
                let ax = open_ax(&root).await?;
                let result = ax_usage::offline::sync_for(&root, ax.db_pool(), Trigger::Manual)
                    .await
                    .ok_or("offline import is disabled in ax.json (\"offline\": {\"enabled\": false})")?;
                let value = ax_usage::offline::result_json(&result);
                print(json, &value, || serde_json::to_string_pretty(&value).unwrap_or_default());
            }
            Some(url) => {
                let key = std::env::var(&key_env)
                    .map_err(|_| format!("set the remote API key in ${key_env}"))?;
                let report = upload(&root, &url, &key, max).await?;
                let value = serde_json::to_value(&report).unwrap_or_default();
                print(json, &value, || serde_json::to_string_pretty(&value).unwrap_or_default());
                if report.failed.is_some() {
                    super::exit_with_status(1);
                }
            }
        },
        OfflineCommand::Retry { event_id, all, from, json } => {
            let spool = open_spool(&root)?;
            let resolved = match (event_id, all) {
                (Some(id), false) => vec![ops::resolve(&spool, &id, Resolution::Retry, "cli", None)
                    .map_err(|e| e.to_string())?],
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
            print(json, &value, || format!("{} events back in pending/", resolved.len()));
        }
        OfflineCommand::Doctor { json } => {
            let spool = open_spool(&root)?;
            let database = match open_ax(&root).await {
                Ok(ax) => ax_memory::offline::project_identity(ax.db_pool()).await.ok(),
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
        OfflineCommand::Resolve { event_id, retry, dismiss, apply, note, yes, json } => {
            let resolved = if apply {
                if !yes {
                    return Err(format!(
                        "--apply authorizes a destructive change for {event_id}; add --yes to confirm"
                    ));
                }
                let ax = open_ax(&root).await?;
                ax_usage::offline::authorize_destructive(&root, ax.db_pool(), &event_id, "cli", note.as_deref())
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
            print(json, &value, || format!("{}: {} -> {}", resolved.event_id, resolved.from, resolved.to));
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
    for w in value["configWarnings"].as_array().into_iter().flatten() {
        out.push_str(&format!("\nwarning: {}", w.as_str().unwrap_or("")));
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
        let response = request.send().await.map_err(|e| format!("remote unreachable: {e}"))?;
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
        let bytes = response.bytes().await.map_err(|e| format!("remote unreachable: {e}"))?;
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
        if let Some(v) = init.pointer("/result/protocolVersion").and_then(Value::as_str) {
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
            return Err(format!("remote error: {}", error["message"].as_str().unwrap_or("unknown")));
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
                result["content"][0]["text"].as_str().unwrap_or("no reason given")
            ));
        }
        Ok(structured)
    }
}

async fn upload(root: &PathBuf, url: &str, key: &str, max: usize) -> Result<ops::UploadReport, String> {
    let spool = open_spool(root)?;
    let mut remote = Remote::connect(url, key).await?;
    let status = remote.call(json!({"action": "status"})).await?;
    let project = status["databaseProject"]
        .as_str()
        .ok_or("the remote did not say its project id")?
        .to_string();
    // Events must name the remote project; a spool of another project is
    // never uploaded.
    spool.set_project_id(&project).map_err(|e| match e {
        ax_offline::SpoolError::ProjectMismatch => format!(
            "this spool belongs to another project than the remote ({project}); nothing was sent"
        ),
        other => other.to_string(),
    })?;
    let remote = std::sync::Arc::new(tokio::sync::Mutex::new(remote));
    ops::upload(&spool, "cli-upload", max, |batch| {
        let remote = remote.clone();
        async move {
            let events: Vec<Value> = batch
                .into_iter()
                .map(|(id, body)| json!({"eventId": id, "body": body}))
                .collect();
            let answer = remote
                .lock()
                .await
                .call(json!({"action": "import", "events": events}))
                .await?;
            serde_json::from_value::<Vec<Receipt>>(answer["receipts"].clone())
                .map_err(|e| format!("remote receipts unreadable: {e}"))
        }
    })
    .await
    .map_err(|e| e.to_string())
}
