//! `ax_knowledge_export` on the remote server: write and check the Open
//! Knowledge Format bundle of the project of the connection
//! (docs/specs/remote-admin-settings-rest/SPEC-E.md, E2).
//!
//! The folder comes from the project's own configuration; a call cannot name
//! one. No answer holds an absolute path of the server machine.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use ax_core::{
    export_okf_bundle, publish_okf_wiki, validate_okf_bundle, OkfConfig, OkfExportOptions,
    OkfPublishOptions,
};
use serde_json::{json, Value};

/// Most dangling links one answer lists; the count is always complete.
const MAX_LINKS: usize = 200;

/// The projects an export is running for. One at a time per project.
#[derive(Clone, Default)]
pub struct Running(Arc<Mutex<HashSet<String>>>);

/// Held while an export runs; dropping it lets the next one start.
pub(crate) struct Slot {
    running: Running,
    project: String,
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.running
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&self.project);
    }
}

impl Running {
    pub(crate) fn take(&self, project: &str) -> Option<Slot> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(project.to_string())
            .then(|| Slot {
                running: self.clone(),
                project: project.to_string(),
            })
    }
}

/// One row for the audit table. Never a path of the server machine.
pub struct Audit {
    pub event: &'static str,
    pub details: Value,
}

pub fn definition() -> Value {
    json!({
        "name": "ax_knowledge_export",
        "description": "Remote MCP only. The Open Knowledge Format (OKF) bundle of this project: status (default) says where the bundle goes and whether one is there, export writes it to the folder the project configures, validate checks it, publish copies it into the project's wiki remote with git on the server (commit and push, with the server's own git credentials). dry_run previews a publish; no_push commits without pushing. The folder and the remote come from the project's ax.json and cannot be named in a call.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "action": { "type": "string", "enum": ["status", "export", "validate", "publish"], "description": "Default status" },
                "dry_run": { "type": "boolean", "description": "For publish: say what would be copied and change nothing" },
                "no_push": { "type": "boolean", "description": "For publish: commit in the server's clone, do not push" }
            },
            "additionalProperties": false
        }
    })
}

/// `message` without the project folder: an error of the export code may name it.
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
            clean = clean.replace(&text, "<project>");
        }
    }
    clean
}

/// An optional switch of `publish`: a real boolean, or absent.
fn switch(args: &Value, name: &str) -> Result<bool, String> {
    match args.get(name) {
        None => Ok(false),
        Some(Value::Bool(on)) => Ok(*on),
        Some(_) => Err(format!("{name} must be true or false")),
    }
}

fn checked_dir(config: &OkfConfig, root: &Path) -> Result<PathBuf, String> {
    config.out_dir_checked(root).map_err(|_| {
        "The export folder in ax.json (okf.outDir) is not inside the project".to_string()
    })
}

fn status(root: &Path) -> Value {
    let config = OkfConfig::load(root);
    let dir = checked_dir(&config, root);
    let index = dir.as_ref().ok().map(|dir| dir.join("index.md"));
    let written = index
        .as_ref()
        .and_then(|index| std::fs::metadata(index).ok())
        .filter(std::fs::Metadata::is_file)
        .and_then(|meta| meta.modified().ok())
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|since| since.as_millis() as i64);
    let bundle = index.is_some_and(|index| index.is_file());
    let text = match (&dir, config.enabled, bundle) {
        (Err(problem), _, _) => problem.clone(),
        (_, false, _) => "Knowledge export is switched off for this project".to_string(),
        (_, _, true) => format!("A bundle is in {}", config.out_dir),
        (_, _, false) => format!("No bundle yet; export writes to {}", config.out_dir),
    };
    json!({
        "text": text,
        "enabled": config.enabled,
        "outDir": config.out_dir,
        "usable": dir.is_ok(),
        "problem": dir.err(),
        "bundle": bundle,
        "written": written,
        // Whether publishing is set up; never the remote's address, which may hold a credential.
        "wiki": {
            "enabled": config.azdo_wiki.enabled,
            "remote": !config.azdo_wiki.remote.trim().is_empty(),
        },
    })
}

