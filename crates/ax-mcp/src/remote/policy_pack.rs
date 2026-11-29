//! `ax_policy_pack` on the remote server: the policy pack of the project (the
//! shared folder of rules and skills that travels with the repository) and
//! zip packages of chosen rules and skills
//! (docs/specs/remote-admin-settings-rest/SPEC-J.md).
//!
//! A package travels inside the call as base64, so its size is bounded by the
//! request limit of the server, not only by the package limit.

use std::collections::HashMap;
use std::path::Path;

use ax_policy::{PackSpec, RestoreAction, ZipPkgError, ZIP_PACKAGE_MAX_BYTES};
use base64::Engine as _;
use serde_json::{json, Value};

/// One row for the audit table. Never the content of a rule, skill or package.
pub struct Audit {
    pub event: &'static str,
    pub details: Value,
}

pub fn definition() -> Value {
    json!({
        "name": "ax_policy_pack",
        "description": "Remote MCP only. The policy pack of this project and zip packages of rules and skills. status (default) compares the pack folder with the active policy. export writes the shared rules and skills to the pack folder. import reads the pack folder into the project; items that differ from active ones wait for review unless force is true, which overwrites them. package_create returns a zip (base64) of the named rules and skills. package_preview says what a zip (base64) would change. package_diff shows the difference for one item. package_restore writes the items of a zip into the project according to decisions (per item: overwrite or skip).",
        "inputSchema": {
            "type": "object",
            "properties": {
                "action": { "type": "string", "enum": ["status", "export", "import", "package_create", "package_preview", "package_diff", "package_restore"], "description": "Default status" },
                "force": { "type": "boolean", "description": "For import: overwrite conflicting local items instead of staging them for review" },
                "name": { "type": "string", "description": "For package_create: the package's name" },
                "description": { "type": "string", "description": "For package_create" },
                "rule_ids": { "type": "array", "items": { "type": "string" }, "description": "For package_create: the rules to include" },
                "skill_names": { "type": "array", "items": { "type": "string" }, "description": "For package_create: the skills to include" },
                "zip_base64": { "type": "string", "description": "For package_preview, package_diff and package_restore: the package" },
                "kind": { "type": "string", "enum": ["rule", "skill"], "description": "For package_diff" },
                "id": { "type": "string", "description": "For package_diff: the rule id or skill name" },
                "decisions": { "type": "object", "description": "For package_restore: item key (as package_preview lists it, kind:id) to \"overwrite\" or \"skip\"" }
            },
            "additionalProperties": false
        }
    })
}

/// `message` without the project folder.
fn scrub(message: &str, root: &Path) -> String {
    let mut clean = message.to_string();
    let mut roots = vec![root.to_path_buf()];
    if let Ok(real) = root.canonicalize() {
        roots.push(real);
    }
    roots.sort_by_key(|path| std::cmp::Reverse(path.as_os_str().len()));
    for path in roots {
        let text = path.display().to_string();
        if !text.is_empty() {
            // On Windows the folder is followed by `\`, elsewhere by `/`.
            clean = clean
                .replace(&format!("{text}/"), "")
                .replace(&format!("{text}{}", std::path::MAIN_SEPARATOR), "")
                .replace(&text, ".");
        }
    }
    clean
}

/// A path of the server as the part below the project folder.
fn relative(path: &str, root: &Path) -> String {
    scrub(path, root)
}

fn strings(args: &Value, name: &str) -> Result<Vec<String>, String> {
    match args.get(name) {
        None => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| {
                item.as_str()
                    .map(str::to_string)
                    .ok_or_else(|| format!("{name} must be a list of text"))
            })
            .collect(),
        Some(_) => Err(format!("{name} must be a list of text")),
    }
}

/// The package of a call, decoded and within the package limit.
fn package(args: &Value) -> Result<Vec<u8>, String> {
    let encoded = args
        .get("zip_base64")
        .and_then(Value::as_str)
        .ok_or("zip_base64 is required")?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded.trim())
        .map_err(|_| "zip_base64 is not valid base64".to_string())?;
    if bytes.len() > ZIP_PACKAGE_MAX_BYTES {
        return Err(ZipPkgError::TooLarge.to_string());
    }
    Ok(bytes)
}

fn decisions(args: &Value) -> Result<HashMap<String, RestoreAction>, String> {
    match args.get("decisions") {
        None | Some(Value::Null) => Ok(HashMap::new()),
        Some(value @ Value::Object(_)) => serde_json::from_value(value.clone())
            .map_err(|_| "decisions must map an item to \"overwrite\" or \"skip\"".to_string()),
        Some(_) => Err("decisions must be an object".into()),
    }
}

const ARGUMENTS: &[&str] = &[
    "action",
    "force",
    "name",
    "description",
    "rule_ids",
    "skill_names",
    "zip_base64",
    "kind",
    "id",
    "decisions",
    "session",
];

