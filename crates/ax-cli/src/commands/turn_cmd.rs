//! `ax turn` — explicit agent turn lifecycle (no IDE hooks required).

use std::io::Read;

use serde_json::{json, Value};

use crate::commands::preflight::invoke_shared_tool;
use crate::commands::resolve_project_root;

#[derive(Debug, Clone)]
pub enum TurnAction {
    Begin,
    Event,
    Checkpoint,
    Finish,
    Fail,
    Status,
}

pub struct TurnArgs {
    pub action: TurnAction,
    /// `--session`; without it, the project's CLI session (see `ax_usage::cli_session`).
    pub session: Option<String>,
    pub turn: Option<String>,
    pub path: Option<String>,
    pub prompt_stdin: bool,
    pub input_stdin: bool,
    pub outcome_stdin: bool,
    pub reason_stdin: bool,
    pub agent: Option<String>,
    /// `ax turn finish --used`: the preflight blocks this turn used, as
    /// feedback for the relevance gate (`rule:<id>,skill:<name>,…`).
    pub used: Option<String>,
    /// `ax turn begin --no-preflight`: record the turn only. A hook whose agent
    /// never reads the preflight answer saves a full preflight per prompt.
    pub no_preflight: bool,
    pub json: bool,
}

pub async fn run(mut args: TurnArgs) -> Result<(), String> {
    let root = resolve_project_root(args.path.clone());
    // Bind to the named session, else AX_SESSION / the current CLI session / a new
    // one; registered either way. Without --turn, the turn `ax turn begin` opened.
    // A `--session` nobody issued is refused before anything is bound or logged
    // under it, so a mistyped id never becomes a session.
    // A hook names its agent: `ax turn begin --session <chat> --agent <name>`
    // starts that chat's session when it is new (hooks written before
    // 2026.8 rely on it). Without --agent an unknown id is still refused.
    let hook_begin = matches!(args.action, TurnAction::Begin) && args.agent.is_some();
    if hook_begin {
        // The id is taken as given.
    } else if let Err(error) =
        ax_usage::cli_session::require_known(&root, args.session.as_deref()).await
    {
        return Err(match args.action {
            TurnAction::Status => format!("turn not found: {error}"),
            _ => error,
        });
    }
    let binding = ax_usage::cli_session::resolve(&root, args.session.as_deref()).await;
    let session = binding.session_id.clone();
    if args.turn.is_none() && !matches!(args.action, TurnAction::Begin | TurnAction::Status) {
        args.turn = ax_usage::cli_session::open_cli_turn(&root, &session);
    }
    match args.action {
        TurnAction::Begin => {
            let prompt = if args.prompt_stdin {
                read_stdin()?
            } else {
                String::new()
            };
            let agent = args.agent.clone().or_else(ax_usage::detect_cli_agent);
            let snap = begin_cli_turn(&root, &binding, &prompt, agent.as_deref(), true).await?;

            if args.no_preflight {
                return print_json_or(
                    args.json,
                    &json!({
                        "turnId": snap.turn_id,
                        "sessionId": snap.session_id,
                        "state": "open",
                        "preflight": Value::Null,
                    }),
                    &format!(
                        "turn={} session={} state=open",
                        snap.turn_id, snap.session_id
                    ),
                );
            }

            // Shared preflight after turn begin.
            let preflight = invoke_shared_tool(
                &root,
                "ax_preflight",
                json!({
                    "prompt": prompt,
                    "session": session,
                }),
            )
            .await
            .unwrap_or_else(|e| json!({"error": e}));

            let _ = ax_usage::record_activity(
                &root,
                ax_usage::ActivityRecord {
                    idempotency_key: format!("cli.context.loaded:{}", snap.turn_id),
                    source: Some(ax_usage::ActivitySource::Cli),
                    session_id: Some(session.clone()),
                    turn_id: Some(snap.turn_id.clone()),
                    operation: "context.loaded".into(),
                    status: Some(ax_usage::ActivityStatus::Success),
                    summary: "preflight after turn begin".into(),
                    ..ax_usage::ActivityRecord::default()
                },
            )
            .await;

            print_json_or(
                args.json,
                &json!({
                    "turnId": snap.turn_id,
                    "sessionId": snap.session_id,
                    "state": "open",
                    "preflight": preflight,
                }),
                &format!(
                    "turn={} session={} state=open",
                    snap.turn_id, snap.session_id
                ),
            )?;
        }
        TurnAction::Event => {
            let turn_id = require_turn(&args)?;
            let input = parse_event_input(args.input_stdin)?;
            let snap = ax_usage::turn_event(&root, &session, &turn_id, input).await?;
            print_json_or(
                args.json,
                &serde_json::to_value(&snap).map_err(|e| e.to_string())?,
                &format!("turn={} events={}", snap.turn_id, snap.events.len()),
            )?;
        }
        TurnAction::Checkpoint => {
            let turn_id = require_turn(&args)?;
            let note = if args.input_stdin {
                read_stdin()?
            } else {
                String::new()
            };
            let snap = ax_usage::turn_checkpoint(&root, &session, &turn_id, &note).await?;
            print_json_or(
                args.json,
                &serde_json::to_value(&snap).map_err(|e| e.to_string())?,
                &format!("turn={} checkpointed", snap.turn_id),
            )?;
        }
        TurnAction::Finish => {
            let turn_id = require_turn(&args)?;
            let finish = parse_finish_input(args.outcome_stdin || args.input_stdin)?;
            let receipt = {
                let _spinner = crate::ui::SpinnerGuard::new("writing the turn memory", false);
                let ax = ax_core::Ax::open(&root).await.map_err(|e| e.to_string())?;
                ax_usage::turn_finish(&root, ax.db_pool(), &session, &turn_id, finish).await?
            };
            clear_open_turn(&root, &session, &turn_id);
            if let Some(used) = args.used.as_deref() {
                let used: Vec<String> = used
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from)
                    .collect();
                ax_mcp::preflight_gate::record_feedback(&root, &[], &used);
                // Preflight quality reads `used` from the call log.
                if let Err(e) = ax_usage::preflight_quality::record_turn_feedback(
                    &root, &session, &turn_id, &used,
                )
                .await
                {
                    eprintln!("warning: --used was not logged: {e}");
                }
            }
            print_json_or(
                args.json,
                &serde_json::to_value(&receipt).map_err(|e| e.to_string())?,
                &format!(
                    "turn={} finished memory={:?} idempotent={}",
                    receipt.turn_id, receipt.memory_id, receipt.idempotent
                ),
            )?;
            for warning in &receipt.warnings {
                eprintln!("warning: {warning}");
            }
        }
        TurnAction::Fail => {
            let turn_id = require_turn(&args)?;
            let reason = if args.reason_stdin || args.input_stdin {
                read_stdin()?
            } else {
                "failed".into()
            };
            let snap = ax_usage::turn_fail(&root, &session, &turn_id, &reason).await?;
            clear_open_turn(&root, &session, &turn_id);
            print_json_or(
                args.json,
                &serde_json::to_value(&snap).map_err(|e| e.to_string())?,
                &format!("turn={} failed", snap.turn_id),
            )?;
        }
        TurnAction::Status => {
            let status = ax_usage::turn_status(&root, &session, args.turn.as_deref())?;
            print_json_or(args.json, &status, &status.to_string())?;
        }
    }
    Ok(())
}

