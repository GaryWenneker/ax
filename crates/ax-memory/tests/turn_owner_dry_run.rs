//! Dry run: which turn memories are filed under the wrong chat, and the repair.
//!
//! Until 2026-12-12 a turn memory took its session from the project's
//! `.ax/turns/current.json`, the chat that started a turn last in that project,
//! so a turn that ended after another chat started one was filed under that
//! other chat. A turn memory's id is `turn-` + blake3("<chat>\n<turn>")[..16],
//! so its real chat and turn can be proven: a chat whose transcript holds the
//! turn's request, and a turn number whose hash gives the id.
//!
//! Reads both databases read-only and writes nothing to them. It prints a
//! summary and writes the proposed UPDATE statements to `AX_REPAIR_OUT`.
//!
//! AX_REPAIR_DB=~/io/ax/.ax/ax.db AX_REPAIR_OUT=/tmp/turn-owner-repair.sql \
//!   cargo test -p ax-memory --test turn_owner_dry_run -- --ignored --nocapture
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use sqlx::SqlitePool;
use std::collections::BTreeMap;

async fn read_only(path: &str) -> SqlitePool {
    let options = SqliteConnectOptions::new()
        .filename(path)
        .read_only(true)
        .create_if_missing(false);
    SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .unwrap_or_else(|e| panic!("open {path} read-only: {e}"))
}

fn turn_id_of(chat: &str, turn: &str) -> String {
    let hash = blake3::hash(format!("{chat}\n{turn}").as_bytes());
    format!("turn-{}", &hash.to_hex()[..16])
}

/// The hook's turn ids: a counter per chat, or the agent's generation id.
const MAX_COUNTER: u32 = 5_000;

fn prove(id: &str, chat: &str, known_turn: &str) -> Option<String> {
    if !known_turn.is_empty() && turn_id_of(chat, known_turn) == id {
        return Some(known_turn.to_string());
    }
    (1..=MAX_COUNTER)
        .map(|n| n.to_string())
        .find(|t| turn_id_of(chat, t) == id)
}

#[tokio::test]
#[ignore = "reads a real ax.db; set AX_REPAIR_DB"]
async fn turn_owner_dry_run() {
    let Ok(db) = std::env::var("AX_REPAIR_DB") else {
        eprintln!("AX_REPAIR_DB is not set");
        return;
    };
    let usage_db = std::env::var("AX_REPAIR_USAGE_DB")
        .unwrap_or_else(|_| format!("{}/.ax/usage.db", std::env::var("HOME").unwrap_or_default()));
    let memory = read_only(&db).await;
    let usage = read_only(&usage_db).await;

    let turns: Vec<(String, String, String, String)> = sqlx::query_as(
        "SELECT id, session_id, turn_id, title FROM memories WHERE kind = 'turn' ORDER BY created_at",
    )
    .fetch_all(&memory)
    .await
    .unwrap();

    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    let mut updates = Vec::new();
    let mut examples = Vec::new();
    for (id, session, turn, title) in &turns {
        // The chats whose transcript holds this turn's request.
        let needle: String = title.split_whitespace().collect::<Vec<_>>().join(" ");
        let needle: String = needle.chars().take(40).collect();
        let mut chats: Vec<String> = if needle.chars().count() >= 12 {
            sqlx::query_scalar(
                "SELECT DISTINCT s.session FROM ax_durable_entry e
                 JOIN ax_durable_scope s ON s.conversation = e.conversation_id
                 WHERE e.kind = 'user' AND instr(replace(e.body, char(10), ' '), ?) > 0",
            )
            .bind(&needle)
            .fetch_all(&usage)
            .await
            .unwrap_or_default()
        } else {
            Vec::new()
        };
        if !session.is_empty() && !chats.contains(session) {
            chats.insert(0, session.clone());
        }
        let owner = chats
            .iter()
            .find_map(|chat| prove(id, chat, turn).map(|t| (chat.clone(), t)));
        let verdict = match (&owner, session.is_empty()) {
            (Some((chat, t)), _) if chat == session && t == turn => "right chat",
            (Some((chat, _)), _) if chat == session => "right chat, wrong turn",
            (Some(_), true) => "no chat yet, owner proven",
            (Some(_), false) => "wrong chat, owner proven",
            (None, true) => "no chat, owner unknown",
            (None, false) => "owner not provable",
        };
        *counts.entry(verdict).or_default() += 1;
        if let Some((chat, t)) = owner.filter(|(c, t)| c != session || t != turn) {
            updates.push(format!(
                "UPDATE memories SET session_id = '{chat}', turn_id = '{t}' WHERE id = '{id}' AND session_id = '{session}' AND turn_id = '{turn}';"
            ));
            if examples.len() < 10 && !session.is_empty() {
                examples.push(format!(
                    "{id}: {} -> {chat} turn {t}  ({needle})",
                    &session[..session.len().min(8)]
                ));
            }
        }
    }
    println!("turn memories: {}", turns.len());
    for (verdict, n) in &counts {
        println!("  {verdict}: {n}");
    }
    println!("proposed updates: {}", updates.len());
    for e in &examples {
        println!("  {e}");
    }
    if let Ok(out) = std::env::var("AX_REPAIR_OUT") {
        let mut sql = String::from(
            "-- Dry run: proposed repair of turn memories filed under the wrong chat.\n\
             -- Each row is proven: blake3(\"<chat>\\n<turn>\") gives the memory id.\n\
             -- Back up ax.db first. Nothing was written to it.\nBEGIN;\n",
        );
        for u in &updates {
            sql.push_str(u);
            sql.push('\n');
        }
        sql.push_str("COMMIT;\n");
        std::fs::write(&out, sql).unwrap();
        println!("written to {out}");
    }
}
