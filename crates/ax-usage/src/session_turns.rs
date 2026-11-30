//! Turns of one ax session, read from the per-chat session index.
//!
//! Every MCP call that carries a session id adds a row to `mcp_session_index`, and the
//! prompt hook adds a `user_prompt` row when the agent receives a prompt. A turn starts
//! at a `user_prompt` row, or at an `ax_preflight` row when the current turn already ran
//! preflight (agents without the prompt hook start every turn with preflight).

use std::collections::BTreeMap;

use crate::store::open_pool;

/// Rows read per session; older rows fall outside the turn list.
const MAX_ROWS: i64 = 5_000;
/// Characters kept of the one-line prompt summary.
const TITLE_CHARS: usize = 120;

/// One row of the session index: tool name, prompt summary (only for `user_prompt`), time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionIndexEvent {
    pub tool: String,
    pub summary: Option<String>,
    /// Unix milliseconds.
    pub at_ms: i64,
}

/// One row of the session index with what the call put into the agent's context.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionCall {
    pub tool: String,
    /// Prompt summary, only for `user_prompt` rows.
    pub summary: Option<String>,
    /// Unix milliseconds.
    pub at_ms: i64,
    /// Tokens of the full reply, never negative.
    pub tokens: i64,
    /// The reply was shortened and the rest kept in the context cache.
    pub shortened: bool,
}

/// One tool inside a context part.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextTool {
    pub tool: String,
    pub tokens: i64,
    pub calls: u32,
}

/// A group of tools: policy, code graph, memory and so on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextPart {
    pub id: &'static str,
    pub label: &'static str,
    pub tokens: i64,
    pub calls: u32,
    /// Largest first; ties by name.
    pub tools: Vec<ContextTool>,
}

/// What ax put into the context of one session.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionContext {
    pub total_tokens: i64,
    pub calls: u32,
    /// Calls whose reply was shortened; they count at their full size.
    pub shortened_calls: u32,
    /// Largest first; ties by id. A part without calls is left out.
    pub parts: Vec<ContextPart>,
}

/// One turn of a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionTurn {
    /// 1-based position of the turn in the session, oldest first.
    pub number: usize,
    pub started_at_ms: i64,
    /// Time of the last call in the turn.
    pub last_at_ms: i64,
    /// One-line prompt summary when the prompt hook recorded one.
    pub title: Option<String>,
    /// Tool name and call count, most called first.
    pub tools: Vec<(String, u32)>,
    pub calls: u32,
    /// Tokens the calls of this turn put into the context.
    pub context_tokens: i64,
}

/// The row that is not a tool call: the prompt hook's marker.
const PROMPT_ROW: &str = "user_prompt";

/// Part id and label of a tool. A tool not named here is `other`.
pub fn context_part_of(tool: &str) -> (&'static str, &'static str) {
    match tool {
        "ax_preflight" | "ax_rules" | "ax_skill" | "ax_guard" | "ax_policy_capture"
        | "ax_policy_index" | "ax_policy_manage" => ("policy", "Policy"),
        "ax_explore" | "ax_search" | "ax_node" | "ax_callers" | "ax_callees" | "ax_impact"
        | "ax_affected" | "ax_context" | "ax_path" | "ax_cycles" | "ax_insights" | "ax_report"
        | "ax_files" | "ax_api" => ("code", "Code graph"),
        "ax_recall" | "ax_remember" | "ax_history" | "ax_memory_manage" => ("memory", "Memory"),
        "ax_session" | "ax_sessions" | "ax_durable" | "ax_stash" => ("session", "Session notes"),
        "ax_expand" | "ax_cache_status" => ("cache", "Cache reads"),
        "ax_specs" => ("specs", "Specs"),
        _ => ("other", "Other"),
    }
}

/// What the calls (any order) put into the context, per part and tool.
/// Tokens and calls per tool, for one part of the context.
type ToolTotals<'a> = BTreeMap<&'a str, (i64, u32)>;

/// One row of `session_calls`: tool, summary, created at, tokens, shortened.
type CallRow = (String, Option<String>, i64, Option<i64>, bool);

