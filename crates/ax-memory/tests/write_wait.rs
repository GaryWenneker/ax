//! Write-wait tests for every ax-memory transaction (SPEC-12 Q12-1, gate 11-P5).
//!
//! In WAL mode a deferred transaction that reads before it writes cannot
//! upgrade to a write lock while another connection writes: SQLite refuses at
//! once with "database is locked" (SQLITE_BUSY, or SQLITE_BUSY_SNAPSHOT when the
//! other write committed after the read) and ignores the busy timeout. Each test
//! here lets a second connection hold `BEGIN IMMEDIATE` for 500 ms and commit a
//! write; the ax-memory operation starts during that hold and must succeed once
//! the hold ends.

use std::path::{Path, PathBuf};
use std::time::Duration;

use ax_memory::{RememberInput, TurnRecord};
use sqlx::sqlite::SqlitePoolOptions;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode};
use sqlx::{Connection, SqliteConnection, SqlitePool};
use tokio::task::JoinHandle;

const DAY_MS: i64 = 86_400_000;
const NOW: i64 = 1_790_000_000_000;
const HOLD: Duration = Duration::from_millis(500);

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    db_path: PathBuf,
    db: ax_db::Database,
}

impl Fixture {
    fn pool(&self) -> &SqlitePool {
        self.db.pool()
    }

    /// A new pool on the same file with one connection that has not touched
    /// `memories_fts` yet, as a fresh MCP server, watcher or CLI process has.
    /// On such a connection, opening the FTS5 table from a trigger reads before
    /// the write, so even a deferred transaction whose first statement writes
    /// `memories` fails its lock upgrade (seen: a warm connection waits, a cold
    /// one gets "database is locked").
    async fn fresh_pool(&self) -> SqlitePool {
        SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(ax_db::connect_options(&self.db_path, false))
            .await
            .unwrap()
    }
}

async fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    std::fs::create_dir_all(root.join(".ax")).unwrap();
    let db_path = root.join(".ax/ax.db");
    let db = ax_db::Database::open(&db_path).await.unwrap();
    sqlx::query("CREATE TABLE write_wait_probe (n INTEGER)")
        .execute(db.pool())
        .await
        .unwrap();
    Fixture {
        _dir: dir,
        root,
        db_path,
        db,
    }
}

/// Another connection takes the write lock, writes, and commits after [`HOLD`].
/// The lock is held when this returns, so an operation started next runs into it.
async fn hold_write_lock(db_path: &Path) -> JoinHandle<()> {
    let mut other = SqliteConnection::connect_with(
        &SqliteConnectOptions::new()
            .filename(db_path)
            .journal_mode(SqliteJournalMode::Wal),
    )
    .await
    .unwrap();
    sqlx::query("BEGIN IMMEDIATE")
        .execute(&mut other)
        .await
        .unwrap();
    sqlx::query("INSERT INTO write_wait_probe (n) VALUES (1)")
        .execute(&mut other)
        .await
        .unwrap();
    tokio::spawn(async move {
        tokio::time::sleep(HOLD).await;
        sqlx::query("COMMIT").execute(&mut other).await.unwrap();
        other.close().await.unwrap();
    })
}

async fn insert_node(pool: &SqlitePool, id: &str, signature: &str, start: i64, end: i64) {
    sqlx::query(
        "INSERT INTO nodes (id, kind, name, qualified_name, file_path, language, start_line, end_line, start_column, end_column, signature, updated_at)
         VALUES (?, 'function', 'parse', 'parse', 'src/p.rs', 'rust', ?, ?, 0, 1, ?, 1)",
    )
    .bind(id)
    .bind(start)
    .bind(end)
    .bind(signature)
    .execute(pool)
    .await
    .unwrap();
}

fn note(title: &str) -> RememberInput {
    RememberInput {
        title: title.into(),
        body: "Body of the note.".into(),
        kind: Some("decision".into()),
        ..Default::default()
    }
}

fn turn(id: &str) -> TurnRecord {
    TurnRecord {
        id: id.into(),
        title: format!("Turn {id}"),
        body: format!("Turn {id}\n\nRequest: change the cache\n\nFiles: src/cache.rs"),
        files: vec!["src/cache.rs".into()],
    }
}

/// brain.rs `capture_graph_episodes`: reads `nodes` and `graph_symbol_state`,
/// then writes episodes and fingerprints in the same transaction.
#[tokio::test]
async fn graph_episode_capture_waits_for_another_writer() {
    let f = fixture().await;
    insert_node(f.pool(), "np", "fn parse()", 1, 3).await;
    assert_eq!(
        ax_memory::capture_graph_episodes(f.pool()).await.unwrap(),
        0
    );
    sqlx::query("UPDATE nodes SET signature = 'fn parse(input: &str)' WHERE id = 'np'")
        .execute(f.pool())
        .await
        .unwrap();
    let pool = f.fresh_pool().await;
    let holder = hold_write_lock(&f.db_path).await;
    let captured = ax_memory::capture_graph_episodes(&pool).await;
    holder.await.unwrap();
    assert_eq!(captured.unwrap(), 1);
}

