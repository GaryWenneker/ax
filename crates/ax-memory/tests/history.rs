//! Turn history (docs/specs/turn-memory-outcomes.md): related turns in preflight (R1-R3),
//! "when did I change X" (H1-H4).

use std::path::Path;

mod common;

use common::git;

use ax_memory::{
    continuation_turns, format_history, format_turn_history_block, format_when, history,
    history_entry, is_history_question, related_turns, remember, save_turn, HistoryQuery,
    RememberInput, TurnRecord, OUTCOME_MARKER,
};

const DAY_MS: i64 = 86_400_000;
/// 2026-09-21T14:13:20Z.
const NOW: i64 = 1_790_000_000_000;

async fn open_db(dir: &Path) -> ax_db::Database {
    ax_db::Database::open(&dir.join("ax.db")).await.unwrap()
}

fn record(id: &str, title: &str, outcome: &str, files: &[&str]) -> TurnRecord {
    let files: Vec<String> = files.iter().map(|f| f.to_string()).collect();
    let mut body = format!("{title}\n\nFiles: {}", files.join(", "));
    if !outcome.is_empty() {
        body.push_str(OUTCOME_MARKER);
        body.push_str(outcome);
    }
    TurnRecord {
        id: id.into(),
        title: title.into(),
        body,
        files,
    }
}

async fn save(db: &ax_db::Database, r: &TurnRecord, at: i64) {
    assert!(save_turn(db.pool(), r, at).await.unwrap());
}

fn ids(rows: &[ax_memory::MemoryRow]) -> Vec<&str> {
    rows.iter().map(|r| r.id.as_str()).collect()
}

const SETTINGS: &str = "crates/ax-web/web-ui/src/pages/Settings.tsx";

#[tokio::test]
async fn r1_turn_that_changed_an_open_file_is_related() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    save(
        &db,
        &record(
            "turn-a",
            "Fix the dropdown",
            "Fixed the dropdown, 11 languages now load.",
            &[SETTINGS],
        ),
        NOW,
    )
    .await;
    save(
        &db,
        &record("turn-b", "Tune the parser", "Done.", &["src/parser.rs"]),
        NOW,
    )
    .await;

    let rows = related_turns(db.pool(), "zzz qqq", &[SETTINGS.to_string()], 3)
        .await
        .unwrap();
    assert_eq!(ids(&rows), vec!["turn-a"]);

    let block = format_turn_history_block(&rows, 1_200);
    assert!(block.starts_with("<ax_turn_history>"), "{block}");
    assert!(block.ends_with("</ax_turn_history>"), "{block}");
    assert!(block.contains(&format_when(NOW)), "{block}");
    assert!(block.contains("Fix the dropdown"), "{block}");
    assert!(
        block.contains("Fixed the dropdown, 11 languages now load."),
        "{block}"
    );
    assert!(block.contains(SETTINGS), "{block}");
}

#[tokio::test]
async fn r1_turn_sharing_two_words_with_the_prompt_is_related() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    save(
        &db,
        &record(
            "turn-a",
            "Rework the policy cache invalidation",
            "Cache is keyed by generation.",
            &["src/cache.rs"],
        ),
        NOW,
    )
    .await;

    let hit = related_turns(db.pool(), "the policy cache is stale again", &[], 3)
        .await
        .unwrap();
    assert_eq!(ids(&hit), vec!["turn-a"]);

    let one_word = related_turns(db.pool(), "a policy question", &[], 3)
        .await
        .unwrap();
    assert!(
        one_word.is_empty(),
        "one shared word is not enough: {one_word:?}"
    );
}

#[tokio::test]
async fn r2_nothing_related_gives_no_block() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    save(
        &db,
        &record("turn-a", "Tune the parser", "Done.", &["src/parser.rs"]),
        NOW,
    )
    .await;
    remember(
        db.pool(),
        RememberInput {
            title: "Settings dropdown decision".into(),
            body: "The settings dropdown lists languages.".into(),
            files: vec![SETTINGS.into()],
            ..Default::default()
        },
    )
    .await
    .unwrap();

    let rows = related_turns(
        db.pool(),
        "settings dropdown languages",
        &[SETTINGS.to_string()],
        3,
    )
    .await
    .unwrap();
    assert!(
        rows.is_empty(),
        "only turn memories are turn history: {rows:?}"
    );
    assert_eq!(format_turn_history_block(&rows, 1_200), "");
}

