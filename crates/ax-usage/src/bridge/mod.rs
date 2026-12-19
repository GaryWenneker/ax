//! ax.bridge v2: messages and tasks between agents, stored in `usage.db`.
//!
//! Protocol v1 was a folder of JSON files (`mailbox/messages`, `receipts`,
//! `attachments`, `agents.json`). v2 keeps that envelope and stores it in two
//! append-only tables ([`store`]); the folder stays the import/export format
//! ([`folder`]). [`validate`] holds the message rules, [`ops`] the actions the
//! CLI (`ax bridge`) and the MCP tool (`ax_bridge`) share, so both answer the
//! same way.

pub mod admin;
pub mod folder;
pub mod ops;
pub mod remote;
pub mod store;
pub mod tasks;
pub mod validate;

use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

pub use store::{insert_message, insert_receipt, refusal, Agent, Origin, Receipt, Stored, Writer};

/// Most bytes one attachment may have (protocol v1, section 3).
pub const MAX_ATTACHMENT_BYTES: u64 = 20 * 1024 * 1024;

/// `<ax home>/bridge`: next to the usage database, so a test that points
/// `AX_USAGE_DB` at a temporary file keeps its attachments there too.
pub fn bridge_dir() -> PathBuf {
    crate::store::usage_db_path()
        .parent()
        .map(|p| p.join("bridge"))
        .unwrap_or_else(|| PathBuf::from(".ax").join("bridge"))
}

/// `<ax home>/bridge/attachments/<message_id>/<file>`.
pub fn attachments_dir() -> PathBuf {
    bridge_dir().join("attachments")
}

/// The v1 path of an attachment, relative to a bridge root.
pub fn attachment_v1_path(message_id: &str, name: &str) -> String {
    format!("mailbox/attachments/{message_id}/{name}")
}

/// The file part of a v1 attachment path: what follows
/// `mailbox/attachments/<message_id>/`, without `..` or absolute parts.
pub fn attachment_name<'a>(message_id: &str, path: &'a str) -> Result<&'a str, String> {
    let prefix = format!("mailbox/attachments/{message_id}/");
    let name = path.strip_prefix(&prefix).ok_or_else(|| {
        format!("attachment {path} is not under mailbox/attachments/{message_id}/")
    })?;
    let safe = !name.is_empty()
        && !name.contains('\\')
        && Path::new(name)
            .components()
            .all(|c| matches!(c, Component::Normal(_)));
    if !safe {
        return Err(format!(
            "attachment path {path} is not a plain relative path"
        ));
    }
    Ok(name)
}

/// Where the store keeps the file of a v1 attachment path.
pub fn attachment_file(message_id: &str, path: &str) -> Result<PathBuf, String> {
    Ok(attachments_dir()
        .join(message_id)
        .join(attachment_name(message_id, path)?))
}

pub fn sha256_file(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(hex::encode(Sha256::digest(&bytes)))
}

fn checked_size(path: &Path) -> Result<u64, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if !meta.is_file() {
        return Err(format!("{} is not a file", path.display()));
    }
    if meta.len() > MAX_ATTACHMENT_BYTES {
        return Err(format!(
            "{} is {} bytes; an attachment is at most 20 MB",
            path.display(),
            meta.len()
        ));
    }
    Ok(meta.len())
}

/// The attachment's file is in the store and matches its checksum.
pub(crate) fn check_stored_attachment(message_id: &str, att: &Value) -> Result<(), String> {
    let path = att["path"].as_str().unwrap_or("");
    let file = attachment_file(message_id, path)?;
    if !file.exists() {
        return Err(format!("attachment missing: {path}"));
    }
    checked_size(&file)?;
    if sha256_file(&file)? != att["sha256"].as_str().unwrap_or("") {
        return Err(format!("attachment checksum differs: {path}"));
    }
    Ok(())
}

pub fn media_type(name: &str) -> Option<&'static str> {
    let ext = Path::new(name).extension()?.to_str()?.to_ascii_lowercase();
    Some(match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "md" => "text/markdown",
        "txt" | "log" => "text/plain",
        "json" => "application/json",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "csv" => "text/csv",
        _ => return None,
    })
}

/// Copies `src` into the attachment folder of `message_id` and returns the
/// v1 `attachments` entry (path, sha256, media type, description). A file
/// already there with the same checksum is kept; one that differs is refused.
pub fn store_attachment(
    message_id: &str,
    src: &Path,
    name: Option<&str>,
    description: Option<&str>,
    media: Option<&str>,
) -> Result<Value, String> {
    checked_size(src)?;
    let name = match name {
        Some(n) => n.to_string(),
        None => src
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| format!("{} has no file name", src.display()))?
            .to_string(),
    };
    let v1 = attachment_v1_path(message_id, &name);
    let dest = attachment_file(message_id, &v1)?;
    let sha = sha256_file(src)?;
    if dest.exists() {
        if sha256_file(&dest)? != sha {
            return Err(format!(
                "attachment {v1} already exists with other content; attached files never change"
            ));
        }
    } else {
        let dir = dest.parent().expect("attachment folder");
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let tmp = dir.join(format!(".{name}.tmp"));
        std::fs::copy(src, &tmp).map_err(|e| format!("{}: {e}", src.display()))?;
        std::fs::rename(&tmp, &dest).map_err(|e| format!("{}: {e}", dest.display()))?;
    }
    let mut entry = json!({ "path": v1, "sha256": sha });
    if let Some(m) = media.or_else(|| media_type(&name)) {
        entry["media_type"] = json!(m);
    }
    if let Some(d) = description.filter(|d| !d.trim().is_empty()) {
        entry["description"] = json!(d);
    }
    Ok(entry)
}

