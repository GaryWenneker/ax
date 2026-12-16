//! Resolving a conflict between shared rules, skills or agents.
//!
//! A person picks the text (often merged line by line in AX Admin), the files
//! that keep it, and the files that go to the trash. Ax writes only files of
//! this project that define the same kind and id, keeps each file's own
//! frontmatter, moves trashed files to `.ax/trash/policy/<stamp>/` so they can
//! be put back, and imports the policy again. A person can also ignore a
//! conflict: it stays hidden until one of its texts changes.

use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::SqlitePool;

use super::{
    body_hash, conflicts, forbidden, load_state, local_policy, normalized, read_small, save_state,
    scan_project, without_ax_block, SharedConflict, SharedState, MAX_FILE_BYTES,
};

const TRASH_DIR: &str = "trash/policy";
const MANIFEST: &str = "manifest.json";

/// What a person chose for one conflict.
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Resolution {
    pub kind: String,
    pub id: String,
    /// The text the kept files get (without frontmatter). Leave out to keep
    /// each kept file as it is.
    #[serde(default)]
    pub body: Option<String>,
    /// Project files that keep `body`.
    #[serde(default)]
    pub keep: Vec<String>,
    /// Project files to move to the trash.
    #[serde(default)]
    pub trash: Vec<String>,
    /// Hide this conflict until one of these texts changes (the hashes of its sides).
    #[serde(default)]
    pub ignore: Option<Vec<String>>,
    /// Show an ignored conflict again.
    #[serde(default)]
    pub unignore: bool,
}

/// One trashed file or skill folder, as the trash lists it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashedEntry {
    /// The project path it came from.
    pub path: String,
    /// Where it is now, under `.ax/`.
    pub at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashBatch {
    pub id: String,
    pub kind: String,
    pub item: String,
    pub trashed_at: i64,
    pub entries: Vec<TrashedEntry>,
}

fn key(kind: &str, id: &str) -> String {
    format!("{kind}:{id}")
}

fn sorted_hashes(conflict: &SharedConflict) -> Vec<String> {
    let mut hashes: Vec<String> = conflict.sides.iter().map(|s| s.hash.clone()).collect();
    hashes.sort();
    hashes.dedup();
    hashes
}

/// Split the conflicts into the ones to show and the ones a person ignored
/// while their texts stayed the same.
pub(super) fn split_ignored(
    all: Vec<SharedConflict>,
    state: &SharedState,
) -> (Vec<SharedConflict>, Vec<SharedConflict>) {
    all.into_iter().partition(|c| {
        state
            .ignored
            .get(&key(&c.kind, &c.id))
            .is_none_or(|hashes| *hashes != sorted_hashes(c))
    })
}

/// A project-relative path with `/`, without `..`, absolute parts or private policy.
fn clean_rel(rel: &str) -> Result<String, String> {
    let rel = rel.replace('\\', "/");
    let path = Path::new(&rel);
    if rel.is_empty()
        || path.is_absolute()
        || path
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(format!("{rel} is not a path inside this project"));
    }
    if forbidden(&rel) {
        return Err(format!("{rel} is private or inactive policy"));
    }
    Ok(rel)
}

/// The frontmatter (with its closing `---` line) and the whitespace that
/// follows it, so a new body can take the place of the old one.
fn head_of(raw: &str) -> String {
    let lead = raw.len() - raw.trim_start().len();
    let trimmed = &raw[lead..];
    let mut lines = trimmed.split_inclusive('\n');
    let mut end = 0;
    if lines.next().map(str::trim_end) == Some("---") {
        let mut offset = trimmed.find('\n').map_or(trimmed.len(), |i| i + 1);
        for line in lines {
            if line.trim_end() == "---" {
                end = offset + line.len();
                break;
            }
            offset += line.len();
        }
    }
    let rest = &trimmed[end..];
    let gap = rest.len() - rest.trim_start().len();
    let head = raw[..lead + end + gap].to_string();
    if end > 0 && gap == 0 && !head.ends_with('\n') {
        format!("{head}\n")
    } else {
        head
    }
}

/// The file's text with `body` in place of its body.
pub fn with_body(raw: &str, body: &str) -> String {
    format!("{}{}\n", head_of(raw), body.trim())
}

fn write_atomic(path: &Path, text: &str) -> Result<(), String> {
    let dir = path.parent().ok_or("No folder")?;
    let tmp = dir.join(format!(".resolve.{}.tmp", std::process::id()));
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })
}

/// What a trashed path takes along: a skill's whole folder, else the file.
fn trash_unit(rel: &str, kind: &str) -> String {
    if kind == "skill" {
        if let Some(folder) = rel.strip_suffix("/SKILL.md") {
            // `<client>/skills/<name>/SKILL.md`: the folder is the skill.
            let parts: Vec<&str> = folder.split('/').collect();
            if parts.len() >= 3 && parts[parts.len() - 2] == "skills" {
                return folder.to_string();
            }
        }
    }
    rel.to_string()
}