#[tokio::test]
async fn disabled_turns_are_not_related() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    save(
        &db,
        &record("turn-a", "Fix the dropdown", "Done.", &[SETTINGS]),
        NOW,
    )
    .await;
    ax_memory::set_enabled(db.pool(), "turn-a", false)
        .await
        .unwrap();
    let rows = related_turns(db.pool(), "", &[SETTINGS.to_string()], 3)
        .await
        .unwrap();
    assert!(rows.is_empty(), "{rows:?}");
}

#[tokio::test]
async fn r3_at_most_three_newest_first_within_1200_characters() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    let long = "x".repeat(2_000);
    for i in 0..10 {
        let title = format!("Settings change number {i} {}", "y".repeat(400));
        save(
            &db,
            &record(
                &format!("turn-{i}"),
                &title,
                &long,
                &[SETTINGS, "a.rs", "b.rs", "c.rs", "d.rs", "e.rs", "f.rs"],
            ),
            NOW - (10 - i) * DAY_MS,
        )
        .await;
    }

    let rows = related_turns(db.pool(), "", &[SETTINGS.to_string()], 3)
        .await
        .unwrap();
    assert_eq!(ids(&rows), vec!["turn-9", "turn-8", "turn-7"]);

    let block = format_turn_history_block(&rows, 6_000);
    assert!(
        block.chars().count() <= 6_000,
        "{} chars",
        block.chars().count()
    );
    assert_eq!(
        format_turn_history_block(&rows, 200),
        "",
        "an entry that does not fit is left out"
    );
    assert!(block.contains("Settings change number 9"), "{block}");
    assert!(
        block.contains(&"x".repeat(800)),
        "outcome keeps 800 characters"
    );
    assert!(
        !block.contains(&"x".repeat(801)),
        "outcome is cut to 800 characters"
    );
    assert!(block.contains("e.rs"), "six files are shown: {block}");
    assert!(
        !block.contains("f.rs"),
        "at most 6 files per entry: {block}"
    );
}

#[tokio::test]
async fn recent_turns_are_included_when_nothing_matches() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    save(
        &db,
        &record(
            "turn-a",
            "Fix the dropdown",
            "The language list is sorted.",
            &[SETTINGS],
        ),
        NOW,
    )
    .await;
    ax_memory::set_enabled(db.pool(), "turn-a", false)
        .await
        .unwrap();
    save(
        &db,
        &record(
            "turn-b",
            "Tune the parser",
            "The parser keeps the last token.",
            &["src/parser.rs"],
        ),
        NOW - DAY_MS,
    )
    .await;

    let rows = continuation_turns(db.pool(), "zzzz", &["src/other.rs".into()], 5, 3)
        .await
        .unwrap();
    assert_eq!(ids(&rows), vec!["turn-b"]);

    let block = format_turn_history_block(&rows, 6_000);
    assert!(block.contains("Recent agent turns"), "{block}");
    assert!(
        block.contains("The parser keeps the last token."),
        "{block}"
    );
}

#[tokio::test]
async fn a_request_id_finds_that_turn() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    let request = "0dfcb2fb-253c-415a-a686-27a0bf374066";
    save(
        &db,
        &TurnRecord {
            id: "turn-a".into(),
            title: "pr review deze".into(),
            body: format!("pr review\n\nRequest: {request}{OUTCOME_MARKER}Draft PR 451 is open."),
            files: vec![],
        },
        NOW,
    )
    .await;

    let found = history(db.pool(), dir.path(), &query(request))
        .await
        .unwrap();
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].id, "turn-a");
    assert_eq!(found[0].request_id.as_deref(), Some(request));

    let one = history_entry(db.pool(), request).await.unwrap().unwrap();
    assert_eq!(one.outcome.as_deref(), Some("Draft PR 451 is open."));

    let block = format_turn_history_block(
        &[ax_memory::get(db.pool(), "turn-a").await.unwrap().unwrap()],
        6_000,
    );
    assert!(block.contains(&format!("Request: {request}")), "{block}");
}

