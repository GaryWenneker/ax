//! `ax session` — working context (same engine as `ax_session` MCP).

use std::io::Read;

use serde_json::{json, Value};

use crate::commands::preflight::invoke_shared_tool;
use crate::commands::resolve_project_root;

#[derive(Debug, Clone)]
pub enum SessionAction {
    Start,
    Get,
    Add,
    Update,
    Compact,
    Fork,
    Handoff,
    Resume,
    End,
}

pub struct SessionArgs {
    pub action: SessionAction,
    pub session: Option<String>,
    pub path: Option<String>,
    pub input_stdin: bool,
    pub json: bool,
    /// What `ax session start` records about the session (optional).
    pub meta: SessionMeta,
}

/// Optional facts about a session, recorded in the session registry when it starts.
#[derive(Debug, Clone, Default)]
pub struct SessionMeta {
    pub agent: Option<String>,
    pub external_chat_id: Option<String>,
    pub title: Option<String>,
    pub parent_session_id: Option<String>,
    /// `ax session resume --turn`: the recorded turn to resume at.
    pub turn: Option<String>,
}

pub async fn run(args: SessionArgs) -> Result<(), String> {
    let root = resolve_project_root(args.path);
    let session = match (&args.action, &args.session) {
        (SessionAction::Start, None) => mint_session_id(),
        (_, Some(id)) => id.clone(),
        // Without --session: the CLI session this project is working in
        // (AX_SESSION, the hook's turn, or the current CLI session).
        (_, None) => ax_usage::cli_session::resolve(&root, None).await.session_id,
    };

    // Only `start` may name a session that does not exist yet; every other
    // action works on a session this project holds.
    if !matches!(args.action, SessionAction::Start) {
        ax_usage::cli_session::require_known(&root, args.session.as_deref()).await?;
    }

    let mut params = if args.input_stdin {
        parse_stdin_json()?
    } else {
        json!({})
    };
    apply_action(&args.action, &session, &mut params)?;
    if let Some(turn) = &args.meta.turn {
        params["turnId"] = json!(turn);
    }

    // Register first, from the CLI: the session is listed and found from now on,
    // with or without an objective, notes or turns. End and resume go through the
    // registry's lifecycle (ax_session end|resume) and never delete notes.
    ax_usage::checked_session_id(&session)?;
    ax_usage::register_session(
        &root,
        ax_usage::RegisterSession {
            session_id: session.clone(),
            source: "cli".into(),
            agent: args.meta.agent.clone().or_else(ax_usage::detect_cli_agent),
            external_chat_id: args.meta.external_chat_id.clone(),
            title: args.meta.title.clone(),
            parent_session_id: args.meta.parent_session_id.clone(),
            ..ax_usage::RegisterSession::default()
        },
    )
    .await?;

    // From now on this is the project's current CLI session: later commands
    // without --session (`ax preflight`, `ax explore`, ...) log under it. An
    // ended session is forgotten, so the next command starts a new one.
    match args.action {
        SessionAction::End => {
            // A turn still open in the ending session is finished, so its memory exists.
            crate::commands::turn_cmd::finish_open_cli_turn(&root, &session).await;
            ax_usage::cli_session::forget(&root, &session)
        }
        _ => ax_usage::cli_session::bind(&root, &session, "flag"),
    }

    // Ensure durable scope exists for this session.
    let _ = ax_usage::durable_project_apply(&root, &session, &json!({"action": "read"})).await;

    let result = invoke_shared_tool(&root, "ax_session", params).await?;
    let _ = ax_usage::record_activity(
        &root,
        ax_usage::ActivityRecord {
            idempotency_key: format!("cli.session.{:?}:{session}", args.action),
            source: Some(ax_usage::ActivitySource::Cli),
            session_id: Some(session.clone()),
            operation: format!("session.{:?}", args.action).to_ascii_lowercase(),
            status: Some(ax_usage::ActivityStatus::Success),
            summary: format!("ax session {:?}", args.action),
            ..ax_usage::ActivityRecord::default()
        },
    )
    .await;

    let out = json!({
        "session": session,
        "result": result,
    });
    if args.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?
        );
    } else {
        println!("session={session}");
        println!("{}", ax_mcp::format_tool_result(&result));
    }
    Ok(())
}