/// Runs `ax_knowledge_export` for the project at `root`. `graph` is the
/// project database, opened read-only.
pub async fn tool(
    running: &Running,
    project: &str,
    root: &Path,
    graph: &sqlx::SqlitePool,
    args: &Value,
    audit: &mut Vec<Audit>,
) -> Result<Value, String> {
    let arguments = args.as_object().ok_or("Tool arguments must be an object")?;
    if let Some(extra) = arguments
        .keys()
        .find(|key| !matches!(key.as_str(), "action" | "session" | "dry_run" | "no_push"))
    {
        return Err(format!(
            "unknown argument {extra:?}: the export folder comes from the project's configuration"
        ));
    }
    match args
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("status")
    {
        "status" => Ok(status(root)),
        "export" => {
            let config = OkfConfig::load(root);
            checked_dir(&config, root)?;
            let Some(_slot) = running.take(project) else {
                return Err("An export is already running for this project".into());
            };
            let queries = ax_db::queries::QueryBuilder::new(graph.clone());
            let nodes = queries
                .get_all_nodes()
                .await
                .map_err(|_| "Cannot read the project index".to_string())?;
            let edges = queries
                .get_all_edges()
                .await
                .map_err(|_| "Cannot read the project index".to_string())?;
            let folder = root.to_path_buf();
            let report = tokio::task::spawn_blocking(move || {
                export_okf_bundle(
                    &folder,
                    &nodes,
                    &edges,
                    &OkfExportOptions {
                        out: None,
                        limit: 0,
                    },
                )
            })
            .await
            .map_err(|_| "The export stopped unexpectedly".to_string())?
            .map_err(|message| scrub(&message, root))?;
            audit.push(Audit {
                event: "knowledge.exported",
                details: json!({ "exported": report.exported, "outDir": config.out_dir }),
            });
            Ok(json!({
                "text": format!("Exported {} pages to {}", report.exported, config.out_dir),
                "exported": report.exported,
                "byKind": report.by_kind,
                "outDir": config.out_dir,
            }))
        }
        "validate" => {
            let config = OkfConfig::load(root);
            let dir = checked_dir(&config, root)?;
            let report = tokio::task::spawn_blocking(move || validate_okf_bundle(&dir))
                .await
                .map_err(|_| "The check stopped unexpectedly".to_string())?
                .map_err(|message| scrub(&message, root))?;
            let total = report.dangling_links.len();
            let links: Vec<String> = report
                .dangling_links
                .iter()
                .take(MAX_LINKS)
                .map(|link| scrub(link, root))
                .collect();
            Ok(json!({
                "text": if report.ok { format!("{} pages, no problems", report.pages) } else { format!("{} pages, {total} dangling links", report.pages) },
                "ok": report.ok,
                "missingIndex": report.missing_index,
                "pages": report.pages,
                "danglingLinks": links,
                "danglingLinkCount": total,
                "outDir": config.out_dir,
            }))
        }
        "publish" => {
            let dry_run = switch(args, "dry_run")?;
            let no_push = switch(args, "no_push")?;
            let config = OkfConfig::load(root);
            let bundle = checked_dir(&config, root)?;
            if !config.azdo_wiki.enabled {
                return Err("Publishing to a wiki is switched off for this project (okf.azdoWiki.enabled in ax.json)".into());
            }
            let remote = config.azdo_wiki.remote.trim().to_string();
            if remote.is_empty() {
                return Err(
                    "No wiki remote is set for this project (okf.azdoWiki.remote in ax.json)"
                        .into(),
                );
            }
            let Some(_slot) = running.take(project) else {
                return Err("An export or publish is already running for this project".into());
            };
            let folder = root.to_path_buf();
            let report = tokio::task::spawn_blocking(move || {
                publish_okf_wiki(&folder, &bundle, &OkfPublishOptions { dry_run, no_push })
            })
            .await
            .map_err(|_| "The publish stopped unexpectedly".to_string())?
            // A git error may name the remote, and the remote may hold a credential.
            .map_err(|message| scrub(&message, root).replace(&remote, "<wiki remote>"))?;
            if !report.dry_run {
                audit.push(Audit {
                    event: "knowledge.published",
                    details: json!({
                        "filesCopied": report.files_copied,
                        "committed": report.committed,
                        "pushed": report.pushed,
                    }),
                });
            }
            let text = if report.dry_run {
                format!("Would copy {} pages to the wiki", report.files_copied)
            } else if report.pushed {
                format!("Published {} pages to the wiki", report.files_copied)
            } else if report.committed {
                format!(
                    "Committed {} pages in the server's wiki clone; not pushed",
                    report.files_copied
                )
            } else {
                "The wiki already holds this bundle; nothing to publish".to_string()
            };
            Ok(json!({
                "text": text,
                "wikiAction": report.wiki_action,
                "subdir": config.azdo_wiki.subdir,
                "filesCopied": report.files_copied,
                "committed": report.committed,
                "pushed": report.pushed,
                "dryRun": report.dry_run,
            }))
        }
        other => Err(format!(
            "unknown action {other:?}: use status, export, validate or publish"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_export_of_one_project_waits_for_nothing_and_is_refused() {
        let running = Running::default();
        let first = running.take("alpha");
        assert!(first.is_some());
        assert!(running.take("alpha").is_none(), "one at a time per project");
        assert!(
            running.take("beta").is_some(),
            "another project is not held up"
        );
        drop(first);
        assert!(
            running.take("alpha").is_some(),
            "free again after the first ended"
        );
    }

    #[test]
    fn a_message_never_names_the_project_folder() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("demo");
        std::fs::create_dir_all(&root).unwrap();
        let real = root.canonicalize().unwrap();
        for path in [root.clone(), real] {
            let message = format!("cannot write {}/.ax/knowledge/index.md", path.display());
            let clean = scrub(&message, &root);
            assert_eq!(clean, "cannot write <project>/.ax/knowledge/index.md");
        }
        assert_eq!(scrub("nothing to hide", &root), "nothing to hide");
    }

    #[test]
    fn status_reports_the_configured_folder_and_what_is_there() {
        let dir = tempfile::tempdir().unwrap();
        let out = status(dir.path());
        assert_eq!(out["enabled"], json!(true));
        assert_eq!(out["outDir"], json!(".ax/knowledge"));
        assert_eq!(out["usable"], json!(true));
        assert_eq!(out["bundle"], json!(false));
        assert_eq!(out["written"], Value::Null);
        assert_eq!(out["problem"], Value::Null);

        std::fs::write(
            dir.path().join("ax.json"),
            r#"{"okf":{"outDir":"docs/okf"}}"#,
        )
        .unwrap();
        std::fs::create_dir_all(dir.path().join("docs/okf")).unwrap();
        // A folder named index.md is not a bundle.
        std::fs::create_dir_all(dir.path().join("docs/okf/index.md")).unwrap();
        assert_eq!(status(dir.path())["bundle"], json!(false));
        std::fs::remove_dir(dir.path().join("docs/okf/index.md")).unwrap();
        std::fs::write(dir.path().join("docs/okf/index.md"), "# Index\n").unwrap();
        let out = status(dir.path());
        assert_eq!(out["outDir"], json!("docs/okf"));
        assert_eq!(out["bundle"], json!(true));
        assert!(out["written"].as_i64().unwrap() > 1_600_000_000_000);

        for outside in ["../elsewhere", "/tmp/elsewhere"] {
            std::fs::write(
                dir.path().join("ax.json"),
                json!({"okf":{"outDir":outside}}).to_string(),
            )
            .unwrap();
            let out = status(dir.path());
            assert_eq!(out["usable"], json!(false), "{outside}");
            assert_eq!(out["bundle"], json!(false));
            assert_eq!(
                out["problem"],
                json!("The export folder in ax.json (okf.outDir) is not inside the project")
            );
            assert!(!out.to_string().contains(dir.path().to_str().unwrap()));
        }
        std::fs::write(dir.path().join("ax.json"), r#"{"okf":{"enabled":false}}"#).unwrap();
        assert_eq!(status(dir.path())["enabled"], json!(false));
    }

    #[test]
    fn a_publish_switch_is_a_real_boolean_or_absent() {
        assert_eq!(switch(&json!({}), "dry_run"), Ok(false));
        assert_eq!(switch(&json!({"dry_run": true}), "dry_run"), Ok(true));
        assert_eq!(switch(&json!({"dry_run": false}), "dry_run"), Ok(false));
        for odd in [json!("true"), json!(1), Value::Null] {
            assert_eq!(
                switch(&json!({ "no_push": odd }), "no_push"),
                Err("no_push must be true or false".into())
            );
        }
    }

    #[test]
    fn status_says_whether_publishing_is_set_up_without_the_remote() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            status(dir.path())["wiki"],
            json!({"enabled": false, "remote": false})
        );
        std::fs::write(dir.path().join("ax.json"), r#"{"okf":{"azdoWiki":{"enabled":true,"remote":"https://user:pw@wiki.example/x.git"}}}"#).unwrap();
        let out = status(dir.path());
        assert_eq!(out["wiki"], json!({"enabled": true, "remote": true}));
        assert!(!out.to_string().contains("wiki.example"));
    }

    #[test]
    fn the_definition_offers_no_folder_and_no_remote() {
        let tool = definition();
        assert_eq!(tool["name"], "ax_knowledge_export");
        assert_eq!(
            tool["inputSchema"]["properties"]
                .as_object()
                .unwrap()
                .keys()
                .collect::<Vec<_>>(),
            ["action", "dry_run", "no_push"],
            "no argument names a folder or a remote"
        );
        assert_eq!(
            tool["inputSchema"]["properties"]["action"]["enum"],
            json!(["status", "export", "validate", "publish"])
        );
    }
}
