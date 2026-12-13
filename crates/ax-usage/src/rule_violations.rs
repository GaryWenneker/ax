//! Per-turn rule violations the turn hook detects (first: `emoji-moments`).
//! One row per answer that broke the rule; turns without one write nothing.

use serde::Serialize;
use sqlx::SqlitePool;

#[derive(Debug, Clone, Default)]
pub struct Violation {
    pub project: String,
    pub rule: String,
    pub agent: String,
    pub session_id: String,
    pub turn_id: String,
    /// Matches of the rule's pattern in the answer (for emoji: emoji outside code).
    pub hits: i64,
    pub violations: i64,
    pub sample: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AgentViolations {
    pub agent: String,
    pub turns: i64,
    pub violations: i64,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ViolationEntry {
    pub id: i64,
    pub at: i64,
    pub agent: String,
    pub session_id: String,
    pub turn_id: String,
    pub emoji: i64,
    pub violations: i64,
    pub sample: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ViolationReport {
    pub total: i64,
    pub agents: Vec<AgentViolations>,
    pub entries: Vec<ViolationEntry>,
}

pub async fn record_in(pool: &SqlitePool, v: &Violation) -> Result<(), String> {
    sqlx::query(
        "INSERT INTO rule_violation (project, rule, agent, session_id, turn_id, hits, violations, sample, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
    )
    .bind(&v.project)
    .bind(&v.rule)
    .bind(&v.agent)
    .bind(&v.session_id)
    .bind(&v.turn_id)
    .bind(v.hits)
    .bind(v.violations)
    .bind(&v.sample)
    .bind(v.created_at)
    .execute(pool)
    .await
    .map(|_| ())
    .map_err(|e| e.to_string())
}

/// Store one violation row in the usage database.
pub async fn record(v: &Violation) -> Result<(), String> {
    let pool = crate::store::open_pool().await.map_err(|e| e.to_string())?;
    record_in(&pool, v).await
}

pub async fn report_in(
    pool: &SqlitePool,
    project: &str,
    rule: &str,
    since: i64,
    limit: i64,
) -> Result<ViolationReport, String> {
    report_kept_in(pool, project, rule, since, limit, |_| true).await
}

/// Like `report_in`, counting only the rows whose sample `keep` still calls a
/// violation: a detector that learnt to skip quoted rule text drops the turns
/// it flagged before, without rewriting the stored rows.
pub async fn report_kept_in(
    pool: &SqlitePool,
    project: &str,
    rule: &str,
    since: i64,
    limit: i64,
    keep: impl Fn(&str) -> bool,
) -> Result<ViolationReport, String> {
    let rows = sqlx::query_as::<_, (i64, i64, String, String, String, i64, i64, String)>(
        "SELECT id, created_at, agent, session_id, turn_id, hits, violations, sample FROM rule_violation
         WHERE project = ?1 AND rule = ?2 AND created_at >= ?3
         ORDER BY created_at DESC, id DESC LIMIT 20000",
    )
    .bind(project)
    .bind(rule)
    .bind(since)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    let kept: Vec<ViolationEntry> = rows
        .into_iter()
        .filter(|row| keep(&row.7))
        .map(
            |(id, at, agent, session_id, turn_id, emoji, violations, sample)| ViolationEntry {
                id,
                at,
                agent,
                session_id,
                turn_id,
                emoji,
                violations,
                sample,
            },
        )
        .collect();
    let mut per_agent: std::collections::BTreeMap<String, (i64, i64)> = Default::default();
    for e in &kept {
        let slot = per_agent.entry(e.agent.clone()).or_default();
        slot.0 += 1;
        slot.1 += e.violations;
    }
    let mut agents: Vec<AgentViolations> = per_agent
        .into_iter()
        .map(|(agent, (turns, violations))| AgentViolations {
            agent,
            turns,
            violations,
        })
        .collect();
    agents.sort_by(|a, b| {
        b.violations
            .cmp(&a.violations)
            .then_with(|| a.agent.cmp(&b.agent))
    });
    Ok(ViolationReport {
        total: agents.iter().map(|a| a.turns).sum(),
        agents,
        entries: kept.into_iter().take(limit.max(0) as usize).collect(),
    })
}

pub async fn report(
    project: &str,
    rule: &str,
    since: i64,
    limit: i64,
    keep: impl Fn(&str) -> bool,
) -> Result<ViolationReport, String> {
    let pool = crate::store::open_pool().await.map_err(|e| e.to_string())?;
    report_kept_in(&pool, project, rule, since, limit, keep).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn violations_are_counted_per_agent() {
        let dir = tempfile::tempdir().unwrap();
        let pool = crate::store::open_pool_at(&dir.path().join("usage.db"))
            .await
            .unwrap();
        for (agent, n, at) in [
            ("claude", 2, 10),
            ("cursor", 1, 20),
            ("claude", 1, 30),
            ("codex", 5, 1),
        ] {
            record_in(
                &pool,
                &Violation {
                    project: "/p".into(),
                    rule: "emoji-moments".into(),
                    agent: agent.into(),
                    session_id: "s".into(),
                    turn_id: format!("t{at}"),
                    hits: n + 1,
                    violations: n,
                    sample: "x".into(),
                    created_at: at,
                },
            )
            .await
            .unwrap();
        }
        let report = report_in(&pool, "/p", "emoji-moments", 5, 10)
            .await
            .unwrap();
        assert_eq!(report.total, 3, "the codex row is older than since");
        assert_eq!(
            report.agents[0],
            AgentViolations {
                agent: "claude".into(),
                turns: 2,
                violations: 3
            }
        );
        assert_eq!(report.entries[0].turn_id, "t30");
        let kept = report_kept_in(&pool, "/p", "emoji-moments", 5, 10, |_| false)
            .await
            .unwrap();
        assert_eq!(
            (kept.total, kept.agents.len(), kept.entries.len()),
            (0, 0, 0),
            "rows the detector no longer flags drop out"
        );
        assert!(report_in(&pool, "/other", "emoji-moments", 0, 10)
            .await
            .unwrap()
            .entries
            .is_empty());
    }
}
