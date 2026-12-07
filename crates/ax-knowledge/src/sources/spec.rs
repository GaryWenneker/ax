//! Specification and plan revisions as sources (P06.A, decision 3).
//!
//! Reads the project `ax.db` only (tables of `ax_usage` `spec_hierarchy`):
//! - `spec_revisions`: `spec_id`, `version`, `status`, `body`,
//!   `content_hash`, `created_at`; `specs`: `id`, `title`;
//! - `plan_revisions`: `plan_id`, `version`, `status`, `body`,
//!   `content_hash`, `created_at`; `plans`: `id`, `title`;
//! - `approval_events` (when present): `artifact_kind`, `artifact_id`,
//!   `version`, `created_at`.
//!
//! The adapters never call `ensure_hierarchy_schema` (it may write): when
//! the revision or title table does not exist the source is empty.
//!
//! **Ids** are `<spec id>@<version>` and `<plan id>@<version>`.
//!
//! **Authority:** `approved` and `superseded` revisions are
//! [`Authority::Authoritative`]; a `draft` (or any unknown status) is
//! [`Authority::Unverified`]; `change_requested` is [`Authority::Rejected`].
//!
//! **Supersession** follows the approval order, not the version order. The
//! authoritative revisions (`approved` and `superseded`) of one artifact are
//! ordered by when they were last approved: the newest `approved` approval
//! event of that exact version, or, for a revision without one (the spec
//! registry path writes no event), its `created_at`; ties go by version.
//! Each `superseded` revision is superseded by the next revision in that
//! order. A `superseded` revision that comes last (inconsistent data) is
//! linked to the currently `approved` revision, when there is one. So when
//! version 3 is approved and version 2 is approved again afterwards,
//! version 2 supersedes version 3, and version 3 supersedes what was
//! approved before it.
//!
//! **Statement:** the artifact title, a blank line and the revision body,
//! bounded to [`crate::sources::adapters::MAX_STATEMENT_BYTES`].
//!
//! **Revision:** [`revision_hash`] over the id, `content_hash`, status, title
//! and the supersedes list.
//!
//! **Order:** `updated_at` is the later of the revision's `created_at` and
//! the newest approval event of the same artifact at any version (an
//! approval can supersede any other revision of the artifact). An approval
//! that writes no event (the spec registry path) leaves `updated_at`
//! unchanged; [`Source::revisions`] then reports the new revision. Spec and
//! plan tables are small, so every call reads them whole and pages in memory.

use std::collections::BTreeMap;

use sqlx::{Row, SqlitePool};

use crate::canonical::revision_hash;
use crate::error::Result;
use crate::model::{KnowledgeType, SourceKind};
use crate::sources::adapters::{page_in_memory, table_exists, titled_statement, SourceOptions};
use crate::sources::{Authority, BoxFuture, Cursor, Page, Source, SourceRecord, SourceScope};

/// The authority of a spec or plan revision status.
pub fn revision_authority(status: &str) -> Authority {
    match status.trim() {
        "approved" | "superseded" => Authority::Authoritative,
        "change_requested" => Authority::Rejected,
        _ => Authority::Unverified,
    }
}

/// Which artifact family an adapter reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Family {
    Spec,
    Plan,
}

impl Family {
    fn kind(self) -> SourceKind {
        match self {
            Family::Spec => SourceKind::SpecRevision,
            Family::Plan => SourceKind::PlanRevision,
        }
    }

    fn knowledge_type(self) -> KnowledgeType {
        match self {
            Family::Spec => KnowledgeType::Specification,
            Family::Plan => KnowledgeType::Plan,
        }
    }

    fn tables(self) -> (&'static str, &'static str) {
        match self {
            Family::Spec => ("spec_revisions", "specs"),
            Family::Plan => ("plan_revisions", "plans"),
        }
    }

