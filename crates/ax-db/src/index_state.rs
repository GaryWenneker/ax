//! The index generation: a cheap "has the index changed?" check.
//!
//! Triggers on `files` (schema v47, see `index_state.sql`) bump one counter
//! in the same transaction as every insert, update and delete, whichever
//! code path writes the row (index, sync, removals, replication, `clear_all`).
//! A reader compares [`index_fingerprint`] values instead of loading and
//! hashing every `(path, content_hash)` pair, and loads per-file hashes only
//! for the paths it cares about with [`indexed_hashes_for`].

use std::collections::BTreeMap;

use sqlx::SqlitePool;

use ax_utils::errors::{AxError, DatabaseError};

/// SQLite's default limit on bound parameters is 999; stay well under it.
const PATHS_PER_QUERY: usize = 500;

fn db_err(e: sqlx::Error) -> AxError {
    AxError::Database(DatabaseError::new(e.to_string()))
}

/// How many times `files` has changed since the table was created.
pub async fn index_generation(pool: &SqlitePool) -> Result<i64, AxError> {
    sqlx::query_scalar("SELECT generation FROM index_state WHERE id = 1")
        .fetch_one(pool)
        .await
        .map_err(db_err)
}

/// A 16-hex-digit fingerprint of the whole index: equal values mean no row
/// of `files` changed in between. It mixes the database's random epoch with
/// the generation through a bijection, so two generations of one database
/// never share a value, and every hex digit changes with the generation (a
/// caller may show a prefix). Read it before any per-file hashes, so a write
/// that lands in between makes the fingerprint newer than the hashes, never
/// older.
pub async fn index_fingerprint(pool: &SqlitePool) -> Result<String, AxError> {
    let (epoch, generation): (String, i64) =
        sqlx::query_as("SELECT epoch, generation FROM index_state WHERE id = 1")
            .fetch_one(pool)
            .await
            .map_err(db_err)?;
    let epoch = u64::from_str_radix(&epoch, 16).unwrap_or(0);
    Ok(format!("{:016x}", epoch ^ splitmix64(generation as u64)))
}

/// SplitMix64's finalizer: a bijection on u64 that spreads every input bit.
fn splitmix64(x: u64) -> u64 {
    let mut z = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// The indexed `content_hash` of each of `paths` that is in `files`.
pub async fn indexed_hashes_for(
    pool: &SqlitePool,
    paths: &[String],
) -> Result<BTreeMap<String, String>, AxError> {
    let mut out = BTreeMap::new();
    for chunk in paths.chunks(PATHS_PER_QUERY) {
        let marks = vec!["?"; chunk.len()].join(",");
        let sql = format!("SELECT path, content_hash FROM files WHERE path IN ({marks})");
        // Safe: the only interpolated text is a list of `?` placeholders.
        let mut query = sqlx::query_as::<_, (String, String)>(sqlx::AssertSqlSafe(sql));
        for path in chunk {
            query = query.bind(path);
        }
        out.extend(query.fetch_all(pool).await.map_err(db_err)?);
    }
    Ok(out)
}
