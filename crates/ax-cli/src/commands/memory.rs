//! ax remember / ax recall / ax history / ax memory export|import — memory vault CLI.

use std::path::PathBuf;

use crate::commands::resolve_project_root;

pub struct RememberArgs {
    pub text: Option<String>,
    pub title: Option<String>,
    pub kind: Option<String>,
    pub tags: Vec<String>,
    pub files: Vec<String>,
    pub triggers: Vec<String>,
    pub confirm: Option<String>,
    pub purge: Option<String>,
    pub when: Option<String>,
    pub operation_id: Option<String>,
    pub json: bool,
    /// Also add the title as a dated line to this project memory note.
    pub topic: Option<String>,
    /// `--path`: the project folder; the current folder's project without it.
    pub path: Option<String>,
}

pub async fn run_remember(args: RememberArgs) -> Result<(), String> {
    let RememberArgs {
        text,
        title,
        kind,
        tags,
        files,
        triggers,
        confirm,
        purge,
        when,
        operation_id,
        json,
        topic,
        path,
    } = args;
    let root = resolve_project_root(path);
    let text = if confirm.is_none() && purge.is_none() {
        Some(text.ok_or("give the memory text, or --confirm ID, or --purge ID")?)
    } else {
        text
    };
    let trace = ax_usage::ToolTrace::begin(
        Some(&root),
        "ax_remember",
        &serde_json::json!({
            "body": text,
            "title": title,
            "kind": kind,
            "triggers": triggers,
        }),
    );
    ax_usage::log_memory(Some(&root), "remember start");
    let opened = {
        let _spinner = crate::ui::SpinnerGuard::new("opening the memory store", json);
        ax_core::Ax::open(&root).await
    };
    let ax = match opened {
        Ok(ax) => ax,
        Err(e) => {
            ax_usage::log_memory(Some(&root), "remember fail stage=open");
            trace.finish_err(&e.to_string());
            return Err(e.to_string());
        }
    };
    if let Some(id) = confirm {
        let confirmed = ax_memory::confirm_memory(ax.db_pool(), &id)
            .await
            .map_err(|e| e.to_string())?;
        if json {
            println!(
                "{}",
                serde_json::json!({ "ok": confirmed, "id": id, "confirmed": confirmed })
            );
        } else if confirmed {
            println!("Confirmed {id}");
        } else {
            println!("No candidate memory with id {id}");
        }
        return Ok(());
    }
    if let Some(id) = purge {
        let purged = ax_memory::purge_memory(ax.db_pool(), &id)
            .await
            .map_err(|e| e.to_string())?;
        // The lines ax derived from it in the topic notes go with it.
        let note_lines = if purged {
            ax_memory::topic_lines::forget_memory(&root, &id)
        } else {
            0
        };
        if json {
            println!(
                "{}",
                serde_json::json!({ "ok": purged, "id": id, "purged": purged, "noteLinesRemoved": note_lines })
            );
        } else if purged {
            println!("Purged {id}");
            if note_lines > 0 {
                println!("Removed {note_lines} line(s) derived from it from the project notes");
            }
        } else {
            println!("No memory with id {id}");
        }
        return Ok(());
    }
    let text = text.unwrap_or_default();
    if text.trim().is_empty() {
        let msg = "memory body is empty: give the text to remember".to_string();
        trace.finish_err(&msg);
        return Err(msg);
    }
    // As over MCP: a credential in the text is replaced before it is stored.
    let text = ax_utils::redact::redact_text(&text);
    let mut tags = tags;
    if let Some(when) = when {
        if let Some(clause) = ax_memory::parse_when(&when) {
            tags.push(format!("when:{}:{}", clause.kind, clause.pattern));
        } else {
            return Err(format!("invalid --when {when}"));
        }
    }
    if let Err(e) = ax_memory::assert_scope(&root, &files) {
        let msg = e.to_string();
        trace.finish_err(&msg);
        return Err(msg);
    }
    let input = ax_memory::RememberInput {
        title: title.unwrap_or_default(),
        body: text,
        kind,
        tags,
        files,
        source: Some("manual".into()),
    };
    let stored = match operation_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(op) => {
            ax_memory::offline::remember_operation(ax.db_pool(), op, input, &triggers).await
        }
        None => ax_memory::remember_with_triggers(ax.db_pool(), input, &triggers)
            .await
            .map(|row| (row, false)),
    };
    let row = match stored {
        Ok((row, true)) => {
            ax_usage::log_memory(Some(&root), format!("remember replayed id={}", row.id));
            trace.finish_ok("operation already stored");
            if json {
                println!(
                    "{}",
                    serde_json::json!({ "ok": true, "id": row.id, "title": row.title, "kind": row.kind, "replayed": true })
                );
            } else {
                println!(
                    "Already stored [{}] {} (id {})",
                    row.kind, row.title, row.id
                );
            }
            return Ok(());
        }
        Ok((row, false)) => row,
        Err(e) => {
            ax_usage::log_memory(Some(&root), "remember fail");
            trace.finish_err(&e.to_string());
            return Err(e.to_string());
        }
    };

    ax_usage::log_memory(
        Some(&root),
        format!("remember ok id={} kind={}", row.id, row.kind),
    );
    if let Some(topic) = topic.as_deref().filter(|t| !t.trim().is_empty()) {
        let note = ax_memory::project_notes::append(&root, topic, &row.title, "")?;
        if !json {
            println!("Added to project memory note {}.", note.topic);
        }
    }
    let suggestions = ax_memory::suggested_triggers(&row.title, &row.files, &row.body, &triggers);
    let summary = format!("Remembered [{}] {}", row.kind, row.title);
    trace.finish_ok(&summary);

    // Near-identical memories are usually duplicates or contradictions.
    let similar = ax_memory::find_similar(
        ax.db_pool(),
        &format!("{} {}", row.title, row.body),
        Some(&row.id),
        0.80,
        3,
    )
    .await
    .unwrap_or_default();

    if json {
        let out = serde_json::json!({
            "ok": true,
            "id": row.id,
            "title": row.title,
            "kind": row.kind,
            "memory": row,
            "similar": similar,
            "suggested_triggers": suggestions
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?
        );
    } else {
        println!("Remembered [{}] {}", row.kind, row.title);
        println!("  id: {}", row.id);
        if !row.tags.is_empty() {
            println!("  tags: {}", row.tags.join(", "));
        }
        if !similar.is_empty() {
            println!("\n  Similar existing memories (possible duplicate/contradiction):");
            for s in &similar {
                println!(
                    "  - [{:.0}% similar] {} ({})",
                    s.score * 100.0,
                    s.memory.title,
                    s.memory.id
                );
            }
        }
        if !suggestions.is_empty() {
            println!("  suggested triggers: {}", suggestions.join(", "));
        }
    }
    Ok(())
}

