//! Adaptive Intelligence: ax gets better by changing its own settings, under
//! control. Nothing is trained. A strategy is a named set of parameters with
//! a version; a new version is a proposal, and it becomes active only when
//! three things hold: it was measured against the active one on the holdout
//! part of a dataset, the measurement says `better`, and a person approved
//! the proposal. Rollback puts the previous version back as it was.
//!
//! Signals (what was delivered, accepted, corrected) are collected as
//! feedback rows. A count of those is a correlation, and is reported as one.

use serde_json::Value;
use sqlx::{Row, SqlitePool};

use crate::contract::{
    EvaluationResult, IntelligenceEvidence, IntelligenceFeedback, IntelligenceProposal,
    CONTRACT_VERSION,
};
use crate::error::IntelligenceError;
use crate::evaluation::Comparison;
use crate::proposals;

/// The permission a person needs to change how ax behaves.
pub const REQUIRES: &str = "ax:admin";

fn storage(error: sqlx::Error) -> IntelligenceError {
    IntelligenceError::Storage(error.to_string())
}

fn refused(reason: &str) -> IntelligenceError {
    IntelligenceError::ConfigInvalid {
        key: "strategy".into(),
        reason: reason.into(),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Strategy {
    /// What it tunes, e.g. `context.thresholds` or `routing.context`.
    pub profile_id: String,
    pub version: u32,
    pub active: bool,
    pub params: Value,
}

fn from_row(row: &sqlx::sqlite::SqliteRow) -> Strategy {
    Strategy {
        profile_id: row.get("profile_id"),
        version: row.get::<i64, _>("version") as u32,
        active: row.get("active"),
        params: serde_json::from_str(&row.get::<String, _>("profile_json")).unwrap_or(Value::Null),
    }
}

pub async fn versions(
    pool: &SqlitePool,
    project_id: &str,
    profile_id: &str,
) -> Result<Vec<Strategy>, IntelligenceError> {
    let rows = sqlx::query("SELECT profile_id, version, active, profile_json FROM intelligence_profiles WHERE project_id = ? AND profile_id = ? ORDER BY version")
        .bind(project_id)
        .bind(profile_id)
        .fetch_all(pool)
        .await
        .map_err(storage)?;
    Ok(rows.iter().map(from_row).collect())
}

pub async fn active(
    pool: &SqlitePool,
    project_id: &str,
    profile_id: &str,
) -> Result<Option<Strategy>, IntelligenceError> {
    Ok(versions(pool, project_id, profile_id)
        .await?
        .into_iter()
        .find(|strategy| strategy.active))
}

fn target(profile_id: &str, version: u32) -> String {
    format!("{profile_id}@{version}")
}

/// Store a candidate as the next version, inactive, and open a proposal for
/// it. Returns the candidate and the proposal.
pub async fn propose(
    pool: &SqlitePool,
    project_id: &str,
    profile_id: &str,
    params: &Value,
    reason: &str,
    evidence: &[String],
    now_ms: i64,
) -> Result<(Strategy, IntelligenceProposal), IntelligenceError> {
    if profile_id.is_empty() || !params.is_object() || reason.trim().is_empty() {
        return Err(refused(
            "needs a profile id, parameters as an object, and a reason",
        ));
    }
    if evidence.is_empty() {
        return Err(refused(
            "a strategy change needs evidence: the ids of the evaluations or feedback it rests on",
        ));
    }
    let existing = versions(pool, project_id, profile_id).await?;
    let version = existing.last().map_or(1, |last| last.version + 1);
    let current = existing.iter().find(|strategy| strategy.active);
    sqlx::query("INSERT INTO intelligence_profiles (profile_id, version, project_id, active, profile_json, created_at_ms) VALUES (?, ?, ?, 0, ?, ?)")
        .bind(profile_id)
        .bind(i64::from(version))
        .bind(project_id)
        .bind(params.to_string())
        .bind(now_ms)
        .execute(pool)
        .await
        .map_err(storage)?;
    let proposal = IntelligenceProposal {
        schema_version: CONTRACT_VERSION,
        proposal_id: format!(
            "strategy-{}",
            &blake3::hash(format!("{project_id}\n{profile_id}\n{version}").as_bytes()).to_hex()
                [..20]
        ),
        project_id: project_id.to_string(),
        target_kind: "strategy".into(),
        target_id: target(profile_id, version),
        original: current
            .map(|strategy| strategy.params.to_string())
            .unwrap_or_else(|| "{}".into()),
        proposed: params.to_string(),
        reason: reason.to_string(),
        evidence: evidence
            .iter()
            .map(|id| IntelligenceEvidence {
                source_id: id.clone(),
                locator: None,
                quote: None,
            })
            .collect(),
        expected_impact:
            "Measured on the holdout set before activation; see the evaluation it cites.".into(),
        requires: REQUIRES.into(),
        rollback: format!(
            "Activate version {} of {profile_id} again.",
            current.map_or(0, |strategy| strategy.version)
        ),
        status: proposals::PENDING.into(),
        created_at_ms: now_ms,
    };
    proposals::create(pool, &proposal).await?;
    Ok((
        Strategy {
            profile_id: profile_id.to_string(),
            version,
            active: false,
            params: params.clone(),
        },
        proposal,
    ))
}

/// What activation rests on.
pub struct Basis<'a> {
    /// The proposal for this version, as stored.
    pub proposal: &'a IntelligenceProposal,
    /// The candidate's stored result, on the holdout part.
    pub result: &'a EvaluationResult,
    /// Candidate against the active strategy, on the same examples.
    pub comparison: &'a Comparison,
    /// The model that produced the candidate's outputs, and the one that
    /// judged them, as `provider/model`. Empty when no model judged.
    pub generator: &'a str,
    pub judge: &'a str,
}

/// Make `version` the active strategy. Refused unless the proposal for
/// exactly this version is approved, the result is a holdout result, the
/// comparison says `better`, and no model judged its own output.
pub async fn activate(
    pool: &SqlitePool,
    project_id: &str,
    profile_id: &str,
    version: u32,
    basis: &Basis<'_>,
) -> Result<Strategy, IntelligenceError> {
    if basis.proposal.project_id != project_id
        || basis.proposal.target_kind != "strategy"
        || basis.proposal.target_id != target(profile_id, version)
    {
        return Err(refused("the proposal is for something else"));
    }
    if basis.proposal.status != proposals::APPROVED {
        return Err(IntelligenceError::PermissionDenied);
    }
    if basis.result.split != "holdout" {
        return Err(refused(
            "the result is not from the holdout part of a dataset",
        ));
    }
    if basis.comparison.verdict != "better" {
        return Err(refused(
            "the measurement does not show the candidate to be better",
        ));
    }
    if !basis.judge.is_empty() && basis.judge == basis.generator {
        return Err(refused("a model may not judge its own output"));
    }
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await.map_err(storage)?;
    let exists = sqlx::query("SELECT COUNT(*) AS n FROM intelligence_profiles WHERE project_id = ? AND profile_id = ? AND version = ?")
        .bind(project_id)
        .bind(profile_id)
        .bind(i64::from(version))
        .fetch_one(&mut *tx)
        .await
        .map_err(storage)?;
    if exists.get::<i64, _>("n") != 1 {
        return Err(refused("no such version"));
    }
    sqlx::query("UPDATE intelligence_profiles SET active = (version = ?) WHERE project_id = ? AND profile_id = ?")
        .bind(i64::from(version))
        .bind(project_id)
        .bind(profile_id)
        .execute(&mut *tx)
        .await
        .map_err(storage)?;
    tx.commit().await.map_err(storage)?;
    active(pool, project_id, profile_id)
        .await?
        .ok_or_else(|| refused("activation did not take"))
}

/// Put the version before the active one back. With no earlier version the
/// profile has no active strategy again, which is the built-in behaviour.
pub async fn rollback(
    pool: &SqlitePool,
    project_id: &str,
    profile_id: &str,
) -> Result<Option<Strategy>, IntelligenceError> {
    let all = versions(pool, project_id, profile_id).await?;
    let Some(current) = all.iter().find(|strategy| strategy.active) else {
        return Err(refused("nothing is active"));
    };
    let previous = all
        .iter()
        .filter(|strategy| strategy.version < current.version)
        .next_back()
        .map(|strategy| strategy.version);
    sqlx::query("UPDATE intelligence_profiles SET active = (version = ?) WHERE project_id = ? AND profile_id = ?")
        .bind(previous.map(i64::from).unwrap_or(-1))
        .bind(project_id)
        .bind(profile_id)
        .execute(pool)
        .await
        .map_err(storage)?;
    active(pool, project_id, profile_id).await
}

/// Record one signal.
pub async fn feedback(
    pool: &SqlitePool,
    feedback: &IntelligenceFeedback,
) -> Result<(), IntelligenceError> {
    if !matches!(
        feedback.kind.as_str(),
        "accepted" | "rejected" | "corrected" | "outcome"
    ) {
        return Err(IntelligenceError::ConfigInvalid {
            key: "kind".into(),
            reason: "must be accepted, rejected, corrected or outcome".into(),
        });
    }
    let json = serde_json::to_string(feedback)
        .map_err(|error| IntelligenceError::Storage(error.to_string()))?;
    sqlx::query("INSERT INTO intelligence_feedback (request_id, project_id, feedback_json, at_ms) VALUES (?, ?, ?, ?)")
        .bind(&feedback.request_id)
        .bind(&feedback.project_id)
        .bind(json)
        .bind(feedback.at_ms)
        .execute(pool)
        .await
        .map_err(storage)?;
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Signals {
    pub accepted: u64,
    pub rejected: u64,
    pub corrected: u64,
    pub outcomes: u64,
    /// Context ids that were rejected or corrected, most often first.
    pub weak_items: Vec<(String, u64)>,
    /// What these numbers are, for whoever reads them.
    pub note: &'static str,
}

/// Counts over one project's feedback. A pattern here is where to look, not
/// proof of what caused it.
pub async fn signals(pool: &SqlitePool, project_id: &str) -> Result<Signals, IntelligenceError> {
    let rows = sqlx::query(
        "SELECT feedback_json FROM intelligence_feedback WHERE project_id = ? ORDER BY id",
    )
    .bind(project_id)
    .fetch_all(pool)
    .await
    .map_err(storage)?;
    let mut out = Signals { note: "Counts of recorded feedback. They show where delivered context was not used; they do not show why.", ..Signals::default() };
    let mut weak: std::collections::BTreeMap<String, u64> = std::collections::BTreeMap::new();
    for row in rows {
        let Ok(item) =
            serde_json::from_str::<IntelligenceFeedback>(&row.get::<String, _>("feedback_json"))
        else {
            continue;
        };
        match item.kind.as_str() {
            "accepted" => out.accepted += 1,
            "rejected" => out.rejected += 1,
            "corrected" => out.corrected += 1,
            _ => out.outcomes += 1,
        }
        if matches!(item.kind.as_str(), "rejected" | "corrected") {
            for id in item.item_ids {
                *weak.entry(id).or_default() += 1;
            }
        }
    }
    out.weak_items = weak.into_iter().collect();
    out.weak_items
        .sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    Ok(out)
}