    fn artifact_kind(self) -> &'static str {
        match self {
            Family::Spec => "spec",
            Family::Plan => "plan",
        }
    }

    fn rows_sql(self) -> &'static str {
        match self {
            Family::Spec => {
                "SELECT r.spec_id AS artifact_id, r.version AS version, r.status AS status,
                        r.body AS body, r.content_hash AS content_hash,
                        r.created_at AS created_at, COALESCE(s.title, '') AS title
                   FROM spec_revisions r LEFT JOIN specs s ON s.id = r.spec_id"
            }
            Family::Plan => {
                "SELECT r.plan_id AS artifact_id, r.version AS version, r.status AS status,
                        r.body AS body, r.content_hash AS content_hash,
                        r.created_at AS created_at, COALESCE(p.title, '') AS title
                   FROM plan_revisions r LEFT JOIN plans p ON p.id = r.plan_id"
            }
        }
    }
}

struct RevisionRow {
    artifact_id: String,
    version: i64,
    status: String,
    body: String,
    content_hash: String,
    created_at: i64,
    title: String,
}

/// The shared reader of both families.
#[derive(Debug, Clone)]
struct RevisionReader {
    pool: SqlitePool,
    options: SourceOptions,
    family: Family,
}

impl RevisionReader {
    async fn records(&self) -> Result<Vec<SourceRecord>> {
        let (revisions, titles) = self.family.tables();
        if !table_exists(&self.pool, revisions).await? || !table_exists(&self.pool, titles).await? {
            return Ok(Vec::new());
        }
        let rows = sqlx::query(self.family.rows_sql())
            .fetch_all(&self.pool)
            .await?
            .iter()
            .map(|row| -> Result<RevisionRow> {
                Ok(RevisionRow {
                    artifact_id: row.try_get("artifact_id")?,
                    version: row.try_get("version")?,
                    status: row.try_get("status")?,
                    body: row.try_get("body")?,
                    content_hash: row.try_get("content_hash")?,
                    created_at: row.try_get("created_at")?,
                    title: row.try_get("title")?,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let approvals = self.approvals().await?;
        Ok(build_records(self.family, rows, &approvals))
    }

    /// `(artifact id, version, created_at)` of every approval event of this
    /// family; empty when the table does not exist.
    async fn approvals(&self) -> Result<Vec<(String, i64, i64)>> {
        if !table_exists(&self.pool, "approval_events").await? {
            return Ok(Vec::new());
        }
        let rows = sqlx::query(
            "SELECT artifact_id, version, created_at FROM approval_events
             WHERE artifact_kind = ?1 AND action = 'approved'",
        )
        .bind(self.family.artifact_kind())
        .fetch_all(&self.pool)
        .await?;
        rows.iter()
            .map(|row| -> Result<(String, i64, i64)> {
                Ok((
                    row.try_get::<String, _>("artifact_id")?,
                    row.try_get::<i64, _>("version")?,
                    row.try_get::<i64, _>("created_at")?,
                ))
            })
            .collect()
    }

    async fn read_page(&self, cursor: Option<&Cursor>, limit: usize) -> Result<Page> {
        let records = self.records().await?;
        Ok(page_in_memory(
            records,
            cursor,
            self.options.page_rows(limit),
        ))
    }

    async fn read_revisions(&self) -> Result<Vec<(String, String)>> {
        Ok(self
            .records()
            .await?
            .into_iter()
            .map(|record| (record.id, record.revision))
            .collect())
    }
}

/// When `row` was last approved: its newest approval event, else its
/// creation time.
fn approval_time(row: &RevisionRow, approvals: &[(String, i64, i64)]) -> i64 {
    approvals
        .iter()
        .filter(|(artifact, version, _)| *artifact == row.artifact_id && *version == row.version)
        .map(|(_, _, at)| *at)
        .max()
        .unwrap_or(row.created_at)
}

/// Per artifact: the revision index each authoritative revision supersedes
/// (see the module documentation).
fn supersession_chain(rows: &[RevisionRow], approvals: &[(String, i64, i64)]) -> Vec<Vec<usize>> {
    let mut supersedes: Vec<Vec<usize>> = vec![Vec::new(); rows.len()];
    let mut by_artifact: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (index, row) in rows.iter().enumerate() {
        if revision_authority(&row.status) == Authority::Authoritative {
            by_artifact
                .entry(row.artifact_id.as_str())
                .or_default()
                .push(index);
        }
    }
    for indexes in by_artifact.values_mut() {
        indexes.sort_by_key(|&index| (approval_time(&rows[index], approvals), rows[index].version));
        let current = indexes
            .iter()
            .rev()
            .copied()
            .find(|&index| rows[index].status.trim() == "approved");
        for (position, &index) in indexes.iter().enumerate() {
            if rows[index].status.trim() != "superseded" {
                continue;
            }
            let next = indexes.get(position + 1).copied().or(current);
            if let Some(next) = next.filter(|&next| next != index) {
                supersedes[next].push(index);
            }
        }
    }
    supersedes
}

fn build_records(
    family: Family,
    rows: Vec<RevisionRow>,
    approvals: &[(String, i64, i64)],
) -> Vec<SourceRecord> {
    let chain = supersession_chain(&rows, approvals);
    rows.iter()
        .enumerate()
        .map(|(index, row)| {
            let id = format!("{}@{}", row.artifact_id, row.version);
            let status = row.status.trim();
            let authority = revision_authority(status);
            let mut supersedes: Vec<String> = chain[index]
                .iter()
                .map(|&older| format!("{}@{}", rows[older].artifact_id, rows[older].version))
                .collect();
            supersedes.sort();
            supersedes.dedup();
            let approved_at = approvals
                .iter()
                .filter(|(artifact, _, _)| *artifact == row.artifact_id)
                .map(|(_, _, at)| *at)
                .max()
                .unwrap_or(0);
            let supersedes_text = supersedes.join("\n");
            let revision = revision_hash(&[
                ("id", &id),
                ("content_hash", &row.content_hash),
                ("status", status),
                ("title", &row.title),
                ("supersedes", &supersedes_text),
            ]);
            SourceRecord {
                kind: family.kind(),
                id,
                revision,
                statement: titled_statement(&row.title, &row.body),
                knowledge_type: family.knowledge_type(),
                authority,
                tags: Vec::new(),
                author: None,
                created_at_ms: row.created_at,
                updated_at_ms: row.created_at.max(approved_at),
                enabled: true,
                supersedes,
                anchors_stale: false,
                instruction_like: false,
                scope: SourceScope::from_tags::<&str>(&[], None),
            }
        })
        .collect()
}

/// Read-only adapter over specification revisions.
#[derive(Debug, Clone)]
pub struct SpecRevisionSource {
    reader: RevisionReader,
}

impl SpecRevisionSource {
    /// An adapter over the project `ax.db` pool.
    pub fn new(pool: SqlitePool, options: SourceOptions) -> Self {
        Self {
            reader: RevisionReader {
                pool,
                options,
                family: Family::Spec,
            },
        }
    }
}

impl Source for SpecRevisionSource {
    fn kind(&self) -> SourceKind {
        SourceKind::SpecRevision
    }

    fn page<'a>(&'a self, cursor: Option<&'a Cursor>, limit: usize) -> BoxFuture<'a, Result<Page>> {
        Box::pin(self.reader.read_page(cursor, limit))
    }

    fn revisions(&self) -> BoxFuture<'_, Result<Vec<(String, String)>>> {
        Box::pin(self.reader.read_revisions())
    }
}

/// Read-only adapter over plan revisions.
#[derive(Debug, Clone)]
pub struct PlanRevisionSource {
    reader: RevisionReader,
}

impl PlanRevisionSource {
    /// An adapter over the project `ax.db` pool.
    pub fn new(pool: SqlitePool, options: SourceOptions) -> Self {
        Self {
            reader: RevisionReader {
                pool,
                options,
                family: Family::Plan,
            },
        }
    }
}

impl Source for PlanRevisionSource {
    fn kind(&self) -> SourceKind {
        SourceKind::PlanRevision
    }

    fn page<'a>(&'a self, cursor: Option<&'a Cursor>, limit: usize) -> BoxFuture<'a, Result<Page>> {
        Box::pin(self.reader.read_page(cursor, limit))
    }

    fn revisions(&self) -> BoxFuture<'_, Result<Vec<(String, String)>>> {
        Box::pin(self.reader.read_revisions())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(version: i64, status: &str) -> RevisionRow {
        RevisionRow {
            artifact_id: "s".into(),
            version,
            status: status.into(),
            body: format!("body {version}"),
            content_hash: format!("h{version}"),
            created_at: version * 10,
            title: "Title".into(),
        }
    }

    #[test]
    fn statuses_map_to_authority() {
        assert_eq!(revision_authority("approved"), Authority::Authoritative);
        assert_eq!(revision_authority("superseded"), Authority::Authoritative);
        assert_eq!(revision_authority("draft"), Authority::Unverified);
        assert_eq!(revision_authority("change_requested"), Authority::Rejected);
        assert_eq!(revision_authority("other"), Authority::Unverified);
    }

    #[test]
    fn approved_revisions_supersede_in_approval_order() {
        let rows = vec![
            row(1, "superseded"),
            row(2, "superseded"),
            row(3, "draft"),
            row(4, "approved"),
        ];
        let approvals = vec![("s".to_string(), 4, 100), ("s".to_string(), 2, 50)];
        let records = build_records(Family::Spec, rows, &approvals);
        let by_id: BTreeMap<&str, &SourceRecord> =
            records.iter().map(|r| (r.id.as_str(), r)).collect();
        assert!(by_id["s@1"].supersedes.is_empty());
        assert_eq!(by_id["s@2"].supersedes, vec!["s@1"]);
        assert!(by_id["s@3"].supersedes.is_empty());
        assert_eq!(by_id["s@4"].supersedes, vec!["s@2"]);
        assert_eq!(by_id["s@1"].updated_at_ms, 100);
        assert_eq!(by_id["s@3"].updated_at_ms, 100);
        assert_eq!(by_id["s@4"].updated_at_ms, 100);
        assert_eq!(by_id["s@4"].statement, "Title\n\nbody 4");
        assert_eq!(by_id["s@4"].knowledge_type, KnowledgeType::Specification);
    }

    #[test]
    fn re_approving_an_older_version_follows_the_approval_order() {
        // v1 approved at 10, v2 at 20, v3 at 30, then v2 again at 40: v3 is
        // superseded and v2 is the approved revision.
        let rows = vec![
            row(1, "superseded"),
            row(2, "approved"),
            row(3, "superseded"),
        ];
        let approvals = vec![
            ("s".to_string(), 1, 10),
            ("s".to_string(), 2, 20),
            ("s".to_string(), 3, 30),
            ("s".to_string(), 2, 40),
        ];
        let records = build_records(Family::Plan, rows, &approvals);
        let by_id: BTreeMap<&str, &SourceRecord> =
            records.iter().map(|r| (r.id.as_str(), r)).collect();
        assert_eq!(by_id["s@2"].supersedes, vec!["s@3"]);
        assert_eq!(by_id["s@3"].supersedes, vec!["s@1"]);
        assert!(by_id["s@1"].supersedes.is_empty());
        // Every revision moved with the latest approval of the artifact.
        for id in ["s@1", "s@2", "s@3"] {
            assert_eq!(by_id[id].updated_at_ms, 40, "{id}");
        }
        assert_eq!(by_id["s@2"].knowledge_type, KnowledgeType::Plan);
    }

    #[test]
    fn a_trailing_superseded_revision_links_to_the_approved_one() {
        // Without events the order is the creation time: v2 (created 20)
        // is approved, v3 (created 30) is superseded after it.
        let rows = vec![row(2, "approved"), row(3, "superseded")];
        let records = build_records(Family::Spec, rows, &[]);
        let by_id: BTreeMap<&str, &SourceRecord> =
            records.iter().map(|r| (r.id.as_str(), r)).collect();
        assert_eq!(by_id["s@2"].supersedes, vec!["s@3"]);
        assert!(by_id["s@3"].supersedes.is_empty());
    }
}
