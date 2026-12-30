//! Code symbols by meaning: the Search page of AX Admin, `ax_search {semantic:true}` and
//! `ax query --meaning` find functions and types by what they do, not only by their name.
//!
//! Vectors live in `neural_embedding` (entity kind `code`, keyed by node id and model id) in
//! the project's own database, so they are kept between runs. A symbol is embedded as its
//! kind, its name in words, its qualified name, its signature and its doc comment; a symbol
//! whose text changed (another content hash) is embedded again.
//!
//! Embedding a whole code base takes minutes, so it never happens inside a search: the first
//! search starts a background task that fills in missing vectors a few at a time, and every
//! search ranks the vectors that are there already and says how far the indexing got.
//!
//! The answer model helps as well: [`start_terms`] turns a question (Dutch or English) into
//! search terms for code names, and [`start_answer`] writes a short answer over the hits.

use super::answer_model::{self, user_block, JobKind};
use super::{embed_passages, embed_query, search_active, ModelSpec};
use futures_util::TryStreamExt;
use serde_json::{json, Value};
use sqlx::{Row, SqlitePool};
use std::collections::HashMap;
use std::sync::Mutex;

pub const ENTITY_KIND: &str = "code";

/// The node kinds that are embedded: things with a name that says what they do. Fields,
/// variables, parameters, imports and files are left out (too many, too little meaning).
pub const KINDS: &[&str] = &[
    "module",
    "class",
    "struct",
    "interface",
    "trait",
    "protocol",
    "function",
    "method",
    "constant",
    "enum",
    "type_alias",
    "namespace",
    "route",
    "component",
    "test",
    "table",
    "doc",
];

/// Symbols embedded per batch of the background task (about 30 ms each).
pub const BATCH: usize = 16;
/// Characters of a symbol's text that are embedded.
const MAX_CHARS: usize = 1_200;
/// Hits within this distance of the best one are kept.
const SPREAD: f32 = 0.06;
/// Code reads a little further from a question than a memory does: the floor is this much
/// below the model's memory floor.
const CODE_FLOOR_SLACK: f32 = 0.04;

/// Which symbols are embedded, as a condition on `nodes n`: those kinds, and one part of a
/// namespace that many files add to. All its parts read the same and would fill the hits.
fn embedded_sql() -> String {
    let kinds: Vec<String> = KINDS.iter().map(|k| format!("'{k}'")).collect();
    format!(
        "n.kind IN ({}) AND {}",
        kinds.join(", "),
        ax_db::queries::one_part_per_namespace("")
    )
}

/// "parseConfigFile" and "parse_config_file" read as "parse config file".
pub fn words(name: &str) -> String {
    let mut out = String::new();
    let mut prev: Option<char> = None;
    for c in name.chars() {
        if c == '_' || c == '-' || c == '.' || c == ':' {
            if !out.ends_with(' ') && !out.is_empty() {
                out.push(' ');
            }
        } else {
            if let Some(p) = prev {
                if c.is_uppercase()
                    && (p.is_lowercase() || p.is_ascii_digit())
                    && !out.ends_with(' ')
                {
                    out.push(' ');
                }
            }
            out.extend(c.to_lowercase());
        }
        prev = Some(c);
    }
    out.trim().to_string()
}

/// The text a symbol is embedded as.
pub fn passage(
    kind: &str,
    name: &str,
    qualified: &str,
    signature: Option<&str>,
    doc: Option<&str>,
) -> String {
    let mut text = format!(
        "{} {name}: {}\n{qualified}",
        kind.replace('_', " "),
        words(name)
    );
    for part in [signature, doc].into_iter().flatten() {
        let part = part.trim();
        if !part.is_empty() {
            text.push('\n');
            text.push_str(part);
        }
    }
    match text.char_indices().nth(MAX_CHARS) {
        Some((i, _)) => text[..i].to_string(),
        None => text,
    }
}

pub fn content_hash(text: &str) -> String {
    blake3::hash(text.as_bytes()).to_hex().to_string()
}