pub async fn run_capture_git(limit: Option<u32>, quiet: bool, json: bool) -> Result<(), String> {
    let root = resolve_project_root(None);
    ax_usage::log_memory(
        Some(&root),
        format!("capture-git start limit={}", limit.unwrap_or(100)),
    );
    let ax = ax_core::Ax::open(&root).await.map_err(|e| e.to_string())?;
    let result = match ax_memory::capture_git_history(
        ax.db_pool(),
        ax.project_root(),
        limit.unwrap_or(100) as usize,
    )
    .await
    {
        Ok(r) => r,
        Err(e) => {
            ax_usage::log_memory(Some(&root), "capture-git fail");
            return Err(e.to_string());
        }
    };
    ax_usage::log_memory(
        Some(&root),
        format!(
            "capture-git ok scanned={} captured={}",
            result.scanned, result.captured
        ),
    );

    if quiet {
        return Ok(());
    }
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&result).map_err(|e| e.to_string())?
        );
    } else {
        println!(
            "Git capture: {} commits scanned, {} new memories, {} already captured ({} got details added), {} trivial skipped.",
            result.scanned,
            result.captured,
            result.skipped_existing,
            result.upgraded,
            result.skipped_trivial
        );
    }
    Ok(())
}

/// The period and, for a conversation search, the session and entry kind of `ax history`.
#[derive(Default)]
pub struct HistoryRange {
    pub since: Option<String>,
    pub until: Option<String>,
    pub conversations: bool,
    pub session: Option<String>,
    pub kind: Option<String>,
    /// Every project and folder.
    pub all: bool,
    /// Import Claude Code chats first.
    pub import_chats: bool,
    pub agent: Option<String>,
    pub folder: Option<String>,
    pub commit: Option<String>,
    /// The previous page's cursor: the overview gives the page before it.
    pub cursor: Option<String>,
    /// Only this session or chat, for the overview and topic answers.
    pub from_session: Option<String>,
}