fn mint_session_id() -> String {
    format!("axs_{}", &uuid_lite()[..16])
}

fn uuid_lite() -> String {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    use std::time::{SystemTime, UNIX_EPOCH};
    let mut h = DefaultHasher::new();
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
        .hash(&mut h);
    std::process::id().hash(&mut h);
    format!("{:016x}{:016x}", h.finish(), h.finish().rotate_left(7))
}

/// Put the session id and the typed subcommand's action into the request.
fn apply_action(action: &SessionAction, session: &str, params: &mut Value) -> Result<(), String> {
    let Some(obj) = params.as_object_mut() else {
        return Err("stdin JSON must be an object".into());
    };
    obj.insert("session".into(), json!(session));
    let action = match action {
        SessionAction::Start | SessionAction::Get => "get",
        SessionAction::Resume => "resume",
        SessionAction::Add => "add",
        SessionAction::Update => "update",
        SessionAction::Compact => "compact",
        SessionAction::Fork => "fork",
        SessionAction::Handoff => "handoff",
        // Ending completes the session; it keeps notes, turns and memories.
        SessionAction::End => "end",
    };
    // An `action` key from stdin never replaces the typed subcommand.
    obj.insert("action".into(), json!(action));
    Ok(())
}

fn parse_stdin_json() -> Result<Value, String> {
    let mut buf = String::new();
    std::io::stdin()
        .read_to_string(&mut buf)
        .map_err(|e| e.to_string())?;
    if buf.trim().is_empty() {
        return Ok(json!({}));
    }
    serde_json::from_str(&buf).map_err(|e| format!("stdin JSON: {e}"))
}

/// Command-line form of `ax session`, mapped onto [`SessionArgs`].
#[derive(clap::Subcommand)]
pub enum SessionCliAction {
    /// Create a session and register it (an objective is optional), or print an existing one
    Start {
        #[arg(long)]
        session: Option<String>,
        #[arg(long)]
        path: Option<String>,
        #[arg(long)]
        json: bool,
        /// The agent that owns the session (claude, cursor, codex, ...)
        #[arg(long)]
        agent: Option<String>,
        /// The agent's own chat id, kept beside the ax session id
        #[arg(long = "external-chat")]
        external_chat: Option<String>,
        /// A title; without one, the first turn's prompt becomes the title
        #[arg(long)]
        title: Option<String>,
        /// The session this one continues
        #[arg(long)]
        parent: Option<String>,
    },
    Get {
        #[arg(long)]
        session: Option<String>,
        #[arg(long)]
        path: Option<String>,
        #[arg(long)]
        json: bool,
    },
    Add {
        #[arg(long)]
        session: Option<String>,
        #[arg(long)]
        path: Option<String>,
        #[arg(long = "input-stdin", action = clap::ArgAction::SetTrue)]
        input_stdin: bool,
        #[arg(long)]
        json: bool,
    },
    Update {
        #[arg(long)]
        session: Option<String>,
        #[arg(long)]
        path: Option<String>,
        #[arg(long = "input-stdin", action = clap::ArgAction::SetTrue)]
        input_stdin: bool,
        #[arg(long)]
        json: bool,
    },
    Compact {
        #[arg(long)]
        session: Option<String>,
        #[arg(long)]
        path: Option<String>,
        #[arg(long = "input-stdin", action = clap::ArgAction::SetTrue)]
        input_stdin: bool,
        #[arg(long)]
        json: bool,
    },
    Fork {
        #[arg(long)]
        session: Option<String>,
        #[arg(long)]
        path: Option<String>,
        #[arg(long)]
        json: bool,
    },
    Handoff {
        #[arg(long)]
        session: Option<String>,
        #[arg(long)]
        path: Option<String>,
        #[arg(long = "input-stdin", action = clap::ArgAction::SetTrue)]
        input_stdin: bool,
        #[arg(long)]
        json: bool,
    },
    Resume {
        #[arg(long)]
        session: Option<String>,
        /// Resume at this recorded turn of the session; another turn id is refused
        #[arg(long)]
        turn: Option<String>,
        #[arg(long)]
        path: Option<String>,
        #[arg(long)]
        json: bool,
    },
    End {
        #[arg(long)]
        session: Option<String>,
        #[arg(long)]
        path: Option<String>,
        #[arg(long)]
        json: bool,
    },
}