pub fn session_context(calls: &[SessionCall]) -> SessionContext {
    let mut context = SessionContext::default();
    // Part id -> (label, tool -> (tokens, calls)).
    let mut grouped: BTreeMap<&'static str, (&'static str, ToolTotals)> = BTreeMap::new();
    for call in calls.iter().filter(|call| call.tool != PROMPT_ROW) {
        let tokens = call.tokens.max(0);
        context.total_tokens += tokens;
        context.calls += 1;
        if call.shortened {
            context.shortened_calls += 1;
        }
        let (id, label) = context_part_of(&call.tool);
        let tool = grouped
            .entry(id)
            .or_insert_with(|| (label, BTreeMap::new()))
            .1
            .entry(call.tool.as_str())
            .or_insert((0, 0));
        tool.0 += tokens;
        tool.1 += 1;
    }
    // Both maps iterate by name, and the sorts are stable: ties stay in name order.
    context.parts = grouped
        .into_iter()
        .map(|(id, (label, by_tool))| {
            let mut tools: Vec<ContextTool> = by_tool
                .into_iter()
                .map(|(tool, (tokens, calls))| ContextTool {
                    tool: tool.to_string(),
                    tokens,
                    calls,
                })
                .collect();
            tools.sort_by_key(|tool| std::cmp::Reverse(tool.tokens));
            ContextPart {
                id,
                label,
                tokens: tools.iter().map(|t| t.tokens).sum(),
                calls: tools.iter().map(|t| t.calls).sum(),
                tools,
            }
        })
        .collect();
    context
        .parts
        .sort_by_key(|part| std::cmp::Reverse(part.tokens));
    context
}

fn clip_title(text: &str) -> Option<String> {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.is_empty() {
        return None;
    }
    if line.chars().count() <= TITLE_CHARS {
        return Some(line);
    }
    let mut short: String = line.chars().take(TITLE_CHARS - 1).collect();
    short.push('…');
    Some(short)
}

struct Draft {
    started_at_ms: i64,
    last_at_ms: i64,
    title: Option<String>,
    preflight: bool,
    tools: BTreeMap<String, u32>,
    context_tokens: i64,
}

impl Draft {
    fn new(at_ms: i64) -> Self {
        Self {
            started_at_ms: at_ms,
            last_at_ms: at_ms,
            title: None,
            preflight: false,
            tools: BTreeMap::new(),
            context_tokens: 0,
        }
    }

    fn finish(self, number: usize) -> SessionTurn {
        let calls = self.tools.values().sum();
        let mut tools: Vec<(String, u32)> = self.tools.into_iter().collect();
        tools.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        SessionTurn {
            number,
            started_at_ms: self.started_at_ms,
            last_at_ms: self.last_at_ms,
            title: self.title,
            tools,
            calls,
            context_tokens: self.context_tokens,
        }
    }
}

/// Group index rows (oldest first) into turns, newest turn first.
pub fn group_session_turns(events: &[SessionIndexEvent]) -> Vec<SessionTurn> {
    let calls: Vec<SessionCall> = events
        .iter()
        .map(|event| SessionCall {
            tool: event.tool.clone(),
            summary: event.summary.clone(),
            at_ms: event.at_ms,
            tokens: 0,
            shortened: false,
        })
        .collect();
    group_session_calls(&calls)
}

/// [`group_session_turns`] for rows that carry their context tokens.
pub fn group_session_calls(events: &[SessionCall]) -> Vec<SessionTurn> {
    let mut done: Vec<SessionTurn> = Vec::new();
    let mut current: Option<Draft> = None;
    for event in events {
        let prompt = event.tool == PROMPT_ROW;
        let starts = match &current {
            None => true,
            Some(draft) => prompt || (event.tool == "ax_preflight" && draft.preflight),
        };
        if starts {
            if let Some(draft) = current.take() {
                done.push(draft.finish(done.len() + 1));
            }
            current = Some(Draft::new(event.at_ms));
        }
        let Some(draft) = current.as_mut() else {
            continue;
        };
        draft.last_at_ms = draft.last_at_ms.max(event.at_ms);
        if prompt {
            if draft.title.is_none() {
                draft.title = event.summary.as_deref().and_then(clip_title);
            }
            continue;
        }
        if event.tool == "ax_preflight" {
            draft.preflight = true;
        }
        *draft.tools.entry(event.tool.clone()).or_insert(0) += 1;
        draft.context_tokens += event.tokens.max(0);
    }
    if let Some(draft) = current.take() {
        done.push(draft.finish(done.len() + 1));
    }
    done.reverse();
    done
}