/// Embeds up to `cap` symbols that have no vector for `spec` (or an old one); symbols
/// without any vector go first. Returns how many were embedded.
pub async fn backfill(
    pool: &SqlitePool,
    spec: &'static ModelSpec,
    cap: usize,
) -> Result<usize, String> {
    let mut rows = sqlx::query(sqlx::AssertSqlSafe(format!(
        "SELECT n.id, n.kind, n.name, n.qualified_name, n.signature, n.docstring,
                e.content_hash AS hash
         FROM nodes n
         LEFT JOIN neural_embedding e
           ON e.entity_kind = '{ENTITY_KIND}' AND e.entity_id = n.id AND e.model_id = ?
         WHERE {}
         ORDER BY (e.content_hash IS NULL) DESC, n.updated_at DESC",
        embedded_sql()
    )))
    .bind(spec.id)
    .fetch(pool);
    let mut todo: Vec<(String, String, String)> = Vec::new();
    while let Some(row) = rows.try_next().await.map_err(|e| e.to_string())? {
        let text = passage(
            &row.get::<String, _>("kind"),
            &row.get::<String, _>("name"),
            &row.get::<String, _>("qualified_name"),
            row.get::<Option<String>, _>("signature").as_deref(),
            row.get::<Option<String>, _>("docstring").as_deref(),
        );
        let now = content_hash(&text);
        let hash: Option<String> = row.get("hash");
        if hash.as_deref() != Some(now.as_str()) {
            todo.push((row.get("id"), text, now));
            if todo.len() >= cap {
                break;
            }
        }
    }
    drop(rows);
    if todo.is_empty() {
        return Ok(0);
    }
    let texts: Vec<String> = todo.iter().map(|(_, text, _)| text.clone()).collect();
    let vectors = tokio::task::spawn_blocking(move || embed_passages(spec, &texts))
        .await
        .map_err(|e| format!("embedding task failed: {e}"))??;
    for ((id, _, hash), vector) in todo.iter().zip(vectors) {
        store(pool, id, hash, spec.id, &vector).await?;
    }
    Ok(todo.len())
}

pub(crate) async fn store(
    pool: &SqlitePool,
    id: &str,
    hash: &str,
    model: &str,
    vector: &[f32],
) -> Result<(), String> {
    sqlx::query(
        "INSERT INTO neural_embedding (
            entity_kind, entity_id, content_hash, model_id, dim, embedding, created_at
        ) VALUES (?, ?, ?, ?, ?, ?, ?)
        ON CONFLICT(entity_kind, entity_id, model_id) DO UPDATE SET
            content_hash = excluded.content_hash,
            dim = excluded.dim,
            embedding = excluded.embedding,
            created_at = excluded.created_at",
    )
    .bind(ENTITY_KIND)
    .bind(id)
    .bind(hash)
    .bind(model)
    .bind(vector.len() as i64)
    .bind(ax_memory::embed::embedding_to_blob(vector))
    .bind(super::now_ms())
    .execute(pool)
    .await
    .map(|_| ())
    .map_err(|e| e.to_string())
}

/// Drops the vectors of symbols that are no longer in the index, or not embedded any more.
async fn prune(pool: &SqlitePool) -> Result<u64, String> {
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "DELETE FROM neural_embedding WHERE entity_kind = '{ENTITY_KIND}'
           AND entity_id NOT IN (SELECT n.id FROM nodes n WHERE {})",
        embedded_sql()
    )))
    .execute(pool)
    .await
    .map(|r| r.rows_affected())
    .map_err(|e| e.to_string())
}

/// How many symbols have a vector for `model`, and how many could have one.
pub async fn coverage(pool: &SqlitePool, model: &str) -> Result<(i64, i64), String> {
    let total: i64 = sqlx::query(sqlx::AssertSqlSafe(format!(
        "SELECT COUNT(*) AS total FROM nodes n WHERE {}",
        embedded_sql()
    )))
    .fetch_one(pool)
    .await
    .map_err(|e| e.to_string())?
    .get("total");
    let done: i64 = sqlx::query(sqlx::AssertSqlSafe(format!(
        "SELECT COUNT(*) AS done FROM neural_embedding e JOIN nodes n ON n.id = e.entity_id
         WHERE e.entity_kind = '{ENTITY_KIND}' AND e.model_id = ? AND {}",
        embedded_sql()
    )))
    .bind(model)
    .fetch_one(pool)
    .await
    .map_err(|e| e.to_string())?
    .get("done");
    Ok((done.min(total), total))
}

