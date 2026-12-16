//! `ax durable` — transcript / task persistence (same engine as `ax_durable`).

use std::io::Read;

use serde_json::{json, Value};

use crate::commands::resolve_project_root;

#[derive(Debug, Clone)]
pub enum DurableAction {
    Append {
        kind: String,
    },
    /// Without an offset or a limit the whole transcript, from its first entry.
    Read {
        offset: Option<u64>,
        limit: Option<u64>,
    },
    Search {
        query: String,
    },
    Compact,
    Fork,
    Handoff,
    DocPut {
        kind: String,
    },
    DocGet {
        kind: String,
    },
    TaskStart,
    TaskCheckpoint,
    TaskResume,
    TaskFinish,
}

pub struct DurableArgs {
    pub action: DurableAction,
    pub session: String,
    pub path: Option<String>,
    pub body_stdin: bool,
    pub input_stdin: bool,
    pub json: bool,
}

pub async fn run(args: DurableArgs) -> Result<(), String> {
    let root = resolve_project_root(args.path);
    let mut request = if args.input_stdin || args.body_stdin {
        let raw = read_stdin()?;
        if args.body_stdin {
            json!({"body": raw})
        } else if raw.trim().is_empty() {
            json!({})
        } else {
            serde_json::from_str(&raw).map_err(|e| format!("stdin JSON: {e}"))?
        }
    } else {
        json!({})
    };

    let action_name = apply_action(&args.action, &mut request)?;

    let text = ax_usage::durable_project_apply(&root, &args.session, &request).await?;
    let _ = ax_usage::record_activity(
        &root,
        ax_usage::ActivityRecord {
            idempotency_key: format!(
                "cli.durable.{action_name}:{}:{}",
                args.session,
                chrono_stamp()
            ),
            source: Some(ax_usage::ActivitySource::Cli),
            session_id: Some(args.session.clone()),
            operation: format!("durable.{action_name}"),
            status: Some(ax_usage::ActivityStatus::Success),
            summary: format!("ax durable {action_name}"),
            ..ax_usage::ActivityRecord::default()
        },
    )
    .await;

    if args.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "session": args.session,
                "action": action_name,
                "text": text,
            }))
            .map_err(|e| e.to_string())?
        );
    } else {
        println!("{text}");
    }
    Ok(())
}

/// Put the typed subcommand's action (and its arguments) into the request.
fn apply_action(action: &DurableAction, request: &mut Value) -> Result<&'static str, String> {
    if !request.is_object() {
        return Err("stdin JSON must be an object".into());
    }
    let action_name = match action {
        DurableAction::Append { kind } => {
            if let Some(obj) = request.as_object_mut() {
                obj.insert("kind".into(), json!(kind));
                obj.insert("action".into(), json!("append"));
            }
            "append"
        }
        DurableAction::Read { offset, limit } => {
            merge_action(request, "read");
            if let Some(obj) = request.as_object_mut() {
                match (offset, limit) {
                    (None, None) => {
                        obj.entry("all").or_insert(json!(true));
                    }
                    _ => {
                        if let Some(offset) = offset {
                            obj.insert("offset".into(), json!(offset));
                        }
                        if let Some(limit) = limit {
                            obj.insert("limit".into(), json!(limit));
                        }
                    }
                }
            }
            "read"
        }
        DurableAction::Search { query } => {
            if let Some(obj) = request.as_object_mut() {
                obj.insert("action".into(), json!("search"));
                obj.insert("query".into(), json!(query));
            }
            "search"
        }
        DurableAction::Compact => {
            merge_action(request, "compact");
            "compact"
        }
        DurableAction::Fork => {
            merge_action(request, "fork");
            "fork"
        }
        DurableAction::Handoff => {
            merge_action(request, "handoff");
            "handoff"
        }
        DurableAction::DocPut { kind } => {
            if let Some(obj) = request.as_object_mut() {
                obj.insert("action".into(), json!("doc_put"));
                obj.insert("kind".into(), json!(kind));
            }
            "doc_put"
        }
        DurableAction::DocGet { kind } => {
            if let Some(obj) = request.as_object_mut() {
                obj.insert("action".into(), json!("doc_get"));
                obj.insert("kind".into(), json!(kind));
            }
            "doc_get"
        }
        DurableAction::TaskStart => {
            merge_action(request, "task_start");
            "task_start"
        }
        DurableAction::TaskCheckpoint => {
            merge_action(request, "task_checkpoint");
            "task_checkpoint"
        }
        DurableAction::TaskResume => {
            merge_action(request, "task_resume");
            "task_resume"
        }
        DurableAction::TaskFinish => {
            merge_action(request, "task_finish");
            "task_finish"
        }
    };

    Ok(action_name)
}

