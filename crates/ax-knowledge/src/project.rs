//! The project key a knowledge store is keyed by (decision 2, ADR-008).
//!
//! - The replication project id when the server resolved one for the
//!   project ([`ax_memory::provider::ResolvedProject::replication_id`]). No
//!   local table maps a checkout to its replication id yet; that verified
//!   mapping is P12, so callers pass the id they hold from server state and
//!   never from caller input.
//! - Otherwise the per-database offline project identity
//!   ([`ax_memory::offline::project_identity`]), as in P04 decision 6.
//!
//! The local checkout path is recorded as an alias only. It is never the
//! key, so moving a checkout keeps its knowledge.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use crate::error::{KnowledgeError, Result};

/// Where a project key came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeySource {
    /// The replication project id (ADR-008).
    Replication,
    /// The per-database offline identity in `project_metadata`.
    OfflineIdentity,
}

impl KeySource {
    pub fn as_str(self) -> &'static str {
        match self {
            KeySource::Replication => "replication",
            KeySource::OfflineIdentity => "offline_identity",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "replication" => Some(KeySource::Replication),
            "offline_identity" => Some(KeySource::OfflineIdentity),
            _ => None,
        }
    }
}

/// A resolved project key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectKey {
    /// The key records and access scopes carry.
    pub key: String,
    pub source: KeySource,
    /// The canonical local root, recorded as an alias only.
    pub local_alias: Option<String>,
}

impl ProjectKey {
    /// A key the caller already holds. Refused when empty or padded with
    /// whitespace (as `ResolvedProject::activation_key` does).
    pub fn new(
        key: impl Into<String>,
        source: KeySource,
        local_alias: Option<String>,
    ) -> Result<Self> {
        let key = key.into();
        if !usable(&key) {
            return Err(KnowledgeError::Invalid(
                "project key is empty or padded with whitespace".into(),
            ));
        }
        Ok(Self {
            key,
            source,
            local_alias,
        })
    }

    /// The directory name of this project under `learned-memory/`: the key
    /// itself when it is a plain name (letters, digits, `-`, `_`, `.`, at
    /// most 64 characters, not starting with a dot), otherwise `k-` plus 32
    /// hex digits of its blake3 hash. Never contains a path separator.
    pub fn directory_name(&self) -> String {
        let plain = !self.key.is_empty()
            && self.key.len() <= 64
            && !self.key.starts_with('.')
            && self
                .key
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
        if plain {
            self.key.clone()
        } else {
            let hex = blake3::hash(self.key.as_bytes()).to_hex();
            format!("k-{}", &hex.as_str()[..32])
        }
    }
}

fn usable(key: &str) -> bool {
    !key.is_empty() && key.trim() == key
}

/// The canonical form of a project root for the alias: canonicalised when
/// the path exists, as given otherwise.
pub fn canonical_root(root: &Path) -> PathBuf {
    root.canonicalize().unwrap_or_else(|_| root.to_path_buf())
}

/// Resolve the key of the project whose `ax.db` is behind `pool`.
///
/// `replication_id` is the id the server resolved for this project, if any
/// (never caller input). An unusable id (empty or whitespace-padded) is
/// ignored and the offline identity is used. Creating the offline identity
/// writes one `project_metadata` row the first time, exactly as the offline
/// spool does.
pub async fn resolve_project_key(
    pool: &SqlitePool,
    replication_id: Option<&str>,
    root: &Path,
) -> Result<ProjectKey> {
    let alias = Some(canonical_root(root).to_string_lossy().into_owned());
    if let Some(id) = replication_id.filter(|id| usable(id)) {
        return ProjectKey::new(id, KeySource::Replication, alias);
    }
    let identity = ax_memory::offline::project_identity(pool).await?;
    ProjectKey::new(identity, KeySource::OfflineIdentity, alias)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::sqlite::SqlitePoolOptions;

    async fn metadata_pool() -> SqlitePool {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .expect("pool");
        sqlx::query(
            "CREATE TABLE project_metadata (key TEXT PRIMARY KEY, value TEXT NOT NULL, updated_at INTEGER)",
        )
        .execute(&pool)
        .await
        .expect("table");
        pool
    }

    #[tokio::test]
    async fn prefers_the_replication_id() {
        let pool = metadata_pool().await;
        let dir = tempfile::tempdir().expect("tempdir");
        let key = resolve_project_key(&pool, Some("proj-42"), dir.path())
            .await
            .expect("key");
        assert_eq!(key.key, "proj-42");
        assert_eq!(key.source, KeySource::Replication);
        assert!(key.local_alias.is_some());
    }

    #[tokio::test]
    async fn falls_back_to_the_stable_offline_identity() {
        let pool = metadata_pool().await;
        let dir = tempfile::tempdir().expect("tempdir");
        let first = resolve_project_key(&pool, Some(" padded "), dir.path())
            .await
            .expect("key");
        assert_eq!(first.source, KeySource::OfflineIdentity);
        let second = resolve_project_key(&pool, None, dir.path())
            .await
            .expect("key");
        assert_eq!(first.key, second.key);
    }

    #[test]
    fn directory_names_never_escape() {
        let plain = ProjectKey::new("proj-1.a_b", KeySource::Replication, None).expect("key");
        assert_eq!(plain.directory_name(), "proj-1.a_b");
        for odd in ["../etc", "a/b", "..", ".hidden", "x\\y"] {
            let key = ProjectKey::new(odd, KeySource::Replication, None).expect("key");
            let name = key.directory_name();
            assert!(name.starts_with("k-"), "{odd} -> {name}");
            assert_eq!(name.len(), 34);
        }
        assert!(ProjectKey::new("", KeySource::Replication, None).is_err());
        assert!(ProjectKey::new(" a", KeySource::Replication, None).is_err());
    }
}
