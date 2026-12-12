//! Exact BPE token counting (o200k_base) with a per-file cache.
//!
//! Falls back to a chars/4 heuristic only when the tokenizer fails to
//! initialize, so savings numbers are measured rather than estimated.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

use serde::Serialize;
use tiktoken_rs::CoreBPE;

static BPE: OnceLock<Option<CoreBPE>> = OnceLock::new();

/// Cap the file-token cache so a long-running daemon cannot grow unbounded.
pub const FILE_TOKEN_CACHE_CAPACITY: usize = 8192;
const FILE_CACHE_MAX_ENTRIES: usize = FILE_TOKEN_CACHE_CAPACITY;

static TOKEN_CACHE_HITS: AtomicU64 = AtomicU64::new(0);
static TOKEN_CACHE_MISSES: AtomicU64 = AtomicU64::new(0);
static TOKEN_CACHE_EVICTIONS: AtomicU64 = AtomicU64::new(0);

/// Max input bytes accepted by [`tokenize_text`] (UI / API protection).
pub const TOKENIZE_MAX_INPUT_BYTES: usize = 32 * 1024;
/// Max token chips returned by [`tokenize_text`].
pub const TOKENIZE_MAX_TOKENS: usize = 4096;

/// Result of splitting text into o200k BPE token strings for visualization.
#[derive(Debug, Clone, Serialize)]
pub struct TokenizeResult {
    pub tokens: Vec<String>,
    /// Full token count of the (possibly input-capped) text before chip truncation.
    pub count: usize,
    pub chars: usize,
    /// True when input or chip list was truncated to stay within caps.
    pub truncated: bool,
}

#[derive(Clone, Copy)]
struct CachedFileTokens {
    mtime_ms: u64,
    size: u64,
    tokens: i64,
}

static FILE_CACHE: OnceLock<Mutex<HashMap<PathBuf, CachedFileTokens>>> = OnceLock::new();

fn bpe() -> Option<&'static CoreBPE> {
    BPE.get_or_init(|| tiktoken_rs::o200k_base().ok()).as_ref()
}

/// Build the o200k encoder on a background thread, so a long-running server
/// pays its ~130 ms (loading and sorting the BPE tables) at start instead of
/// inside the first preflight. Calls after the first do nothing; a caller that
/// needs the encoder before the thread is done waits for it in [`bpe`].
pub fn warm_tokenizer() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let _ = std::thread::Builder::new()
            .name("ax-tokenizer-warm".into())
            .spawn(|| {
                bpe();
            });
    });
}

/// Whether exact BPE counting is available (o200k_base loaded).
pub fn tokenizer_available() -> bool {
    bpe().is_some()
}

/// Count tokens in `text`. Exact (o200k_base BPE) when available,
/// otherwise a conservative chars/4 heuristic.
pub fn count_tokens(text: &str) -> usize {
    match bpe() {
        Some(enc) => enc.encode_ordinary(text).len(),
        None => text.len() / 4,
    }
}

/// Truncate `text` to at most `max_bytes` on a UTF-8 char boundary.
pub fn truncate_utf8(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_string();
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_string()
}

/// Split `text` into o200k token strings for chip visualization.
///
/// Caps input at [`TOKENIZE_MAX_INPUT_BYTES`] and returned chips at
/// [`TOKENIZE_MAX_TOKENS`]. When the BPE encoder is unavailable, falls back to
/// ~4-char chunks so the UI still has something to render.
pub fn tokenize_text(text: &str) -> TokenizeResult {
    let input_truncated = text.len() > TOKENIZE_MAX_INPUT_BYTES;
    let slice = if input_truncated {
        truncate_utf8(text, TOKENIZE_MAX_INPUT_BYTES)
    } else {
        text.to_string()
    };
    let chars = slice.chars().count();

    match bpe() {
        Some(enc) => {
            let ids = enc.encode_ordinary(&slice);
            let count = ids.len();
            let chip_truncated = count > TOKENIZE_MAX_TOKENS;
            let take = count.min(TOKENIZE_MAX_TOKENS);
            let tokens: Vec<String> = ids[..take]
                .iter()
                .map(|id| match enc.decode_bytes(&[*id]) {
                    Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
                    Err(_) => format!("<{id}>"),
                })
                .collect();
            TokenizeResult {
                tokens,
                count,
                chars,
                truncated: input_truncated || chip_truncated,
            }
        }
        None => {
            let chunks: Vec<String> = slice
                .chars()
                .collect::<Vec<_>>()
                .chunks(4)
                .map(|c| c.iter().collect::<String>())
                .collect();
            let count = chunks.len();
            let chip_truncated = count > TOKENIZE_MAX_TOKENS;
            let tokens = chunks.into_iter().take(TOKENIZE_MAX_TOKENS).collect();
            TokenizeResult {
                tokens,
                count,
                chars,
                truncated: input_truncated || chip_truncated,
            }
        }
    }
}