/// Runs `ax_policy_pack` for the project at `root`. `pool` is the project
/// database, opened for writing.
pub async fn tool(
    root: &Path,
    pool: &sqlx::SqlitePool,
    args: &Value,
    audit: &mut Vec<Audit>,
) -> Result<Value, String> {
    let arguments = args.as_object().ok_or("Tool arguments must be an object")?;
    if let Some(extra) = arguments
        .keys()
        .find(|key| !ARGUMENTS.contains(&key.as_str()))
    {
        return Err(format!("unknown argument {extra:?}"));
    }
    let fail = |e: ax_utils::errors::AxError| scrub(&e.to_string(), root);
    let zip_fail = |e: ZipPkgError| scrub(&e.to_string(), root);
    match args.get("action").and_then(Value::as_str).unwrap_or("status") {
        "status" => {
            let status = ax_policy::pack_status(pool, root).await.map_err(fail)?;
            let mut value = serde_json::to_value(&status).map_err(|e| e.to_string())?;
            value["packPath"] = json!(relative(&status.pack_path, root));
            value["text"] = json!(format!(
                "{} rules and {} skills in the pack; {} and {} shared in the project",
                status.rules_in_pack,
                status.skills_in_pack,
                status.local_shared_rules,
                status.local_shared_skills
            ));
            Ok(value)
        }
        "export" => {
            let result = ax_policy::export_pack(pool, root, "shared", None)
                .await
                .map_err(fail)?;
            audit.push(Audit {
                event: "policy_pack.exported",
                details: json!({ "rules": result.rules_exported, "skills": result.skills_exported }),
            });
            let mut value = serde_json::to_value(&result).map_err(|e| e.to_string())?;
            value["path"] = json!(relative(&result.path, root));
            value["text"] = json!(format!(
                "Exported {} rules and {} skills to the pack",
                result.rules_exported, result.skills_exported
            ));
            Ok(value)
        }
        "import" => {
            let force = match args.get("force") {
                None => false,
                Some(Value::Bool(force)) => *force,
                Some(_) => return Err("force must be true or false".into()),
            };
            let result = ax_policy::import_pack(pool, root, None, force)
                .await
                .map_err(fail)?;
            audit.push(Audit {
                event: "policy_pack.imported",
                details: json!({
                    "force": force,
                    "added": result.rules_added + result.skills_added,
                    "updated": result.rules_updated + result.skills_updated,
                    "pending": result.rules_pending + result.skills_pending,
                    "conflicts": result.conflicts,
                }),
            });
            let text = format!(
                "Imported: {} added, {} updated, {} waiting for review",
                result.rules_added + result.skills_added,
                result.rules_updated + result.skills_updated,
                result.rules_pending + result.skills_pending
            );
            let mut value = serde_json::to_value(&result).map_err(|e| e.to_string())?;
            scrub_strings(&mut value, root);
            value["text"] = json!(text);
            Ok(value)
        }
        "package_create" => {
            let name = args
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .ok_or("name is required")?
                .to_string();
            let spec = PackSpec {
                name: name.clone(),
                description: args
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                rule_ids: strings(args, "rule_ids")?,
                skill_names: strings(args, "skill_names")?,
                ax_version: env!("CARGO_PKG_VERSION").into(),
                package_version: None,
                author: None,
            };
            let (rules, skills) = (spec.rule_ids.len(), spec.skill_names.len());
            let filename = ax_policy::slug_package_filename(&spec.name);
            let folder = root.to_path_buf();
            let bytes = tokio::task::spawn_blocking(move || ax_policy::build_policy_zip(&folder, &spec))
                .await
                .map_err(|_| "The package could not be built".to_string())?
                .map_err(zip_fail)?;
            audit.push(Audit {
                event: "policy_package.created",
                details: json!({ "name": name, "rules": rules, "skills": skills, "bytes": bytes.len() }),
            });
            Ok(json!({
                "text": format!("Package {filename} with {rules} rules and {skills} skills"),
                "filename": filename,
                "bytes": bytes.len(),
                "zip_base64": base64::engine::general_purpose::STANDARD.encode(&bytes),
            }))
        }
        "package_preview" => {
            let bytes = package(args)?;
            let folder = root.to_path_buf();
            let preview = tokio::task::spawn_blocking(move || ax_policy::preview_policy_zip(&folder, &bytes))
                .await
                .map_err(|_| "The package could not be read".to_string())?
                .map_err(zip_fail)?;
            let mut value = serde_json::to_value(&preview).map_err(|e| e.to_string())?;
            value["text"] = json!(format!("{} items in the package", preview.items.len()));
            Ok(value)
        }
        "package_diff" => {
            let bytes = package(args)?;
            let kind = match args.get("kind").and_then(Value::as_str) {
                Some(kind @ ("rule" | "skill")) => kind.to_string(),
                _ => return Err("kind must be rule or skill".into()),
            };
            let id = args
                .get("id")
                .and_then(Value::as_str)
                .ok_or("id is required")?
                .to_string();
            let folder = root.to_path_buf();
            let diff = tokio::task::spawn_blocking(move || {
                ax_policy::diff_policy_zip_item(&folder, &bytes, &kind, &id)
            })
            .await
            .map_err(|_| "The package could not be read".to_string())?
            .map_err(zip_fail)?;
            let mut value = serde_json::to_value(&diff).map_err(|e| e.to_string())?;
            value["text"] = json!(format!("{} {}", diff.kind, diff.id));
            Ok(value)
        }
        "package_restore" => {
            let bytes = package(args)?;
            let decisions = decisions(args)?;
            let folder = root.to_path_buf();
            let result = tokio::task::spawn_blocking(move || {
                ax_policy::restore_policy_zip(&folder, &bytes, &decisions)
            })
            .await
            .map_err(|_| "The package could not be restored".to_string())?
            .map_err(zip_fail)?;
            // What was written must reach agents and the revision history, as in the Command Center.
            ax_policy::index_policy(pool, root, true).await.map_err(fail)?;
            ax_policy::record_restore_writes(pool, root, &result.written)
                .await
                .map_err(fail)?;
            audit.push(Audit {
                event: "policy_package.restored",
                details: json!({
                    "written": result.written,
                    "skipped": result.skipped.len(),
                    "errors": result.errors.len(),
                }),
            });
            let text = format!(
                "Restored {} items, skipped {}, {} errors",
                result.written.len(),
                result.skipped.len(),
                result.errors.len()
            );
            let mut value = serde_json::to_value(&result).map_err(|e| e.to_string())?;
            scrub_strings(&mut value, root);
            value["text"] = json!(text);
            Ok(value)
        }
        other => Err(format!(
            "unknown action {other:?}: use status, export, import, package_create, package_preview, package_diff or package_restore"
        )),
    }
}

