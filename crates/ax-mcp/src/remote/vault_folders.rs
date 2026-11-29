//! `ax_vault_folders` on the remote server: the extra folders of the server
//! machine that the project imports into memory
//! (docs/specs/remote-admin-settings-rest/SPEC-H.md).
//!
//! The list is the Command Center's (`.ax/vault-folders.json`), under the same
//! rules. By the owner's decision a credential with the admin grant may add
//! any folder the server process can read, so every change is audited with
//! the folder's path.

use std::path::{Path, PathBuf};

use ax_memory::vault_folders::{load, save, validate, VaultFolder};
use serde_json::{json, Value};

use super::knowledge_export::Running;

/// One row for the audit table.
pub struct Audit {
    pub event: &'static str,
    /// The folder's name.
    pub folder: String,
    pub details: Value,
}

pub fn definition() -> Value {
    json!({
        "name": "ax_vault_folders",
        "description": "Remote MCP only. The vault folders of this project: folders of the server machine that Ax can import into memory. list (default) shows them. add takes a name, an absolute path and optionally index; with index on, every text file in the folder becomes a memory that agents of this project can recall. sync imports a folder again. set_index switches importing on or off; off deletes the memories that came from the folder. remove takes the folder off the list and deletes its memories; the folder on disk is not touched.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "action": { "type": "string", "enum": ["list", "add", "sync", "set_index", "remove"], "description": "Default list" },
                "name": { "type": "string", "description": "The folder's name: 1-32 letters, digits, spaces, - or _" },
                "path": { "type": "string", "description": "For add: the absolute path of a folder on the server machine" },
                "index": { "type": "boolean", "description": "For add and set_index: import the folder's files as memories" }
            },
            "additionalProperties": false
        }
    })
}

fn listing(root: &Path) -> Value {
    load(root)
        .into_iter()
        .map(|folder| {
            json!({
                "name": folder.name,
                "path": folder.path,
                "index": folder.index,
                "exists": folder.path.is_dir(),
            })
        })
        .collect()
}

fn answer(root: &Path, text: String) -> Value {
    json!({ "text": text, "folders": listing(root) })
}

fn name_of(args: &Value) -> Result<String, String> {
    args.get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .map(str::to_string)
        .ok_or_else(|| "name is required".to_string())
}

fn flag(args: &Value, required: bool) -> Result<bool, String> {
    match args.get("index") {
        Some(Value::Bool(on)) => Ok(*on),
        None if !required => Ok(false),
        _ => Err("index must be true or false".into()),
    }
}

async fn import(
    pool: &sqlx::SqlitePool,
    folder: &VaultFolder,
) -> Result<ax_memory::FolderSyncReport, String> {
    ax_memory::sync_folder(pool, &folder.name, &folder.path)
        .await
        .map_err(|e| e.to_string())
}

async fn forget(pool: &sqlx::SqlitePool, name: &str) -> Result<usize, String> {
    ax_memory::remove_folder_memories(pool, name)
        .await
        .map_err(|e| e.to_string())
}