/// Background indexing per project (and model): running, or the error that stopped it.
#[derive(Debug, Clone, Default)]
struct Indexing {
    running: bool,
    error: Option<String>,
}

static INDEXING: Mutex<Option<HashMap<String, Indexing>>> = Mutex::new(None);

fn with_indexing<T>(f: impl FnOnce(&mut HashMap<String, Indexing>) -> T) -> T {
    let mut guard = INDEXING.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(HashMap::new))
}

/// Whether the background task of `project` is running now.
pub fn indexing(project: &str, model: &str) -> bool {
    with_indexing(|m| {
        m.get(&format!("{project}|{model}"))
            .is_some_and(|i| i.running)
    })
}

/// Starts the background task that embeds the symbols of `project` that have no vector
/// yet, unless it runs already. Returns false when there is no async runtime.
pub fn ensure_indexing(project: &str, pool: SqlitePool, spec: &'static ModelSpec) -> bool {
    let key = format!("{project}|{}", spec.id);
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        return false;
    };
    let start = with_indexing(|m| {
        let entry = m.entry(key.clone()).or_default();
        if entry.running {
            false
        } else {
            entry.running = true;
            entry.error = None;
            true
        }
    });
    if !start {
        return true;
    }
    handle.spawn(async move {
        let mut error = None;
        if let Err(e) = prune(&pool).await {
            error = Some(e);
        }
        while error.is_none() {
            match backfill(&pool, spec, BATCH).await {
                Ok(0) => break,
                Ok(_) => tokio::task::yield_now().await,
                Err(e) => error = Some(e),
            }
        }
        with_indexing(|m| {
            let entry = m.entry(key).or_default();
            entry.running = false;
            entry.error = error;
        });
    });
    true
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct Hit {
    pub id: String,
    pub score: f32,
}

/// What a code search by meaning found, with how far the indexing got.
#[derive(Debug, Clone)]
pub struct Found {
    pub model: &'static ModelSpec,
    pub hits: Vec<Hit>,
    pub indexed: i64,
    pub total: i64,
    pub indexing: bool,
}

impl Found {
    /// The `meaning` block of `ax_search`, without the hits (the caller adds the nodes).
    pub fn header_json(&self) -> Value {
        json!({
            "available": true,
            "model": self.model.id,
            "modelName": self.model.name,
            "indexed": self.indexed,
            "total": self.total,
            "indexing": self.indexing,
        })
    }
}

/// Symbols ranked by meaning, best first. `None` when no embedding model is on (or this
/// ax is built without the embedder). Never embeds symbols itself: it starts the
/// background task and ranks what is there.
pub async fn search(
    pool: &SqlitePool,
    project: &str,
    query: &str,
    limit: usize,
) -> Result<Option<Found>, String> {
    let Some(spec) = search_active() else {
        return Ok(None);
    };
    let query = query.trim().to_string();
    let started = ensure_indexing(project, pool.clone(), spec);
    let (indexed, total) = coverage(pool, spec.id).await?;
    let mut found = Found {
        model: spec,
        hits: Vec::new(),
        indexed,
        total,
        indexing: started && indexed < total && indexing(project, spec.id),
    };
    if query.is_empty() || indexed == 0 {
        return Ok(Some(found));
    }
    let q = tokio::task::spawn_blocking(move || embed_query(spec, &query))
        .await
        .map_err(|e| format!("embedding task failed: {e}"))??;
    found.hits = rank(pool, spec.id, spec.min_score - CODE_FLOOR_SLACK, &q, limit).await?;
    Ok(Some(found))
}

