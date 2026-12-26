//! `ax artifact` and `ax intel`: the same actions and answers as MCP
//! `ax_artifact` and `ax_intel`.

use serde_json::{json, Value};

use crate::{ArtifactCommands, IntelCommands, TrackCommands};

fn stdin_text() -> Result<String, String> {
    let mut text = String::new();
    std::io::Read::read_to_string(&mut std::io::stdin(), &mut text).map_err(|e| e.to_string())?;
    Ok(text)
}

/// `dir` as given when it is absolute, else under the folder ax was called from.
fn absolute(dir: &std::path::Path) -> String {
    if dir.is_absolute() {
        dir.to_string_lossy().to_string()
    } else {
        std::env::current_dir()
            .unwrap_or_default()
            .join(dir)
            .to_string_lossy()
            .to_string()
    }
}

fn print(value: &Value, json: bool) {
    if json {
        println!("{value}");
    } else {
        println!("{}", value["text"].as_str().unwrap_or_default());
    }
}

/// `ax artifact …`
pub fn run_artifact(command: ArtifactCommands, json: bool) -> Result<(), String> {
    use ArtifactCommands as C;
    let root = super::resolve_project_root(None);
    let session = std::env::var("AX_SESSION").unwrap_or_default();
    let args = match command {
        C::List {
            topic,
            query,
            limit,
        } => {
            json!({ "action": "list", "topic": topic.unwrap_or_default(), "query": query.unwrap_or_default(), "limit": limit.unwrap_or(50) })
        }
        C::Show { slug, version } => json!({ "action": "get", "slug": slug, "version": version }),
        C::Create {
            title,
            kind,
            topic,
            body,
            slug,
            attach,
        } => {
            let body = match body {
                Some(b) => b,
                None => stdin_text()?,
            };
            let attachments: Vec<Value> = attach.iter().map(|p| json!({ "path": p })).collect();
            json!({ "action": "create", "title": title, "kind": kind.unwrap_or_default(), "topic": topic.unwrap_or_default(), "body": body, "slug": slug.unwrap_or_default(), "session": session, "attachments": attachments })
        }
        C::Update {
            slug,
            body,
            note,
            title,
            attach,
            remove_attachment,
        } => {
            // Only attachments change: the text stays, nothing is read from stdin.
            let files_only = !attach.is_empty() || !remove_attachment.is_empty();
            let body = match body {
                Some(b) => b,
                None if files_only => String::new(),
                None => stdin_text()?,
            };
            let attachments: Vec<Value> = attach.iter().map(|p| json!({ "path": p })).collect();
            json!({ "action": "update", "slug": slug, "body": body, "note": note.unwrap_or_default(), "title": title, "session": session, "attachments": attachments, "removeAttachments": remove_attachment })
        }
        C::Attachment {
            slug,
            name,
            version,
            out,
        } => {
            let args =
                json!({ "action": "attachment", "slug": slug, "name": name, "version": version });
            let mut value = ax_mcp::intel_tool::artifact_call(&root, &args)?;
            if let Some(out) = out {
                let from = value["path"].as_str().unwrap_or_default().to_string();
                std::fs::copy(&from, &out).map_err(|e| format!("could not write {out}: {e}"))?;
                value["text"] = json!(format!("Wrote {name} of {slug} to {out}."));
                value["written"] = json!(out);
            }
            print(&value, json);
            return Ok(());
        }
        C::Diff { slug, from, to } => {
            json!({ "action": "diff", "slug": slug, "from": from, "to": to })
        }
        C::Restore { slug, version } => {
            json!({ "action": "restore", "slug": slug, "version": version, "session": session })
        }
        C::Delete { slug } => json!({ "action": "delete", "slug": slug }),
        C::Search { query } => json!({ "action": "search", "query": query }),
    };
    let value = ax_mcp::intel_tool::artifact_call(&root, &args)?;
    print(&value, json);
    Ok(())
}