/// store.rs `delete` (`delete_with_dependents`): reads `memory_vec_map` before
/// its first delete. `delete` retries a locked attempt, so it recovers.
#[tokio::test]
async fn deleting_a_memory_waits_for_another_writer() {
    let f = fixture().await;
    let row = ax_memory::remember(f.pool(), note("Delete me"))
        .await
        .unwrap();
    let pool = f.fresh_pool().await;
    let holder = hold_write_lock(&f.db_path).await;
    let deleted = ax_memory::delete(&pool, &row.id).await;
    holder.await.unwrap();
    assert!(deleted.unwrap());
    assert!(ax_memory::get(f.pool(), &row.id).await.unwrap().is_none());
}

/// backup.rs `collect_rows`: a read-only transaction; it must not wait or fail.
#[tokio::test]
async fn a_backup_reads_while_another_writer_holds_the_lock() {
    let f = fixture().await;
    ax_memory::remember(f.pool(), note("Back me up"))
        .await
        .unwrap();
    let pool = f.fresh_pool().await;
    let holder = hold_write_lock(&f.db_path).await;
    let backup = ax_memory::write_full_backup(&pool, &f.root, NOW).await;
    holder.await.unwrap();
    assert_eq!(backup.unwrap().count, 1);
}

/// anchors.rs `refresh_anchor_flags`: its first statement is an UPDATE.
#[tokio::test]
async fn refreshing_anchor_flags_waits_for_another_writer() {
    let f = fixture().await;
    let row = ax_memory::remember(f.pool(), note("Anchored note"))
        .await
        .unwrap();
    assert!(ax_memory::anchor_memory(f.pool(), &row.id, "gone", 1)
        .await
        .unwrap());
    let pool = f.fresh_pool().await;
    let holder = hold_write_lock(&f.db_path).await;
    let flagged = ax_memory::refresh_anchor_flags(&pool).await;
    holder.await.unwrap();
    assert_eq!(flagged.unwrap(), (0, 1));
}

/// turns.rs `link_turn_conversations`: its rows are read before the
/// transaction; the transaction's first statement is an UPDATE of `memories`,
/// whose FTS trigger reads before the write on a fresh connection.
#[tokio::test]
async fn linking_turn_conversations_waits_for_another_writer() {
    let f = fixture().await;
    assert!(ax_memory::save_turn(f.pool(), &turn("turn-a"), NOW)
        .await
        .unwrap());
    let links = vec![("turn-a".to_string(), "chat-1".to_string())];
    let backups = f.root.join("backups");
    let pool = f.fresh_pool().await;
    let holder = hold_write_lock(&f.db_path).await;
    let changed = ax_memory::link_turn_conversations(&pool, &links, NOW, &backups).await;
    holder.await.unwrap();
    assert_eq!(changed.unwrap(), 1);
}

/// turns.rs `prune_turns`: expired rows are read before the transaction; the
/// transaction's first statement is an UPDATE of `memories`, whose FTS
/// trigger reads before the write on a fresh connection.
#[tokio::test]
async fn pruning_turns_waits_for_another_writer() {
    let f = fixture().await;
    assert!(
        ax_memory::save_turn(f.pool(), &turn("turn-old"), NOW - 31 * DAY_MS)
            .await
            .unwrap()
    );
    let backups = f.root.join("backups");
    let pool = f.fresh_pool().await;
    let holder = hold_write_lock(&f.db_path).await;
    let pruned = ax_memory::prune_turns(&pool, NOW, 30, &backups).await;
    holder.await.unwrap();
    assert_eq!(pruned.unwrap(), 1);
}

/// sync_capture.rs `upgrade_legacy_hash`: its first statement is an INSERT.
#[tokio::test]
async fn upgrading_a_legacy_version_hash_waits_for_another_writer() {
    let f = fixture().await;
    insert_node(f.pool(), "np", "fn parse()", 1, 3).await;
    let paths = vec!["src/p.rs".to_string()];
    // Without stored source the version is recorded with the legacy hash.
    assert_eq!(
        ax_memory::record_versions_for_paths(f.pool(), &f.root, &paths, 10)
            .await
            .unwrap(),
        1
    );
    let legacy: String =
        sqlx::query_scalar("SELECT body_hash FROM graph_node_versions WHERE node_key = 'np'")
            .fetch_one(f.pool())
            .await
            .unwrap();
    let source = "fn parse() {\n    no_alloc()\n}\n";
    sqlx::query(
        "INSERT INTO file_contents (path, content_hash, content, byte_len, updated_at)
         VALUES ('src/p.rs', ?, ?, ?, 1)",
    )
    .bind(blake3::hash(source.as_bytes()).to_hex().to_string())
    .bind(source)
    .bind(source.len() as i64)
    .execute(f.pool())
    .await
    .unwrap();
    let pool = f.fresh_pool().await;
    let holder = hold_write_lock(&f.db_path).await;
    let recorded = ax_memory::record_versions_for_paths(&pool, &f.root, &paths, 20).await;
    holder.await.unwrap();
    assert_eq!(recorded.unwrap(), 0);
    let upgraded: Vec<(i64, String)> =
        sqlx::query_as("SELECT version, body_hash FROM graph_node_versions WHERE node_key = 'np'")
            .fetch_all(f.pool())
            .await
            .unwrap();
    assert_eq!(upgraded.len(), 1);
    assert_eq!(upgraded[0].0, 1);
    assert_ne!(upgraded[0].1, legacy);
}