/// Where a folder's chats are kept, for imports.
pub(crate) fn chat_place_of(dir: &std::path::Path) -> (std::path::PathBuf, Option<String>) {
    ax_context::directory::chat_place(dir)
}

/// How long `ax history` may spend on the automatic chat import.
const AUTO_CHAT_IMPORT_BUDGET: std::time::Duration = std::time::Duration::from_secs(15);

/// `ax history import --vendor <v|all>`: the chats of the agents on this machine,
/// only what is not kept yet. The same fields as MCP `ax_history action=import`
/// (`--sources` / `--dry-run`: `action=sources`).
pub async fn run_chat_import(
    vendor: Option<&str>,
    dry_run: bool,
    since: Option<&str>,
    project: Option<&std::path::Path>,
    json: bool,
    quiet: bool,
) -> Result<(), String> {
    use ax_usage::chat_sources as cs;
    let project = project.map(|p| p.display().to_string());
    let options =
        ax_mcp::tools::chat_import_options(vendor, dry_run, since, project.as_deref(), now_ms())?;
    let home = cs::SourceHome::detect().ok_or("no home folder to find agent chats in")?;
    let report = cs::import_chats(&home, &options, &chat_place_of).await?;
    if quiet {
        return Ok(());
    }
    if json {
        println!(
            "{}",
            serde_json::to_string(&report).map_err(|e| e.to_string())?
        );
    } else {
        println!("{}", cs::format_report(&report));
    }
    Ok(())
}

/// `ax history import <export>`: a claude.ai data export into the projects it is about.
/// `ax history unassigned`: the chats that name no ax project, waiting to be assigned.
pub async fn run_history_unassigned(json: bool) -> Result<(), String> {
    let list = ax_usage::claude_ai_import::list_unassigned().await?;
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({ "conversations": list }))
                .map_err(|e| e.to_string())?
        );
    } else if list.is_empty() {
        println!("No unassigned conversations.");
    } else {
        for c in &list {
            println!("{}  {} ({} turns)", c.uuid, c.title, c.turns);
        }
        println!("Assign one: ax history assign <id> --project <folder>");
    }
    Ok(())
}

/// `ax history default-project [<folder>] [--clear]`: where chats that name no
/// ax project go (F-039). The same answer as MCP `ax_history action=default_project`.
pub fn run_history_default_project(
    folder: Option<std::path::PathBuf>,
    clear: bool,
    json: bool,
) -> Result<(), String> {
    let mut params = serde_json::json!({ "clear": clear });
    if let Some(folder) = folder {
        params["path"] = serde_json::json!(folder.display().to_string());
    }
    let out = ax_mcp::tools::history_default_project(&params)?;
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?
        );
    } else {
        println!("{}", out["text"].as_str().unwrap_or_default());
    }
    Ok(())
}

/// `ax history coverage`: per vendor, the chats in History, those parked under
/// Unassigned and the last import. The same answer as MCP `ax_history action=coverage`.
pub async fn run_history_coverage(json: bool) -> Result<(), String> {
    let out = ax_mcp::tools::history_coverage().await?;
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?
        );
    } else {
        println!("{}", out["text"].as_str().unwrap_or_default());
    }
    Ok(())
}

/// `ax history assign <id>`: write a parked chat into a project (this one by
/// default). With `dry_run`, only count.
pub async fn run_history_assign(
    id: &str,
    project: Option<std::path::PathBuf>,
    dry_run: bool,
    json: bool,
) -> Result<(), String> {
    let root = resolve_project_root(project.map(|p| p.to_string_lossy().into_owned()));
    let (turns, text) = if dry_run {
        let turns = ax_usage::claude_ai_import::list_unassigned()
            .await?
            .into_iter()
            .find(|c| c.uuid == id)
            .map(|c| c.turns)
            .ok_or_else(|| format!("no unassigned conversation {id}"))?;
        let text = format!(
            "Would assign {id} to {}: {turns} turn(s). Nothing was written.",
            root.display()
        );
        (turns as usize, text)
    } else {
        let turns = ax_usage::claude_ai_import::assign_unassigned(id, Some(&root)).await?;
        let text = format!(
            "Assigned {id} to {}: {turns} turn(s) written.",
            root.display()
        );
        (turns, text)
    };
    if json {
        println!(
            "{}",
            serde_json::json!({ "id": id, "project": root.display().to_string(), "turns": turns, "dryRun": dry_run })
        );
    } else {
        println!("{text}");
    }
    Ok(())
}

