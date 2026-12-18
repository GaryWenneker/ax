//! `ax artifact` and `ax intel`: the same actions and answers as MCP
//! `ax_artifact` and `ax_intel`.

use serde_json::{json, Value};

use crate::{ArtifactCommands, IntelCommands};

fn stdin_text() -> Result<String, String> {
    let mut text = String::new();
    std::io::Read::read_to_string(&mut std::io::stdin(), &mut text).map_err(|e| e.to_string())?;
    Ok(text)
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
        } => {
            let body = match body {
                Some(b) => b,
                None => stdin_text()?,
            };
            json!({ "action": "create", "title": title, "kind": kind.unwrap_or_default(), "topic": topic.unwrap_or_default(), "body": body, "slug": slug.unwrap_or_default(), "session": session })
        }
        C::Update {
            slug,
            body,
            note,
            title,
        } => {
            let body = match body {
                Some(b) => b,
                None => stdin_text()?,
            };
            json!({ "action": "update", "slug": slug, "body": body, "note": note.unwrap_or_default(), "title": title, "session": session })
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
        C::Proposals { status } => (
            json!({ "action": "proposals", "status": status.unwrap_or_else(|| "pending".into()) }),
            false,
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