fn trash_root(project_root: &Path) -> PathBuf {
    project_root.join(".ax").join(TRASH_DIR)
}

/// Apply a person's choice for one conflict.
pub async fn resolve(
    pool: &SqlitePool,
    project_root: &Path,
    choice: &Resolution,
) -> Result<Value, String> {
    let kind = choice.kind.as_str();
    if !matches!(kind, "rule" | "skill" | "agent") {
        return Err("kind must be rule, skill or agent".into());
    }
    if choice.id.trim().is_empty() {
        return Err("id is required".into());
    }
    let keep: Vec<String> = choice
        .keep
        .iter()
        .map(|p| clean_rel(p))
        .collect::<Result<_, _>>()?;
    let trash: Vec<String> = choice
        .trash
        .iter()
        .map(|p| clean_rel(p))
        .collect::<Result<_, _>>()?;
    if let Some(both) = keep.iter().find(|p| trash.contains(p)) {
        return Err(format!("{both} cannot be kept and trashed at once"));
    }
    if let Some(body) = &choice.body {
        if body.trim().is_empty() && !keep.is_empty() {
            return Err("The merged text is empty".into());
        }
        if body.len() as u64 > MAX_FILE_BYTES {
            return Err("The merged text is too large".into());
        }
    }

    // Only files of this project that define this very kind and id.
    let items = scan_project(pool, project_root).await;
    let own = |rel: &str| {
        items
            .iter()
            .any(|i| i.route == "repo" && i.kind == kind && i.id == choice.id && i.path == rel)
    };
    for rel in keep.iter().chain(&trash) {
        if !own(rel) {
            return Err(format!(
                "{rel} does not define the {kind} `{}` in this project",
                choice.id
            ));
        }
    }

    let mut written = Vec::new();
    if let Some(body) = &choice.body {
        for rel in &keep {
            let path = project_root.join(rel);
            let meta = std::fs::symlink_metadata(&path).map_err(|e| format!("{rel}: {e}"))?;
            if meta.file_type().is_symlink() {
                return Err(format!("{rel} is a link; ax does not write through it"));
            }
            let raw = read_small(&path).ok_or_else(|| format!("{rel} cannot be read"))?;
            if without_ax_block(&raw) != raw {
                return Err(format!(
                    "{rel} holds a block ax keeps up to date; edit it by hand"
                ));
            }
            let next = with_body(&raw, body);
            if normalized(&next) != normalized(&raw) {
                write_atomic(&path, &next)?;
                written.push(rel.clone());
            }
        }
    }

    let mut trashed = Vec::new();
    if !trash.is_empty() {
        let stamp = super::now_ms();
        let batch_id = format!("{stamp}-{}", std::process::id());
        let dir = trash_root(project_root).join(&batch_id);
        let mut units: Vec<String> = trash.iter().map(|rel| trash_unit(rel, kind)).collect();
        units.sort();
        units.dedup();
        for unit in units {
            let from = project_root.join(&unit);
            let to = dir.join("files").join(&unit);
            if let Some(parent) = to.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            std::fs::rename(&from, &to).map_err(|e| format!("{unit}: {e}"))?;
            trashed.push(TrashedEntry {
                path: unit.clone(),
                at: format!(".ax/{TRASH_DIR}/{batch_id}/files/{unit}"),
            });
        }
        let batch = TrashBatch {
            id: batch_id,
            kind: kind.to_string(),
            item: choice.id.clone(),
            trashed_at: stamp,
            entries: trashed.clone(),
        };
        let text = serde_json::to_string_pretty(&batch).map_err(|e| e.to_string())?;
        std::fs::write(dir.join(MANIFEST), text).map_err(|e| e.to_string())?;
    }

    let mut state = load_state(project_root);
    let k = key(kind, &choice.id);
    if choice.unignore {
        state.ignored.remove(&k);
    }
    if let Some(hashes) = &choice.ignore {
        let mut hashes = hashes.clone();
        hashes.sort();
        hashes.dedup();
        state.ignored.insert(k.clone(), hashes);
    }
    if choice.unignore || choice.ignore.is_some() {
        save_state(project_root, &state);
    }

    let imported = if written.is_empty() && trashed.is_empty() {
        false
    } else {
        reimport(pool, project_root, kind).await
    };
    let remaining = remaining(pool, project_root, kind, &choice.id).await;
    Ok(json!({
        "written": written,
        "trashed": trashed,
        "ignored": choice.ignore.is_some(),
        "imported": imported,
        "resolved": remaining.is_none(),
        "conflict": remaining,
    }))
}