pub async fn run_history_import(
    export: std::path::PathBuf,
    project: Option<std::path::PathBuf>,
    dry_run: bool,
    json: bool,
) -> Result<(), String> {
    let project = match project {
        Some(path) => {
            let path = path
                .canonicalize()
                .map_err(|e| format!("{}: {e}", path.display()))?;
            if ax_usage::history_db_path(&path).is_none() {
                return Err(format!(
                    "{} is not an ax project (no .ax folder); run ax init there first",
                    path.display()
                ));
            }
            Some(path)
        }
        None => None,
    };
    let report =
        ax_usage::claude_ai_import::import_export(&export, project.as_deref(), dry_run).await?;
    if json {
        println!("{}", serde_json::to_string(&report).unwrap_or_default());
    } else {
        println!("{}", ax_usage::claude_ai_import::format_report(&report));
    }
    Ok(())
}

pub async fn run_history(
    query: Option<String>,
    range: HistoryRange,
    limit: Option<u32>,
    id: Option<String>,
    depth: String,
    json: bool,
) -> Result<(), String> {
    let root = resolve_project_root(None);
    let now = now_ms();
    if range.import_chats {
        run_chat_import(
            Some("all"),
            false,
            range.since.as_deref(),
            None,
            json,
            false,
        )
        .await?;
        if query.is_none() && id.is_none() {
            return Ok(());
        }
    } else {
        // Chats the hooks missed (another agent, a folder without hooks) are found too;
        // a long first backfill stops after a while and the next run goes on.
        let deadline = std::time::Instant::now() + AUTO_CHAT_IMPORT_BUDGET;
        let _ = ax_usage::chat_sources::import_new_chats(&chat_place_of, Some(deadline)).await;
    }
    let plan = if id.is_some() {
        None
    } else {
        Some(ax_usage::work_overview::plan_history(
            query.as_deref(),
            range.since.as_deref(),
            range.until.as_deref(),
            now,
        )?)
    };
    if plan.is_some() && !range.conversations {
        // The same answer as MCP ax_history gives, with the same filters.
        let ax = ax_core::Ax::open(&root).await.map_err(|e| e.to_string())?;
        ax_mcp::tools::register_topic_embedder();
        let ask = ax_usage::work_overview::HistoryAsk {
            query: query.clone(),
            since: range.since.clone(),
            until: range.until.clone(),
            limit: limit.map(|n| n as usize),
            archive: ax_memory::Depth::parse(&depth)? == ax_memory::Depth::Archive,
            now_ms: now,
            agent: range.agent.clone(),
            session: range.from_session.clone(),
            folder: range.folder.clone(),
            commit: range.commit.clone(),
            all_folders: range.all,
            cursor: range.cursor.clone(),
        };
        let answer =
            ax_usage::work_overview::answer_history(ax.db_pool(), ax.project_root(), &ask).await?;
        if json {
            println!("{}", answer.value);
        } else {
            println!("{}", answer.text);
        }
        return Ok(());
    }
    if let Some(ax_usage::work_overview::HistoryPlan::Overview { since_ms, until_ms }) = plan {
        if !range.conversations {
            let limit = limit.unwrap_or(500).clamp(1, 2000) as usize;
            let scope = (!range.all).then_some(root.as_path());
            let text = ax_usage::work_overview::overview_page(
                scope,
                since_ms,
                until_ms,
                limit,
                json,
                range.cursor.as_deref(),
            )
            .await?;
            println!("{text}");
            return Ok(());
        }
    }
    let (query, since_ms, until_ms) = match plan {
        Some(ax_usage::work_overview::HistoryPlan::Search {
            query,
            since_ms,
            until_ms,
        }) => (Some(query), since_ms, until_ms),
        Some(ax_usage::work_overview::HistoryPlan::Overview { since_ms, until_ms }) => {
            (query, Some(since_ms), Some(until_ms))
        }
        None => (query, None, None),
    };
    if range.conversations {
        let search = ax_usage::ConversationSearch {
            all_projects: range.all,
            query: query.unwrap_or_default(),
            session: range.session.or(range.from_session),
            kind: range.kind,
            since_ms,
            until_ms,
            limit: limit.unwrap_or(20).clamp(1, 100) as usize,
        };
        let hits = ax_usage::search_conversations(&root, &search).await?;
        if json {
            println!(
                "{}",
                serde_json::json!({ "hits": hits, "count": hits.len() })
            );
        } else {
            println!("{}", ax_usage::format_conversation_hits(&hits));
        }
        return Ok(());
    }
    let ax = ax_core::Ax::open(&root).await.map_err(|e| e.to_string())?;
    let by_id = id.is_some();
    let entries = if let Some(id) = id {
        let entry = ax_memory::history_entry(ax.db_pool(), &id)
            .await
            .map_err(|e| e.to_string())?;
        let Some(entry) = entry else {
            // A commit hash: the commit in full, as MCP ax_history id=<hash> gives it.
            if ax_memory::commit_show::is_commit_hash(&id) {
                let detail = ax_memory::commit_show::commit_detail(
                    ax.project_root(),
                    &id,
                    ax_memory::commit_show::DEFAULT_DIFF_CHARS,
                );
                if let Some(detail) = detail {
                    if json {
                        println!("{}", serde_json::json!({ "commit": detail }));
                    } else {
                        println!("{}", ax_memory::commit_show::format_commit(&detail));
                    }
                    return Ok(());
                }
            }
            return Err(format!("No turn memory or commit with id {id}."));
        };
        vec![entry]
    } else {
        let history_query = ax_memory::HistoryQuery {
            query: query
                .clone()
                .filter(|q| !q.trim().is_empty())
                .ok_or("give a file, symbol, topic or period (or --id)")?,
            since_ms,
            until_ms,
            limit: limit.unwrap_or(20).clamp(1, 50) as usize,
            archive: ax_memory::Depth::parse(&depth)? == ax_memory::Depth::Archive,
        };
        ax_memory::history(ax.db_pool(), ax.project_root(), &history_query)
            .await
            .map_err(|e| e.to_string())?
    };
    // The chats about the topic: kept for every chat, in any folder.
    let chats = match (&query, by_id) {
        // Chats are searched in every folder: the work often ran elsewhere.
        (Some(q), false) => ax_usage::work_overview::chat_hits(
            None,
            q,
            since_ms,
            until_ms,
            limit.unwrap_or(10).clamp(1, 50) as usize,
        )
        .await
        .unwrap_or_default(),
        _ => Vec::new(),
    };
    ax_usage::work_overview::record_found_chats(ax.project_root(), &chats).await;
    if json {
        println!(
            "{}",
            serde_json::json!({ "entries": entries, "count": entries.len(), "chats": chats })
        );
        return Ok(());
    }
    let outcome_chars = if by_id { usize::MAX } else { 600 };
    let listing = ax_memory::format_history(&entries, outcome_chars);
    let chat_text = ax_usage::work_overview::format_chat_hits(&chats, true);
    if entries.is_empty() && !chat_text.is_empty() {
        println!("{chat_text}");
    } else if chat_text.is_empty() {
        println!("{listing}");
    } else {
        println!("{listing}\n\n{chat_text}");
    }
    Ok(())
}

