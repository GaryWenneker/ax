//! What a turn delivered, kept as it was: an immutable manifest per turn and
//! the bytes of its artifacts (request, visible output, patch, changed files)
//! in the project database, so a delivery can be read back and rebuilt later.
//!
//! A manifest is written once, when the turn finishes, and never changed. It
//! covers the session up to that turn: the commit the session started from,
//! the commit at the end of the turn, and every request and output so far.

use std::path::{Component, Path, PathBuf};

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::{Row, SqlitePool};

use crate::turn_lifecycle::TurnSnapshot;

/// The most bytes of one artifact the store keeps. A larger one is named in
/// the manifest with `stored: false`.
pub const OBJECT_MAX: usize = 8 * 1024 * 1024;
/// The most changed files of one delivery whose bytes are kept.
const FILES_MAX: usize = 500;
const GIT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);
const MARKER: &str = ".ax-replay-in-progress";

fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

async fn ensure_tables(pool: &SqlitePool) -> Result<(), String> {
    for sql in [
        "CREATE TABLE IF NOT EXISTS delivery_objects (
            sha256 TEXT PRIMARY KEY,
            bytes BLOB NOT NULL,
            size INTEGER NOT NULL,
            created_at_ms INTEGER NOT NULL
        )",
        "CREATE TABLE IF NOT EXISTS delivery_manifests (
            session_id TEXT NOT NULL,
            turn_id TEXT NOT NULL,
            seq INTEGER NOT NULL,
            manifest TEXT NOT NULL,
            digest TEXT NOT NULL,
            created_at_ms INTEGER NOT NULL,
            PRIMARY KEY (session_id, turn_id)
        )",
    ] {
        sqlx::query(sql)
            .execute(pool)
            .await
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

async fn has_tables(pool: &SqlitePool) -> bool {
    sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'delivery_manifests'",
    )
    .fetch_one(pool)
    .await
    .is_ok_and(|count| count > 0)
}

/// Stdout of a successful git call, with the user's configuration left out so
/// a patch has the same bytes on every machine.
async fn git(root: &Path, args: &[&str], envs: &[(&str, &Path)]) -> Result<Vec<u8>, String> {
    let mut command = tokio::process::Command::new("git");
    command
        .args(args)
        .current_dir(root)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("LC_ALL", "C")
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    for (key, value) in envs {
        command.env(key, value);
    }
    match tokio::time::timeout(GIT_TIMEOUT, command.output()).await {
        Ok(Ok(out)) if out.status.success() => Ok(out.stdout),
        Ok(Ok(out)) => Err(format!(
            "git {} failed: {}",
            args.first().copied().unwrap_or(""),
            String::from_utf8_lossy(&out.stderr).trim()
        )),
        Ok(Err(error)) => Err(format!("git could not run: {error}")),
        Err(_) => Err(format!(
            "git {} timed out",
            args.first().copied().unwrap_or("")
        )),
    }
}

async fn rev(root: &Path, spec: &str) -> Option<String> {
    let out = git(root, &["rev-parse", "--verify", "--quiet", spec], &[])
        .await
        .ok()?;
    let text = String::from_utf8_lossy(&out).trim().to_string();
    (!text.is_empty()).then_some(text)
}

struct Change {
    status: String,
    path: String,
    old_mode: String,
    new_mode: String,
    old_object: String,
    new_object: String,
}

/// `git diff-tree -r -z` records: `:<old mode> <new mode> <old> <new> <status>\0<path>\0`.
fn parse_changes(raw: &[u8]) -> Vec<Change> {
    let mut changes = Vec::new();
    let mut parts = raw.split(|byte| *byte == 0);
    while let Some(head) = parts.next() {
        let head = String::from_utf8_lossy(head);
        let Some(head) = head.strip_prefix(':') else {
            continue;
        };
        let fields: Vec<&str> = head.split(' ').collect();
        let (Some(path), true) = (parts.next(), fields.len() == 5) else {
            continue;
        };
        changes.push(Change {
            old_mode: fields[0].to_string(),
            new_mode: fields[1].to_string(),
            old_object: fields[2].to_string(),
            new_object: fields[3].to_string(),
            status: fields[4].chars().take(1).collect(),
            path: String::from_utf8_lossy(path).into_owned(),
        });
    }
    changes
}

