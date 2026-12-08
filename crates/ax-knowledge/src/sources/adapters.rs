//! The production source adapters together, and what they share.
//!
//! [`all`] builds one read-only adapter per source kind over the project
//! `ax.db` pool:
//!
//! | Adapter | Kind | Reads |
//! |---|---|---|
//! | [`MemorySource`] | `memory` | `memories`, `memory_links`, `memory_anchors`, `memory_tombstones`, `ax_replica_memory_ledger` (when present) |
//! | [`SpecRevisionSource`] | `spec_revision` | `spec_revisions`, `specs`, `approval_events` |
//! | [`PlanRevisionSource`] | `plan_revision` | `plan_revisions`, `plans`, `approval_events` |
//! | [`CodeRelationshipSource`] | `code_relationship` | `edges`, `nodes` |
//! | [`SessionOutcomeSource`] | `session_outcome` | `agent_turns` |
//!
//! No adapter writes, creates a table or runs a migration. A table that does
//! not exist yet (a project that never captured a spec, say) reads as an
//! empty source.
//!
//! **Statement bound.** Every statement is cut to at most
//! [`MAX_STATEMENT_BYTES`] bytes (8 KiB) on a UTF-8 character boundary,
//! after trimming, with no marker. The revision hash is computed over the
//! full source fields, so a change beyond the cut is still a new revision.
//!
//! **Volume bound.** A page holds at most `min(limit, batch_size)` rows
//! ([`SourceOptions::batch_size`], the store's `batchSize`). The code graph
//! is the one source that can be very large, so it is also capped in total
//! ([`SourceOptions::max_graph_edges`]): the first current edges of the
//! kinds `calls`, `imports`, `extends`, `implements`, `overrides` and
//! `instantiates`, in edge id order; see [`CodeRelationshipSource`].
//!
//! **Replica-origin data (P14 decisions 1 and 5).** Replicated memories are
//! never authoritative, and are served as revoked once the checkout's
//! replica lease ([`SourceOptions::replica_lease`]) has ended; a replica
//! copy of a memory this node holds natively is not served at all (F10).
//! Peer code graphs projected under `ax-replica/` ids are not sources. See
//! [`MemorySource`] and [`CodeRelationshipSource`].

use sqlx::SqlitePool;

use crate::config::{StoreLimits, DEFAULT_BATCH_SIZE};
use crate::error::Result;
use crate::project::ReplicaLease;
use crate::sources::graph::CodeRelationshipSource;
use crate::sources::memory::MemorySource;
use crate::sources::session::SessionOutcomeSource;
use crate::sources::spec::{PlanRevisionSource, SpecRevisionSource};
use crate::sources::{Cursor, Page, Source, SourceRecord};

/// Upper bound of a statement in bytes (8 KiB).
pub const MAX_STATEMENT_BYTES: usize = 8 * 1024;

/// Default total cap of code-graph edges one run sees.
pub const DEFAULT_MAX_GRAPH_EDGES: usize = 20_000;

/// Volume bounds of the adapters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SourceOptions {
    /// Rows per page at most, whatever `limit` the caller passes.
    pub batch_size: usize,
    /// Current code-graph edges served at most (the first ones in edge id
    /// order).
    pub max_graph_edges: usize,
    /// The replica lease of this checkout (P14 decision 5), from
    /// [`crate::project::read_replica_binding`]. While it does not admit
    /// replica-origin sources, the memory source serves them as
    /// [`crate::sources::Authority::Revoked`]. Defaults to
    /// [`ReplicaLease::Unbound`] (the lease does not apply).
    pub replica_lease: ReplicaLease,
}

impl Default for SourceOptions {
    fn default() -> Self {
        Self {
            batch_size: usize::try_from(DEFAULT_BATCH_SIZE).unwrap_or(200),
            max_graph_edges: DEFAULT_MAX_GRAPH_EDGES,
            replica_lease: ReplicaLease::Unbound,
        }
    }
}

impl SourceOptions {
    /// The options a store's limits imply (`batchSize`), with the default
    /// graph cap.
    pub fn from_limits(limits: &StoreLimits) -> Self {
        Self {
            batch_size: usize::try_from(limits.batch_size)
                .unwrap_or(usize::MAX)
                .max(1),
            ..Self::default()
        }
    }

    /// The rows one page may hold: at least 1, at most `batch_size`.
    pub fn page_rows(&self, limit: usize) -> usize {
        limit.min(self.batch_size).max(1)
    }

    /// These options with the checkout's replica lease (P14 decision 5).
    pub fn with_replica_lease(self, replica_lease: ReplicaLease) -> Self {
        Self {
            replica_lease,
            ..self
        }
    }
}