/// Runs `ax_vault_folders` for the project at `root`. `pool` is the project
/// database, opened for writing.
pub async fn tool(
    running: &Running,
    project: &str,
    root: &Path,
    pool: &sqlx::SqlitePool,
    args: &Value,
    audit: &mut Vec<Audit>,
) -> Result<Value, String> {
    let arguments = args.as_object().ok_or("Tool arguments must be an object")?;
    if let Some(extra) = arguments.keys().find(|key| {
        !matches!(
            key.as_str(),
            "action" | "name" | "path" | "index" | "session"
        )
    }) {
        return Err(format!("unknown argument {extra:?}"));
    }
    let action = args.get("action").and_then(Value::as_str).unwrap_or("list");
    if action == "list" {
        let count = load(root).len();
        return Ok(answer(root, format!("{count} vault folders")));
    }
    if !matches!(action, "add" | "sync" | "set_index" | "remove") {
        return Err(format!(
            "unknown action {action:?}: use list, add, sync, set_index or remove"
        ));
    }
    // One change at a time per project: each reads the list, changes it and writes it back.
    let Some(_slot) = running.take(project) else {
        return Err("Another change to the vault folders of this project is in progress".into());
    };
    let name = name_of(args)?;
    let mut list = load(root);
    let at = list.iter().position(|folder| folder.name == name);
    match action {
        "add" => {
            let path = args
                .get("path")
                .and_then(Value::as_str)
                .ok_or("path is required")?;
            let index = flag(args, false)?;
            list.push(VaultFolder {
                name,
                path: PathBuf::from(path),
                index,
            });
            let list = validate(list)?;
            let added = list.last().cloned().ok_or("nothing to add")?;
            save(root, &list).map_err(|e| e.to_string())?;
            audit.push(Audit {
                event: "vault.added",
                folder: added.name.clone(),
                details: json!({ "path": added.path, "index": added.index }),
            });
            let mut out = answer(root, format!("Added {}", added.name));
            if added.index {
                let report = import(pool, &added)
                    .await
                    .map_err(|e| format!("The folder was added, but its import failed: {e}"))?;
                out["report"] = json!(report);
            }
            Ok(out)
        }
        "sync" => {
            let folder = at.map(|at| list[at].clone()).ok_or("no such folder")?;
            if !folder.index {
                return Err("indexing is off for this folder; turn it on to sync it".into());
            }
            let report = import(pool, &folder).await?;
            audit.push(Audit {
                event: "vault.synced",
                folder: folder.name.clone(),
                details: json!({ "report": report }),
            });
            let mut out = answer(root, format!("Synced {}", folder.name));
            out["report"] = json!(report);
            Ok(out)
        }
        "set_index" => {
            let at = at.ok_or("no such folder")?;
            let index = flag(args, true)?;
            if list[at].index == index {
                return Ok(answer(root, "No change".into()));
            }
            list[at].index = index;
            let folder = list[at].clone();
            save(root, &list).map_err(|e| e.to_string())?;
            audit.push(Audit {
                event: "vault.index_changed",
                folder: folder.name.clone(),
                details: json!({ "index": index }),
            });
            let mut out = answer(
                root,
                format!(
                    "Indexing of {} is {}",
                    folder.name,
                    if index { "on" } else { "off" }
                ),
            );
            if index {
                out["report"] = json!(import(pool, &folder).await.map_err(|e| {
                    format!("Indexing was switched on, but the import failed: {e}")
                })?);
            } else {
                out["removedMemories"] = json!(forget(pool, &folder.name).await?);
            }
            Ok(out)
        }
        _ => {
            let folder = list.remove(at.ok_or("no such folder")?);
            save(root, &list).map_err(|e| e.to_string())?;
            audit.push(Audit {
                event: "vault.removed",
                folder: folder.name.clone(),
                details: json!({ "path": folder.path }),
            });
            let removed = if folder.index {
                forget(pool, &folder.name).await?
            } else {
                0
            };
            let mut out = answer(root, format!("Removed {}", folder.name));
            out["removedMemories"] = json!(removed);
            Ok(out)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_definition_names_what_indexing_does() {
        let tool = definition();
        assert_eq!(tool["name"], "ax_vault_folders");
        assert_eq!(
            tool["inputSchema"]["properties"]["action"]["enum"],
            json!(["list", "add", "sync", "set_index", "remove"])
        );
        assert!(tool["description"]
            .as_str()
            .unwrap()
            .contains("becomes a memory"));
    }

    #[test]
    fn a_list_says_whether_each_folder_is_still_there() {
        let dir = tempfile::tempdir().unwrap();
        let here = dir.path().join("here");
        std::fs::create_dir_all(&here).unwrap();
        let gone = dir.path().join("gone");
        save(
            dir.path(),
            &[
                VaultFolder {
                    name: "here".into(),
                    path: here.clone(),
                    index: true,
                },
                VaultFolder {
                    name: "gone".into(),
                    path: gone.clone(),
                    index: false,
                },
            ],
        )
        .unwrap();
        assert_eq!(
            listing(dir.path()),
            json!([
                {"name": "here", "path": here, "index": true, "exists": true},
                {"name": "gone", "path": gone, "index": false, "exists": false},
            ])
        );
        assert_eq!(listing(tempfile::tempdir().unwrap().path()), json!([]));
    }

    #[test]
    fn index_is_a_real_boolean_or_nothing() {
        assert_eq!(flag(&json!({}), false), Ok(false));
        assert_eq!(flag(&json!({"index": true}), false), Ok(true));
        assert!(flag(&json!({}), true).is_err());
        for odd in [json!("true"), json!(1), Value::Null] {
            assert!(flag(&json!({ "index": odd }), false).is_err());
        }
    }
}
