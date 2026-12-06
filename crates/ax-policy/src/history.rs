//! Append-only record of bundled rules, skills, and IDE files.
//!
//! Seed reads the latest action. `removed` means the file stays absent.
//! A later ax version still creates an id this record has never seen.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

pub const CATALOG_VERSION: i64 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PolicyEvent {
    pub kind: String,
    pub item_id: String,
    pub action: String,
    pub catalog_version: i64,
    pub at: i64,
}

pub fn project_history_path(project_root: &Path) -> PathBuf {
    project_root.join(".ax").join("policy-history.jsonl")
}

pub fn global_history_path(global_policy_root: &Path) -> PathBuf {
    global_policy_root.join("history.jsonl")
}

/// Reads every event. A line that does not parse (a torn write, a hand
/// edit) is skipped with a warning, so one damaged line cannot stop seeding.
pub fn read_events(path: &Path) -> std::io::Result<Vec<PolicyEvent>> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err),
    };
    let text = String::from_utf8_lossy(&bytes);
    let mut events = Vec::new();
    for (line_no, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        match serde_json::from_str::<PolicyEvent>(line) {
            Ok(event) => events.push(event),
            Err(err) => eprintln!(
                "[ax policy] skipping damaged line {}:{}: {err}",
                path.display(),
                line_no + 1
            ),
        }
    }
    Ok(events)
}

/// Appends one event as a single write under an exclusive lock on the file,
/// so parallel writers (CLI and MCP server) never interleave a line. A last
/// line left without its newline by a killed process gets one first, so the
/// new event starts on its own line.
fn append_event(path: &Path, event: &PolicyEvent) -> std::io::Result<()> {
    use fs2::FileExt;
    use std::io::{Read, Seek, SeekFrom, Write};

    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let mut line = serde_json::to_string(event)
        .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidData, err.to_string()))?;
    line.push('\n');
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .read(true)
        .append(true)
        .open(path)?;
    file.lock_exclusive()?;
    let result = (|| {
        let len = file.seek(SeekFrom::End(0))?;
        if len > 0 {
            let mut last = [0u8; 1];
            file.seek(SeekFrom::Start(len - 1))?;
            file.read_exact(&mut last)?;
            if last[0] != b'\n' {
                line.insert(0, '\n');
            }
        }
        file.write_all(line.as_bytes())
    })();
    let _ = FileExt::unlock(&file);
    result
}

pub fn latest<'a>(events: &'a [PolicyEvent], kind: &str, item_id: &str) -> Option<&'a str> {
    events
        .iter()
        .rev()
        .find(|event| event.kind == kind && event.item_id == item_id)
        .map(|event| event.action.as_str())
}