async fn put_object(pool: &SqlitePool, bytes: &[u8]) -> Result<String, String> {
    let sha = sha256_hex(bytes);
    sqlx::query(
        "INSERT OR IGNORE INTO delivery_objects (sha256, bytes, size, created_at_ms)
         VALUES (?, ?, ?, ?)",
    )
    .bind(&sha)
    .bind(bytes)
    .bind(bytes.len() as i64)
    .bind(chrono::Utc::now().timestamp_millis())
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(sha)
}

/// One artifact entry. Bytes over [`OBJECT_MAX`] are not kept and the entry says so.
async fn artifact(
    pool: &SqlitePool,
    role: &str,
    index: usize,
    bytes: &[u8],
) -> Result<Value, String> {
    let mut entry = json!({
        "role": role,
        "index": index,
        "bytes": bytes.len(),
        "sha256": sha256_hex(bytes),
    });
    if bytes.len() > OBJECT_MAX {
        entry["stored"] = json!(false);
        entry["reason"] = json!(format!("larger than {OBJECT_MAX} bytes"));
    } else {
        put_object(pool, bytes).await?;
    }
    Ok(entry)
}

async fn latest_of_session(pool: &SqlitePool, session_id: &str) -> Option<(i64, Value)> {
    let row = sqlx::query(
        "SELECT seq, manifest FROM delivery_manifests WHERE session_id = ?
         ORDER BY seq DESC LIMIT 1",
    )
    .bind(session_id)
    .fetch_optional(pool)
    .await
    .ok()??;
    let manifest: String = row.try_get("manifest").ok()?;
    Some((
        row.try_get("seq").ok()?,
        serde_json::from_str(&manifest).ok()?,
    ))
}