/// `ax intel …`
pub async fn run_intel(command: IntelCommands, json: bool) -> Result<(), String> {
    use IntelCommands as C;
    if let C::Summarize { path, quiet, limit } = &command {
        let root = super::resolve_project_root(path.clone());
        let done = ax_mcp::intel_tool::summarize_pending(&root, limit.unwrap_or(3))?;
        if !quiet {
            println!("Summarized {done} turn(s).");
        }
        return Ok(());
    }
    if let C::Promote { turn, path, quiet } = &command {
        let root = super::resolve_project_root(path.clone());
        let ax = ax_core::Ax::open(&root).await.ok();
        let turn = turn
            .as_deref()
            .and_then(|id| ax_mcp::topic_promote::TurnRef::kept(&root, id));
        let report =
            ax_mcp::topic_promote::promote(&root, ax.as_ref().map(|a| a.db_pool()), turn.as_ref())
                .await;
        if json {
            println!(
                "{}",
                serde_json::to_string_pretty(&report).unwrap_or_default()
            );
        } else if !quiet {
            print!("{}", report.text());
        }
        return Ok(());
    }
    let root = super::resolve_project_root(None);
    let (args, needs_db) = match command {
        C::Overview => (json!({ "action": "overview" }), false),
        C::Topic { topic } => (json!({ "action": "topic", "topic": topic }), true),
        C::Turns { query, limit } => (
            json!({ "action": "turns", "query": query.unwrap_or_default(), "limit": limit.unwrap_or(20) }),
            false,
        ),
        C::Earlier { prompt } => (json!({ "action": "earlier_work", "prompt": prompt }), true),
        C::Resume {
            branch,
            prompt,
            limit,
            session_id,
        } => {
            let mut args = json!({ "action": "resume", "branch": branch.unwrap_or_default(), "prompt": prompt.unwrap_or_default() });
            if let Some(id) = session_id {
                args["sessionId"] = json!(id);
            }
            // Without --limit the tool takes its own default: 5 sessions, or 6 turns of one.
            if let Some(limit) = limit {
                args["limit"] = json!(limit);
            }
            (args, true)
        }
        C::Features { limit } => (
            json!({ "action": "features", "limit": limit.unwrap_or(20) }),
            false,
        ),
        C::Feature { name } => (json!({ "action": "feature", "name": name }), true),
        C::Subject { prompt, stdin } => {
            let prompt = if stdin {
                stdin_text()?
            } else {
                prompt.unwrap_or_default()
            };
            (json!({ "action": "subject", "prompt": prompt }), true)
        }
        C::Asked { prompt, stdin } => {
            let prompt = if stdin {
                stdin_text()?
            } else {
                prompt.unwrap_or_default()
            };
            (json!({ "action": "asked", "prompt": prompt }), true)
        }
        C::Estimate { plan, stdin, limit } => {
            let plan = if stdin {
                stdin_text()?
            } else {
                plan.unwrap_or_default()
            };
            (
                json!({ "action": "estimate", "prompt": plan, "limit": limit.unwrap_or(5) }),
                false,
            )
        }
        C::RebuildPrepare {
            name,
            dir,
            no_worktrees,
        } => (
            json!({ "action": "rebuild_prepare", "name": name, "dir": absolute(&dir), "worktrees": !no_worktrees }),
            false,
        ),
        C::RebuildScore { dir } => (
            json!({ "action": "rebuild_score", "dir": absolute(&dir) }),
            false,
        ),
        C::Proposals { status, origin } => (
            json!({ "action": "proposals", "status": status.unwrap_or_else(|| "pending".into()), "origin": origin.unwrap_or_default() }),
            false,
        ),
        C::ScanSessions {
            vendor,
            dry_run,
            force,
            import_turns,
        } => (
            json!({ "action": "scan_sessions", "vendor": vendor.unwrap_or_default(), "dryRun": dry_run, "force": force, "importTurns": import_turns }),
            true,
        ),
        C::Accept { id } => (json!({ "action": "accept", "id": id }), true),
        C::Dismiss { id } => (json!({ "action": "dismiss", "id": id }), false),
        C::Dedupe { apply } => (json!({ "action": "dedupe", "apply": apply }), true),
        C::ImportHost { from, dir, dry_run } => (
            json!({ "action": "import_host", "from": from, "dir": dir, "dryRun": dry_run }),
            false,
        ),
        C::Summarize { .. } | C::Promote { .. } => unreachable!("handled above"),
    };
    let ax = if needs_db {
        ax_core::Ax::open(&root).await.ok()
    } else {
        None
    };
    let value =
        ax_mcp::intel_tool::intel_call(&root, ax.as_ref().map(|a| a.db_pool()), &args).await?;
    print(&value, json);
    Ok(())
}

/// `ax how`, `ax fix` and `ax restore`: one `ax_intel` action each, over what
/// the project kept of its turns' commands and edits. None of them writes.
pub async fn run_action(args: Value, json: bool) -> Result<(), String> {
    let root = super::resolve_project_root(None);
    let value = ax_mcp::intel_tool::intel_call(&root, None, &args).await?;
    print(&value, json);
    Ok(())
}

/// `ax track …`: the same actions and answers as MCP `ax_track`.
pub async fn run_track(
    command: TrackCommands,
    json: bool,
    session: Option<String>,
) -> Result<(), String> {
    use TrackCommands as C;
    let root = super::resolve_project_root(None);
    let session = session
        .or_else(|| std::env::var("AX_SESSION").ok())
        .filter(|s| !s.trim().is_empty());
    let args = match command {
        C::Get { key, max_age_min } => {
            json!({ "action": "get", "key": key, "maxAgeMin": max_age_min })
        }
        C::History { key, types, limit } => {
            json!({ "action": "history", "key": key, "types": types, "limit": limit })
        }
        C::List {
            kind,
            status,
            own,
            waiting_office_hours,
            older_than_min,
            limit,
        } => json!({
            "action": "list",
            "kind": kind,
            "status": status,
            "own": own.then_some(true),
            "waitingOfficeHours": waiting_office_hours,
            "olderThanMin": older_than_min,
            "limit": limit,
        }),
        C::Put {
            key,
            snapshot,
            fetched_utc,
        } => {
            let raw = match snapshot {
                Some(s) => s,
                None => stdin_text()?,
            };
            let snapshot: Value = serde_json::from_str(raw.trim())
                .map_err(|e| format!("the snapshot is no JSON object: {e}"))?;
            json!({ "action": "put", "key": key, "snapshot": snapshot, "fetchedUtc": fetched_utc })
        }
        C::Event {
            key,
            kind,
            channel,
            post_id,
            thread_id,
            commit,
            vote,
            reviewer,
            url,
            note,
            at,
        } => {
            let mut data = serde_json::Map::new();
            for (name, value) in [
                ("channel", channel),
                ("postId", post_id),
                ("threadId", thread_id),
                ("commit", commit),
                ("reviewer", reviewer),
                ("url", url),
                ("note", note),
                ("at", at),
            ] {
                if let Some(v) = value {
                    data.insert(name.into(), json!(v));
                }
            }
            if let Some(v) = vote {
                data.insert("vote".into(), json!(v));
            }
            json!({ "action": "event", "key": key, "type": kind, "data": data })
        }
    };
    let writer = ax_usage::tracker::Writer {
        session,
        turn: None,
        agent: ax_usage::detect_cli_agent(),
    };
    let value = ax_usage::tracker::track_call(&root, &args, writer).await?;
    print(&value, json);
    Ok(())
}