/// Cosine of every stored symbol vector of `model` against `q`; the best ones near the top.
pub async fn rank(
    pool: &SqlitePool,
    model: &str,
    floor: f32,
    q: &[f32],
    limit: usize,
) -> Result<Vec<Hit>, String> {
    let mut rows = sqlx::query(sqlx::AssertSqlSafe(format!(
        "SELECT e.entity_id, e.embedding FROM neural_embedding e
         JOIN nodes n ON n.id = e.entity_id
         WHERE e.entity_kind = '{ENTITY_KIND}' AND e.model_id = ? AND e.dim = ? AND {}",
        embedded_sql()
    )))
    .bind(model)
    .bind(q.len() as i64)
    .fetch(pool);
    let mut hits = Vec::new();
    while let Some(row) = rows.try_next().await.map_err(|e| e.to_string())? {
        let blob: Vec<u8> = row.get("embedding");
        let Some(v) = ax_memory::embed::blob_to_embedding(&blob) else {
            continue;
        };
        if v.len() != q.len() {
            continue;
        }
        let score = ax_memory::embed::cosine(q, &v);
        if score >= floor {
            hits.push(Hit {
                id: row.get("entity_id"),
                score,
            });
        }
    }
    Ok(select(hits, limit))
}

/// Best first; only hits close to the best one, at most `limit`.
fn select(mut hits: Vec<Hit>, limit: usize) -> Vec<Hit> {
    hits.sort_by(|a, b| b.score.total_cmp(&a.score));
    let top = hits.first().map_or(0.0, |h| h.score);
    hits.retain(|h| h.score >= top - SPREAD);
    hits.truncate(limit);
    hits
}

// ---------------------------------------------------------------------------------------
// The answer model on code
// ---------------------------------------------------------------------------------------

/// How the answer model answers a question about the code from the symbols ax found.
pub const CODE_PROMPT: &str = "You are the answer helper inside ax, a local code index. You never replace the developer's coding agent; you only explain what ax found.

The FOUND block lists code symbols that ax found for a developer's question, numbered [1], [2], ...: kind, name, file, and the signature or doc comment.

Answer with 2 to 4 bullets. Each bullet starts with \"- \", says in your own words what one symbol does for the question, names it in backticks, and ends with its number. Do not copy the FOUND lines. Use only the FOUND symbols; if none of them fits the question, write one sentence saying so. Answer in the language of the question (Dutch or English).

Example FOUND:
[1] function save_user (src/users.rs:10): fn save_user(db: &Db, user: &User)
[2] method insert (src/db.rs:40): fn insert(&self, row: Row)
Example QUESTION: where is a user stored?
Example answer:
- `save_user` stores the user in the database [1]
- it writes the row with `insert` [2]";

/// How the answer model turns a question into search terms for code names.
pub const CODE_TERMS_PROMPT: &str = "You help ax search a code base. Given a developer's question, write one line of 3 to 8 short search terms that could appear in the names of functions, types or files: English code words, snake_case or camelCase names, and the English translation of Dutch words (keep the Dutch word too when it could be a name). Comma separated, nothing else.

Example question: waar wordt het wachtwoord gecontroleerd?
Example line: password, verify_password, check, wachtwoord, auth, credentials";

/// The FOUND block: one numbered line per symbol, capped at `cap` characters.
pub fn evidence_context(symbols: &[Value], cap: usize) -> String {
    let field = |v: &Value, k: &str| {
        v.get(k)
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string()
    };
    let mut out = String::new();
    for (i, s) in symbols.iter().enumerate() {
        let mut detail = field(s, "signature");
        let doc = field(s, "doc");
        if !doc.is_empty() {
            let first = doc
                .lines()
                .map(str::trim)
                .find(|l| !l.is_empty())
                .unwrap_or("");
            if detail.is_empty() {
                detail = first.to_string();
            } else if !first.is_empty() {
                detail = format!("{detail} // {first}");
            }
        }
        let detail: String = detail.chars().take(220).collect();
        let line = format!(
            "[{}] {} {} ({}){}\n",
            i + 1,
            field(s, "kind"),
            field(s, "name"),
            field(s, "file"),
            if detail.is_empty() {
                String::new()
            } else {
                format!(": {detail}")
            }
        );
        if out.len() + line.len() > cap {
            break;
        }
        out.push_str(&line);
    }
    if out.is_empty() {
        out.push_str("(nothing found)\n");
    }
    out
}