/// Set the action; an `action` key from stdin never replaces the typed one.
fn merge_action(request: &mut Value, action: &str) {
    if let Some(obj) = request.as_object_mut() {
        obj.insert("action".into(), json!(action));
    }
}

fn read_stdin() -> Result<String, String> {
    let mut buf = String::new();
    std::io::stdin()
        .read_to_string(&mut buf)
        .map_err(|e| e.to_string())?;
    Ok(buf)
}

fn chrono_stamp() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Command-line form of `ax durable`, mapped onto [`DurableArgs`].
#[derive(clap::Subcommand)]
pub enum DurableCliAction {
    Append {
        #[arg(long)]
        session: String,
        #[arg(long)]
        kind: String,
        #[arg(long)]
        path: Option<String>,
        #[arg(long = "body-stdin", action = clap::ArgAction::SetTrue)]
        body_stdin: bool,
        #[arg(long)]
        json: bool,
    },
    Read {
        #[arg(long)]
        session: String,
        #[arg(long)]
        path: Option<String>,
        /// First entry to show (0 is the first); without --offset and --limit all entries are shown
        #[arg(long)]
        offset: Option<u64>,
        /// Most entries to show
        #[arg(long)]
        limit: Option<u64>,
        #[arg(long)]
        json: bool,
    },
    Search {
        #[arg(long)]
        session: String,
        #[arg(long)]
        query: String,
        #[arg(long)]
        path: Option<String>,
        #[arg(long)]
        json: bool,
    },
    Compact {
        #[arg(long)]
        session: String,
        #[arg(long)]
        path: Option<String>,
        #[arg(long = "summary-stdin", action = clap::ArgAction::SetTrue)]
        summary_stdin: bool,
        #[arg(long)]
        json: bool,
    },
    #[command(name = "task-start")]
    TaskStart {
        #[arg(long)]
        session: String,
        #[arg(long)]
        path: Option<String>,
        #[arg(long = "input-stdin", action = clap::ArgAction::SetTrue)]
        input_stdin: bool,
        #[arg(long)]
        json: bool,
    },
    #[command(name = "task-checkpoint")]
    TaskCheckpoint {
        #[arg(long)]
        session: String,
        #[arg(long)]
        path: Option<String>,
        #[arg(long = "input-stdin", action = clap::ArgAction::SetTrue)]
        input_stdin: bool,
        #[arg(long)]
        json: bool,
    },
    #[command(name = "task-resume")]
    TaskResume {
        #[arg(long)]
        session: String,
        #[arg(long)]
        path: Option<String>,
        #[arg(long)]
        json: bool,
    },
    #[command(name = "task-finish")]
    TaskFinish {
        #[arg(long)]
        session: String,
        #[arg(long)]
        path: Option<String>,
        #[arg(long = "input-stdin", action = clap::ArgAction::SetTrue)]
        input_stdin: bool,
        #[arg(long)]
        json: bool,
    },
    Fork {
        #[arg(long)]
        session: String,
        #[arg(long)]
        path: Option<String>,
        #[arg(long = "input-stdin", action = clap::ArgAction::SetTrue)]
        input_stdin: bool,
        #[arg(long)]
        json: bool,
    },
    Handoff {
        #[arg(long)]
        session: String,
        #[arg(long)]
        path: Option<String>,
        #[arg(long = "input-stdin", action = clap::ArgAction::SetTrue)]
        input_stdin: bool,
        #[arg(long)]
        json: bool,
    },
    #[command(name = "doc-put")]
    DocPut {
        #[arg(long)]
        session: String,
        #[arg(long)]
        kind: String,
        #[arg(long)]
        path: Option<String>,
        #[arg(long = "body-stdin", action = clap::ArgAction::SetTrue)]
        body_stdin: bool,
        #[arg(long)]
        json: bool,
    },
    #[command(name = "doc-get")]
    DocGet {
        #[arg(long)]
        session: String,
        #[arg(long)]
        kind: String,
        #[arg(long)]
        path: Option<String>,
        #[arg(long)]
        json: bool,
    },
}