#[tokio::test]
async fn preflight_omits_a_durable_memory_when_the_prompt_does_not_match() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    save(
        &db,
        &record("turn-a", "Tune the parser", "Done.", &["src/parser.rs"]),
        NOW,
    )
    .await;
    remember(
        db.pool(),
        RememberInput {
            title: "Language list decision".into(),
            body: "The settings dropdown lists languages.".into(),
            ..Default::default()
        },
    )
    .await
    .unwrap();

    let rows = ax_memory::memories_for_preflight(db.pool(), "zzzz", 3).await;
    assert!(rows.is_empty(), "{rows:?}");
}

#[tokio::test]
async fn r3_prompt_matches_are_capped_at_three_newest_first() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    for i in 0..10 {
        let id = format!("turn-{i}");
        let file = format!("src/f{i}.rs");
        let r = record(&id, "Settings dropdown tweak", "", &[file.as_str()]);
        save(&db, &r, NOW - (10 - i) * DAY_MS).await;
    }
    let rows = related_turns(db.pool(), "settings dropdown colours", &[], 3)
        .await
        .unwrap();
    assert_eq!(ids(&rows), vec!["turn-9", "turn-8", "turn-7"]);
}

#[test]
fn h2_history_questions_are_recognised() {
    assert!(is_history_question(
        "wanneer heb ik de review-taal aangepast?"
    ));
    assert!(is_history_question("Wanneer hebben we de cache veranderd"));
    assert!(is_history_question("When did I change the cache?"));
    assert!(is_history_question("what did I change in Settings.tsx"));
    assert!(is_history_question("wat heb ik aangepast aan de parser"));
    assert!(!is_history_question("fix the cache"));
    assert!(!is_history_question(""));
}

#[test]
fn format_when_is_date_and_minutes() {
    let text = format_when(NOW);
    let shape: Vec<bool> = text.chars().map(|c| c.is_ascii_digit()).collect();
    assert_eq!(text.len(), 16, "{text}");
    assert_eq!(&text[4..5], "-");
    assert_eq!(&text[7..8], "-");
    assert_eq!(&text[10..11], " ");
    assert_eq!(&text[13..14], ":");
    assert!(
        shape
            .iter()
            .enumerate()
            .all(|(i, d)| *d || [4, 7, 10, 13].contains(&i)),
        "{text}"
    );
    assert!(text.starts_with("2026-09-2"), "{text}");
}

const LANG_FILE: &str = "crates/ax-core/src/review_language.rs";
/// 2026-09-20T10:00:00Z, one day before `NOW`.
const COMMIT_DATE: &str = "2026-09-20T10:00:00Z";
const COMMIT_MS: i64 = 1_789_898_400_000;

/// A repo with one commit touching `LANG_FILE` and an indexed file + symbol for it.
async fn project() -> (tempfile::TempDir, ax_db::Database) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &[], &["init", "-q"]);
    std::fs::write(root.join("README.md"), "readme\n").unwrap();
    git(root, &[], &["add", "."]);
    git(root, &[], &["commit", "-q", "-m", "initial"]);
    std::fs::create_dir_all(root.join("crates/ax-core/src")).unwrap();
    std::fs::write(
        root.join(LANG_FILE),
        "pub fn resolve_review_language() {}\n",
    )
    .unwrap();
    git(root, &[], &["add", "."]);
    let dates = [
        ("GIT_AUTHOR_DATE", COMMIT_DATE),
        ("GIT_COMMITTER_DATE", COMMIT_DATE),
    ];
    git(
        root,
        &dates,
        &["commit", "-q", "-m", "Add review comment language setting"],
    );

    let db = open_db(root).await;
    sqlx::query(
        "INSERT INTO files (path, content_hash, language, size, modified_at, indexed_at) VALUES (?, 'h', 'rust', 1, 0, 0)",
    )
    .bind(LANG_FILE)
    .execute(db.pool())
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO nodes (id, kind, name, qualified_name, file_path, language, start_line, end_line, start_column, end_column, updated_at) \
         VALUES ('n1', 'function', 'resolve_review_language', 'review_language::resolve_review_language', ?, 'rust', 1, 1, 0, 0, 0)",
    )
    .bind(LANG_FILE)
    .execute(db.pool())
    .await
    .unwrap();
    save(
        &db,
        &record(
            "turn-lang",
            "Make the review comment language a setting",
            "Added reviews.commentLanguage with a dropdown.",
            &[LANG_FILE],
        ),
        NOW,
    )
    .await;
    save(
        &db,
        &record("turn-other", "Tune the parser", "Done.", &["src/parser.rs"]),
        NOW,
    )
    .await;
    (dir, db)
}