/// Every production adapter over the project `ax.db` pool, in a fixed order:
/// memories, spec revisions, plan revisions, code relationships, session
/// outcomes.
pub fn all(pool: &SqlitePool, options: SourceOptions) -> Vec<Box<dyn Source>> {
    vec![
        Box::new(MemorySource::new(pool.clone(), options)),
        Box::new(SpecRevisionSource::new(pool.clone(), options)),
        Box::new(PlanRevisionSource::new(pool.clone(), options)),
        Box::new(CodeRelationshipSource::new(pool.clone(), options)),
        Box::new(SessionOutcomeSource::new(pool.clone(), options)),
    ]
}

/// `text` trimmed and cut to [`MAX_STATEMENT_BYTES`] on a character
/// boundary.
pub fn bound_statement(text: &str) -> String {
    let text = text.trim();
    if text.len() <= MAX_STATEMENT_BYTES {
        return text.to_string();
    }
    let mut end = MAX_STATEMENT_BYTES;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].trim_end().to_string()
}

/// A title and a body as one statement: either alone when the other is
/// empty, otherwise the title, a blank line and the body. Bounded.
pub fn titled_statement(title: &str, body: &str) -> String {
    let title = title.trim();
    let body = body.trim();
    let joined = match (title.is_empty(), body.is_empty()) {
        (true, _) => body.to_string(),
        (false, true) => title.to_string(),
        (false, false) => format!("{title}\n\n{body}"),
    };
    bound_statement(&joined)
}

/// Whether `table` exists in the main schema. Reads only.
pub(crate) async fn table_exists(pool: &SqlitePool, table: &str) -> Result<bool> {
    let found: Option<i64> =
        sqlx::query_scalar("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1")
            .bind(table)
            .fetch_optional(pool)
            .await?;
    Ok(found.is_some())
}

/// A row count as an SQL `LIMIT` value.
pub(crate) fn sql_limit(rows: usize) -> i64 {
    i64::try_from(rows).unwrap_or(i64::MAX)
}

/// The page made from up to `rows + 1` records read in cursor order: the
/// extra record only tells that another page follows.
pub(crate) fn page_of(mut records: Vec<SourceRecord>, rows: usize) -> Page {
    let more = records.len() > rows;
    records.truncate(rows);
    let next = if more {
        records.last().map(Cursor::after)
    } else {
        None
    };
    Page { records, next }
}

/// The page of `records` (any order) strictly after `cursor`, for sources
/// small enough to read whole.
pub(crate) fn page_in_memory(
    mut records: Vec<SourceRecord>,
    cursor: Option<&Cursor>,
    rows: usize,
) -> Page {
    records.sort_by(|a, b| {
        a.updated_at_ms
            .cmp(&b.updated_at_ms)
            .then_with(|| a.id.cmp(&b.id))
    });
    let after: Vec<SourceRecord> = records
        .into_iter()
        .filter(|record| match cursor {
            None => true,
            Some(cursor) => {
                (record.updated_at_ms, record.id.as_str())
                    > (cursor.updated_at_ms, cursor.id.as_str())
            }
        })
        .take(rows.saturating_add(1))
        .collect();
    page_of(after, rows)
}

/// `true`/`false` as revision field text.
pub(crate) fn flag(value: bool) -> &'static str {
    if value {
        "true"
    } else {
        "false"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statements_are_bounded_on_a_character_boundary() {
        let long = "é".repeat(MAX_STATEMENT_BYTES);
        let bounded = bound_statement(&long);
        assert!(bounded.len() <= MAX_STATEMENT_BYTES);
        assert!(bounded.chars().all(|c| c == 'é'));
        assert_eq!(bound_statement("  short  "), "short");
        assert_eq!(titled_statement("Title", ""), "Title");
        assert_eq!(titled_statement("", "Body"), "Body");
        assert_eq!(titled_statement("Title", "Body"), "Title\n\nBody");
    }

    #[test]
    fn pages_are_at_least_one_row_and_at_most_a_batch() {
        let options = SourceOptions {
            batch_size: 5,
            max_graph_edges: 10,
            ..SourceOptions::default()
        };
        assert_eq!(options.replica_lease, ReplicaLease::Unbound);
        assert_eq!(
            options
                .with_replica_lease(ReplicaLease::Refused)
                .replica_lease,
            ReplicaLease::Refused
        );
        assert_eq!(options.page_rows(0), 1);
        assert_eq!(options.page_rows(3), 3);
        assert_eq!(options.page_rows(50), 5);
        let limits = StoreLimits {
            batch_size: 7,
            ..StoreLimits::default()
        };
        assert_eq!(SourceOptions::from_limits(&limits).batch_size, 7);
    }
}