/// Removes the project folder from every text in `value`.
fn scrub_strings(value: &mut Value, root: &Path) {
    match value {
        Value::String(text) => *text = scrub(text, root),
        Value::Array(items) => items.iter_mut().for_each(|item| scrub_strings(item, root)),
        Value::Object(fields) => fields
            .values_mut()
            .for_each(|item| scrub_strings(item, root)),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_package_is_real_base64_within_the_limit() {
        let good = base64::engine::general_purpose::STANDARD.encode(b"PK\x03\x04");
        assert_eq!(
            package(&json!({ "zip_base64": good })).unwrap(),
            b"PK\x03\x04"
        );
        assert_eq!(package(&json!({})).unwrap_err(), "zip_base64 is required");
        assert_eq!(
            package(&json!({"zip_base64": 7})).unwrap_err(),
            "zip_base64 is required"
        );
        assert_eq!(
            package(&json!({"zip_base64": "not base64!"})).unwrap_err(),
            "zip_base64 is not valid base64"
        );
        let big =
            base64::engine::general_purpose::STANDARD.encode(vec![0u8; ZIP_PACKAGE_MAX_BYTES + 1]);
        assert_eq!(
            package(&json!({ "zip_base64": big })).unwrap_err(),
            ZipPkgError::TooLarge.to_string()
        );
    }

    #[test]
    fn decisions_are_overwrite_or_skip_per_item() {
        assert!(decisions(&json!({})).unwrap().is_empty());
        let parsed =
            decisions(&json!({"decisions": {"rule:a": "overwrite", "skill:b": "skip"}})).unwrap();
        assert_eq!(parsed.get("rule:a"), Some(&RestoreAction::Overwrite));
        assert_eq!(parsed.get("skill:b"), Some(&RestoreAction::Skip));
        assert!(decisions(&json!({"decisions": ["rule:a"]})).is_err());
        assert!(decisions(&json!({"decisions": {"rule:a": 7}})).is_err());
    }

    #[test]
    fn lists_are_lists_of_text() {
        assert_eq!(
            strings(&json!({}), "rule_ids").unwrap(),
            Vec::<String>::new()
        );
        assert_eq!(
            strings(&json!({"rule_ids": ["a", "b"]}), "rule_ids").unwrap(),
            ["a", "b"]
        );
        assert!(strings(&json!({"rule_ids": "a"}), "rule_ids").is_err());
        assert!(strings(&json!({"rule_ids": ["a", 7]}), "rule_ids").is_err());
    }

    #[test]
    fn a_server_path_is_shown_below_the_project_folder() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let inside = root.join(".ax/shared").display().to_string();
        assert_eq!(relative(&inside, root), ".ax/shared");
        assert_eq!(
            scrub(&format!("cannot read {}", root.display()), root),
            "cannot read ."
        );
        let mut value = json!({"errors": [format!("{}/rules/a.mdc: bad", root.display())], "n": 1});
        scrub_strings(&mut value, root);
        assert_eq!(value, json!({"errors": ["rules/a.mdc: bad"], "n": 1}));
    }
}