fn query(text: &str) -> HistoryQuery {
    HistoryQuery {
        query: text.into(),
        since_ms: None,
        until_ms: None,
        limit: 20,
        archive: false,
    }
}

fn kinds_and_ids(entries: &[ax_memory::HistoryEntry]) -> Vec<(String, String)> {
    entries
        .iter()
        .map(|e| {
            (
                e.kind.clone(),
                if e.kind == "turn" {
                    e.id.clone()
                } else {
                    e.title.clone()
                },
            )
        })
        .collect()
}

#[tokio::test]
async fn h1_path_lists_the_turn_and_the_commit_newest_first() {
    let (dir, db) = project().await;
    for q in ["review_language.rs", LANG_FILE] {
        let entries = history(db.pool(), dir.path(), &query(q)).await.unwrap();
        assert_eq!(
            kinds_and_ids(&entries),
            vec![
                ("turn".to_string(), "turn-lang".to_string()),
                (
                    "commit".to_string(),
                    "Add review comment language setting".to_string()
                ),
            ],
            "query {q}"
        );
        assert_eq!(entries[0].at_ms, NOW);
        assert_eq!(entries[1].at_ms, COMMIT_MS);
        assert_eq!(
            entries[0].outcome.as_deref(),
            Some("Added reviews.commentLanguage with a dropdown.")
        );
        assert_eq!(entries[1].files, vec![LANG_FILE.to_string()]);
    }
}

#[tokio::test]
async fn h1_symbol_name_resolves_to_its_file() {
    let (dir, db) = project().await;
    let entries = history(db.pool(), dir.path(), &query("resolve_review_language"))
        .await
        .unwrap();
    assert_eq!(kinds_and_ids(&entries).len(), 2, "{entries:?}");
    assert_eq!(entries[0].id, "turn-lang");
}

#[tokio::test]
async fn h1_free_text_uses_recall_on_turns() {
    let (dir, db) = project().await;
    let entries = history(db.pool(), dir.path(), &query("review comment language"))
        .await
        .unwrap();
    assert!(entries.iter().any(|e| e.id == "turn-lang"), "{entries:?}");
    assert!(!entries.iter().any(|e| e.id == "turn-other"), "{entries:?}");
}

#[tokio::test]
async fn h1_free_text_needs_a_shared_word_beyond_recall() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    save(
        &db,
        &record(
            "turn-drop",
            "Rework dropdown",
            "Reworked it.",
            &["src/ui.rs"],
        ),
        NOW,
    )
    .await;
    // Character trigrams make the plural a vector match without a shared whole word.
    let recalled = ax_memory::recall(db.pool(), "dropdowns", 40).await.unwrap();
    assert!(
        recalled.iter().any(|m| m.memory.id == "turn-drop"),
        "{recalled:?}"
    );

    let entries = history(db.pool(), dir.path(), &query("dropdowns"))
        .await
        .unwrap();
    assert!(entries.is_empty(), "{entries:?}");
    let entries = history(db.pool(), dir.path(), &query("dropdown"))
        .await
        .unwrap();
    let found: Vec<&str> = entries.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(found, vec!["turn-drop"]);
}