async fn reimport(pool: &SqlitePool, project_root: &Path, kind: &str) -> bool {
    if kind == "agent" {
        crate::agents::index_agents(pool, project_root, true)
            .await
            .is_ok()
    } else {
        crate::index::import_policy_from_files(pool, project_root, crate::index::ImportMode::Merge)
            .await
            .is_ok()
    }
}

/// The conflict that is left for this id among the project's files and ax's database.
async fn remaining(
    pool: &SqlitePool,
    project_root: &Path,
    kind: &str,
    id: &str,
) -> Option<SharedConflict> {
    let items = scan_project(pool, project_root).await;
    let local = local_policy(pool).await;
    conflicts(&items, &local)
        .into_iter()
        .find(|c| c.kind == kind && c.id == id)
}

/// What sits in this project's policy trash, newest first.
pub fn trash_list(project_root: &Path) -> Vec<TrashBatch> {
    let Ok(dirs) = std::fs::read_dir(trash_root(project_root)) else {
        return Vec::new();
    };
    let mut out: Vec<TrashBatch> = dirs
        .flatten()
        .filter_map(|d| std::fs::read_to_string(d.path().join(MANIFEST)).ok())
        .filter_map(|t| serde_json::from_str(&t).ok())
        .collect();
    out.sort_by_key(|b| std::cmp::Reverse(b.trashed_at));
    out
}

/// Put one trashed batch back where it came from. A path that exists again
/// is left alone and named in `skipped`.
pub async fn trash_restore(
    pool: &SqlitePool,
    project_root: &Path,
    batch_id: &str,
) -> Result<Value, String> {
    if batch_id.is_empty()
        || !batch_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        return Err("Unknown trash id".into());
    }
    let dir = trash_root(project_root).join(batch_id);
    let text = std::fs::read_to_string(dir.join(MANIFEST)).map_err(|_| "Unknown trash id")?;
    let batch: TrashBatch = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let mut restored = Vec::new();
    let mut skipped = Vec::new();
    for entry in &batch.entries {
        let rel = clean_rel(&entry.path)?;
        let to = project_root.join(&rel);
        if to.exists() {
            skipped.push(rel);
            continue;
        }
        let from = dir.join("files").join(&rel);
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::rename(&from, &to).map_err(|e| format!("{rel}: {e}"))?;
        restored.push(rel);
    }
    if skipped.is_empty() {
        let _ = std::fs::remove_dir_all(&dir);
    }
    let imported = !restored.is_empty() && reimport(pool, project_root, &batch.kind).await;
    Ok(json!({"restored": restored, "skipped": skipped, "imported": imported}))
}