/// Starts an answer over the symbols ax found (`symbols`: `{kind, name, file, signature?,
/// doc?}` in the order of their numbers). Poll it with `ax_answer` `poll`. `conversation`
/// holds the earlier turns of the chat a follow-up belongs to; the evidence stays the hits.
pub fn start_answer(
    question: &str,
    symbols: &[Value],
    conversation: Option<&Value>,
) -> Result<String, String> {
    let context = evidence_context(symbols, answer_model::CONTEXT_CAP);
    let lang = if answer_model::is_dutch(question) {
        "Dutch"
    } else {
        "English"
    };
    let user = format!(
        "{}FOUND:\n{context}\nQUESTION: {}\n\n(Reply in {lang}.)",
        answer_model::conversation_block(conversation),
        question.trim()
    );
    answer_model::start_generation(
        JobKind::Answer,
        question,
        None,
        CODE_PROMPT,
        user_block(&user),
        260,
        // The evidence goes with the job: every poll checks the answer against it
        // (rule model-answers-grounded), so a symbol or file that is not a hit is dropped.
        json!({ "code": true, "evidence": context, "question": question }),
    )
}

/// Starts turning a question into search terms for code names; [`parse_terms`] reads the
/// text the job wrote.
pub fn start_terms(question: &str) -> Result<String, String> {
    answer_model::start_generation(
        JobKind::Answer,
        question,
        None,
        CODE_TERMS_PROMPT,
        user_block(&format!("Question: {}\nLine:", question.trim())),
        48,
        json!({ "terms": true }),
    )
}