#[tokio::test]
async fn h1_path_suffix_finds_a_turn_on_an_unindexed_file() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    save(
        &db,
        &record(
            "turn-deep",
            "Move the widget",
            "",
            &["web/src/deep_widget.tsx"],
        ),
        NOW,
    )
    .await;
    save(
        &db,
        &record(
            "turn-near",
            "Other widget",
            "",
            &["web/src/xdeep_widget.tsx"],
        ),
        NOW,
    )
    .await;
    let entries = history(db.pool(), dir.path(), &query("src/deep_widget.tsx"))
        .await
        .unwrap();
    let found: Vec<&str> = entries.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(found, vec!["turn-deep"]);
}

#[tokio::test]
async fn r3_newer_turns_that_fail_the_word_rule_do_not_crowd_out_file_matches() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    for i in 0..3 {
        let id = format!("turn-file-{i}");
        save(
            &db,
            &record(&id, "Edit settings", "", &[SETTINGS]),
            NOW - DAY_MS - i,
        )
        .await;
    }
    for i in 0..3 {
        let id = format!("turn-word-{i}");
        save(
            &db,
            &record(&id, "Parser dropdown", "", &["src/p.rs"]),
            NOW - i,
        )
        .await;
    }
    // Each newer turn shares only "dropdown" with the prompt: recalled, but under the 2-word rule.
    let rows = related_turns(db.pool(), "dropdown colours", &[SETTINGS.to_string()], 3)
        .await
        .unwrap();
    assert_eq!(
        ids(&rows),
        vec!["turn-file-0", "turn-file-1", "turn-file-2"]
    );
}

#[tokio::test]
async fn h5_a_topic_lists_the_commit_whose_message_has_every_word() {
    let (dir, db) = project().await;
    let entries = history(db.pool(), dir.path(), &query("COMMENT language"))
        .await
        .unwrap();
    let commit = entries
        .iter()
        .find(|e| e.kind == "commit")
        .unwrap_or_else(|| panic!("no commit in {entries:?}"));
    assert_eq!(commit.title, "Add review comment language setting");
    assert_eq!(commit.at_ms, COMMIT_MS);
    assert_eq!(commit.files, vec![LANG_FILE.to_string()]);
    assert_eq!(entries.iter().filter(|e| e.kind == "commit").count(), 1);
}

#[tokio::test]
async fn h6_a_commit_lacking_one_of_the_words_is_not_listed() {
    let (dir, db) = project().await;
    let entries = history(db.pool(), dir.path(), &query("comment dropdown"))
        .await
        .unwrap();
    assert!(!entries.iter().any(|e| e.kind == "commit"), "{entries:?}");
}

#[tokio::test]
async fn h7_since_and_limit_apply_to_topic_commits() {
    let (dir, db) = project().await;
    let mut q = query("comment language");
    q.since_ms = Some(COMMIT_MS + 1);
    let entries = history(db.pool(), dir.path(), &q).await.unwrap();
    assert!(!entries.iter().any(|e| e.kind == "commit"), "{entries:?}");

    let root = dir.path();
    for n in 0..3 {
        std::fs::write(root.join(format!("note{n}.txt")), "x\n").unwrap();
        git(root, &[], &["add", "."]);
        git(
            root,
            &[],
            &["commit", "-q", "-m", &format!("Widget polish {n}")],
        );
    }
    let mut q = query("widget polish");
    q.limit = 2;
    let entries = history(db.pool(), root, &q).await.unwrap();
    let titles: Vec<&str> = entries.iter().map(|e| e.title.as_str()).collect();
    assert_eq!(titles.len(), 2, "{titles:?}");
    assert!(
        titles.iter().all(|t| t.starts_with("Widget polish")),
        "{titles:?}"
    );
}