/// Removes the attachment folder of a message the store does not hold: the
/// files copied for a write that was refused afterwards. A message that is
/// stored keeps its files; ids that are not message ids are never paths here.
pub(crate) async fn drop_orphan_attachments(pool: &sqlx::SqlitePool, message_id: &str) {
    if !validate::is_message_id(message_id) {
        return;
    }
    if store::exists(pool, message_id).await == Ok(false) {
        let dir = attachments_dir().join(message_id);
        if dir.exists() {
            if let Err(e) = std::fs::remove_dir_all(&dir) {
                tracing::warn!("bridge: cannot remove {}: {e}", dir.display());
            }
        }
    }
}

/// A new message id: `<agent>-<UTC yyyyMMddTHHmmssZ>-<6 [a-z0-9]>`.
pub fn new_message_id(agent: &str) -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let now = chrono::Utc::now();
    let seed = format!(
        "{}:{}:{}",
        now.timestamp_nanos_opt().unwrap_or(0),
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    );
    let hash = blake3::hash(seed.as_bytes());
    let alphabet = b"abcdefghijklmnopqrstuvwxyz0123456789";
    let suffix: String = hash.as_bytes()[..6]
        .iter()
        .map(|b| alphabet[(*b as usize) % alphabet.len()] as char)
        .collect();
    format!("{agent}-{}-{suffix}", now.format("%Y%m%dT%H%M%SZ"))
}

/// Client names that are ax itself, not an agent: they fall back to `AX_AGENT`.
const NOT_AN_AGENT: &[&str] = &["ax-cli", "ax", "unknown"];

/// The bridge agent for the name ax sees (MCP `clientInfo.name`, `--agent`,
/// `AX_AGENT`), in this order:
/// 1. a registered agent whose `ax_agent` is that name (case ignored);
/// 2. a registered agent whose id is that name;
/// 3. a registered agent whose id is one word of it (`claude` for `claude-code`);
/// 4. the name's first word of letters (`cursor` for `cursor-vscode`).
pub fn resolve_agent(registry: &[Agent], name: &str) -> Option<String> {
    let name = name.trim().to_ascii_lowercase();
    if name.is_empty() || NOT_AN_AGENT.contains(&name.as_str()) {
        return None;
    }
    if let Some(a) = registry.iter().find(|a| {
        a.ax_agent
            .as_deref()
            .is_some_and(|x| x.eq_ignore_ascii_case(&name))
    }) {
        return Some(a.id.clone());
    }
    if registry.iter().any(|a| a.id == name) {
        return Some(name);
    }
    let words: Vec<&str> = name
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    if let Some(a) = registry.iter().find(|a| words.contains(&a.id.as_str())) {
        return Some(a.id.clone());
    }
    let first: String = name
        .chars()
        .skip_while(|c| !c.is_ascii_lowercase())
        .take_while(|c| c.is_ascii_lowercase())
        .collect();
    (!first.is_empty()).then_some(first)
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_v2;

#[cfg(test)]
mod unit_tests {
    use super::*;

    fn agent(id: &str, ax_agent: Option<&str>) -> Agent {
        Agent {
            id: id.into(),
            ax_agent: ax_agent.map(str::to_string),
            record: json!({"id": id}),
        }
    }

    #[test]
    fn agents_resolve_by_mapping_id_word_then_first_word() {
        let reg = vec![
            agent("claude", None),
            agent("copilot", Some("Visual Studio Code")),
        ];
        assert_eq!(
            resolve_agent(&reg, "visual studio code").as_deref(),
            Some("copilot")
        );
        assert_eq!(resolve_agent(&reg, "claude").as_deref(), Some("claude"));
        assert_eq!(
            resolve_agent(&reg, "claude-code").as_deref(),
            Some("claude")
        );
        assert_eq!(
            resolve_agent(&reg, "cursor-vscode").as_deref(),
            Some("cursor")
        );
        assert_eq!(resolve_agent(&[], "Codex"), Some("codex".into()));
        assert_eq!(resolve_agent(&reg, "ax-cli"), None);
        assert_eq!(resolve_agent(&reg, "  "), None);
    }

    #[test]
    fn new_ids_match_the_v1_pattern_and_differ() {
        let a = new_message_id("claude");
        let b = new_message_id("claude");
        assert!(validate::is_message_id(&a), "{a}");
        assert_ne!(a, b);
    }

    #[test]
    fn attachment_paths_stay_inside_the_message_folder() {
        let id = "claude-20261216T155808Z-754k";
        assert_eq!(
            attachment_name(id, &format!("mailbox/attachments/{id}/shot.png")).unwrap(),
            "shot.png"
        );
        assert!(attachment_name(id, &format!("mailbox/attachments/{id}/../x")).is_err());
        assert!(attachment_name(id, "mailbox/attachments/other-20261216T155808Z-754k/x").is_err());
        assert!(attachment_name(id, &format!("mailbox/attachments/{id}/")).is_err());
    }
}