fn has_kind(events: &[PolicyEvent], kind: &str) -> bool {
    events.iter().any(|event| event.kind == kind)
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn push(path: &Path, kind: &str, item_id: &str, action: &str) -> std::io::Result<PolicyEvent> {
    let event = PolicyEvent {
        kind: kind.to_string(),
        item_id: item_id.to_string(),
        action: action.to_string(),
        catalog_version: CATALOG_VERSION,
        at: now_ms(),
    };
    append_event(path, &event)?;
    Ok(event)
}

/// On the first sight of `kind` in an existing install, record what is already there.
/// Absent bundled ids become `removed` so a later seed does not recreate them.
pub fn establish(
    path: &Path,
    kind: &str,
    items: &[(String, bool)],
    established: bool,
) -> std::io::Result<()> {
    let events = read_events(path)?;
    if has_kind(&events, kind) || !established {
        return Ok(());
    }
    for (item_id, exists) in items {
        push(
            path,
            kind,
            item_id,
            if *exists { "present" } else { "removed" },
        )?;
    }
    Ok(())
}

/// `true` when a missing file must stay missing.
/// A `present` or `restored` id that has disappeared is recorded as `removed`.
pub fn leave_absent(path: &Path, kind: &str, item_id: &str, force: bool) -> std::io::Result<bool> {
    if force {
        return Ok(false);
    }
    let events = read_events(path)?;
    match latest(&events, kind, item_id) {
        Some("removed") => Ok(true),
        Some("present") | Some("restored") => {
            push(path, kind, item_id, "removed")?;
            Ok(true)
        }
        _ => Ok(false),
    }
}

pub fn is_intentional_absence(path: &Path, kind: &str, item_id: &str) -> std::io::Result<bool> {
    Ok(latest(&read_events(path)?, kind, item_id) == Some("removed"))
}

pub fn note_restored(path: &Path, kind: &str, item_id: &str) -> std::io::Result<()> {
    push(path, kind, item_id, "restored")?;
    Ok(())
}

pub fn note_removed(path: &Path, kind: &str, item_id: &str) -> std::io::Result<()> {
    let events = read_events(path)?;
    if latest(&events, kind, item_id) == Some("removed") {
        return Ok(());
    }
    push(path, kind, item_id, "removed")?;
    Ok(())
}

/// ax took the file away itself: its integration was deselected or the
/// project changed mode (P05). Unlike `removed`, this is not the user's
/// choice: [`leave_absent`] lets a later seed write the file again once it is
/// wanted.
pub fn note_withdrawn(path: &Path, kind: &str, item_id: &str) -> std::io::Result<()> {
    if latest(&read_events(path)?, kind, item_id) == Some("withdrawn") {
        return Ok(());
    }
    push(path, kind, item_id, "withdrawn")?;
    Ok(())
}

pub fn note_written(path: &Path, kind: &str, item_id: &str, force: bool) -> std::io::Result<()> {
    let events = read_events(path)?;
    let prev = latest(&events, kind, item_id);
    let action = if force && prev == Some("removed") {
        "restored"
    } else {
        "present"
    };
    if prev == Some(action) {
        return Ok(());
    }
    push(path, kind, item_id, action)?;
    Ok(())
}

/// Copy the JSONL ledger into `policy_history` and archive each new row as a `policy` memory.
pub async fn mirror_project(pool: &SqlitePool, project_root: &Path) -> Result<usize, String> {
    let path = project_history_path(project_root);
    mirror_file(pool, &path).await
}

pub async fn mirror_file(pool: &SqlitePool, path: &Path) -> Result<usize, String> {
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS policy_history (
            kind TEXT NOT NULL,
            item_id TEXT NOT NULL,
            action TEXT NOT NULL,
            catalog_version INTEGER NOT NULL,
            at INTEGER NOT NULL,
            PRIMARY KEY (kind, item_id, action, at)
        )",
    )
    .execute(pool)
    .await
    .map_err(|err| err.to_string())?;

    let events = read_events(path).map_err(|err| err.to_string())?;
    let mut mirrored = 0usize;
    for event in &events {
        let inserted = sqlx::query(
            "INSERT OR IGNORE INTO policy_history (kind, item_id, action, catalog_version, at)
             VALUES (?, ?, ?, ?, ?)",
        )
        .bind(&event.kind)
        .bind(&event.item_id)
        .bind(&event.action)
        .bind(event.catalog_version)
        .bind(event.at)
        .execute(pool)
        .await
        .map_err(|err| err.to_string())?;
        if inserted.rows_affected() == 0 {
            continue;
        }
        mirrored += 1;
        let id = format!(
            "policy-{}-{}-{}",
            event.kind.replace('/', "-"),
            event.item_id.replace('/', "-"),
            event.at
        );
        let title = format!("{} {} {}", event.action, event.kind, event.item_id);
        let body = format!(
            "{} {} {} at catalog {}",
            event.action, event.kind, event.item_id, event.catalog_version
        );
        ax_memory::archive_policy_memory(pool, &id, &title, &body)
            .await
            .map_err(|err| err.to_string())?;
    }
    Ok(mirrored)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn an_unknown_id_is_created_and_a_removed_id_stays_gone() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("history.jsonl");
        push(&path, "rule", "old", "removed").unwrap();
        assert!(leave_absent(&path, "rule", "old", false).unwrap());
        assert!(!leave_absent(&path, "rule", "brand-new", false).unwrap());
        note_written(&path, "rule", "brand-new", false).unwrap();
        assert_eq!(
            latest(&read_events(&path).unwrap(), "rule", "brand-new"),
            Some("present")
        );
    }

    #[test]
    fn a_present_file_that_disappears_is_recorded_removed() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("history.jsonl");
        push(&path, "skill", "startup", "present").unwrap();
        assert!(leave_absent(&path, "skill", "startup", false).unwrap());
        assert!(is_intentional_absence(&path, "skill", "startup").unwrap());
        assert!(!leave_absent(&path, "skill", "startup", true).unwrap());
    }

    #[test]
    fn the_first_snapshot_of_an_existing_install_records_absence() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("history.jsonl");
        let items = vec![
            ("rules/keep.mdc".into(), true),
            ("rules/gone.mdc".into(), false),
        ];
        establish(&path, "rule", &items, true).unwrap();
        establish(&path, "rule", &items, true).unwrap();
        let events = read_events(&path).unwrap();
        assert_eq!(latest(&events, "rule", "rules/keep.mdc"), Some("present"));
        assert_eq!(latest(&events, "rule", "rules/gone.mdc"), Some("removed"));
        assert_eq!(events.len(), 2);
    }

    #[tokio::test]
    async fn seed_keeps_graph_rows_and_archives_the_removal() {
        let dir = tempdir().unwrap();
        let project = dir.path();
        let db_path = project.join(".ax").join("ax.db");
        std::fs::create_dir_all(db_path.parent().unwrap()).unwrap();
        let db = ax_db::Database::open(&db_path).await.unwrap();
        sqlx::query(
            "INSERT INTO nodes (id, kind, name, qualified_name, file_path, language, start_line, end_line, start_column, end_column, signature, updated_at)
             VALUES ('sym-1', 'function', 'save_turn', 'turns::save_turn', 'src/turns.rs', 'rust', 1, 4, 0, 1, 'fn save_turn()', 1)",
        )
        .execute(db.pool())
        .await
        .unwrap();
        crate::seeding::select_profile(
            &crate::seeding::Target::project(project),
            crate::seeding::Profile::Recommended,
        )
        .unwrap();
        crate::seed::seed_default_policy(&project.join(".ax")).unwrap();
        let nodes: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM nodes")
            .fetch_one(db.pool())
            .await
            .unwrap();
        assert_eq!(nodes, 1);
        let mirrored = mirror_project(db.pool(), project).await.unwrap();
        assert!(mirrored > 0);
        let archived: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM memories WHERE kind = 'policy'")
                .fetch_one(db.pool())
                .await
                .unwrap();
        assert!(archived > 0);
        let nodes_after: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM nodes")
            .fetch_one(db.pool())
            .await
            .unwrap();
        assert_eq!(nodes_after, 1);
    }

    #[test]
    fn a_damaged_line_is_skipped_instead_of_failing_every_seed() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("history.jsonl");
        push(&path, "rule", "kept", "removed").unwrap();
        let mut text = std::fs::read_to_string(&path).unwrap();
        text.push_str("{\"kind\":\"rule\",\"item\n");
        std::fs::write(&path, &text).unwrap();
        push(&path, "skill", "later", "present").unwrap();
        let events = read_events(&path).unwrap();
        assert_eq!(latest(&events, "rule", "kept"), Some("removed"));
        assert_eq!(latest(&events, "skill", "later"), Some("present"));
        assert!(leave_absent(&path, "rule", "kept", false).unwrap());
    }

    #[test]
    fn an_append_after_a_torn_last_line_starts_on_a_new_line() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("history.jsonl");
        push(&path, "rule", "first", "present").unwrap();
        let mut text = std::fs::read_to_string(&path).unwrap();
        text.push_str("{\"kind\":\"rule\",\"item_id\":\"torn");
        std::fs::write(&path, &text).unwrap();
        push(&path, "rule", "second", "present").unwrap();
        let events = read_events(&path).unwrap();
        assert_eq!(latest(&events, "rule", "first"), Some("present"));
        assert_eq!(latest(&events, "rule", "second"), Some("present"));
    }

    #[test]
    fn parallel_appends_keep_every_line_whole() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("history.jsonl");
        std::thread::scope(|scope| {
            for t in 0..8 {
                let path = &path;
                scope.spawn(move || {
                    for i in 0..50 {
                        push(path, "rule", &format!("t{t}-{i}"), "present").unwrap();
                    }
                });
            }
        });
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text.lines().count(), 400);
        for line in text.lines() {
            serde_json::from_str::<PolicyEvent>(line).unwrap();
        }
    }
}