/// The hash ax gives a text, for callers that ignore a conflict by its texts.
pub fn text_hash(text: &str) -> String {
    body_hash(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_body_keeps_frontmatter_and_gap() {
        let raw = "---\nname: x\ndescription: y\n---\n\nold body\nline\n";
        assert_eq!(
            with_body(raw, "new\nbody"),
            "---\nname: x\ndescription: y\n---\n\nnew\nbody\n"
        );
    }

    #[test]
    fn with_body_without_frontmatter_replaces_all() {
        assert_eq!(with_body("just text\n", "other"), "other\n");
    }

    #[test]
    fn with_body_adds_newline_after_closing_fence() {
        assert_eq!(with_body("---\na: 1\n---", "b"), "---\na: 1\n---\nb\n");
    }

    #[test]
    fn clean_rel_refuses_escapes() {
        assert!(clean_rel("../x.md").is_err());
        assert!(clean_rel("/etc/passwd").is_err());
        assert!(clean_rel(".ax/policy-private/x.md").is_err());
        assert_eq!(
            clean_rel(".cursor\\rules\\a.mdc").unwrap(),
            ".cursor/rules/a.mdc"
        );
    }

    async fn project() -> (tempfile::TempDir, SqlitePool) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".ax")).unwrap();
        crate::config::write_project_policy_storage(
            dir.path(),
            crate::config::PolicyStorage::Files,
        )
        .unwrap();
        let db = ax_db::Database::open(&dir.path().join(".ax").join("ax.db"))
            .await
            .unwrap();
        let pool = db.pool().clone();
        for (rel, body) in [
            (".agents/skills/x/SKILL.md", "Line one\nAx line\n"),
            (".cursor/skills/x/SKILL.md", "Line one\nCursor line\n"),
        ] {
            let path = dir.path().join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(
                &path,
                format!("---\nname: x\ndescription: d\n---\n\n{body}"),
            )
            .unwrap();
        }
        (dir, pool)
    }

    fn conflicts_of(catalog: &Value, list: &str) -> usize {
        catalog[list]
            .as_array()
            .map(|a| a.iter().filter(|c| c["id"] == "x").count())
            .unwrap_or(0)
    }

    #[tokio::test]
    async fn ignore_hides_until_a_text_changes() {
        let (dir, pool) = project().await;
        let catalog = super::super::catalog(&pool, dir.path()).await;
        assert_eq!(conflicts_of(&catalog, "conflicts"), 1);
        let hashes: Vec<String> = catalog["conflicts"][0]["sides"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["hash"].as_str().unwrap().to_string())
            .collect();
        let choice = Resolution {
            kind: "skill".into(),
            id: "x".into(),
            ignore: Some(hashes),
            ..Default::default()
        };
        resolve(&pool, dir.path(), &choice).await.unwrap();
        let catalog = super::super::catalog(&pool, dir.path()).await;
        assert_eq!(conflicts_of(&catalog, "conflicts"), 0);
        assert_eq!(conflicts_of(&catalog, "ignoredConflicts"), 1);
        std::fs::write(
            dir.path().join(".cursor/skills/x/SKILL.md"),
            "---\nname: x\ndescription: d\n---\nChanged\n",
        )
        .unwrap();
        let catalog = super::super::catalog(&pool, dir.path()).await;
        assert_eq!(
            conflicts_of(&catalog, "conflicts"),
            1,
            "a changed text brings it back"
        );
    }

    #[tokio::test]
    async fn keep_writes_the_merge_into_each_file_and_keeps_frontmatter() {
        let (dir, pool) = project().await;
        let choice = Resolution {
            kind: "skill".into(),
            id: "x".into(),
            body: Some("Line one\nAx line\nCursor line".into()),
            keep: vec![
                ".agents/skills/x/SKILL.md".into(),
                ".cursor/skills/x/SKILL.md".into(),
            ],
            ..Default::default()
        };
        let done = resolve(&pool, dir.path(), &choice).await.unwrap();
        assert_eq!(done["written"].as_array().unwrap().len(), 2);
        assert_eq!(done["resolved"], true, "{done}");
        assert_eq!(
            std::fs::read_to_string(dir.path().join(".cursor/skills/x/SKILL.md")).unwrap(),
            "---\nname: x\ndescription: d\n---\n\nLine one\nAx line\nCursor line\n"
        );
    }

    #[tokio::test]
    async fn trash_moves_the_skill_folder_and_restore_puts_it_back() {
        let (dir, pool) = project().await;
        let choice = Resolution {
            kind: "skill".into(),
            id: "x".into(),
            trash: vec![".cursor/skills/x/SKILL.md".into()],
            ..Default::default()
        };
        let done = resolve(&pool, dir.path(), &choice).await.unwrap();
        assert_eq!(done["resolved"], true, "{done}");
        assert!(!dir.path().join(".cursor/skills/x").exists());
        let batches = trash_list(dir.path());
        assert_eq!(batches.len(), 1);
        assert_eq!(batches[0].entries[0].path, ".cursor/skills/x");
        let back = trash_restore(&pool, dir.path(), &batches[0].id)
            .await
            .unwrap();
        assert_eq!(back["restored"][0], ".cursor/skills/x");
        assert!(dir.path().join(".cursor/skills/x/SKILL.md").is_file());
        assert!(trash_list(dir.path()).is_empty());
    }

    #[tokio::test]
    async fn only_files_of_this_id_can_be_touched() {
        let (dir, pool) = project().await;
        std::fs::write(dir.path().join("README.md"), "hello").unwrap();
        for bad in ["README.md", "../outside.md", ".agents/skills/y/SKILL.md"] {
            let choice = Resolution {
                kind: "skill".into(),
                id: "x".into(),
                trash: vec![bad.into()],
                ..Default::default()
            };
            assert!(resolve(&pool, dir.path(), &choice).await.is_err(), "{bad}");
        }
        let both = Resolution {
            kind: "skill".into(),
            id: "x".into(),
            body: Some("b".into()),
            keep: vec![".cursor/skills/x/SKILL.md".into()],
            trash: vec![".cursor/skills/x/SKILL.md".into()],
            ..Default::default()
        };
        assert!(resolve(&pool, dir.path(), &both).await.is_err());
        assert!(dir.path().join("README.md").exists());
    }

    #[test]
    fn trash_unit_takes_skill_folder() {
        assert_eq!(
            trash_unit(".cursor/skills/ax-reinstall/SKILL.md", "skill"),
            ".cursor/skills/ax-reinstall"
        );
        assert_eq!(
            trash_unit(".cursor/rules/a.mdc", "rule"),
            ".cursor/rules/a.mdc"
        );
        assert_eq!(trash_unit("skills/SKILL.md", "skill"), "skills/SKILL.md");
    }
}