impl From<DurableCliAction> for DurableArgs {
    fn from(action: DurableCliAction) -> Self {
        match action {
            DurableCliAction::Append {
                session,
                kind,
                path,
                body_stdin,
                json,
            } => DurableArgs {
                action: DurableAction::Append { kind },
                session,
                path,
                body_stdin,
                input_stdin: false,
                json,
            },
            DurableCliAction::Read {
                session,
                path,
                offset,
                limit,
                json,
            } => DurableArgs {
                action: DurableAction::Read { offset, limit },
                session,
                path,
                body_stdin: false,
                input_stdin: false,
                json,
            },
            DurableCliAction::Search {
                session,
                query,
                path,
                json,
            } => DurableArgs {
                action: DurableAction::Search { query },
                session,
                path,
                body_stdin: false,
                input_stdin: false,
                json,
            },
            DurableCliAction::Compact {
                session,
                path,
                summary_stdin,
                json,
            } => DurableArgs {
                action: DurableAction::Compact,
                session,
                path,
                body_stdin: summary_stdin,
                input_stdin: false,
                json,
            },
            DurableCliAction::TaskStart {
                session,
                path,
                input_stdin,
                json,
            } => DurableArgs {
                action: DurableAction::TaskStart,
                session,
                path,
                body_stdin: false,
                input_stdin,
                json,
            },
            DurableCliAction::TaskCheckpoint {
                session,
                path,
                input_stdin,
                json,
            } => DurableArgs {
                action: DurableAction::TaskCheckpoint,
                session,
                path,
                body_stdin: false,
                input_stdin,
                json,
            },
            DurableCliAction::TaskResume {
                session,
                path,
                json,
            } => DurableArgs {
                action: DurableAction::TaskResume,
                session,
                path,
                body_stdin: false,
                input_stdin: false,
                json,
            },
            DurableCliAction::TaskFinish {
                session,
                path,
                input_stdin,
                json,
            } => DurableArgs {
                action: DurableAction::TaskFinish,
                session,
                path,
                body_stdin: false,
                input_stdin,
                json,
            },
            DurableCliAction::Fork {
                session,
                path,
                input_stdin,
                json,
            } => DurableArgs {
                action: DurableAction::Fork,
                session,
                path,
                body_stdin: false,
                input_stdin,
                json,
            },
            DurableCliAction::Handoff {
                session,
                path,
                input_stdin,
                json,
            } => DurableArgs {
                action: DurableAction::Handoff,
                session,
                path,
                body_stdin: false,
                input_stdin,
                json,
            },
            DurableCliAction::DocPut {
                session,
                kind,
                path,
                body_stdin,
                json,
            } => DurableArgs {
                action: DurableAction::DocPut { kind },
                session,
                path,
                body_stdin,
                input_stdin: false,
                json,
            },
            DurableCliAction::DocGet {
                session,
                kind,
                path,
                json,
            } => DurableArgs {
                action: DurableAction::DocGet { kind },
                session,
                path,
                body_stdin: false,
                input_stdin: false,
                json,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_typed_subcommand_wins_over_an_action_in_stdin() {
        let actions = [
            DurableAction::Append {
                kind: "user".into(),
            },
            DurableAction::Read {
                offset: None,
                limit: None,
            },
            DurableAction::Compact,
            DurableAction::Fork,
            DurableAction::Handoff,
            DurableAction::TaskStart,
            DurableAction::TaskCheckpoint,
            DurableAction::TaskResume,
            DurableAction::TaskFinish,
        ];
        for action in actions {
            let mut request = json!({"action": "compact", "body": "kept"});
            if matches!(action, DurableAction::Compact) {
                request["action"] = json!("read");
            }
            let name = apply_action(&action, &mut request).unwrap();
            assert_eq!(request["action"], json!(name), "{action:?}");
            assert_eq!(request["body"], json!("kept"));
        }
    }

    #[test]
    fn a_stdin_payload_that_is_not_an_object_is_refused() {
        for payload in [json!([1, 2]), json!("text"), json!(3)] {
            let mut request = payload.clone();
            assert!(
                apply_action(
                    &DurableAction::Read {
                        offset: None,
                        limit: None,
                    },
                    &mut request
                )
                .is_err(),
                "{payload}"
            );
        }
    }
}