fn require_turn(args: &TurnArgs) -> Result<String, String> {
    args.turn
        .clone()
        .ok_or_else(|| "--turn <id> is required (no open turn: run ax turn begin first)".into())
}

/// Outcome recorded on a turn ax closes itself because no `ax turn finish` came.
const AUTO_CLOSED: &str =
    "Closed by ax: the next turn began (or the session ended) without `ax turn finish`.";

/// Whether `ax preflight` opens and closes CLI turns itself (`AX_CLI_AUTO_TURN=0` turns it off).
pub(crate) fn auto_turn_enabled() -> bool {
    !matches!(
        std::env::var("AX_CLI_AUTO_TURN")
            .ok()
            .as_deref()
            .map(str::trim),
        Some("0" | "false" | "off" | "no")
    )
}

/// Open a CLI turn for `prompt` in the binding's session. A turn still open for the
/// same prompt is reused; a turn still open for another prompt (or left open by an
/// idle session) is finished first, so every turn ends with its memory written.
///
/// `explicit` is `ax turn begin`: it reuses a turn ax opened itself for the same
/// prompt (preflight came first), and after that every begin is a new turn, so
/// two begins with the same request never share a turn id.
pub(crate) async fn begin_cli_turn(
    root: &std::path::Path,
    binding: &ax_usage::CliBinding,
    prompt: &str,
    agent: Option<&str>,
    explicit: bool,
) -> Result<ax_usage::TurnSnapshot, String> {
    let session = binding.session_id.as_str();
    if let Some((old_session, old_turn)) = &binding.previous_open_turn {
        auto_finish(root, old_session, old_turn).await;
    }
    if let Some(open) = ax_usage::cli_session::open_cli_turn(root, session) {
        let reusable = !explicit
            || prompt.trim().is_empty()
            || ax_usage::cli_session::open_turn_is_auto(root, session);
        let snap = ax_usage::turn_status(root, session, Some(&open))
            .ok()
            .and_then(|v| serde_json::from_value::<ax_usage::TurnSnapshot>(v).ok());
        match snap {
            Some(snap)
                if reusable
                    && snap.state == ax_usage::TurnState::Open
                    && (prompt.trim().is_empty() || snap.prompt.trim() == prompt.trim()) =>
            {
                if explicit {
                    // From here on the turn is the caller's own.
                    ax_usage::cli_session::set_open_turn(root, session, Some(&snap.turn_id));
                }
                return Ok(snap);
            }
            Some(snap) if snap.state == ax_usage::TurnState::Open => {
                auto_finish(root, session, &open).await;
            }
            _ => ax_usage::cli_session::set_open_turn(root, session, None),
        }
    }
    let snap = ax_usage::turn_begin(root, session, prompt, agent).await?;
    ax_usage::cli_session::set_open_turn_by(root, session, Some(&snap.turn_id), !explicit);
    Ok(snap)
}