/// A `--since` / `--until` of `ax recall`: Unix ms, a date (YYYY-MM-DD) or a
/// named period in English or Dutch, as its start (`since`) or end.
pub fn recall_bound(text: Option<&str>, since: bool) -> Result<Option<i64>, String> {
    let Some(text) = text.map(str::trim).filter(|t| !t.is_empty()) else {
        return Ok(None);
    };
    if let Ok(ms) = text.parse::<i64>() {
        return Ok(Some(ms));
    }
    let now = now_ms();
    let found = if since {
        ax_memory::named_period(text, now).map(|(start, _)| start)
    } else {
        ax_memory::period_until(text, now)
    };
    found.map(Some).ok_or_else(|| {
        format!(
            "--{} takes a date (YYYY-MM-DD), a period such as \"last week\" or \"gisteren\", or Unix ms",
            if since { "since" } else { "until" }
        )
    })
}

/// The end of a named `--since` period; a date or Unix ms has none.
pub fn recall_period_end(since: Option<&str>) -> Option<i64> {
    let text = since?.trim();
    if text.is_empty() || text.parse::<i64>().is_ok() || ax_memory::parse_since(text).is_some() {
        return None;
    }
    ax_memory::named_period(text, now_ms()).map(|(_, end)| end)
}

/// `ax recall --kind <k> --all`: every memory of one kind, unranked and
/// uncapped (`ax_recall` `all`).
pub async fn run_recall_all(kind: &str, json: bool) -> Result<(), String> {
    let root = resolve_project_root(None);
    let ax = ax_core::Ax::open(&root).await.map_err(|e| e.to_string())?;
    let found = ax_memory::all_of_kind(ax.db_pool(), kind)
        .await
        .map_err(|e| e.to_string())?;
    if json {
        let mut matches = ax_memory::matches_with_origin(ax.db_pool(), &found)
            .await
            .map_err(|e| e.to_string())?;
        ax_usage::fill_origins(&root, &mut matches).await;
        println!(
            "{}",
            serde_json::json!({ "matches": matches, "count": found.len(), "cues": [] })
        );
        return Ok(());
    }
    if found.is_empty() {
        println!("No memories of kind \"{kind}\".");
        return Ok(());
    }
    println!("{} memories of kind \"{kind}\":\n", found.len());
    for m in &found {
        println!("  {}  {}", m.memory.id, m.memory.title);
    }
    Ok(())
}

