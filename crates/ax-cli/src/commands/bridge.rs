//! `ax bridge`: messages and tasks between agents (ax.bridge v2). The same
//! actions and answers as the `ax_bridge` MCP tool (ax_usage::bridge::ops).
//! The calling agent is `--agent`, else `AX_AGENT`.

use std::path::PathBuf;

use ax_usage::bridge::ops::{self, Identity};
use clap::Subcommand;
use serde_json::{json, Value};

use super::{current_dir, find_project_root};

#[derive(Subcommand)]
pub enum BridgeCommand {
    /// Send a message: validated, then appended to the store
    Send {
        /// Agent id, or any
        #[arg(long)]
        to: String,
        /// Message type, e.g. task.request, task.result, finding.status, question.ask
        #[arg(long = "type", value_name = "TYPE")]
        kind: String,
        /// Thread id (default: the payload's task_id or finding_id, or the replied message's thread)
        #[arg(long)]
        thread: Option<String>,
        /// Payload JSON object
        #[arg(long, value_name = "JSON")]
        payload: Option<String>,
        /// Payload read from a JSON file
        #[arg(long, value_name = "FILE", conflicts_with = "payload")]
        payload_file: Option<PathBuf>,
        /// P1, P2 (default) or P3
        #[arg(long)]
        priority: Option<String>,
        /// Message id this one answers
        #[arg(long, value_name = "MESSAGE_ID")]
        reply_to: Option<String>,
        /// The receiver needs the user's approval before acting
        #[arg(long)]
        requires_approval: bool,
        /// v1 references JSON (findings, tasks, files, commits, urls, ...)
        #[arg(long, value_name = "JSON")]
        references: Option<String>,
        /// Attach a local file (at most 20 MB); repeat for more
        #[arg(long = "attach", value_name = "FILE")]
        attach: Vec<PathBuf>,
        /// Date-time after which the message no longer applies
        #[arg(long, value_name = "RFC3339")]
        expires_at: Option<String>,
    },
    /// Your unread messages, P1 first
    Inbox {
        #[arg(long)]
        limit: Option<i64>,
    },
    /// Show one message and write your receipt (default: the next unread)
    Read {
        /// Message id or #seq
        message: Option<String>,
    },
    /// Write receipts without showing the messages
    Ack {
        /// Message ids or #seq
        messages: Vec<String>,
        /// Every unread message
        #[arg(long)]
        all: bool,
        #[arg(long)]
        note: Option<String>,
    },
    /// Every message of one thread, in order, with who read it
    Thread { thread: String },
    /// Every task's current state and approval
    Tasks,
    /// Every finding's current state (finding.report, then finding.status)
    Findings,
    /// Write the v1 folder format: a .zip or a new folder
    Export {
        target: PathBuf,
        /// Only messages after this seq (and the ones they point at)
        #[arg(long)]
        since: Option<i64>,
        /// Only one thread (and the messages it points at)
        #[arg(long)]
        thread: Option<String>,
    },
    /// Read a v1 bridge root, mailbox folder or .zip; known messages are skipped
    Import { source: PathBuf },
    /// Send this machine's new messages and receipts to your ax remote server
    Push {
        /// Remote MCP endpoint, e.g. https://host/mcp/<project> (default: AX_BRIDGE_REMOTE, else your ax mcp remote login)
        #[arg(long, value_name = "URL")]
        remote: Option<String>,
        /// Environment variable that holds an API key for it (default: AX_BRIDGE_REMOTE_KEY, else the sign-in)
        #[arg(long, value_name = "VAR")]
        key_env: Option<String>,
    },
    /// Fetch the messages and receipts your ax remote server has that this machine has not
    Pull {
        /// Remote MCP endpoint, e.g. https://host/mcp/<project> (default: AX_BRIDGE_REMOTE, else your ax mcp remote login)
        #[arg(long, value_name = "URL")]
        remote: Option<String>,
        /// Environment variable that holds an API key for it (default: AX_BRIDGE_REMOTE_KEY, else the sign-in)
        #[arg(long, value_name = "VAR")]
        key_env: Option<String>,
    },
}

fn absolute(path: PathBuf) -> PathBuf {
    if path.is_absolute() {
        path
    } else {
        current_dir().join(path)
    }
}