#[tokio::test]
async fn h8_no_significant_word_or_no_repository_lists_no_commit() {
    let (dir, db) = project().await;
    // "add" is too short to be a significant word; every commit here contains it or not.
    let entries = history(db.pool(), dir.path(), &query("add the"))
        .await
        .unwrap();
    assert!(!entries.iter().any(|e| e.kind == "commit"), "{entries:?}");

    let plain = tempfile::tempdir().unwrap();
    let db = open_db(plain.path()).await;
    save(
        &db,
        &record("turn-topic", "Widget polish", "Polished.", &["src/w.rs"]),
        NOW,
    )
    .await;
    let entries = history(db.pool(), plain.path(), &query("widget polish"))
        .await
        .unwrap();
    assert_eq!(
        kinds_and_ids(&entries),
        vec![("turn".to_string(), "turn-topic".to_string())]
    );
}

#[tokio::test]
async fn h3_since_drops_older_entries() {
    let (dir, db) = project().await;
    let mut q = query(LANG_FILE);
    q.since_ms = Some(NOW - DAY_MS / 2);
    let entries = history(db.pool(), dir.path(), &q).await.unwrap();
    assert_eq!(
        kinds_and_ids(&entries),
        vec![("turn".to_string(), "turn-lang".to_string())]
    );
}

#[tokio::test]
async fn h3_since_in_the_future_drops_a_commit_made_just_now() {
    // git rejects --since timestamps from 2100 on and falls back to about now, which keeps
    // any commit dated after now; an hour ahead makes that deterministic.
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &[], &["init", "-q"]);
    std::fs::write(root.join("fresh.rs"), "fn f() {}\n").unwrap();
    git(root, &[], &["add", "fresh.rs"]);
    let in_an_hour = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
        + 3600;
    let date = format!("@{in_an_hour} +0000");
    git(
        root,
        &[("GIT_COMMITTER_DATE", &date), ("GIT_AUTHOR_DATE", &date)],
        &["commit", "-qm", "fresh"],
    );
    let db = open_db(root).await;

    let mut q = query("fresh.rs");
    assert_eq!(history(db.pool(), root, &q).await.unwrap().len(), 1);
    q.since_ms = ax_memory::parse_since("2999-01-01");
    let entries = history(db.pool(), root, &q).await.unwrap();
    assert!(entries.is_empty(), "{entries:?}");
}

#[tokio::test]
async fn h3_since_drops_older_turns() {
    let (dir, db) = project().await;
    save(
        &db,
        &record("turn-older", "Older edit", "Done.", &[LANG_FILE]),
        NOW - 3 * DAY_MS,
    )
    .await;
    let mut q = query(LANG_FILE);
    q.since_ms = Some(NOW - 2 * DAY_MS);
    let entries = history(db.pool(), dir.path(), &q).await.unwrap();
    assert!(!entries.iter().any(|e| e.id == "turn-older"), "{entries:?}");
    assert!(entries.iter().any(|e| e.id == "turn-lang"), "{entries:?}");
}

#[tokio::test]
async fn history_entry_is_only_for_turn_memories() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    let note = remember(
        db.pool(),
        RememberInput {
            title: "A decision".into(),
            body: "Not a turn".into(),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(history_entry(db.pool(), &note.id).await.unwrap(), None);
}

#[tokio::test]
async fn h4_listing_cuts_the_outcome_and_the_id_gives_it_in_full() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    let outcome: String = (0..5_000)
        .map(|i| char::from(b'a' + (i % 26) as u8))
        .collect();
    save(
        &db,
        &record("turn-long", "Long turn", &outcome, &["src/a.rs"]),
        NOW,
    )
    .await;

    let entries = history(db.pool(), dir.path(), &query("src/a.rs"))
        .await
        .unwrap();
    assert_eq!(entries.len(), 1, "{entries:?}");
    let listing = format_history(&entries, 600);
    assert!(listing.contains(&outcome[..600]), "{listing}");
    assert!(!listing.contains(&outcome[..601]), "listing is cut at 600");
    assert!(listing.contains("turn-long"), "{listing}");
    assert!(listing.contains(&format_when(NOW)), "{listing}");

    let full = history_entry(db.pool(), "turn-long")
        .await
        .unwrap()
        .expect("found");
    assert_eq!(full.outcome.as_deref(), Some(outcome.as_str()));
    assert!(format_history(&[full], usize::MAX).contains(&outcome));
    assert_eq!(history_entry(db.pool(), "missing").await.unwrap(), None);
}