fn file_cache() -> &'static Mutex<HashMap<PathBuf, CachedFileTokens>> {
    FILE_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn mtime_ms(meta: &std::fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Exact BPE token count for an inclusive 1-indexed line range in a file.
/// Returns `None` when the file cannot be read or the tokenizer is unavailable.
pub fn count_file_line_range_tokens(path: &Path, start_line: u32, end_line: u32) -> Option<i64> {
    if bpe().is_none() || start_line == 0 || end_line < start_line {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let lines: Vec<&str> = text.lines().collect();
    let start_idx = (start_line - 1) as usize;
    let end_idx = (end_line as usize).min(lines.len());
    if start_idx >= end_idx {
        return Some(0);
    }
    let slice = lines[start_idx..end_idx].join("\n");
    if slice.is_empty() {
        return Some(0);
    }
    Some(count_tokens(&slice) as i64)
}

/// Exact token count of a file's current contents, cached by (mtime, size).
/// Returns `None` when the file cannot be read or the tokenizer is unavailable.
pub fn count_file_tokens(path: &Path) -> Option<i64> {
    count_file_tokens_observed(path).map(|(tokens, _)| tokens)
}

/// Whether one [`count_file_tokens`] call was answered from the cache.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CacheOutcome {
    Hit,
    Miss,
}

/// [`count_file_tokens`], plus whether this call was a cache hit or miss. The
/// process-wide counters add up every caller; this is what one call did.
fn count_file_tokens_observed(path: &Path) -> Option<(i64, CacheOutcome)> {
    bpe()?;
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let key_mtime = mtime_ms(&meta);
    let key_size = meta.len();

    if let Ok(cache) = file_cache().lock() {
        if let Some(hit) = cache.get(path) {
            if hit.mtime_ms == key_mtime && hit.size == key_size {
                TOKEN_CACHE_HITS.fetch_add(1, Ordering::Relaxed);
                return Some((hit.tokens, CacheOutcome::Hit));
            }
        }
    }

    let bytes = std::fs::read(path).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let tokens = count_tokens(&text) as i64;

    if let Ok(mut cache) = file_cache().lock() {
        let evicted = admit_file_cache(
            &mut cache,
            path.to_path_buf(),
            CachedFileTokens {
                mtime_ms: key_mtime,
                size: key_size,
                tokens,
            },
            FILE_CACHE_MAX_ENTRIES,
        );
        if evicted > 0 {
            TOKEN_CACHE_EVICTIONS.fetch_add(evicted, Ordering::Relaxed);
        }
        TOKEN_CACHE_MISSES.fetch_add(1, Ordering::Relaxed);
    }
    Some((tokens, CacheOutcome::Miss))
}

fn admit_file_cache(
    cache: &mut HashMap<PathBuf, CachedFileTokens>,
    path: PathBuf,
    entry: CachedFileTokens,
    max_entries: usize,
) -> u64 {
    let mut evicted = 0u64;
    if cache.len() >= max_entries && !cache.contains_key(&path) {
        evicted = cache.len() as u64;
        cache.clear();
    }
    cache.insert(path, entry);
    evicted
}

/// In-process file-token cache counters. No paths and no file bytes.
pub fn token_cache_status() -> TokenCacheStatus {
    let (entries, lock_ok) = match file_cache().lock() {
        Ok(cache) => (cache.len(), true),
        Err(_) => (0, false),
    };
    TokenCacheStatus {
        entries,
        capacity: FILE_TOKEN_CACHE_CAPACITY,
        hits: TOKEN_CACHE_HITS.load(Ordering::Relaxed),
        misses: TOKEN_CACHE_MISSES.load(Ordering::Relaxed),
        evictions: TOKEN_CACHE_EVICTIONS.load(Ordering::Relaxed),
        tokenizer: tokenizer_available(),
        lock_ok,
    }
}

/// Counter values of this process already added to `file_token_cache_counters`.
static FLUSHED_HITS: AtomicU64 = AtomicU64::new(0);
static FLUSHED_MISSES: AtomicU64 = AtomicU64::new(0);
static FLUSHED_EVICTIONS: AtomicU64 = AtomicU64::new(0);

fn flush_lock() -> &'static tokio::sync::Mutex<()> {
    static LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

/// Adds this process's file-token cache counts since its last flush to the
/// shared totals in the usage database. Every process that counts tokens (an
/// `ax tool` call, a stdio MCP server, a hook) calls this when it records a
/// call, so the totals cover all of them. Never fails a caller.
pub async fn flush_token_cache_counters(pool: &sqlx::SqlitePool) {
    let _one = flush_lock().lock().await;
    let hits = TOKEN_CACHE_HITS.load(Ordering::Relaxed);
    let misses = TOKEN_CACHE_MISSES.load(Ordering::Relaxed);
    let evictions = TOKEN_CACHE_EVICTIONS.load(Ordering::Relaxed);
    let delta = (
        hits.saturating_sub(FLUSHED_HITS.load(Ordering::Relaxed)),
        misses.saturating_sub(FLUSHED_MISSES.load(Ordering::Relaxed)),
        evictions.saturating_sub(FLUSHED_EVICTIONS.load(Ordering::Relaxed)),
    );
    if delta == (0, 0, 0) {
        return;
    }
    let written = sqlx::query(
        "INSERT INTO file_token_cache_counters (id, hits, misses, evictions, updated_at)
         VALUES (1, ?1, ?2, ?3, ?4)
         ON CONFLICT(id) DO UPDATE SET hits = hits + excluded.hits,
             misses = misses + excluded.misses,
             evictions = evictions + excluded.evictions,
             updated_at = excluded.updated_at",
    )
    .bind(delta.0 as i64)
    .bind(delta.1 as i64)
    .bind(delta.2 as i64)
    .bind(chrono::Utc::now().timestamp_millis())
    .execute(pool)
    .await;
    if written.is_ok() {
        FLUSHED_HITS.store(hits, Ordering::Relaxed);
        FLUSHED_MISSES.store(misses, Ordering::Relaxed);
        FLUSHED_EVICTIONS.store(evictions, Ordering::Relaxed);
    }
}

/// The file-token cache counters of every process, after flushing this one's:
/// `(hits, misses, evictions)`. `None` when the table cannot be read.
pub async fn shared_token_cache_counters(pool: &sqlx::SqlitePool) -> Option<(u64, u64, u64)> {
    flush_token_cache_counters(pool).await;
    let row: Option<(i64, i64, i64)> = sqlx::query_as(
        "SELECT hits, misses, evictions FROM file_token_cache_counters WHERE id = 1",
    )
    .fetch_optional(pool)
    .await
    .ok()?;
    let (h, m, e) = row.unwrap_or((0, 0, 0));
    Some((h.max(0) as u64, m.max(0) as u64, e.max(0) as u64))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenCacheStatus {
    pub entries: usize,
    pub capacity: usize,
    pub hits: u64,
    pub misses: u64,
    pub evictions: u64,
    pub tokenizer: bool,
    pub lock_ok: bool,
}

#[cfg(test)]
mod tests {

    /// Hits and misses reach the shared table, so a process that never counts
    /// tokens itself (the server AX Admin asks) still reports them.
    #[tokio::test]
    async fn counters_are_shared_through_the_usage_database() {
        let dir = tempfile::tempdir().unwrap();
        let pool = crate::store::open_pool_at(&dir.path().join("usage.db"))
            .await
            .unwrap();
        let before = shared_token_cache_counters(&pool).await.unwrap();
        let file = dir.path().join("shared.rs");
        std::fs::write(&file, "fn shared() {}\n").unwrap();
        count_file_tokens(&file).unwrap();
        count_file_tokens(&file).unwrap();
        let after = shared_token_cache_counters(&pool).await.unwrap();
        assert!(
            after.0 > before.0,
            "a hit is counted: {before:?} -> {after:?}"
        );
        assert!(
            after.1 > before.1,
            "a miss is counted: {before:?} -> {after:?}"
        );
        // A second read adds nothing twice.
        let again = shared_token_cache_counters(&pool).await.unwrap();
        assert!(again.0 >= after.0 && again.1 >= after.1);
    }
    use super::*;

    #[test]
    fn warming_twice_leaves_one_encoder_that_counts() {
        warm_tokenizer();
        warm_tokenizer();
        assert!(tokenizer_available());
        assert!(count_tokens("restart the remote server") > 0);
    }

    #[test]
    fn counts_tokens_exactly() {
        assert!(tokenizer_available());
        let n = count_tokens("fn main() { println!(\"hello world\"); }");
        assert!(n > 5 && n < 30, "unexpected token count: {n}");
    }

    #[test]
    fn empty_text_is_zero_tokens() {
        assert_eq!(count_tokens(""), 0);
    }

    #[test]
    fn file_tokens_cached_by_mtime_and_size() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sample.rs");
        std::fs::write(&path, "fn a() {}\nfn b() {}\n").unwrap();

        let first = count_file_tokens_observed(&path).unwrap();
        let second = count_file_tokens_observed(&path).unwrap();
        assert_eq!(first.0, second.0);
        assert!(first.0 > 0);
        assert_eq!(second.1, CacheOutcome::Hit);

        // A different size is a new key: counted again.
        std::fs::write(&path, "fn a() {}\nfn b() {}\nfn c() {}\n").unwrap();
        let changed = count_file_tokens_observed(&path).unwrap();
        assert_eq!(changed.1, CacheOutcome::Miss);
        assert!(changed.0 > first.0);
    }

    #[test]
    fn line_range_tokens_subset_of_full_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("range.rs");
        std::fs::write(&path, "line1\nline2\nline3\nline4\nline5\nline6\nline7\n").unwrap();

        let full = count_file_tokens(&path).unwrap();
        let slice = count_file_line_range_tokens(&path, 2, 4).unwrap();
        assert!(slice > 0);
        assert!(slice < full);
    }

    #[test]
    fn missing_file_returns_none() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("not-here.rs");
        // No observation means the call counted neither a hit nor a miss.
        assert!(count_file_tokens_observed(&missing).is_none());
        assert!(count_file_tokens(&missing).is_none());
    }

    #[test]
    fn file_token_cache_counts_one_miss_then_one_hit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("status.rs");
        std::fs::write(&path, "fn cached() {}\n").unwrap();
        let before = token_cache_status();
        let first = count_file_tokens_observed(&path).unwrap();
        let second = count_file_tokens_observed(&path).unwrap();
        let after = token_cache_status();
        assert_eq!(first.0, second.0);
        assert_eq!(first.1, CacheOutcome::Miss);
        assert_eq!(second.1, CacheOutcome::Hit);
        // The counters are process-wide: other tests may add to them meanwhile.
        assert!(after.misses > before.misses);
        assert!(after.hits > before.hits);
        assert_eq!(after.capacity, FILE_TOKEN_CACHE_CAPACITY);
        assert!(after.tokenizer);
        assert!(after.lock_ok);
    }

    #[test]
    fn one_miss_then_one_hit_while_other_threads_count_files() {
        let dir = tempfile::tempdir().unwrap();
        let other = dir.path().join("other.rs");
        std::fs::write(&other, "fn other() {}\n").unwrap();
        let path = dir.path().join("mine.rs");
        std::fs::write(&path, "fn mine() {}\n").unwrap();
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let busy = {
            let stop = stop.clone();
            std::thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    count_file_tokens(&other);
                }
            })
        };
        std::thread::sleep(std::time::Duration::from_millis(20));
        let first = count_file_tokens_observed(&path).unwrap();
        let second = count_file_tokens_observed(&path).unwrap();
        stop.store(true, Ordering::Relaxed);
        busy.join().unwrap();
        assert_eq!(first.0, second.0);
        assert_eq!(first.1, CacheOutcome::Miss);
        assert_eq!(second.1, CacheOutcome::Hit);
    }

    #[test]
    fn admit_clears_the_map_only_when_a_new_key_exceeds_capacity() {
        let mut cache = HashMap::new();
        let entry = CachedFileTokens {
            mtime_ms: 1,
            size: 1,
            tokens: 2,
        };
        assert_eq!(
            admit_file_cache(&mut cache, PathBuf::from("a"), entry, 2),
            0
        );
        assert_eq!(
            admit_file_cache(&mut cache, PathBuf::from("b"), entry, 2),
            0
        );
        assert_eq!(
            admit_file_cache(&mut cache, PathBuf::from("a"), entry, 2),
            0,
            "replacing a cached path does not evict"
        );
        assert_eq!(cache.len(), 2);
        assert_eq!(
            admit_file_cache(&mut cache, PathBuf::from("c"), entry, 2),
            2
        );
        assert_eq!(cache.len(), 1);
        assert!(cache.contains_key(Path::new("c")));
    }

    #[test]
    fn tokenize_text_roundtrips_visible_tokens() {
        assert!(tokenizer_available());
        let r = tokenize_text("hello world");
        assert!(r.count >= 2);
        assert!(!r.tokens.is_empty());
        assert!(!r.truncated);
        let joined: String = r.tokens.concat();
        assert!(joined.contains("hello") || joined.contains("hell"));
    }

    #[test]
    fn tokenize_text_respects_token_cap() {
        let big = "word ".repeat(TOKENIZE_MAX_TOKENS + 200);
        let r = tokenize_text(&big);
        assert!(r.truncated);
        assert!(r.tokens.len() <= TOKENIZE_MAX_TOKENS);
        assert!(r.count >= r.tokens.len());
    }

    #[test]
    fn truncate_utf8_respects_char_boundary() {
        let s = "café🚀";
        let t = truncate_utf8(s, 5);
        assert!(t.len() <= 5);
        assert!(s.starts_with(&t));
    }
}
