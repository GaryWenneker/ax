//! Policy freshness without repeated imports.
//!
//! [`crate::ensure_policy_ready`] walks every policy layer, parses and hashes
//! every rule and skill, and compares them with the stored rows. Policy tools
//! used to run it on every call (preflight, rules, skill, guard, status), so an
//! idle admin polling `ax_status` rescanned the policy every few seconds, and
//! each pass opened a write transaction.
//!
//! [`ensure_policy_fresh`] runs that refresh only when something it depends on
//! changed:
//!
//! - a fingerprint of the policy sources: every file and folder under each
//!   policy layer (project, workspace, global, roots), the config files that
//!   pick the storage mode and layers, and the source and stub files the stored
//!   rows point at. It uses metadata only (size, modification time, inode), so
//!   it reads no file contents;
//! - a signature of the stored rows, so a row written by another process, a
//!   replaced database or a deleted row is noticed;
//! - a reconciliation interval ([`reconcile_interval`]): after it, the refresh
//!   runs once even when nothing looks changed, so an edit that kept the size and
//!   the timestamp of a file is still picked up.
//!
//! Callers for the same project coalesce: one refresh runs at a time per
//! project in this process, and a caller that waited behind it re-checks the
//! fingerprint first, so it finds the policy fresh instead of running the same
//! refresh again. Across processes, the import itself takes the write lock with
//! `BEGIN IMMEDIATE` and only when something changed.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use sqlx::SqlitePool;

use ax_utils::errors::{AxError, DatabaseError};

/// How a call to [`ensure_policy_fresh`] went.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PolicyFreshness {
    /// The stored policy matched the sources; no refresh ran.
    pub cache_hit: bool,
    /// A refresh ran (it writes only rows that changed).
    pub refreshed: bool,
    /// Time spent waiting for another caller's refresh of the same project.
    pub wait_ms: u64,
    /// Time spent on the source fingerprint and the row signature.
    pub fingerprint_ms: u64,
    /// Time spent in the refresh, 0 on a cache hit.
    pub refresh_ms: u64,
    /// Time since the policy was last verified against its sources.
    pub snapshot_age_ms: u64,
}

#[derive(Clone)]
struct Verified {
    /// `None` when the fingerprint could not be taken; it then never matches.
    sources: Option<[u8; 32]>,
    rows: [u8; 32],
    at: Instant,
}

type Slot = Arc<tokio::sync::Mutex<Option<Verified>>>;

fn slots() -> &'static Mutex<HashMap<PathBuf, Slot>> {
    static SLOTS: OnceLock<Mutex<HashMap<PathBuf, Slot>>> = OnceLock::new();
    SLOTS.get_or_init(Default::default)
}

fn slot(project_root: &Path) -> Slot {
    let key = root_key(project_root);
    slots()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entry(key)
        .or_default()
        .clone()
}

fn verified_roots() -> &'static Mutex<std::collections::HashSet<PathBuf>> {
    static ROOTS: OnceLock<Mutex<std::collections::HashSet<PathBuf>>> = OnceLock::new();
    ROOTS.get_or_init(Default::default)
}

fn root_key(project_root: &Path) -> PathBuf {
    std::fs::canonicalize(project_root).unwrap_or_else(|_| project_root.to_path_buf())
}

/// True once a refresh of `project_root` completed in this process, so there
/// is a verified policy to answer from while a later refresh still runs.
pub fn verified_once(project_root: &Path) -> bool {
    verified_roots()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .contains(&root_key(project_root))
}

/// How long a verified policy is trusted without a refresh when nothing looks
/// changed. `AX_POLICY_RECONCILE_SECS` overrides it (0 to 3600, default 60).
pub fn reconcile_interval() -> Duration {
    let secs = std::env::var("AX_POLICY_RECONCILE_SECS")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(60)
        .min(3600);
    Duration::from_secs(secs)
}

/// Forget the verified state of `project_root`, so the next
/// [`ensure_policy_fresh`] runs the refresh. Call after an explicit policy
/// change that should be visible at once.
pub fn invalidate(project_root: &Path) {
    let slot = slot(project_root);
    // A refresh that holds the slot finishes with a state it verified itself;
    // only a free slot needs clearing.
    if let Ok(mut held) = slot.try_lock() {
        *held = None;
    };
}

/// Brings the stored policy up to date with its sources when they changed.
///
/// Returns at once, with no write and no file read, when the sources and the
/// stored rows match the last verified state and the reconciliation interval
/// has not passed.
pub async fn ensure_policy_fresh(
    pool: &SqlitePool,
    project_root: &Path,
) -> Result<PolicyFreshness, AxError> {
    // One spelling of the root for every write: the index and other writers
    // store canonical source paths, and a second spelling (`/var` against
    // `/private/var` on macOS) would rewrite every row on each refresh.
    let canonical = root_key(project_root);
    let project_root = canonical.as_path();
    let slot = slot(project_root);
    let waited = Instant::now();
    let mut verified = slot.lock().await;
    let wait_ms = waited.elapsed().as_millis() as u64;

    let measured = Instant::now();
    let (rows, paths) = row_signature(pool).await?;
    let sources = source_fingerprint(project_root, paths).await;
    let fingerprint_ms = measured.elapsed().as_millis() as u64;

    if let Some(state) = verified.as_ref() {
        if state.sources.is_some()
            && state.sources == sources
            && state.rows == rows
            && state.at.elapsed() < reconcile_interval()
        {
            return Ok(PolicyFreshness {
                cache_hit: true,
                refreshed: false,
                wait_ms,
                fingerprint_ms,
                refresh_ms: 0,
                snapshot_age_ms: state.at.elapsed().as_millis() as u64,
            });
        }
    }

    // The import may create policy folders, and a file may change while it
    // runs. Refresh until the sources hold still across one pass (at most three
    // passes), and record the state the last pass verified.
    let refreshing = Instant::now();
    let mut sources = sources;
    let mut rows;
    let mut passes = 0;
    let settled = loop {
        crate::index::ensure_policy_ready(pool, project_root).await?;
        passes += 1;
        let (after_rows, paths) = row_signature(pool).await?;
        let after = source_fingerprint(project_root, paths).await;
        rows = after_rows;
        let settled = after.is_some() && after == sources;
        sources = after;
        if settled || passes == 3 {
            break settled;
        }
    };
    let refresh_ms = refreshing.elapsed().as_millis() as u64;
    verified_roots()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(root_key(project_root));
    *verified = Some(Verified {
        // Sources that kept changing are not trusted: the next call refreshes again.
        sources: if settled { sources } else { None },
        rows,
        at: Instant::now(),
    });
    Ok(PolicyFreshness {
        cache_hit: false,
        refreshed: true,
        wait_ms,
        fingerprint_ms,
        refresh_ms,
        snapshot_age_ms: 0,
    })
}

