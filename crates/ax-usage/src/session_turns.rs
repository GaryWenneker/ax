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
}

impl Draft {
    fn new(at_ms: i64) -> Self {
        Self {
            started_at_ms: at_ms,
            last_at_ms: at_ms,
            title: None,
            preflight: false,
            tools: BTreeMap::new(),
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
        }
    }
}

/// Group index rows (oldest first) into turns, newest turn first.
pub fn group_session_turns(events: &[SessionIndexEvent]) -> Vec<SessionTurn> {
    let mut done: Vec<SessionTurn> = Vec::new();
    let mut current: Option<Draft> = None;
    for event in events {
        let prompt = event.tool == "user_prompt";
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
    }
    if let Some(draft) = current.take() {
        done.push(draft.finish(done.len() + 1));
    }
    done.reverse();
    done
}

/// Index rows of `session`, oldest first (at most the newest 5000).
pub async fn session_index_events(session: &str) -> Result<Vec<SessionIndexEvent>, String> {
    if session.trim().is_empty() {
        return Ok(Vec::new());
    }
    let pool = open_pool().await.map_err(|e| e.to_string())?;
    session_index_events_with(&pool, session).await
}

async fn session_index_events_with(
    pool: &sqlx::SqlitePool,
    session: &str,
) -> Result<Vec<SessionIndexEvent>, String> {
    let rows: Vec<(String, Option<String>, i64)> = sqlx::query_as(
        "SELECT tool, summary, created_at FROM (
             SELECT id, tool,
                    CASE WHEN tool = 'user_prompt' THEN summary END AS summary,
                    created_at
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
        .map(|(tool, summary, created_at)| SessionIndexEvent {
            tool,
            summary,
            at_ms: created_at.saturating_mul(1000),
        })
        .collect())
}

/// Turns of `session`, newest first.
pub async fn session_turns(session: &str) -> Result<Vec<SessionTurn>, String> {
    Ok(group_session_turns(&session_index_events(session).await?))
}

/// Turns of many sessions over one connection pool (a list page opens the store once).
pub async fn session_turns_many(
    sessions: &[String],
) -> Result<std::collections::HashMap<String, Vec<SessionTurn>>, String> {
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
        let events = session_index_events_with(&pool, session).await?;
        out.insert(session.clone(), group_session_turns(&events));
    }
    Ok(out)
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
}