/// Index rows of `session`, oldest first (at most the newest 5000).
pub async fn session_index_events(session: &str) -> Result<Vec<SessionIndexEvent>, String> {
    Ok(session_calls(session)
        .await?
        .into_iter()
        .map(|call| SessionIndexEvent {
            tool: call.tool,
            summary: call.summary,
            at_ms: call.at_ms,
        })
        .collect())
}

/// Index rows of `session` with their context tokens, oldest first (at most the newest 5000).
pub async fn session_calls(session: &str) -> Result<Vec<SessionCall>, String> {
    if session.trim().is_empty() {
        return Ok(Vec::new());
    }
    let pool = open_pool().await.map_err(|e| e.to_string())?;
    session_calls_with(&pool, session).await
}

async fn session_calls_with(
    pool: &sqlx::SqlitePool,
    session: &str,
) -> Result<Vec<SessionCall>, String> {
    let rows: Vec<CallRow> = sqlx::query_as(
        "SELECT tool, summary, created_at, tokens, shortened FROM (
             SELECT id, tool,
                    CASE WHEN tool = 'user_prompt' THEN summary END AS summary,
                    created_at,
                    original_tokens AS tokens,
                    cache_id IS NOT NULL AS shortened
             FROM mcp_session_index
             WHERE session_id = ?
             ORDER BY id DESC LIMIT ?
         ) ORDER BY id ASC",
    )
    .bind(session)
    .bind(MAX_ROWS)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(rows
        .into_iter()
        .map(
            |(tool, summary, created_at, tokens, shortened)| SessionCall {
                tool,
                summary,
                at_ms: created_at.saturating_mul(1000),
                tokens: tokens.unwrap_or(0).max(0),
                shortened,
            },
        )
        .collect())
}

/// Turns of `session`, newest first.
pub async fn session_turns(session: &str) -> Result<Vec<SessionTurn>, String> {
    Ok(group_session_calls(&session_calls(session).await?))
}

/// Index rows of many sessions over one connection pool (a list page opens the store once).
pub async fn session_calls_many(
    sessions: &[String],
) -> Result<std::collections::HashMap<String, Vec<SessionCall>>, String> {
    let mut out = std::collections::HashMap::with_capacity(sessions.len());
    let wanted: Vec<&String> = sessions.iter().filter(|s| !s.trim().is_empty()).collect();
    if wanted.is_empty() {
        return Ok(out);
    }
    let pool = open_pool().await.map_err(|e| e.to_string())?;
    for session in wanted {
        if out.contains_key(session) {
            continue;
        }
        let calls = session_calls_with(&pool, session).await?;
        out.insert(session.clone(), calls);
    }
    Ok(out)
}

