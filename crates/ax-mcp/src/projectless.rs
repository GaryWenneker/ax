//! A preflight without a project (F-033 part 2).
//!
//! A chat without a workspace (the VS Code Agents window, an empty window, a
//! terminal in the home folder) has no `.ax` folder, so the normal preflight
//! has nothing to open and failed. This one answers instead, with what does
//! not need a project: the company (`~/.ax/global_policy`) and personal
//! (`~/.ax/private_policy`) rules and skills matched against the prompt, and
//! the memories of the default project (`history.defaultProject` in
//! `~/.ax/config.json`) when one is set. The answer is marked
//! `<ax_no_project>` and `noProject: true`, so neither the agent nor the user
//! takes it for a project's preflight.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

/// The marker the inject opens with.
pub const NO_PROJECT_TAG: &str = "ax_no_project";

/// The folder of this process's policy index: a database of the company and
/// personal layers only, outside every project. One per process, so the
/// matcher's cache keeps one entry.
fn index_root() -> PathBuf {
    std::env::temp_dir().join(format!("ax-projectless-{}", std::process::id()))
}

static INDEX: tokio::sync::OnceCell<ax_db::Database> = tokio::sync::OnceCell::const_new();

async fn index_db(root: &Path) -> Result<&'static ax_db::Database, String> {
    INDEX
        .get_or_try_init(|| async {
            let dir = root.join(".ax");
            std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            ax_db::Database::open(&dir.join("ax.db"))
                .await
                .map_err(|e| e.to_string())
        })
        .await
}

/// The company and personal rules and skills that match `prompt`, read from
/// `index` (a folder outside every project; its own project layer is empty).
pub async fn match_global_policy(
    pool: &sqlx::SqlitePool,
    index: &Path,
    prompt: &str,
) -> Result<ax_policy::MatchResult, String> {
    ax_policy::import_policy_from_files(pool, index, ax_policy::ImportMode::Replace)
        .await
        .map_err(|e| e.to_string())?;
    ax_policy::match_policy(
        pool,
        &ax_policy::MatchInput {
            prompt: prompt.to_string(),
            cwd: index.to_path_buf(),
            open_files: Vec::new(),
            changed_files: Vec::new(),
        },
    )
    .await
    .map_err(|e| e.to_string())
}

/// The text that says this answer has no project, and what to do about it.
pub fn no_project_note(default_project: Option<&Path>) -> String {
    let memories = match default_project {
        Some(path) => format!(
            "Memories come from your default project {}.",
            path.display()
        ),
        None => "No memories: set a default project for chats without one with `ax history default-project <folder>`.".to_string(),
    };
    format!(
        "<{NO_PROJECT_TAG}>\nThis chat has no ax project (no workspace, or its folder has no .ax). Loaded: your company and personal rules and skills. Not loaded: project rules, the code graph and project memory. {memories} Open a project folder, or run `ax init` in one, for the full preflight.\n</{NO_PROJECT_TAG}>"
    )
}

/// `ax_preflight` / `ax preflight` without a project.
pub async fn preflight(params: &Value) -> Result<Value, String> {
    let prompt = params
        .get("prompt")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let index = index_root();
    let db = index_db(&index).await?;
    let matched = match_global_policy(db.pool(), &index, &prompt).await?;
    let default_project = ax_usage::chat_sources::default_project::configured();
    let mut memories = Value::Null;
    let mut memory_text = String::new();
    if let Some(project) = default_project.as_deref() {
        if !prompt.trim().is_empty() {
            match ax_core::Ax::open(project).await {
                Ok(mut ax) => {
                    let found = crate::tools::ToolHandler::call_tool(
                        &mut ax,
                        "ax_recall",
                        json!({ "query": prompt, "limit": 5 }),
                    )
                    .await;
                    match found {
                        Ok(value) => {
                            memory_text = value
                                .get("text")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string();
                            memories = value;
                        }
                        Err(e) => memory_text = format!("Memories not read: {e}"),
                    }
                }
                Err(e) => memory_text = format!("Memories not read: {e}"),
            }
        }
    }
    let note = no_project_note(default_project.as_deref());
    let mut inject = note.clone();
    if !matched.inject.trim().is_empty() {
        inject.push('\n');
        inject.push_str(&matched.inject);
    }
    if !memory_text.trim().is_empty() {
        let project = default_project
            .as_deref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        inject.push_str(&format!(
            "\n<ax_memories project=\"{project}\">\n{}\n</ax_memories>",
            memory_text.trim()
        ));
    }
    Ok(json!({
        "text": inject,
        "inject": inject,
        "noProject": true,
        "rules": matched.rules.iter().map(|r| json!({ "id": r.id, "level": r.level })).collect::<Vec<_>>(),
        "skills": matched.skills.iter().map(|s| s.name.clone()).collect::<Vec<_>>(),
        "defaultProject": default_project.map(|p| p.display().to_string()),
        "memories": memories,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_note_says_there_is_no_project_and_how_to_get_memories() {
        let none = no_project_note(None);
        assert!(none.starts_with("<ax_no_project>"));
        assert!(none.contains("ax history default-project"));
        let some = no_project_note(Some(Path::new("/p/notes")));
        assert!(some.contains("default project /p/notes"));
    }

    #[tokio::test]
    async fn company_and_personal_rules_match_without_a_project() {
        let home = tempfile::tempdir().unwrap();
        let index = tempfile::tempdir().unwrap();
        let rules = home.path().join(".ax").join("global_policy").join("rules");
        std::fs::create_dir_all(&rules).unwrap();
        std::fs::write(
            rules.join("policy-lives-in-ax.mdc"),
            "---\nid: policy-lives-in-ax\nlevel: CRITICAL\nalwaysApply: true\nscope: company\n---\nMake rules in ax.\n",
        )
        .unwrap();
        let private = home.path().join(".ax").join("private_policy").join("rules");
        std::fs::create_dir_all(&private).unwrap();
        std::fs::write(
            private.join("my-style.mdc"),
            "---\nid: my-style\nlevel: INFO\nalwaysApply: true\nscope: private_user\n---\nShort answers.\n",
        )
        .unwrap();
        let _env = crate::test_env::exclusive().await;
        let _home = crate::test_env::EnvVar::set("AX_HOME_DIR", home.path());
        let db = ax_db::Database::open(&index.path().join("ax.db"))
            .await
            .unwrap();
        let matched = match_global_policy(db.pool(), index.path(), "anything")
            .await
            .unwrap();
        let ids: Vec<&str> = matched.rules.iter().map(|r| r.id.as_str()).collect();
        assert!(ids.contains(&"policy-lives-in-ax"), "{ids:?}");
        assert!(ids.contains(&"my-style"), "{ids:?}");
        assert!(matched.inject.contains("Make rules in ax."));
    }
}