pub async fn run_recall(
    query: Option<String>,
    cue: Option<String>,
    id: Option<String>,
    depth: String,
    limit: Option<u32>,
    filter: ax_memory::MemoryFilter,
    json: bool,
) -> Result<(), String> {
    let root = resolve_project_root(None);
    let query = query.unwrap_or_default();
    let q_len = query.chars().count();
    let trace = ax_usage::ToolTrace::begin(
        Some(&root),
        "ax_recall",
        &serde_json::json!({ "query": query, "cue": cue, "id": id, "depth": depth, "limit": limit }),
    );
    ax_usage::log_memory(Some(&root), format!("recall start q_len={q_len}"));
    let spinner = crate::ui::SpinnerGuard::new("recalling memories", json);
    let ax = match ax_core::Ax::open(&root).await {
        Ok(ax) => ax,
        Err(e) => {
            trace.finish_err(&e.to_string());
            return Err(e.to_string());
        }
    };
    let limit = limit.unwrap_or(5).min(50) as usize;
    let depth = ax_memory::Depth::parse(&depth)?;
    if id.as_deref().unwrap_or("").is_empty()
        && cue.as_deref().unwrap_or("").is_empty()
        && query.trim().is_empty()
        && filter.session.is_none()
        && filter.turn.is_none()
        && filter.file.is_none()
    {
        return Err(
            "give a query, --cue, or --id (or --session / --turn / --file to list their memories)"
                .into(),
        );
    }
    let request = ax_memory::SearchRequest {
        query: query.clone(),
        cue,
        id,
        depth,
        files: Vec::new(),
        limit,
    };
    let matches = match ax_memory::recall_explicit(ax.db_pool(), &request, &filter).await {
        Ok(mut m) => {
            if request.id.is_none() && request.cue.is_none() && depth != ax_memory::Depth::Backup {
                ax_usage::add_turns_from_conversations(&root, ax.db_pool(), &query, &mut m, limit)
                    .await;
            }
            // The same weighting and use count as ax_recall (MCP).
            // A listing (no query: a session, a turn, a file) keeps its own order.
            if request.id.is_none() && request.cue.is_none() && !query.trim().is_empty() {
                ax_usage::history_use::weigh_memory_matches(&root, &mut m).await;
            }
            // With a model on (`ax model use`), memories found by meaning join the result.
            ax_neural::semantic::memory::fuse_recall(
                ax.db_pool(),
                &request,
                &filter,
                &mut m,
                limit,
            )
            .await;
            ax_usage::history_use::record_recalled(&root, &m).await;
            m
        }
        Err(e) => {
            ax_usage::log_memory(Some(&root), "recall fail");
            let msg = e.to_string();
            trace.finish_err(&msg);
            return Err(msg);
        }
    };
    drop(spinner);
    ax_usage::log_memory(
        Some(&root),
        format!("recall ok hits={} limit={limit}", matches.len()),
    );
    trace.finish_ok(&format!("{} memories", matches.len()));

    if json {
        let cues = match request.id.as_deref().filter(|id| !id.is_empty()) {
            Some(id) => ax_memory::cues_for(ax.db_pool(), id)
                .await
                .unwrap_or_default(),
            None => Vec::new(),
        };
        let mut matches = ax_memory::matches_with_origin(ax.db_pool(), &matches)
            .await
            .map_err(|e| e.to_string())?;
        ax_usage::fill_origins(&root, &mut matches).await;
        println!(
            "{}",
            serde_json::json!({ "matches": matches, "cues": cues })
        );
        return Ok(());
    }

    if matches.is_empty() {
        println!("No memories match \"{query}\". Store one with: ax remember \"...\"");
        return Ok(());
    }

    println!(
        "{} memor{} for \"{}\":\n",
        matches.len(),
        if matches.len() == 1 { "y" } else { "ies" },
        query
    );
    for m in &matches {
        let age_days = (now_ms() - m.memory.updated_at).max(0) / 86_400_000;
        let (title, body) = ax_mcp::smart_output::spoken_memory(&m.memory.title, &m.memory.body);
        println!(
            "[{}] {}  (score {:.1}, {}d old)",
            m.memory.kind, title, m.score, age_days
        );
        for line in body.lines().take(4) {
            println!("    {line}");
        }
        if !m.memory.files.is_empty() {
            println!("    files: {}", shown_files(&m.memory.files));
        }
        println!();
    }
    Ok(())
}