/// Finish the open CLI turn of `session` (if any), e.g. before `ax session end`.
pub(crate) async fn finish_open_cli_turn(root: &std::path::Path, session: &str) {
    if let Some(open) = ax_usage::cli_session::open_cli_turn(root, session) {
        auto_finish(root, session, &open).await;
    }
}

/// Finish a turn nobody finished, writing its turn memory. Never fails the caller.
/// What an unfinished turn is closed with: that ax closed it, and its last checkpoint, so
/// the next preflight can resume from there. A checkpoint is stored redacted already.
fn auto_closed_outcome(root: &std::path::Path, session: &str, turn_id: &str) -> String {
    let status = ax_usage::turn_status(root, session, Some(turn_id)).unwrap_or_default();
    let last = status["events"]
        .as_array()
        .into_iter()
        .flatten()
        .rev()
        .find(|event| event["kind"] == "checkpoint")
        .and_then(|event| event["body"].as_str())
        .map(|body| body.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|body| !body.is_empty());
    match last {
        Some(last) => format!("{AUTO_CLOSED} {}{last}", ax_memory::intel::LAST_CHECKPOINT),
        None => AUTO_CLOSED.into(),
    }
}

async fn auto_finish(root: &std::path::Path, session: &str, turn_id: &str) {
    let _spinner = crate::ui::SpinnerGuard::new("closing the previous turn", false);
    let finished = match ax_core::Ax::open(root).await {
        Ok(ax) => ax_usage::turn_finish(
            root,
            ax.db_pool(),
            session,
            turn_id,
            ax_usage::TurnFinishInput {
                outcome: auto_closed_outcome(root, session, turn_id),
                ..ax_usage::TurnFinishInput::default()
            },
        )
        .await
        .map(|_| ()),
        Err(e) => Err(e.to_string()),
    };
    if let Err(error) = finished {
        ax_usage::log_cli(
            Some(root),
            format!("turn {turn_id} not auto-finished ({error})"),
        );
    }
    clear_open_turn(root, session, turn_id);
}