impl From<SessionCliAction> for SessionArgs {
    fn from(action: SessionCliAction) -> Self {
        match action {
            SessionCliAction::Start {
                session,
                path,
                json,
                agent,
                external_chat,
                title,
                parent,
            } => SessionArgs {
                action: SessionAction::Start,
                session,
                path,
                input_stdin: false,
                json,
                meta: SessionMeta {
                    agent,
                    external_chat_id: external_chat,
                    title,
                    parent_session_id: parent,
                    turn: None,
                },
            },
            SessionCliAction::Get {
                session,
                path,
                json,
            } => SessionArgs {
                action: SessionAction::Get,
                session,
                path,
                input_stdin: false,
                json,
                meta: SessionMeta::default(),
            },
            SessionCliAction::Add {
                session,
                path,
                input_stdin,
                json,
            } => SessionArgs {
                action: SessionAction::Add,
                session,
                path,
                input_stdin,
                json,
                meta: SessionMeta::default(),
            },
            SessionCliAction::Update {
                session,
                path,
                input_stdin,
                json,
            } => SessionArgs {
                action: SessionAction::Update,
                session,
                path,
                input_stdin,
                json,
                meta: SessionMeta::default(),
            },
            SessionCliAction::Compact {
                session,
                path,
                input_stdin,
                json,
            } => SessionArgs {
                action: SessionAction::Compact,
                session,
                path,
                input_stdin,
                json,
                meta: SessionMeta::default(),
            },
            SessionCliAction::Fork {
                session,
                path,
                json,
            } => SessionArgs {
                action: SessionAction::Fork,
                session,
                path,
                input_stdin: false,
                json,
                meta: SessionMeta::default(),
            },
            SessionCliAction::Handoff {
                session,
                path,
                input_stdin,
                json,
            } => SessionArgs {
                action: SessionAction::Handoff,
                session,
                path,
                input_stdin,
                json,
                meta: SessionMeta::default(),
            },
            SessionCliAction::Resume {
                session,
                turn,
                path,
                json,
            } => SessionArgs {
                action: SessionAction::Resume,
                session,
                path,
                input_stdin: false,
                json,
                meta: SessionMeta {
                    turn,
                    ..SessionMeta::default()
                },
            },
            SessionCliAction::End {
                session,
                path,
                json,
            } => SessionArgs {
                action: SessionAction::End,
                session,
                path,
                input_stdin: false,
                json,
                meta: SessionMeta::default(),
            },
        }
    }
}

#[cfg(test)]
mod action_tests {
    use super::*;

    #[test]
    fn get_never_turns_into_clear_from_stdin() {
        let mut params = json!({"action": "clear", "note": "kept"});
        apply_action(&SessionAction::Get, "s1", &mut params).unwrap();
        assert_eq!(params["action"], json!("get"));
        assert_eq!(params["session"], json!("s1"));
        assert_eq!(params["note"], json!("kept"));
    }

    #[test]
    fn end_completes_and_never_clears_the_notes() {
        let mut params = json!({});
        apply_action(&SessionAction::End, "s1", &mut params).unwrap();
        assert_eq!(params["action"], json!("end"));
        apply_action(&SessionAction::Resume, "s1", &mut params).unwrap();
        assert_eq!(params["action"], json!("resume"));
    }

    #[test]
    fn a_stdin_payload_that_is_not_an_object_is_refused() {
        let mut params = json!(["clear"]);
        assert!(apply_action(&SessionAction::Get, "s1", &mut params).is_err());
    }
}