/// The terms of a terms job: lower case, no duplicates, no words of the question itself
/// that are too short to search for, at most 8.
pub fn parse_terms(text: &str) -> Vec<String> {
    let line = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    let line = line
        .strip_prefix("Line:")
        .or_else(|| line.strip_prefix("line:"))
        .unwrap_or(line);
    let mut out: Vec<String> = Vec::new();
    for raw in line.split([',', ';']) {
        let term: String = raw
            .trim()
            .trim_matches(|c: char| c == '"' || c == '\'' || c == '`' || c == '.')
            .to_string();
        if term.chars().count() < 3 || term.len() > 40 || (term.contains(' ') && term.len() > 24) {
            continue;
        }
        if !out.iter().any(|t| t.eq_ignore_ascii_case(&term)) {
            out.push(term);
        }
        if out.len() == 8 {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_read_as_words() {
        assert_eq!(words("parseConfigFile"), "parse config file");
        assert_eq!(words("parse_config_file"), "parse config file");
        assert_eq!(words("HTTPServer"), "httpserver");
        assert_eq!(words("Ax::search_nodes"), "ax search nodes");
        let p = passage(
            "type_alias",
            "UserId",
            "src/a.rs::UserId",
            Some("type UserId = u64"),
            Some("  The id of a user.  "),
        );
        assert_eq!(
            p,
            "type alias UserId: user id\nsrc/a.rs::UserId\ntype UserId = u64\nThe id of a user."
        );
        assert_eq!(
            passage("doc", "x", "x", Some(&"y".repeat(5000)), None)
                .chars()
                .count(),
            MAX_CHARS
        );
        assert_ne!(content_hash("a"), content_hash("b"));
    }

    #[test]
    fn select_keeps_hits_near_the_best() {
        let hits = vec![
            Hit {
                id: "a".into(),
                score: 0.82,
            },
            Hit {
                id: "b".into(),
                score: 0.86,
            },
            Hit {
                id: "c".into(),
                score: 0.70,
            },
        ];
        let kept: Vec<String> = select(hits, 5).into_iter().map(|h| h.id).collect();
        assert_eq!(kept, ["b", "a"]);
    }

    #[test]
    fn terms_are_read_from_the_first_line() {
        assert_eq!(
            parse_terms("Line: password, verify_password, Password, \"wachtwoord\", ab\nmore"),
            ["password", "verify_password", "wachtwoord"]
        );
        assert!(parse_terms("").is_empty());
        assert_eq!(
            parse_terms("aa1,bb2,cc3,dd4,ee5,ff6,gg7,hh8,ii9,jj10").len(),
            8
        );
    }

    #[test]
    fn evidence_is_numbered_and_capped() {
        let symbols = vec![
            json!({"kind": "function", "name": "verify_password", "file": "src/auth.rs", "signature": "fn verify_password(hash: &str) -> bool", "doc": "Checks a password.\nMore."}),
            json!({"kind": "struct", "name": "Session", "file": "src/session.rs"}),
        ];
        let ctx = evidence_context(&symbols, 10_000);
        assert_eq!(
            ctx,
            "[1] function verify_password (src/auth.rs): fn verify_password(hash: &str) -> bool // Checks a password.\n[2] struct Session (src/session.rs)\n"
        );
        assert_eq!(evidence_context(&symbols, 20), "(nothing found)\n");
        assert_eq!(evidence_context(&[], 100), "(nothing found)\n");
    }

    /// Rule model-answers-grounded: the answer names only symbols ax found.
    #[test]
    fn a_code_answer_keeps_only_what_the_hits_hold() {
        let symbols = vec![
            json!({"kind": "function", "name": "record_payment", "file": "src/ledger.rs:6", "signature": "pub fn record_payment(ledger: &mut Ledger, cents: Cents)"}),
            json!({"kind": "method", "name": "charge", "file": "src/invoice.rs:11"}),
        ];
        let evidence = evidence_context(&symbols, answer_model::CONTEXT_CAP);
        let answer = "- `record_payment` in src/ledger.rs writes the payment [1]\n- `write_ledger_row` in src/db.rs stores it [2]\n- charge calls it [2]\n- verify_payment checks it [7]";
        let checked = super::super::grounded::check_answer(
            answer,
            &evidence,
            "where is a payment written",
            false,
        );
        assert_eq!(
            checked.text,
            "- `record_payment` in src/ledger.rs writes the payment [1]\n- charge calls it [2]"
        );
        assert_eq!(checked.dropped, 2);
        // No hits: nothing found, never an answer from thin air.
        let none = evidence_context(&[], answer_model::CONTEXT_CAP);
        let checked = super::super::grounded::check_answer(
            "- The ledger is written by `save_ledger` [1]",
            &none,
            "waar wordt de betaling geschreven",
            true,
        );
        assert!(checked.empty);
        assert_eq!(
            checked.text,
            "Ik vond niets over “waar wordt de betaling geschreven”."
        );
    }

    async fn pool() -> SqlitePool {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::query(
            "CREATE TABLE nodes (id TEXT PRIMARY KEY, kind TEXT NOT NULL, name TEXT NOT NULL,
                qualified_name TEXT NOT NULL, signature TEXT, docstring TEXT, updated_at INTEGER NOT NULL,
                file_path TEXT NOT NULL DEFAULT 'a.rs', language TEXT NOT NULL DEFAULT 'rust')",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "CREATE TABLE neural_embedding (entity_kind TEXT NOT NULL, entity_id TEXT NOT NULL,
                content_hash TEXT NOT NULL, model_id TEXT NOT NULL, dim INTEGER NOT NULL,
                embedding BLOB NOT NULL, created_at INTEGER NOT NULL,
                PRIMARY KEY (entity_kind, entity_id, model_id))",
        )
        .execute(&pool)
        .await
        .unwrap();
        for (id, kind) in [
            ("f1", "function"),
            ("f2", "function"),
            ("v1", "variable"),
            ("s1", "struct"),
        ] {
            sqlx::query("INSERT INTO nodes (id, kind, name, qualified_name, updated_at) VALUES (?, ?, ?, ?, 0)")
                .bind(id)
                .bind(kind)
                .bind(id)
                .bind(format!("a.rs::{id}"))
                .execute(&pool)
                .await
                .unwrap();
        }
        pool
    }

    #[tokio::test]
    async fn a_namespace_of_many_files_has_one_vector() {
        let pool = pool().await;
        for file in ["src/Refund.cs", "src/Order.cs", "src/Invoice.cs"] {
            sqlx::query(
                "INSERT INTO nodes (id, kind, name, qualified_name, updated_at, file_path, language)
                 VALUES (?1, 'module', 'Shop.Billing', ?1 || '::Shop.Billing', 0, ?1, 'csharp')",
            )
            .bind(file)
            .execute(&pool)
            .await
            .unwrap();
            // An earlier version stored one for every file.
            store(&pool, file, "h", "m", &[1.0, 0.0]).await.unwrap();
        }
        let hits = rank(&pool, "m", 0.5, &[1.0, 0.0], 10).await.unwrap();
        let ids: Vec<&str> = hits.iter().map(|h| h.id.as_str()).collect();
        assert_eq!(ids, ["src/Order.cs"]);
        // With the two functions and the struct.
        assert_eq!(coverage(&pool, "m").await.unwrap(), (1, 4));
        assert_eq!(prune(&pool).await.unwrap(), 2);
        assert_eq!(coverage(&pool, "m").await.unwrap(), (1, 4));
    }

    #[tokio::test]
    async fn stored_vectors_rank_by_cosine_and_count_only_embeddable_kinds() {
        let pool = pool().await;
        store(&pool, "f1", "h", "m", &[1.0, 0.0]).await.unwrap();
        store(&pool, "f2", "h", "m", &[0.96, 0.28]).await.unwrap();
        store(&pool, "s1", "h", "m", &[0.0, 1.0]).await.unwrap();
        store(&pool, "gone", "h", "m", &[1.0, 0.0]).await.unwrap();
        store(&pool, "f1", "h", "other", &[1.0, 0.0]).await.unwrap();
        assert_eq!(coverage(&pool, "m").await.unwrap(), (3, 3));
        assert_eq!(coverage(&pool, "x").await.unwrap(), (0, 3));
        let hits = rank(&pool, "m", 0.5, &[1.0, 0.0], 10).await.unwrap();
        let ids: Vec<&str> = hits.iter().map(|h| h.id.as_str()).collect();
        // The deleted symbol and the far one are not shown.
        assert_eq!(ids, ["f1", "f2"]);
        assert_eq!(prune(&pool).await.unwrap(), 1);
        assert_eq!(
            rank(&pool, "m", 0.5, &[1.0, 0.0, 0.0], 10)
                .await
                .unwrap()
                .len(),
            0
        );
    }

    #[test]
    fn without_a_model_search_is_off() {
        let _guard = super::super::MODELS_ENV
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        std::env::set_var(super::super::MODELS_DIR_ENV, dir.path());
        let found = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let pool = pool().await;
                search(&pool, "p", "where is the password checked", 10).await
            });
        std::env::remove_var(super::super::MODELS_DIR_ENV);
        assert!(found.unwrap().is_none());
    }
}