/// Write the manifest of a finished turn. A turn that already has one keeps it.
/// `request` and `output` are the texts as the turn record holds them, so a
/// credential that was redacted there is not stored here either.
pub async fn record(
    root: &Path,
    pool: &SqlitePool,
    snap: &TurnSnapshot,
    output: &str,
) -> Result<(), String> {
    ensure_tables(pool).await?;
    let exists: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM delivery_manifests WHERE session_id = ? AND turn_id = ?",
    )
    .bind(&snap.session_id)
    .bind(&snap.turn_id)
    .fetch_one(pool)
    .await
    .map_err(|e| e.to_string())?;
    if exists > 0 {
        return Ok(());
    }
    let earlier = latest_of_session(pool, &snap.session_id).await;
    let (seq, mut turn_ids, mut artifacts, base) = match &earlier {
        Some((seq, manifest)) => (
            seq + 1,
            manifest["turnIds"].as_array().cloned().unwrap_or_default(),
            manifest["artifacts"]
                .as_array()
                .map(|items| {
                    items
                        .iter()
                        .filter(|item| {
                            matches!(
                                item["role"].as_str(),
                                Some("user_request" | "assistant_output")
                            )
                        })
                        .cloned()
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default(),
            manifest["git"]["baseCommit"].as_str().map(str::to_owned),
        ),
        None => (1, Vec::new(), Vec::new(), snap.head.clone()),
    };
    turn_ids.push(json!(snap.turn_id));
    let conversation = artifacts.len() / 2;
    for (role, text) in [
        ("user_request", snap.prompt.as_str()),
        ("assistant_output", output),
    ] {
        let mut entry = artifact(pool, role, conversation, text.as_bytes()).await?;
        entry["turnId"] = json!(snap.turn_id);
        artifacts.push(entry);
    }

    let final_commit = rev(root, "HEAD^{commit}").await;
    let final_tree = rev(root, "HEAD^{tree}").await;
    let mut status = "no_repository";
    if let (Some(base), Some(last)) = (&base, &final_commit) {
        status = if base == last {
            "uncommitted"
        } else {
            "committed"
        };
        if base != last {
            let patch = git(
                root,
                &[
                    "diff",
                    "--binary",
                    "--full-index",
                    "--no-renames",
                    "--no-color",
                    "--no-ext-diff",
                    "--no-textconv",
                    base,
                    last,
                ],
                &[],
            )
            .await?;
            artifacts.push(artifact(pool, "patch", 0, &patch).await?);
            let raw = git(
                root,
                &[
                    "diff-tree",
                    "-r",
                    "-z",
                    "--no-renames",
                    "--no-abbrev",
                    base,
                    last,
                ],
                &[],
            )
            .await?;
            let changes = parse_changes(&raw);
            let listed: Vec<Value> = changes
                .iter()
                .map(|change| {
                    json!({
                        "new_mode": change.new_mode,
                        "new_object": change.new_object,
                        "old_mode": change.old_mode,
                        "old_object": change.old_object,
                        "path": change.path,
                        "status": change.status,
                    })
                })
                .collect();
            let listing = serde_json::to_vec(&listed).map_err(|e| e.to_string())?;
            artifacts.push(artifact(pool, "changes", 0, &listing).await?);
            for (index, change) in changes
                .iter()
                .filter(|change| change.status != "D")
                .enumerate()
            {
                let mut entry = if change.new_mode == "160000" || index >= FILES_MAX {
                    json!({
                        "role": "file", "index": index, "stored": false,
                        "reason": if change.new_mode == "160000" { "a submodule link" } else { "more changed files than the store keeps" },
                    })
                } else {
                    let bytes =
                        git(root, &["cat-file", "blob", change.new_object.as_str()], &[]).await?;
                    artifact(pool, "file", index, &bytes).await?
                };
                entry["path"] = json!(change.path);
                entry["mode"] = json!(change.new_mode);
                artifacts.push(entry);
            }
        }
    }
    let manifest = json!({
        "schemaVersion": 1,
        "sessionId": snap.session_id,
        "turnId": snap.turn_id,
        "turnIds": turn_ids,
        "status": status,
        "git": { "baseCommit": base, "finalCommit": final_commit, "finalTree": final_tree },
        "artifacts": artifacts,
        "createdAtMs": chrono::Utc::now().timestamp_millis(),
    });
    let text = serde_json::to_string(&manifest).map_err(|e| e.to_string())?;
    sqlx::query(
        "INSERT OR IGNORE INTO delivery_manifests
         (session_id, turn_id, seq, manifest, digest, created_at_ms) VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(&snap.session_id)
    .bind(&snap.turn_id)
    .bind(seq)
    .bind(&text)
    .bind(sha256_hex(text.as_bytes()))
    .bind(manifest["createdAtMs"].as_i64().unwrap_or_default())
    .execute(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// The manifest of a turn as it was written, with its digest. An error when
/// the turn has none, or when the stored text no longer matches its digest.
pub async fn manifest(pool: &SqlitePool, session_id: &str, turn_id: &str) -> Result<Value, String> {
    let none = || format!("no delivery manifest for turn {turn_id} of session {session_id}");
    if !has_tables(pool).await {
        return Err(none());
    }
    let row = sqlx::query(
        "SELECT manifest, digest FROM delivery_manifests WHERE session_id = ? AND turn_id = ?",
    )
    .bind(session_id)
    .bind(turn_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?
    .ok_or_else(none)?;
    let text: String = row.try_get("manifest").map_err(|e| e.to_string())?;
    let digest: String = row.try_get("digest").map_err(|e| e.to_string())?;
    if sha256_hex(text.as_bytes()) != digest {
        return Err(format!(
            "the delivery manifest of turn {turn_id} does not match its digest"
        ));
    }
    let mut value: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    value["manifestDigest"] = json!(digest);
    Ok(value)
}

/// The stored bytes under `sha256`. Missing or changed bytes are an error.
async fn object(pool: &SqlitePool, sha256: &str) -> Result<Vec<u8>, String> {
    let bytes: Option<Vec<u8>> =
        sqlx::query_scalar("SELECT bytes FROM delivery_objects WHERE sha256 = ?")
            .bind(sha256)
            .fetch_optional(pool)
            .await
            .map_err(|e| e.to_string())?;
    let bytes = bytes.ok_or_else(|| format!("stored object {sha256} is missing"))?;
    if sha256_hex(&bytes) != sha256 {
        return Err(format!(
            "stored object {sha256} is corrupted: its bytes no longer match its name"
        ));
    }
    Ok(bytes)
}

/// The original bytes of one artifact of a delivery, with its manifest entry.
/// `sha256`, when given, must be the artifact's.
pub async fn artifact_bytes(
    pool: &SqlitePool,
    session_id: &str,
    turn_id: &str,
    role: &str,
    index: usize,
    sha256: Option<&str>,
) -> Result<(Value, Vec<u8>), String> {
    let manifest = manifest(pool, session_id, turn_id).await?;
    let entry = manifest["artifacts"]
        .as_array()
        .and_then(|items| {
            items
                .iter()
                .find(|item| item["role"] == role && item["index"].as_u64() == Some(index as u64))
        })
        .cloned()
        .ok_or_else(|| format!("the delivery has no {role} artifact {index}"))?;
    let recorded = entry["sha256"].as_str().unwrap_or_default().to_string();
    if entry["stored"] == json!(false) {
        return Err(format!(
            "the bytes of {role} artifact {index} were not stored: {}",
            entry["reason"].as_str().unwrap_or("no reason recorded")
        ));
    }
    if let Some(asked) = sha256.filter(|asked| !asked.is_empty()) {
        if !asked.eq_ignore_ascii_case(&recorded) {
            return Err(format!(
                "{role} artifact {index} has sha256 {recorded}, not {asked}"
            ));
        }
    }
    let bytes = object(pool, &recorded).await?;
    Ok((entry, bytes))
}

/// A path of the delivery as a relative path; one that would leave the tree is refused.
fn below(path: &str) -> Result<PathBuf, String> {
    let relative = Path::new(path);
    if relative
        .components()
        .any(|part| !matches!(part, Component::Normal(_)))
    {
        return Err(format!(
            "the delivery names a path outside the tree: {path}"
        ));
    }
    if path.is_empty() {
        return Err("the delivery names an empty path".into());
    }
    Ok(relative.to_path_buf())
}

/// The git tree id of the files in `directory`, hashed with a scratch index
/// against the repository of `root`; nothing in `directory` is changed.
async fn tree_of(root: &Path, directory: &Path) -> Option<String> {
    let directory = directory.canonicalize().ok()?;
    let scratch = tempfile::tempdir().ok()?;
    let index = scratch.path().join("index");
    let git_dir = PathBuf::from(
        String::from_utf8_lossy(
            &git(root, &["rev-parse", "--absolute-git-dir"], &[])
                .await
                .ok()?,
        )
        .trim(),
    );
    let envs: [(&str, &Path); 3] = [
        ("GIT_DIR", git_dir.as_path()),
        ("GIT_INDEX_FILE", index.as_path()),
        ("GIT_WORK_TREE", directory.as_path()),
    ];
    git(&directory, &["add", "-A", "--force", "."], &envs)
        .await
        .ok()?;
    let tree = git(&directory, &["write-tree"], &envs).await.ok()?;
    Some(String::from_utf8_lossy(&tree).trim().to_string())
}

/// Rebuild the tree a delivery ended with in `destination`: the base commit
/// from the repository, then the stored files of the delivery. Nothing is
/// written before every stored object is read and checked, and the result must
/// have the tree id the manifest names. The session and the working tree of
/// the project are not touched. `destination` must be new, empty, or hold an
/// earlier attempt that was interrupted.
pub async fn replay(
    root: &Path,
    pool: &SqlitePool,
    session_id: &str,
    turn_id: &str,
    base: Option<&str>,
    last: Option<&str>,
    destination: &Path,
) -> Result<Value, String> {
    let manifest = manifest(pool, session_id, turn_id).await?;
    if manifest["status"] != "committed" {
        return Err(format!(
            "the delivery of turn {turn_id} has no commit to rebuild (status {})",
            manifest["status"].as_str().unwrap_or("unknown")
        ));
    }
    let text = |pointer: &str| {
        manifest
            .pointer(pointer)
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| format!("the delivery manifest has no {pointer}"))
    };
    let (base_commit, final_commit, final_tree) = (
        text("/git/baseCommit")?,
        text("/git/finalCommit")?,
        text("/git/finalTree")?,
    );
    for (name, asked, recorded) in [("base", base, &base_commit), ("final", last, &final_commit)] {
        if let Some(asked) = asked.filter(|asked| !asked.is_empty()) {
            if asked != recorded {
                return Err(format!(
                    "the delivery has {name} commit {recorded}, not {asked}"
                ));
            }
        }
    }
    // Read and check everything first, so a missing or changed object writes nothing.
    let (_, listing) = artifact_bytes(pool, session_id, turn_id, "changes", 0, None).await?;
    let changes: Vec<Value> = serde_json::from_slice(&listing).map_err(|e| e.to_string())?;
    artifact_bytes(pool, session_id, turn_id, "patch", 0, None).await?;
    let mut files = Vec::new();
    for entry in manifest["artifacts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|entry| entry["role"] == "file")
    {
        let index = entry["index"].as_u64().unwrap_or_default() as usize;
        let (_, bytes) = artifact_bytes(pool, session_id, turn_id, "file", index, None).await?;
        let path = entry["path"].as_str().unwrap_or_default().to_string();
        let target = below(&path)?;
        files.push((
            target,
            entry["mode"].as_str().unwrap_or("100644").to_string(),
            bytes,
        ));
    }
    if rev(root, &format!("{base_commit}^{{commit}}"))
        .await
        .is_none()
    {
        return Err(format!(
            "base commit {base_commit} is not in this repository"
        ));
    }

    let marker = destination.join(MARKER);
    if destination.exists() {
        let mut entries = std::fs::read_dir(destination)
            .map_err(|e| format!("{}: {e}", destination.display()))?;
        if entries.next().is_some() {
            if !marker.exists() {
                // A directory that already holds exactly the delivered tree is a
                // finished rebuild: say so and write nothing.
                if tree_of(root, destination).await.as_deref() == Some(final_tree.as_str()) {
                    return Ok(json!({
                        "sessionId": session_id,
                        "turnId": turn_id,
                        "destination": destination.canonicalize().unwrap_or(destination.into()),
                        "baseCommit": base_commit,
                        "finalCommit": final_commit,
                        "finalTree": final_tree,
                        "files": files.len(),
                        "verified": true,
                        "alreadyRebuilt": true,
                    }));
                }
                return Err(format!(
                    "{} is not empty; a delivery is rebuilt in a new or empty directory",
                    destination.display()
                ));
            }
            std::fs::remove_dir_all(destination).map_err(|e| e.to_string())?;
        }
    }
    std::fs::create_dir_all(destination).map_err(|e| format!("{}: {e}", destination.display()))?;
    std::fs::write(&marker, b"").map_err(|e| e.to_string())?;
    let destination = destination
        .canonicalize()
        .map_err(|e| format!("{}: {e}", destination.display()))?;
    let marker = destination.join(MARKER);
    let scratch = tempfile::tempdir().map_err(|e| e.to_string())?;
    let index = scratch.path().join("index");
    let git_dir = PathBuf::from(
        String::from_utf8_lossy(&git(root, &["rev-parse", "--absolute-git-dir"], &[]).await?)
            .trim(),
    );
    let envs: [(&str, &Path); 3] = [
        ("GIT_DIR", git_dir.as_path()),
        ("GIT_INDEX_FILE", index.as_path()),
        ("GIT_WORK_TREE", destination.as_path()),
    ];
    let root = destination.as_path();
    git(root, &["read-tree", base_commit.as_str()], &envs).await?;
    git(root, &["checkout-index", "-a", "-f"], &envs).await?;
    for change in &changes {
        if change["status"] == "D" {
            let target = below(change["path"].as_str().unwrap_or_default())?;
            let _ = std::fs::remove_file(destination.join(target));
        }
    }
    for (target, mode, bytes) in &files {
        let target = destination.join(target);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let _ = std::fs::remove_file(&target);
        if mode == "120000" {
            #[cfg(unix)]
            std::os::unix::fs::symlink(String::from_utf8_lossy(bytes).as_ref(), &target)
                .map_err(|e| e.to_string())?;
            #[cfg(not(unix))]
            std::fs::write(&target, bytes).map_err(|e| e.to_string())?;
        } else {
            std::fs::write(&target, bytes).map_err(|e| e.to_string())?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let bits = if mode == "100755" { 0o755 } else { 0o644 };
                std::fs::set_permissions(&target, std::fs::Permissions::from_mode(bits))
                    .map_err(|e| e.to_string())?;
            }
        }
    }
    std::fs::remove_file(&marker).map_err(|e| e.to_string())?;
    // The rebuilt tree is hashed by git itself and compared with the manifest.
    git(root, &["add", "-A", "--force", "."], &envs).await?;
    let built = String::from_utf8_lossy(&git(root, &["write-tree"], &envs).await?)
        .trim()
        .to_string();
    if built != final_tree {
        let _ = std::fs::write(&marker, b"");
        return Err(format!(
            "the rebuilt tree is {built}, the delivery ended with {final_tree}"
        ));
    }
    Ok(json!({
        "sessionId": session_id,
        "turnId": turn_id,
        "destination": destination,
        "baseCommit": base_commit,
        "finalCommit": final_commit,
        "finalTree": final_tree,
        "files": files.len(),
        "verified": true,
    }))
}
