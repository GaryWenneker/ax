//! Where a suggestion waits for a person. A capability writes a proposal; it
//! never applies one. Deciding needs the permission the proposal names, and
//! applying an approved proposal is done by the caller through the existing
//! function for that object (a spec revision, a memory confirm), under the
//! approver's identity.

use sqlx::{Row, SqlitePool};

use crate::contract::IntelligenceProposal;
use crate::error::IntelligenceError;

pub const PENDING: &str = "pending";
pub const APPROVED: &str = "approved";
pub const REJECTED: &str = "rejected";
pub const REVISION_REQUESTED: &str = "revision_requested";
pub const ROLLED_BACK: &str = "rolled_back";

fn storage(error: sqlx::Error) -> IntelligenceError {
    IntelligenceError::Storage(error.to_string())
}

/// Store a new proposal as `pending`, whatever status it carries. A proposal
/// with the same id is not overwritten.
pub async fn create(
    pool: &SqlitePool,
    proposal: &IntelligenceProposal,
) -> Result<bool, IntelligenceError> {
    let mut stored = proposal.clone();
    stored.status = PENDING.into();
    let json = serde_json::to_string(&stored)
        .map_err(|error| IntelligenceError::Storage(error.to_string()))?;
    let done = sqlx::query(
        "INSERT OR IGNORE INTO intelligence_proposals (proposal_id, project_id, status, proposal_json, created_at_ms)
         VALUES (?, ?, 'pending', ?, ?)",
    )
    .bind(&stored.proposal_id)
    .bind(&stored.project_id)
    .bind(json)
    .bind(stored.created_at_ms)
    .execute(pool)
    .await
    .map_err(storage)?;
    Ok(done.rows_affected() == 1)
}

fn from_row(row: &sqlx::sqlite::SqliteRow) -> Option<IntelligenceProposal> {
    let mut proposal: IntelligenceProposal =
        serde_json::from_str(&row.get::<String, _>("proposal_json")).ok()?;
    // The column is the truth for the status; the JSON is what was proposed.
    proposal.status = row.get("status");
    Some(proposal)
}

/// One project's proposals, newest first, optionally of one status.
pub async fn list(
    pool: &SqlitePool,
    project_id: &str,
    status: Option<&str>,
) -> Result<Vec<IntelligenceProposal>, IntelligenceError> {
    let rows = sqlx::query(
        "SELECT status, proposal_json FROM intelligence_proposals WHERE project_id = ? AND (? IS NULL OR status = ?)
         ORDER BY created_at_ms DESC, proposal_id DESC",
    )
    .bind(project_id)
    .bind(status)
    .bind(status)
    .fetch_all(pool)
    .await
    .map_err(storage)?;
    Ok(rows.iter().filter_map(from_row).collect())
}

pub async fn get(
    pool: &SqlitePool,
    project_id: &str,
    proposal_id: &str,
) -> Result<Option<IntelligenceProposal>, IntelligenceError> {
    let row = sqlx::query("SELECT status, proposal_json FROM intelligence_proposals WHERE project_id = ? AND proposal_id = ?")
        .bind(project_id)
        .bind(proposal_id)
        .fetch_optional(pool)
        .await
        .map_err(storage)?;
    Ok(row.as_ref().and_then(from_row))
}

/// Who decides, and with which permissions.
pub struct Decider<'a> {
    pub principal: &'a str,
    pub scopes: &'a [String],
}

/// Move a proposal to `to`. Allowed moves: `pending` or `revision_requested`
/// to `approved`, `rejected` or `revision_requested`; `approved` to
/// `rolled_back`. The decider needs the permission the proposal requires.
/// Returns the proposal as it is after the move.
pub async fn decide(
    pool: &SqlitePool,
    project_id: &str,
    proposal_id: &str,
    to: &str,
    decider: &Decider<'_>,
    now_ms: i64,
) -> Result<IntelligenceProposal, IntelligenceError> {
    let proposal = get(pool, project_id, proposal_id)
        .await?
        .ok_or_else(|| IntelligenceError::Storage("no such proposal".into()))?;
    if decider.principal.is_empty()
        || !decider
            .scopes
            .iter()
            .any(|scope| *scope == proposal.requires)
    {
        return Err(IntelligenceError::PermissionDenied);
    }
    let from: &[&str] = match to {
        APPROVED | REJECTED | REVISION_REQUESTED => &[PENDING, REVISION_REQUESTED],
        ROLLED_BACK => &[APPROVED],
        _ => {
            return Err(IntelligenceError::ConfigInvalid {
                key: "status".into(),
                reason: "is not a decision".into(),
            })
        }
    };
    if !from.contains(&proposal.status.as_str()) {
        return Err(IntelligenceError::ConfigInvalid {
            key: "status".into(),
            reason: format!("a proposal that is {} cannot become {to}", proposal.status),
        });
    }
    // The status in the WHERE clause makes two deciders at once safe: one wins.
    let done = sqlx::query(
        "UPDATE intelligence_proposals SET status = ?, decided_at_ms = ?, decided_by = ?
         WHERE project_id = ? AND proposal_id = ? AND status = ?",
    )
    .bind(to)
    .bind(now_ms)
    .bind(decider.principal)
    .bind(project_id)
    .bind(proposal_id)
    .bind(&proposal.status)
    .execute(pool)
    .await
    .map_err(storage)?;
    if done.rows_affected() != 1 {
        return Err(IntelligenceError::ConfigInvalid {
            key: "status".into(),
            reason: "the proposal was decided by someone else just now".into(),
        });
    }
    let mut decided = proposal;
    decided.status = to.to_string();
    Ok(decided)
}