/// Turns of many sessions over one connection pool (a list page opens the store once).
pub async fn session_turns_many(
    sessions: &[String],
) -> Result<std::collections::HashMap<String, Vec<SessionTurn>>, String> {
    Ok(session_calls_many(sessions)
        .await?
        .into_iter()
        .map(|(session, calls)| (session, group_session_calls(&calls)))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(tool: &str, at_s: i64) -> SessionIndexEvent {
        SessionIndexEvent {
            tool: tool.into(),
            summary: None,
            at_ms: at_s * 1000,
        }
    }

    #[test]
    fn preflight_and_prompt_rows_start_turns() {
        let mut prompt = ev("user_prompt", 10);
        prompt.summary = Some("  fix the   sessions page  ".into());
        let events = vec![
            ev("ax_preflight", 1),
            ev("ax_node", 2),
            ev("ax_node", 3),
            prompt,
            ev("ax_preflight", 11),
            ev("ax_guard", 12),
            ev("ax_preflight", 20),
        ];
        let turns = group_session_turns(&events);
        assert_eq!(turns.len(), 3);
        assert_eq!(turns[0].number, 3);
        assert_eq!(turns[0].calls, 1);
        assert_eq!(turns[1].title.as_deref(), Some("fix the sessions page"));
        assert_eq!(turns[1].started_at_ms, 10_000);
        assert_eq!(turns[1].last_at_ms, 12_000);
        assert_eq!(turns[1].calls, 2);
        assert_eq!(turns[2].tools[0], ("ax_node".to_string(), 2));
        assert_eq!(turns[2].title, None);
    }

    #[test]
    fn long_prompt_summaries_are_clipped() {
        let title = clip_title(&"word ".repeat(60)).unwrap();
        assert_eq!(title.chars().count(), TITLE_CHARS);
        assert!(title.ends_with('…'));
        assert_eq!(clip_title("   "), None);
        assert!(group_session_turns(&[]).is_empty());
    }

    fn call(tool: &str, at_s: i64, tokens: i64) -> SessionCall {
        SessionCall {
            tool: tool.into(),
            summary: None,
            at_ms: at_s * 1000,
            tokens,
            shortened: false,
        }
    }

    #[test]
    fn context_parts_sum_to_the_total() {
        let calls = vec![
            call("ax_preflight", 1, 700),
            call("ax_skill", 2, 50),
            call("ax_node", 3, 200),
            call("ax_recall", 4, 30),
            call("ax_preflight", 5, 300),
        ];
        let ctx = session_context(&calls);
        assert_eq!(ctx.total_tokens, 1280);
        assert_eq!(ctx.calls, 5);
        assert_eq!(ctx.shortened_calls, 0);
        assert_eq!(
            ctx.parts.iter().map(|p| p.tokens).sum::<i64>(),
            ctx.total_tokens
        );
        assert_eq!(ctx.parts.iter().map(|p| p.calls).sum::<u32>(), ctx.calls);
        for part in &ctx.parts {
            assert_eq!(
                part.tools.iter().map(|t| t.tokens).sum::<i64>(),
                part.tokens
            );
            assert_eq!(part.tools.iter().map(|t| t.calls).sum::<u32>(), part.calls);
        }
        let policy = &ctx.parts[0];
        assert_eq!(
            (policy.id, policy.label, policy.tokens, policy.calls),
            ("policy", "Policy", 1050, 3)
        );
        assert_eq!(
            policy.tools[0],
            ContextTool {
                tool: "ax_preflight".into(),
                tokens: 1000,
                calls: 2
            }
        );
    }

    #[test]
    fn context_parts_and_tools_are_ordered_largest_first() {
        let calls = vec![
            call("ax_recall", 1, 10),
            call("ax_node", 2, 500),
            call("ax_explore", 3, 500),
            call("ax_search", 4, 900),
            call("ax_skill", 5, 10),
            call("ax_specs", 6, 0),
        ];
        let ctx = session_context(&calls);
        let ids: Vec<&str> = ctx.parts.iter().map(|p| p.id).collect();
        // memory and policy tie on 10 tokens: by id. specs has a call of 0 tokens and stays.
        assert_eq!(ids, vec!["code", "memory", "policy", "specs"]);
        let code: Vec<&str> = ctx.parts[0].tools.iter().map(|t| t.tool.as_str()).collect();
        assert_eq!(code, vec!["ax_search", "ax_explore", "ax_node"]);
        assert!(!ids.contains(&"cache"), "a part without calls is left out");
    }

    #[test]
    fn shortened_replies_are_counted_at_full_size() {
        let mut big = call("ax_explore", 1, 9000);
        big.shortened = true;
        let ctx = session_context(&[big, call("ax_node", 2, 100)]);
        assert_eq!(ctx.shortened_calls, 1);
        assert_eq!(ctx.total_tokens, 9100);
    }

    #[test]
    fn session_without_calls_has_an_empty_context() {
        assert_eq!(session_context(&[]), SessionContext::default());
        let only_prompt = session_context(&[call("user_prompt", 1, 40)]);
        assert_eq!(only_prompt, SessionContext::default());
    }

    #[test]
    fn turn_context_tokens_sum_to_the_session_total() {
        let calls = vec![
            call("ax_preflight", 1, 700),
            call("ax_node", 2, 200),
            call("user_prompt", 10, 40),
            call("ax_preflight", 11, 300),
            call("ax_guard", 12, 5),
            call("ax_preflight", 20, 100),
        ];
        let turns = group_session_calls(&calls);
        let per_turn: Vec<i64> = turns.iter().map(|t| t.context_tokens).collect();
        assert_eq!(per_turn, vec![100, 305, 900]);
        assert_eq!(
            per_turn.iter().sum::<i64>(),
            session_context(&calls).total_tokens
        );
        // Rows without tokens group exactly as before.
        let plain: Vec<SessionIndexEvent> = calls
            .iter()
            .map(|c| SessionIndexEvent {
                tool: c.tool.clone(),
                summary: None,
                at_ms: c.at_ms,
            })
            .collect();
        let old = group_session_turns(&plain);
        assert_eq!(old.len(), turns.len());
        assert!(old.iter().all(|t| t.context_tokens == 0));
    }

    #[test]
    fn unknown_tool_lands_in_other() {
        for (tool, part) in [
            ("ax_preflight", "policy"),
            ("ax_rules", "policy"),
            ("ax_guard", "policy"),
            ("ax_policy_manage", "policy"),
            ("ax_explore", "code"),
            ("ax_files", "code"),
            ("ax_api", "code"),
            ("ax_recall", "memory"),
            ("ax_memory_manage", "memory"),
            ("ax_session", "session"),
            ("ax_sessions", "session"),
            ("ax_stash", "session"),
            ("ax_expand", "cache"),
            ("ax_cache_status", "cache"),
            ("ax_specs", "specs"),
            ("ax_status", "other"),
            ("ax_brand_new", "other"),
            ("", "other"),
        ] {
            assert_eq!(context_part_of(tool).0, part, "{tool}");
        }
        assert_eq!(context_part_of("ax_node"), ("code", "Code graph"));
        assert_eq!(context_part_of("whatever"), ("other", "Other"));
    }

    #[tokio::test]
    async fn context_ignores_other_sessions_prompt_rows_and_bad_numbers() {
        let dir = tempfile::tempdir().unwrap();
        let pool = crate::store::open_pool_at(&dir.path().join("usage.db"))
            .await
            .unwrap();
        for (session, tool, tokens, cache) in [
            ("axs_mine", "ax_preflight", 700_i64, None),
            ("axs_mine", "user_prompt", 40, None),
            ("axs_mine", "ax_explore", 9000, Some("cc_1")),
            ("axs_mine", "ax_node", -5, None),
            ("axs_other", "ax_node", 123_456, None),
        ] {
            sqlx::query(
                "INSERT INTO mcp_session_index (session_id, tool, summary, original_tokens, cache_id, created_at)
                 VALUES (?, ?, 's', ?, ?, 100)",
            )
            .bind(session)
            .bind(tool)
            .bind(tokens)
            .bind(cache)
            .execute(&pool)
            .await
            .unwrap();
        }
        let calls = session_calls_with(&pool, "axs_mine").await.unwrap();
        assert_eq!(calls.len(), 4);
        let node = calls.iter().find(|c| c.tool == "ax_node").unwrap();
        assert_eq!(node.tokens, 0, "a negative count is 0");
        let ctx = session_context(&calls);
        assert_eq!(ctx.total_tokens, 9700);
        assert_eq!(ctx.calls, 3, "the prompt row is not a call");
        assert_eq!(ctx.shortened_calls, 1);
        assert!(session_calls_with(&pool, "axs_nobody")
            .await
            .unwrap()
            .is_empty());
    }
}