type SignatureRow = (String, String, String, String, String, String, String, i64);

/// A hash of every stored rule and skill field an import compares or keeps,
/// and the source and stub paths the rows point at. Reads only.
async fn row_signature(pool: &SqlitePool) -> Result<([u8; 32], Vec<PathBuf>), AxError> {
    let rows: Vec<SignatureRow> = sqlx::query_as(
        "SELECT 'r', id, COALESCE(content_hash, ''), COALESCE(scope, ''), COALESCE(source_path, ''),
                COALESCE(stub_path, ''), COALESCE(storage, ''), COALESCE(enabled, 1)
         FROM policy_rules
         UNION ALL
         SELECT 's', name, COALESCE(content_hash, ''), COALESCE(scope, ''), COALESCE(source_path, ''),
                COALESCE(stub_path, ''), COALESCE(storage, ''), COALESCE(enabled, 1)
         FROM policy_skills
         ORDER BY 1, 2",
    )
    .fetch_all(pool)
    .await
    .map_err(|e| AxError::Database(DatabaseError::new(e.to_string())))?;
    let mut hasher = blake3::Hasher::new();
    let mut paths = Vec::new();
    for (kind, key, hash, scope, source, stub, storage, enabled) in rows {
        for field in [&kind, &key, &hash, &scope, &source, &stub, &storage] {
            hasher.update(field.as_bytes());
            hasher.update(&[0]);
        }
        hasher.update(&enabled.to_le_bytes());
        if !source.is_empty() {
            paths.push(PathBuf::from(source));
        }
        if !stub.is_empty() {
            paths.push(PathBuf::from(stub));
        }
    }
    Ok((*hasher.finalize().as_bytes(), paths))
}

/// A hash of the metadata of every policy source of `project_root`, computed
/// off the async runtime. `None` when the walk failed: that never matches a
/// verified state, so the refresh runs; a failure never hides a change.
async fn source_fingerprint(project_root: &Path, extra: Vec<PathBuf>) -> Option<[u8; 32]> {
    let root = project_root.to_path_buf();
    tokio::task::spawn_blocking(move || source_fingerprint_blocking(&root, &extra))
        .await
        .ok()
}

fn source_fingerprint_blocking(project_root: &Path, extra: &[PathBuf]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    let mut dirs: Vec<PathBuf> = crate::hierarchy::policy_layers(project_root)
        .into_iter()
        .map(|layer| layer.dir)
        .collect();
    dirs.push(crate::agents_share::agents_dir(project_root));
    dirs.push(crate::agents_share::legacy_policy_dir(project_root));
    for dir in &dirs {
        hasher.update(b"dir\0");
        hash_tree(&mut hasher, dir);
    }

    let mut files = vec![crate::config::config_path(project_root)];
    if let Some(home) = crate::paths::home_dir() {
        files.push(home.join(".ax").join("config.json"));
    }
    if let Some(workspace) = crate::hierarchy::find_workspace_root(project_root) {
        files.push(crate::config::config_path(&workspace));
    }
    files.extend(extra.iter().cloned());
    for file in &files {
        hasher.update(b"file\0");
        hash_entry(&mut hasher, file);
    }
    *hasher.finalize().as_bytes()
}

fn hash_tree(hasher: &mut blake3::Hasher, dir: &Path) {
    if !dir.exists() {
        hasher.update(dir.as_os_str().as_encoded_bytes());
        hasher.update(b"\0missing\0");
        return;
    }
    for entry in walkdir::WalkDir::new(dir)
        .follow_links(true)
        .sort_by_file_name()
        .into_iter()
    {
        match entry {
            Ok(entry) => hash_entry(hasher, entry.path()),
            Err(error) => {
                hasher.update(b"error\0");
                hasher.update(error.to_string().as_bytes());
            }
        }
    }
}

fn hash_entry(hasher: &mut blake3::Hasher, path: &Path) {
    hasher.update(path.as_os_str().as_encoded_bytes());
    hasher.update(&[0]);
    let Ok(meta) = std::fs::metadata(path) else {
        hasher.update(b"missing\0");
        return;
    };
    hasher.update(&[meta.is_dir() as u8]);
    hasher.update(&meta.len().to_le_bytes());
    if let Ok(modified) = meta.modified() {
        let nanos = modified
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        hasher.update(&nanos.to_le_bytes());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        hasher.update(&meta.ino().to_le_bytes());
        hasher.update(&meta.ctime().to_le_bytes());
        hasher.update(&meta.ctime_nsec().to_le_bytes());
    }
}

// Tests: crates/ax-policy/tests/freshness.rs (an integration test, so it runs
// with the crate built as in production).