#[cfg(all(test, feature = "neural-answer"))]
mod model_probe {
    use super::*;

    /// Prints what the answer model writes for a code question (AX_MODELS_DIR with a model on).
    #[test]
    #[ignore]
    fn probe_code_answer() {
        let symbols = vec![
            json!({"kind": "function", "name": "record_payment", "file": "src/ledger.rs:6", "signature": "pub fn record_payment(ledger: &mut Ledger, invoice: &Invoice, amount: Cents)"}),
            json!({"kind": "method", "name": "charge", "file": "src/invoice.rs:11", "signature": "pub fn charge(&mut self, amount: Cents)"}),
            json!({"kind": "function", "name": "append", "file": "src/ledger.rs:15", "signature": "fn append(ledger: &mut Ledger, entry: Entry)"}),
        ];
        let q = std::env::var("Q").unwrap_or("where is a payment written to the ledger".into());
        let context = evidence_context(&symbols, 3600);
        let user = format!("FOUND:\n{context}\nQUESTION: {q}\n\n(Reply in English.)");
        let mut out = String::new();
        let stop = std::sync::atomic::AtomicBool::new(false);
        answer_model::generate_blocking(
            CODE_PROMPT,
            &user_block(&user),
            260,
            &mut |t| out.push_str(t),
            &stop,
        )
        .unwrap();
        eprintln!("RAW<<{out}>>");
        let mut terms = String::new();
        answer_model::generate_blocking(
            CODE_TERMS_PROMPT,
            &user_block(&format!("Question: {q}\nLine:")),
            48,
            &mut |t| terms.push_str(t),
            &stop,
        )
        .unwrap();
        eprintln!("TERMS<<{terms}>> {:?}", parse_terms(&terms));
        let checked = super::super::grounded::check_answer(&out, &context, &q, false);
        eprintln!("CHECKED<<{}>> dropped {}", checked.text, checked.dropped);
    }
}
