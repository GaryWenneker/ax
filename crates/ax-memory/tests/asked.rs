//! The requests of other chats that read like a prompt
//! (specs/2026-12-23-long-memory): what is weighed, and what is not.

use std::path::Path;

use ax_memory::asked::{kept_like, question, LIKE_SUBJECT};
use ax_memory::{save_turn, TurnRecord, OUTCOME_MARKER};

const DAY: i64 = 86_400_000;
/// 2026-09-21T14:13:20Z.
const START: i64 = 1_790_000_000_000;

async fn open_db(dir: &Path) -> ax_db::Database {
    ax_db::Database::open(&dir.join("ax.db")).await.unwrap()
}

/// One kept turn of `session`: its request and how it ended.
async fn turn(
    db: &ax_db::Database,
    id: &str,
    session: &str,
    at: i64,
    request: &str,
    outcome: &str,
) {
    let record = TurnRecord {
        id: id.into(),
        title: request
            .lines()
            .next()
            .unwrap_or("")
            .chars()
            .take(80)
            .collect(),
        body: format!("{request}{OUTCOME_MARKER}{outcome}"),
        files: Vec::new(),
    };
    assert!(save_turn(db.pool(), &record, at).await.unwrap());
    sqlx::query("UPDATE memories SET session_id = ? WHERE id = ?")
        .bind(session)
        .bind(id)
        .execute(db.pool())
        .await
        .unwrap();
}

/// Forty turns of other work, so that how rare a word is means something.
async fn other_work(db: &ax_db::Database) {
    for i in 0..40 {
        turn(
            db,
            &format!("turn-other-{i}"),
            &format!("sess-other-{}", i / 4),
            START + i * 3_600_000,
            "werk de pagina van de beheerder bij",
            "De pagina is bijgewerkt.",
        )
        .await;
    }
}

/// What a host puts around every plan it hands over, in the words of this
/// test. Short: the rarity of a word is read from the first line ax keeps of
/// a request, its first eighty characters.
const FIXED: &str = "Bouw het bijgevoegde plan stap voor stap.";

/// A sentence that three chats hold word for word is a fixed text: two
/// requests that share it and nothing else are not alike, and a request is
/// found for what it asks beside it.
#[tokio::test]
async fn a_sentence_three_chats_hold_word_for_word_is_not_weighed() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    other_work(&db).await;
    for (i, (session, task)) in [
        ("sess-a", "Maak de export van facturen sneller."),
        ("sess-b", "Zet herinneringen voor afspraken klaar."),
        ("sess-c", "Geef de klantenlijst een zoekveld."),
    ]
    .into_iter()
    .enumerate()
    {
        turn(
            &db,
            &format!("turn-{session}"),
            session,
            START + 10 * DAY + i as i64 * 3_600_000,
            &format!("{FIXED} {task}"),
            "Het plan is uitgevoerd.",
        )
        .await;
    }
    let pool = db.pool();

    // A fourth plan with the same sentence around it: none of the three is
    // alike, as the task itself shares nothing with theirs.
    let prompt = format!("{FIXED} Laat de voorraad per magazijn zien op het dashboard.");
    let alike = match question(pool, &prompt).await.unwrap() {
        Some(q) => kept_like(pool, &q, &[]).await.unwrap(),
        None => Vec::new(),
    };
    assert!(alike.is_empty(), "{alike:?}");

    // The same task again: found for what it asks, and as alike as without
    // the sentence around the two.
    let prompt = format!("{FIXED} De export van facturen is nog niet sneller, zoek uit waarom.");
    let q = question(pool, &prompt)
        .await
        .unwrap()
        .expect("words to go on");
    let alike = kept_like(pool, &q, &[]).await.unwrap();
    let sessions: Vec<&str> = alike.iter().map(|a| a.key.as_str()).collect();
    assert_eq!(sessions, ["sess-a"], "{alike:?}");
    assert!(alike[0].like >= 0.5, "{}", alike[0].like);

    // A sentence two chats hold is no fixed text yet: it is what was asked.
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    other_work(&db).await;
    for session in ["sess-a", "sess-b"] {
        turn(
            &db,
            &format!("turn-{session}"),
            session,
            START + 10 * DAY,
            &format!("{FIXED} En controleer daarna de uitkomst."),
            "Het plan is uitgevoerd.",
        )
        .await;
    }
    let q = question(db.pool(), FIXED)
        .await
        .unwrap()
        .expect("words to go on");
    let alike = kept_like(db.pool(), &q, &[]).await.unwrap();
    assert_eq!(alike.len(), 2, "{alike:?}");
    assert!(alike.iter().all(|a| a.like >= LIKE_SUBJECT));
}