/// Files shown under one recalled memory. A turn that touched 200 files printed
/// all of them (11 KB for one hit on 2026-12-13); `--id` still shows the memory whole.
const RECALL_FILES_SHOWN: usize = 8;

fn shown_files(files: &[String]) -> String {
    let mut text = files
        .iter()
        .take(RECALL_FILES_SHOWN)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    if files.len() > RECALL_FILES_SHOWN {
        text.push_str(&format!(" (+{} more)", files.len() - RECALL_FILES_SHOWN));
    }
    text
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub async fn run_export(
    tag: Option<String>,
    out: Option<String>,
    quiet: bool,
) -> Result<(), String> {
    let root = resolve_project_root(None);
    ax_usage::log_memory(Some(&root), "export start");
    let ax = ax_core::Ax::open(&root).await.map_err(|e| e.to_string())?;
    let tag = tag.unwrap_or_else(|| "shared".into());
    let out_path = out.map(PathBuf::from);
    let result =
        match ax_memory::export_shared(ax.db_pool(), ax.project_root(), &tag, out_path.as_deref())
            .await
        {
            Ok(r) => r,
            Err(e) => {
                ax_usage::log_memory(Some(&root), "export fail");
                return Err(e.to_string());
            }
        };
    ax_usage::log_memory(
        Some(&root),
        format!("export ok written={} tag={tag}", result.written),
    );
    if !quiet {
        println!(
            "Exported {} memor{} tagged \"{}\" → {}",
            result.written,
            if result.written == 1 { "y" } else { "ies" },
            tag,
            result.path.display()
        );
    }
    Ok(())
}

pub async fn run_import(path: Option<String>, quiet: bool) -> Result<(), String> {
    let root = resolve_project_root(None);
    ax_usage::log_memory(Some(&root), "import start");
    let ax = ax_core::Ax::open(&root).await.map_err(|e| e.to_string())?;
    let path = path
        .map(PathBuf::from)
        .unwrap_or_else(|| ax_memory::default_shared_path(ax.project_root()));
    let result = match ax_memory::import_shared(ax.db_pool(), &path).await {
        Ok(r) => r,
        Err(e) => {
            ax_usage::log_memory(Some(&root), "import fail");
            return Err(e.to_string());
        }
    };
    ax_usage::log_memory(
        Some(&root),
        format!(
            "import ok inserted={} updated={} skipped={}",
            result.inserted, result.updated, result.skipped
        ),
    );
    if !quiet {
        println!(
            "Imported memories from {}: {} new, {} updated, {} skipped",
            path.display(),
            result.inserted,
            result.updated,
            result.skipped
        );
    }
    Ok(())
}

pub async fn run_reindex(json: bool) -> Result<(), String> {
    let root = resolve_project_root(None);
    ax_usage::log_memory(Some(&root), "reindex start");
    let ax = ax_core::Ax::open(&root).await.map_err(|e| e.to_string())?;
    let updated = ax_memory::reindex_memory_fts(ax.db_pool())
        .await
        .map_err(|e| e.to_string())?;
    ax_usage::log_memory(Some(&root), format!("reindex ok updated={updated}"));
    if json {
        println!(
            "{}",
            serde_json::json!({ "ok": true, "search_text_updated": updated })
        );
    } else {
        println!("Rebuilt memories_fts; updated search_text on {updated} rows");
    }
    Ok(())
}

/// Remove `file_change` memories whose every path the index excludes.
pub async fn run_prune_file_changes(apply: bool, json: bool) -> Result<(), String> {
    let root = resolve_project_root(None);
    ax_usage::log_memory(
        Some(&root),
        format!("prune-file-changes start apply={apply}"),
    );
    let ax = ax_core::Ax::open(&root).await.map_err(|e| e.to_string())?;
    let mut filter = ax_extraction::IndexPathFilter::new(&root, &ax.config().exclude);
    let mut excluded = |path: &str| filter.excludes(path);
    let mut progress = |done: usize, total: usize| {
        if !json {
            eprint!("\rpurged {done}/{total}");
            if done == total {
                eprintln!();
            }
        }
    };
    let report =
        ax_memory::prune_excluded_file_changes(ax.db_pool(), &mut excluded, apply, &mut progress)
            .await
            .map_err(|e| e.to_string())?;
    ax_usage::log_memory(
        Some(&root),
        format!(
            "prune-file-changes ok apply={apply} matched={} purged={}",
            report.matched, report.purged
        ),
    );
    if json {
        println!(
            "{}",
            serde_json::to_string(&report).map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    println!(
        "{} file_change memories, {} name only paths the index excludes, {} keep.",
        report.scanned, report.matched, report.kept
    );
    for area in &report.areas {
        println!("  {:>8}  {}", area.count, area.area);
    }
    if report.dry_run {
        if report.matched > 0 {
            println!("Dry run: nothing deleted. Run `ax memory prune-file-changes --apply` to remove them.");
        }
    } else {
        println!("Removed {} memories.", report.purged);
    }
    Ok(())
}

/// `ax notes`: the same actions and answers as MCP `ax_project_memory`.
pub fn run_notes(command: crate::NotesCommands, json: bool) -> Result<(), String> {
    use crate::NotesCommands as C;
    let root = resolve_project_root(None);
    let args = match command {
        C::List => serde_json::json!({ "action": "list" }),
        C::Show { topic } => serde_json::json!({ "action": "get", "topic": topic }),
        C::Preflight { prompt } => serde_json::json!({ "action": "preflight", "prompt": prompt }),
        C::Set {
            topic,
            body,
            description,
        } => {
            let body = match body {
                Some(b) => b,
                None => {
                    let mut text = String::new();
                    std::io::Read::read_to_string(&mut std::io::stdin(), &mut text)
                        .map_err(|e| e.to_string())?;
                    text
                }
            };
            serde_json::json!({ "action": "set", "topic": topic, "body": body, "description": description.unwrap_or_default() })
        }
        C::Append {
            topic,
            line,
            description,
        } => {
            serde_json::json!({ "action": "append", "topic": topic, "body": line, "description": description.unwrap_or_default() })
        }
        C::Delete { topic } => serde_json::json!({ "action": "delete", "topic": topic }),
    };
    let value = ax_mcp::project_memory_call(&root, &args)?;
    if json {
        println!("{value}");
    } else {
        println!("{}", value["text"].as_str().unwrap_or_default());
    }
    Ok(())
}

#[cfg(test)]
mod recall_output_tests {
    use super::*;

    #[test]
    fn a_long_file_list_is_cut_with_a_count() {
        let files: Vec<String> = (0..20).map(|i| format!("f{i}.rs")).collect();
        let text = shown_files(&files);
        assert!(text.starts_with("f0.rs, f1.rs"));
        assert!(text.ends_with("f7.rs (+12 more)"), "{text}");
    }

    #[test]
    fn a_short_file_list_is_shown_whole() {
        let files = vec!["a.rs".to_string(), "b.rs".to_string()];
        assert_eq!(shown_files(&files), "a.rs, b.rs");
    }
}
