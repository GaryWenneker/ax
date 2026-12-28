//! What explicit recall returns and in which order
//! (specs/2026-12-24-recall-ranking): the text ranking orders the full-text
//! candidates, a word is found in the form the stemmer gives it, and a hit far
//! below the best one is left out. The history is invented.

use ax_memory::{recall, remember, set_enabled, RememberInput};

async fn vault() -> (tempfile::TempDir, ax_db::Database) {
    let tmp = tempfile::tempdir().unwrap();
    let db = ax_db::Database::open(&tmp.path().join("ax.db"))
        .await
        .unwrap();
    (tmp, db)
}

async fn note(pool: &sqlx::SqlitePool, title: &str, body: &str) -> String {
    remember(
        pool,
        RememberInput {
            title: title.into(),
            body: body.into(),
            kind: Some("note".into()),
            tags: vec![],
            files: vec![],
            source: Some("test".into()),
        },
    )
    .await
    .unwrap()
    .id
}

/// Ten notes about other things, so a word has a rarity to speak of.
async fn filler(pool: &sqlx::SqlitePool) {
    for (title, body) in [
        ("Parking", "The office garage opens at seven."),
        ("Fonts", "The site uses one serif and one mono font."),
        ("Holiday", "The team is away in the last week of December."),
        ("Coffee", "Descale the machine on the first Monday."),
        ("Invoices", "Send invoices before the fifth of the month."),
        ("Standup", "Standup moved to a quarter past nine."),
        ("Laptop", "Order a new laptop through the service desk."),
        ("Lunch", "Lunch is ordered on Thursday."),
        ("Plants", "Water the plants on Friday afternoon."),
        ("Badge", "A lost badge is reported at the front desk."),
    ] {
        note(pool, title, body).await;
    }
}

async fn ids(pool: &sqlx::SqlitePool, query: &str) -> Vec<String> {
    recall(pool, query, 10)
        .await
        .unwrap()
        .into_iter()
        .map(|hit| hit.memory.id)
        .collect()
}

#[tokio::test]
async fn the_memory_that_holds_the_rare_word_comes_first() {
    let (_tmp, db) = vault().await;
    filler(db.pool()).await;
    let both = note(
        db.pool(),
        "Deploy retries",
        "The deploy runs the retry queue three times before it gives up.",
    )
    .await;
    for (title, body) in [
        ("Deploy notes", "Deploy on Tuesday after the standup."),
        ("Deploy checklist", "Deploy only with a green build."),
        ("Deploy logs", "The deploy logs are kept for thirty days."),
    ] {
        note(db.pool(), title, body).await;
    }

    let ranked = ids(db.pool(), "why does the deploy retry").await;
    assert_eq!(ranked.first(), Some(&both), "got {ranked:?}");
}

#[tokio::test]
async fn a_word_is_found_in_another_form() {
    let (_tmp, db) = vault().await;
    filler(db.pool()).await;
    let painted = note(
        db.pool(),
        "Hallway",
        "We painted the hallway green in the spring.",
    )
    .await;

    let ranked = ids(db.pool(), "paintings").await;
    assert_eq!(
        ranked,
        vec![painted],
        "the stored stems hold paint, and the query now asks for it"
    );
}

#[tokio::test]
async fn a_hit_that_misses_the_subject_is_left_out() {
    let (_tmp, db) = vault().await;
    filler(db.pool()).await;
    let subject = note(
        db.pool(),
        "Gateway timeout",
        "The gateway timeout on login was a missing index.",
    )
    .await;
    let beside = note(
        db.pool(),
        "Worker timeout",
        "A timeout in the worker, fixed by a longer lease.",
    )
    .await;
    for (title, body) in [
        ("Cache timeout", "A timeout of the cache after a restart."),
        ("Upload timeout", "A timeout while a large file uploads."),
    ] {
        note(db.pool(), title, body).await;
    }

    let ranked = ids(db.pool(), "gateway timeout").await;
    assert_eq!(ranked.first(), Some(&subject), "got {ranked:?}");
    assert!(
        !ranked.contains(&beside),
        "a memory with only the common word is far below the best: {ranked:?}"
    );
}

#[tokio::test]
async fn a_disabled_memory_and_a_candidate_stay_out() {
    let (_tmp, db) = vault().await;
    filler(db.pool()).await;
    let kept = note(
        db.pool(),
        "Gateway timeout",
        "The gateway timeout on login.",
    )
    .await;
    let off = note(
        db.pool(),
        "Gateway outage",
        "The gateway was down for an hour.",
    )
    .await;
    assert!(set_enabled(db.pool(), &off, false).await.unwrap());
    let candidate = note(
        db.pool(),
        "Candidate: gateway rule",
        "Always restart the gateway after a deploy.",
    )
    .await;

    let ranked = ids(db.pool(), "gateway").await;
    assert!(ranked.contains(&kept), "got {ranked:?}");
    assert!(!ranked.contains(&off), "a disabled memory came back");
    assert!(!ranked.contains(&candidate), "a candidate came back");
}

#[tokio::test]
async fn a_query_about_nothing_in_the_vault_returns_nothing() {
    let (_tmp, db) = vault().await;
    filler(db.pool()).await;
    note(
        db.pool(),
        "Gateway timeout",
        "The gateway timeout on login.",
    )
    .await;

    let ranked = ids(
        db.pool(),
        "medieval lute tablature for an imaginary symphony",
    )
    .await;
    assert!(ranked.is_empty(), "got {ranked:?}");
}
