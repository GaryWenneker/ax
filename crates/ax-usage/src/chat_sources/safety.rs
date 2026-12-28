//! What the chat import may open. Vendor credential and config files are
//! refused by name, before any read; vendor databases are opened read-only
//! (`mode=ro&immutable=1`), and a database's `ItemTable` (where VS Code and
//! Cursor keep sign-in tokens) is never queried.

use std::io::Read as _;
use std::path::{Path, PathBuf};

use sqlx::sqlite::{SqliteConnectOptions, SqlitePool, SqlitePoolOptions};
use sqlx::ConnectOptions as _;

/// Files never opened: `(folder, file name)`, matched on the last two parts of
/// the path. A name ending in `*` matches by prefix.
const DENIED: &[(&str, &str)] = &[
    (".codex", "auth.json"),
    (".codex", "config.toml"),
    (".codex", "logs_2.sqlite"),
    (".copilot", "config.json"),
    (".cursor", "mcp.json"),
    (".cursor", "cli-config.json"),
    (".cursor", "agent-cli-state.json"),
    (".gemini", "oauth_creds.json"),
    (".gemini", "google_accounts.json"),
    (".claude", ".credentials*"),
    ("opencode", "auth.json"),
    (".hermes", ".env"),
    (".hermes", "config.yaml"),
    (".continue", ".env"),
    (".continue", "config.json"),
    (".continue", "config.yaml"),
];

/// Tables never read.
const DENIED_TABLES: &[&str] = &["itemtable"];

/// Most bytes of one chat file read into memory.
pub const MAX_FILE_BYTES: u64 = 256 * 1024 * 1024;
/// Most bytes of a database copied to read its write-ahead log.
const MAX_SNAPSHOT_BYTES: u64 = 256 * 1024 * 1024;

/// `Err` when `path` is a file the import must never open.
pub fn check_path(path: &Path) -> Result<(), String> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    let folder = path
        .parent()
        .and_then(Path::file_name)
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    let lower = name.to_ascii_lowercase();
    let denied = DENIED.iter().any(|(dir, file)| {
        dir.eq_ignore_ascii_case(folder)
            && match file.strip_suffix('*') {
                Some(prefix) => lower.starts_with(prefix),
                None => lower == *file,
            }
    }) || lower.contains("credential")
        || lower.contains("oauth")
        || lower.ends_with(".pem")
        || lower.ends_with(".key");
    if denied {
        return Err(format!(
            "{} is a credential or config file; not read",
            path.display()
        ));
    }
    Ok(())
}