#[tokio::test]
async fn history_outside_git_still_lists_turns() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    save(
        &db,
        &record("turn-a", "Edit a", "Done.", &["src/a.rs"]),
        NOW,
    )
    .await;
    let entries = history(db.pool(), dir.path(), &query("src/a.rs"))
        .await
        .unwrap();
    assert_eq!(
        kinds_and_ids(&entries),
        vec![("turn".to_string(), "turn-a".to_string())]
    );
}

fn head_hash(root: &Path) -> String {
    let out = std::process::Command::new("git")
        .current_dir(root)
        .args(["rev-parse", "HEAD"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn commit_at(root: &Path, file: &str, text: &str, date: &str) -> String {
    std::fs::write(root.join(file), text).unwrap();
    git(root, &[], &["add", "."]);
    let dates = [("GIT_AUTHOR_DATE", date), ("GIT_COMMITTER_DATE", date)];
    git(root, &dates, &["commit", "-q", "-m", text.trim()]);
    head_hash(root)
}

/// A commit made after a turn ended belongs to the last turn before it that changed one of its
/// files; a turn that recorded its own commit gets none added.
#[tokio::test]
async fn a_turn_without_a_commit_names_the_commits_that_followed_it() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &[], &["init", "-q"]);
    let db = open_db(root).await;
    // 2026-09-21T14:13:20Z is NOW; the commits follow their turns by seconds.
    save(
        &db,
        &record("turn-first", "Add counter", "Added.", &["counter.rs"]),
        NOW,
    )
    .await;
    let first = commit_at(root, "counter.rs", "one\n", "2026-09-21T14:13:25Z");
    let other = commit_at(root, "other.rs", "other\n", "2026-09-21T14:13:30Z");
    save(
        &db,
        &record("turn-second", "Fix counter", "Fixed.", &["counter.rs"]),
        NOW + 60_000,
    )
    .await;
    let second = commit_at(root, "counter.rs", "two\n", "2026-09-21T14:14:25Z");

    let entries = history(db.pool(), root, &query("counter.rs"))
        .await
        .unwrap();
    let after = |id: &str| {
        entries
            .iter()
            .find(|e| e.id == id)
            .unwrap_or_else(|| panic!("{id} missing in {entries:?}"))
            .commits_after
            .clone()
    };
    assert_eq!(after("turn-first"), vec![first]);
    assert_eq!(after("turn-second"), vec![second.clone()]);
    assert!(!entries.iter().any(|e| e.commits_after.contains(&other)));
    let text = ax_memory::format_history(&entries, 200);
    assert!(
        text.contains(&format!("Commits after the turn: {second}")),
        "{text}"
    );
}

#[tokio::test]
async fn every_turn_history_entry_names_its_chat() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    save(
        &db,
        &record("turn-a", "Fix the dropdown", "Done.", &[SETTINGS]),
        NOW,
    )
    .await;
    let rows = related_turns(db.pool(), "", &[SETTINGS.to_string()], 3)
        .await
        .unwrap();
    assert_eq!(ids(&rows), vec!["turn-a"]);
    // The chat from memories.session_id.
    sqlx::query("UPDATE memories SET session_id = 'cpl_c4f55767-1' WHERE id = 'turn-a'")
        .execute(db.pool())
        .await
        .unwrap();
    let row_ids: Vec<String> = rows.iter().map(|r| r.id.clone()).collect();
    let chats = ax_memory::store::session_ids_of(db.pool(), &row_ids)
        .await
        .unwrap();
    let block = ax_memory::format_turn_history_block_with_chats(&rows, &chats, 1_200);
    assert!(block.contains(". Chat: cpl_c4f55767-1"), "{block}");
    assert!(block.contains("fromSession=<Chat>"), "{block}");
    // A hook turn names its chat in the body.
    assert_eq!(
        ax_memory::chat_of_body("Request\n\nChat: conv-1, turn 3 (transcript: ...)"),
        Some("conv-1")
    );
    assert_eq!(ax_memory::chat_of_body("no chat here"), None);
}