/// The CLI turn is no longer open once it finished or failed.
fn clear_open_turn(root: &std::path::Path, session: &str, turn_id: &str) {
    if ax_usage::cli_session::open_cli_turn(root, session).as_deref() == Some(turn_id) {
        ax_usage::cli_session::set_open_turn(root, session, None);
    }
}

fn parse_event_input(from_stdin: bool) -> Result<ax_usage::TurnEventInput, String> {
    if !from_stdin {
        return Ok(ax_usage::TurnEventInput::default());
    }
    let raw = read_stdin()?;
    if let Ok(v) = serde_json::from_str::<Value>(&raw) {
        Ok(ax_usage::TurnEventInput {
            kind: v
                .get("kind")
                .and_then(|x| x.as_str())
                .unwrap_or("note")
                .to_string(),
            body: v
                .get("body")
                .and_then(|x| x.as_str())
                .unwrap_or(raw.as_str())
                .to_string(),
            files: string_array(v.get("files")),
            symbols: string_array(v.get("symbols")),
            decisions: string_array(v.get("decisions")),
        })
    } else {
        Ok(ax_usage::TurnEventInput {
            kind: "note".into(),
            body: raw,
            ..ax_usage::TurnEventInput::default()
        })
    }
}

fn parse_finish_input(from_stdin: bool) -> Result<ax_usage::TurnFinishInput, String> {
    if !from_stdin {
        return Ok(ax_usage::TurnFinishInput::default());
    }
    let raw = read_stdin()?;
    if let Ok(v) = serde_json::from_str::<Value>(&raw) {
        let semantic = v
            .get("memories")
            .and_then(|m| m.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|item| {
                        Some(ax_usage::SemanticMemoryInput {
                            kind: item.get("kind")?.as_str()?.to_string(),
                            title: item
                                .get("title")
                                .and_then(|t| t.as_str())
                                .unwrap_or("")
                                .to_string(),
                            body: item.get("body")?.as_str()?.to_string(),
                            files: string_array(item.get("files")),
                            tags: string_array(item.get("tags")),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(ax_usage::TurnFinishInput {
            outcome: v
                .get("outcome")
                .and_then(|o| o.as_str())
                .unwrap_or(raw.as_str())
                .to_string(),
            decisions: string_array(v.get("decisions")),
            open_questions: string_array(v.get("openQuestions")),
            semantic_memories: semantic,
            // The spec, plan and step the agent names, and for one that did
            // not work in this checkout its branch, files and commits.
            reported: ax_usage::ReportedWork::from_json(&v),
        })
    } else {
        Ok(ax_usage::TurnFinishInput {
            outcome: raw,
            ..ax_usage::TurnFinishInput::default()
        })
    }
}

fn string_array(v: Option<&Value>) -> Vec<String> {
    v.and_then(|x| x.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|i| i.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

fn print_json_or(json_mode: bool, value: &Value, plain: &str) -> Result<(), String> {
    if json_mode {
        println!(
            "{}",
            serde_json::to_string_pretty(value).map_err(|e| e.to_string())?
        );
    } else {
        println!("{plain}");
    }
    Ok(())
}

fn read_stdin() -> Result<String, String> {
    let mut buf = String::new();
    std::io::stdin()
        .read_to_string(&mut buf)
        .map_err(|e| e.to_string())?;
    Ok(buf)
}

/// Command-line form of `ax turn`, mapped onto [`TurnArgs`].
#[derive(clap::Subcommand)]
pub enum TurnCliAction {
    Begin {
        #[arg(long)]
        session: Option<String>,
        #[arg(long)]
        path: Option<String>,
        #[arg(long = "prompt-stdin", action = clap::ArgAction::SetTrue)]
        prompt_stdin: bool,
        #[arg(long)]
        agent: Option<String>,
        /// Record the turn only, without the preflight (for hooks whose agent never reads it)
        #[arg(long = "no-preflight", alias = "record-only")]
        no_preflight: bool,
        #[arg(long)]
        json: bool,
    },
    Event {
        #[arg(long)]
        session: Option<String>,
        #[arg(long)]
        turn: Option<String>,
        #[arg(long)]
        path: Option<String>,
        #[arg(long = "input-stdin", action = clap::ArgAction::SetTrue)]
        input_stdin: bool,
        #[arg(long)]
        json: bool,
    },
    Checkpoint {
        #[arg(long)]
        session: Option<String>,
        #[arg(long)]
        turn: Option<String>,
        #[arg(long)]
        path: Option<String>,
        #[arg(long = "input-stdin", action = clap::ArgAction::SetTrue)]
        input_stdin: bool,
        #[arg(long)]
        json: bool,
    },
    Finish {
        #[arg(long)]
        session: Option<String>,
        #[arg(long)]
        turn: Option<String>,
        #[arg(long)]
        path: Option<String>,
        #[arg(long = "outcome-stdin", action = clap::ArgAction::SetTrue)]
        outcome_stdin: bool,
        #[arg(long = "input-stdin", action = clap::ArgAction::SetTrue)]
        input_stdin: bool,
        /// Preflight blocks this turn used, comma-separated (rule:<id>, skill:<name>, …): feedback for the relevance gate
        #[arg(long)]
        used: Option<String>,
        #[arg(long)]
        json: bool,
    },
    Fail {
        #[arg(long)]
        session: Option<String>,
        #[arg(long)]
        turn: Option<String>,
        #[arg(long)]
        path: Option<String>,
        #[arg(long = "reason-stdin", action = clap::ArgAction::SetTrue)]
        reason_stdin: bool,
        #[arg(long)]
        json: bool,
    },
    Status {
        #[arg(long)]
        session: Option<String>,
        #[arg(long)]
        turn: Option<String>,
        #[arg(long)]
        path: Option<String>,
        #[arg(long)]
        json: bool,
    },
}

impl From<TurnCliAction> for TurnArgs {
    fn from(action: TurnCliAction) -> Self {
        match action {
            TurnCliAction::Begin {
                session,
                path,
                prompt_stdin,
                agent,
                no_preflight,
                json,
            } => TurnArgs {
                action: TurnAction::Begin,
                session,
                turn: None,
                path,
                prompt_stdin,
                input_stdin: false,
                outcome_stdin: false,
                reason_stdin: false,
                agent,
                used: None,
                no_preflight,
                json,
            },
            TurnCliAction::Event {
                session,
                turn,
                path,
                input_stdin,
                json,
            } => TurnArgs {
                action: TurnAction::Event,
                session,
                turn,
                path,
                prompt_stdin: false,
                input_stdin,
                outcome_stdin: false,
                reason_stdin: false,
                agent: None,
                used: None,
                no_preflight: false,
                json,
            },
            TurnCliAction::Checkpoint {
                session,
                turn,
                path,
                input_stdin,
                json,
            } => TurnArgs {
                action: TurnAction::Checkpoint,
                session,
                turn,
                path,
                prompt_stdin: false,
                input_stdin,
                outcome_stdin: false,
                reason_stdin: false,
                agent: None,
                used: None,
                no_preflight: false,
                json,
            },
            TurnCliAction::Finish {
                session,
                turn,
                path,
                outcome_stdin,
                input_stdin,
                used,
                json,
            } => TurnArgs {
                action: TurnAction::Finish,
                session,
                turn,
                path,
                prompt_stdin: false,
                input_stdin,
                outcome_stdin,
                reason_stdin: false,
                agent: None,
                used,
                no_preflight: false,
                json,
            },
            TurnCliAction::Fail {
                session,
                turn,
                path,
                reason_stdin,
                json,
            } => TurnArgs {
                action: TurnAction::Fail,
                session,
                turn,
                path,
                prompt_stdin: false,
                input_stdin: false,
                outcome_stdin: false,
                reason_stdin,
                agent: None,
                used: None,
                no_preflight: false,
                json,
            },
            TurnCliAction::Status {
                session,
                turn,
                path,
                json,
            } => TurnArgs {
                action: TurnAction::Status,
                session,
                turn,
                path,
                prompt_stdin: false,
                input_stdin: false,
                outcome_stdin: false,
                reason_stdin: false,
                agent: None,
                used: None,
                no_preflight: false,
                json,
            },
        }
    }
}