/// The text of a chat file (`.zst` files are decompressed), after the deny check.
pub fn read_text(path: &Path) -> Result<String, String> {
    check_path(path)?;
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut bytes = Vec::new();
    let zst = path.extension().is_some_and(|e| e == "zst");
    let read = if zst {
        zstd::stream::read::Decoder::new(file)
            .map_err(|e| e.to_string())?
            .take(MAX_FILE_BYTES)
            .read_to_end(&mut bytes)
    } else {
        file.take(MAX_FILE_BYTES).read_to_end(&mut bytes)
    };
    read.map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// The first line of a chat file, without reading the rest.
pub fn first_line(path: &Path) -> Option<String> {
    use std::io::BufRead as _;
    check_path(path).ok()?;
    let file = std::fs::File::open(path).ok()?;
    let mut line = String::new();
    if path.extension().is_some_and(|e| e == "zst") {
        let decoder = zstd::stream::read::Decoder::new(file).ok()?;
        std::io::BufReader::new(decoder.take(MAX_FILE_BYTES))
            .read_line(&mut line)
            .ok()?;
    } else {
        std::io::BufReader::new(file.take(MAX_FILE_BYTES))
            .read_line(&mut line)
            .ok()?;
    }
    Some(line)
}

/// `Err` for a query that names a table the import must never read.
pub fn check_sql(sql: &str) -> Result<(), String> {
    let lower = sql.to_ascii_lowercase();
    match DENIED_TABLES.iter().find(|t| lower.contains(*t)) {
        Some(table) => Err(format!("the table {table} is never read")),
        None => Ok(()),
    }
}

/// A vendor database, opened read-only. Keep it as long as the pool is used:
/// a snapshot copy is removed when this goes.
pub struct ReadOnlyDb {
    pub pool: SqlitePool,
    _copy: Option<tempfile::TempDir>,
}

async fn open_pool(path: &Path, immutable: bool) -> Result<SqlitePool, String> {
    let options = SqliteConnectOptions::new()
        .filename(path)
        .read_only(true)
        .immutable(immutable)
        .create_if_missing(false)
        .disable_statement_logging();
    SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// Open `path` read-only and immutable: SQLite neither writes nor locks it.
///
/// An immutable open does not see what still waits in the `-wal` file. With
/// `snapshot`, a database with a non-empty log (and at most 256 MB in all) is
/// copied with its log to a private folder and read from there, so the vendor's
/// own files are never touched and nothing is missed.
pub async fn open_sqlite(path: &Path, snapshot: bool) -> Result<ReadOnlyDb, String> {
    check_path(path)?;
    if !path.is_file() {
        return Err(format!("{} not found", path.display()));
    }
    let wal = PathBuf::from(format!("{}-wal", path.display()));
    let wal_len = std::fs::metadata(&wal).map_or(0, |m| m.len());
    let db_len = std::fs::metadata(path).map_or(0, |m| m.len());
    if snapshot && wal_len > 0 && db_len + wal_len <= MAX_SNAPSHOT_BYTES {
        let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
        let copy = dir.path().join("snapshot.db");
        std::fs::copy(path, &copy).map_err(|e| e.to_string())?;
        std::fs::copy(&wal, dir.path().join("snapshot.db-wal")).map_err(|e| e.to_string())?;
        // The copy is ours: a normal open replays its log.
        let options = SqliteConnectOptions::new()
            .filename(&copy)
            .disable_statement_logging();
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .map_err(|e| format!("{}: {e}", path.display()))?;
        return Ok(ReadOnlyDb {
            pool,
            _copy: Some(dir),
        });
    }
    Ok(ReadOnlyDb {
        pool: open_pool(path, true).await?,
        _copy: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credential_and_config_files_are_refused() {
        for path in [
            "/h/.codex/auth.json",
            "/h/.codex/config.toml",
            "/h/.codex/logs_2.sqlite",
            "/h/.copilot/config.json",
            "/h/.cursor/mcp.json",
            "/h/.cursor/cli-config.json",
            "/h/.cursor/agent-cli-state.json",
            "/h/.gemini/oauth_creds.json",
            "/h/.claude/.credentials.json",
            "/h/.local/share/opencode/auth.json",
            "/h/.hermes/.env",
            "/h/.hermes/config.yaml",
            "/h/.continue/.env",
            "/h/.continue/config.json",
            "/h/.continue/config.yaml",
        ] {
            assert!(check_path(Path::new(path)).is_err(), "{path}");
            assert!(read_text(Path::new(path)).is_err(), "{path}");
        }
        assert!(check_path(Path::new("/h/.codex/sessions/2026/12/01/rollout-a.jsonl")).is_ok());
        assert!(check_path(Path::new("/h/.local/share/opencode/opencode.db")).is_ok());
        assert!(check_path(Path::new("/h/.hermes/state.db")).is_ok());
        assert!(check_path(Path::new("/h/.continue/sessions/sessions.json")).is_ok());
        assert!(check_path(Path::new(
            "/h/.cursor/projects/x/agent-transcripts/a/a.jsonl"
        ))
        .is_ok());
    }

    #[test]
    fn a_denied_file_is_refused_even_when_it_exists() {
        let dir = tempfile::tempdir().unwrap();
        let codex = dir.path().join(".codex");
        std::fs::create_dir_all(&codex).unwrap();
        std::fs::write(codex.join("auth.json"), r#"{"token":"x"}"#).unwrap();
        let err = read_text(&codex.join("auth.json")).unwrap_err();
        assert!(err.contains("not read"), "{err}");
        assert!(first_line(&codex.join("auth.json")).is_none());
    }

    #[test]
    fn item_table_is_never_queried() {
        assert!(check_sql("SELECT value FROM ItemTable WHERE key = ?").is_err());
        assert!(check_sql("SELECT value FROM cursorDiskKV WHERE key = ?").is_ok());
    }

    #[tokio::test]
    async fn a_database_with_a_log_is_read_from_a_copy_and_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.db");
        let writer = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(
                SqliteConnectOptions::new()
                    .filename(&path)
                    .create_if_missing(true)
                    .journal_mode(sqlx::sqlite::SqliteJournalMode::Wal),
            )
            .await
            .unwrap();
        sqlx::query("PRAGMA wal_autocheckpoint = 0")
            .execute(&writer)
            .await
            .unwrap();
        sqlx::query("CREATE TABLE t (v TEXT)")
            .execute(&writer)
            .await
            .unwrap();
        sqlx::query("INSERT INTO t VALUES ('in the log')")
            .execute(&writer)
            .await
            .unwrap();
        let before = std::fs::read(&path).unwrap();
        let db = open_sqlite(&path, true).await.unwrap();
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM t")
            .fetch_one(&db.pool)
            .await
            .unwrap();
        assert_eq!(n, 1);
        assert_eq!(std::fs::read(&path).unwrap(), before);
        drop(writer);
    }
}