fn json_arg(flag: &str, text: &str) -> Result<Value, String> {
    serde_json::from_str(text).map_err(|e| format!("--{flag} is not JSON: {e}"))
}

/// The action and its arguments, named as the MCP tool names them.
fn to_call(command: BridgeCommand) -> Result<(&'static str, Value), String> {
    Ok(match command {
        BridgeCommand::Send {
            to,
            kind,
            thread,
            payload,
            payload_file,
            priority,
            reply_to,
            requires_approval,
            references,
            attach,
            expires_at,
        } => {
            let payload = match (payload, payload_file) {
                (Some(text), _) => Some(json_arg("payload", &text)?),
                (None, Some(file)) => {
                    let text = std::fs::read_to_string(&file)
                        .map_err(|e| format!("{}: {e}", file.display()))?;
                    Some(json_arg("payload-file", &text)?)
                }
                (None, None) => None,
            };
            let mut args = json!({ "to": to, "type": kind });
            for (key, value) in [
                ("thread", thread.map(Value::from)),
                ("payload", payload),
                ("priority", priority.map(Value::from)),
                ("inReplyTo", reply_to.map(Value::from)),
                (
                    "references",
                    references.map(|r| json_arg("references", &r)).transpose()?,
                ),
                ("expiresAt", expires_at.map(Value::from)),
            ] {
                if let Some(v) = value {
                    args[key] = v;
                }
            }
            if requires_approval {
                args["requiresApproval"] = json!(true);
            }
            if !attach.is_empty() {
                args["attachments"] = attach
                    .into_iter()
                    .map(|f| json!({ "file": absolute(f).display().to_string() }))
                    .collect();
            }
            ("send", args)
        }
        BridgeCommand::Inbox { limit } => ("inbox", json!({ "limit": limit })),
        BridgeCommand::Read { message } => ("read", json!({ "message": message })),
        BridgeCommand::Ack {
            messages,
            all,
            note,
        } => (
            "ack",
            json!({ "messages": messages, "all": all, "note": note }),
        ),
        BridgeCommand::Thread { thread } => ("thread", json!({ "thread": thread })),
        BridgeCommand::Tasks => ("tasks", json!({})),
        BridgeCommand::Findings => ("findings", json!({})),
        BridgeCommand::Export {
            target,
            since,
            thread,
        } => (
            "export",
            json!({
                "target": absolute(target).display().to_string(),
                "since": since,
                "thread": thread,
            }),
        ),
        BridgeCommand::Import { source } => (
            "import",
            json!({ "source": absolute(source).display().to_string() }),
        ),
        BridgeCommand::Push { remote, key_env } => {
            ("push", json!({ "remote": remote, "keyEnv": key_env }))
        }
        BridgeCommand::Pull { remote, key_env } => {
            ("pull", json!({ "remote": remote, "keyEnv": key_env }))
        }
    })
}

/// The ax session a CLI call writes from: `--session`, else `AX_SESSION`.
fn cli_session(flag: Option<String>) -> Option<String> {
    flag.or_else(|| std::env::var("AX_SESSION").ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

pub async fn run(
    command: BridgeCommand,
    json_out: bool,
    agent: Option<String>,
    session: Option<String>,
) -> Result<(), String> {
    let (action, args) = to_call(command)?;
    let pool = ax_usage::open_pool().await.map_err(|e| e.to_string())?;
    let root = find_project_root(&current_dir());
    let value = if ops::REMOTE_ACTIONS.contains(&action) {
        // The same function as ax_bridge push / pull.
        ax_mcp::bridge_tool::transfer(
            &pool,
            action,
            args["remote"].as_str(),
            args["keyEnv"].as_str(),
        )
        .await?
    } else {
        ops::run(
            &pool,
            action,
            &args,
            &Identity::cli(agent.as_deref()).in_session(cli_session(session).as_deref()),
            root.as_deref(),
        )
        .await?
    };
    if json_out {
        println!(
            "{}",
            serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?
        );
    } else {
        println!("{}", value["text"].as_str().unwrap_or_default());
    }
    let rejected = value["rejected"].as_array().map_or(0, Vec::len);
    if rejected > 0 {
        return Err(format!(
            "{rejected} {} rejected",
            if ops::REMOTE_ACTIONS.contains(&action) {
                "message(s) or receipt(s)"
            } else {
                "file(s)"
            }
        ));
    }
    Ok(())
}
