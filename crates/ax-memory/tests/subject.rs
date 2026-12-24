//! The subject a prompt names and what every kept turn holds on it
//! (specs/2026-12-23-long-memory): a new chat that gets a task on something
//! older sessions worked on gets those sessions, page by page over its turns.

use std::path::Path;

use ax_memory::asked::Asked;
use ax_memory::subject::{
    carried_subject, format_page, history_of, history_with, rank_alike, subject_block,
    subject_block_with, subject_of, SubjectSession, SubjectTurn, SUBJECT_BUDGET_CHARS,
};
use ax_memory::{save_turn, TurnRecord, OUTCOME_MARKER};

const DAY: i64 = 86_400_000;
/// 2026-09-21T14:13:20Z.
const START: i64 = 1_790_000_000_000;

async fn open_db(dir: &Path) -> ax_db::Database {
    ax_db::Database::open(&dir.join("ax.db")).await.unwrap()
}

/// One kept turn of `session`: its request, the files it changed and how it ended.
async fn turn(
    db: &ax_db::Database,
    id: &str,
    session: &str,
    at: i64,
    request: &str,
    files: &[&str],
    outcome: &str,
) {
    let files: Vec<String> = files.iter().map(|f| f.to_string()).collect();
    let mut body = request.to_string();
    if !files.is_empty() {
        body.push_str(&format!("\n\nFiles: {}", files.join(", ")));
    }
    if !outcome.is_empty() {
        body.push_str(OUTCOME_MARKER);
        body.push_str(outcome);
    }
    let record = TurnRecord {
        id: id.into(),
        title: request
            .lines()
            .next()
            .unwrap_or("")
            .chars()
            .take(80)
            .collect(),
        body,
        files,
    };
    assert!(save_turn(db.pool(), &record, at).await.unwrap());
    sqlx::query("UPDATE memories SET session_id = ? WHERE id = ?")
        .bind(session)
        .bind(id)
        .execute(db.pool())
        .await
        .unwrap();
}

/// A history of sixty turns: two sessions that worked on the Obsidian plugin
/// months ago, one turn that lists one of its files in passing, a session
/// that says "sneller" three times, a spec folder, and other work.
async fn history(db: &ax_db::Database) {
    for i in 0..4 {
        turn(
            db,
            &format!("turn-plan-{i}"),
            "sess-plan",
            START + i * 60_000,
            if i == 0 {
                "make a plan for a plugin that shows the notes in obsidian"
            } else {
                "ga door"
            },
            &["obsidian/getax/main.js", "obsidian/getax/src/api.ts"],
            &format!("Step {i} of the plugin is done. Reload Obsidian and open the list again."),
        )
        .await;
    }
    for i in 0..3 {
        turn(
            db,
            &format!("turn-vault-{i}"),
            "sess-vault",
            START + 60 * DAY + i * 60_000,
            "show the notes of a folder in one list",
            &["obsidian/getax/src/policyView.ts", "crates/ax-web/src/vault.rs"],
            &format!("Round {i}: the folder list is there. Open: the empty folder still shows a spinner."),
        )
        .await;
    }
    turn(
        db,
        "turn-commit",
        "sess-other",
        START + 20 * DAY,
        "commit everything",
        &["obsidian/getax/styles.css", "README.md"],
        "Everything is in one commit.",
    )
    .await;
    for i in 0..3 {
        turn(
            db,
            &format!("turn-fast-{i}"),
            "sess-fast",
            START + 30 * DAY + i * 60_000,
            "maak de lijst sneller",
            &["crates/ax-admin/src/list.rs"],
            "De lijst is nu sneller dan eerst.",
        )
        .await;
    }
    for i in 0..3 {
        turn(
            db,
            &format!("turn-repl-{i}"),
            "sess-repl",
            START + 40 * DAY + i * 60_000,
            "update the replica",
            &[
                "docs/specs/headless-replication/spec.md",
                "crates/ax-db/src/replication.rs",
            ],
            "The spec is updated.",
        )
        .await;
    }
    for i in 0..46 {
        turn(
            db,
            &format!("turn-admin-{i}"),
            &format!("sess-admin-{}", i / 5),
            START + 70 * DAY + i * 3_600_000,
            "change the admin page",
            &["crates/ax-admin/web-ui/src/pages/home.tsx"],
            "The page is changed and tested.",
        )
        .await;
    }
}

#[tokio::test]
async fn a_subject_is_a_rare_name_a_session_worked_on() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    history(&db).await;
    let pool = db.pool();
    assert_eq!(
        subject_of(
            pool,
            "er zit nog een fout in obsidian, zoek uit wat er mis is"
        )
        .await
        .unwrap(),
        vec!["obsidian".to_string()]
    );
    // An everyday word is no subject, however rare and however much one session used it.
    assert!(subject_of(pool, "maak het nu echt sneller")
        .await
        .unwrap()
        .is_empty());
    // Nor is a word most turns hold, or one no turn holds.
    assert!(subject_of(pool, "pas de admin aan")
        .await
        .unwrap()
        .is_empty());
    assert!(subject_of(pool, "bouw een kalender")
        .await
        .unwrap()
        .is_empty());
    // A name of two words, written with a space or as the folder is.
    for prompt in [
        "pas de headless replication aan",
        "ga verder met headless-replication",
    ] {
        assert_eq!(
            subject_of(pool, prompt).await.unwrap(),
            vec!["headless replication".to_string()],
            "{prompt}"
        );
    }
}

#[tokio::test]
async fn a_new_chat_gets_the_sessions_that_worked_on_the_subject() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    history(&db).await;
    let history = history_of(db.pool(), &["obsidian".to_string()], "")
        .await
        .unwrap()
        .unwrap();
    // Where it was last worked on first, then where it was worked on most; the
    // turn that lists a file of it in passing is counted, not given.
    let keys: Vec<&str> = history.sessions.iter().map(|s| s.key.as_str()).collect();
    assert_eq!(keys, ["sess-vault", "sess-plan"]);
    assert_eq!((history.turns, history.mentions), (7, 1));
    let (page, given) = format_page(
        &history,
        &Default::default(),
        &|_| false,
        SUBJECT_BUDGET_CHARS,
    )
    .unwrap();
    assert!(
        page.starts_with("Earlier work on \"obsidian\", from every kept turn: 7 turn(s) in 2 session(s) that worked on it"),
        "{page}"
    );
    assert!(
        page.contains("1 more turn(s) mention it in passing"),
        "{page}"
    );
    // Where it was last worked on in full: what was asked, and the end of how
    // it ended, as what is open stands there. A session whose requests do not
    // name it says what it began with.
    assert!(
        page.contains(
            "session sess-vault, 3 turn(s) on it. It began with: \"show the notes of a folder in one list\""
        ),
        "{page}"
    );
    assert!(
        page.contains("Open: the empty folder still shows a spinner."),
        "{page}"
    );
    assert!(page.contains("Turn: turn-vault-2."), "{page}");
    // The other session is named with what it asked and no more: nothing
    // says it worked on what this prompt asks.
    assert!(
        page.contains(
            "session sess-plan, 4 turn(s) on it: \"make a plan for a plugin that shows the notes in obsidian\"."
        ),
        "{page}"
    );
    assert_eq!(page.matches("It ended: ").count(), 1, "{page}");
    // Two sessions leave room: their turns follow, with their files.
    assert!(
        page.contains("Turns of session sess-vault on it, newest first:"),
        "{page}"
    );
    assert!(
        page.contains("Files: obsidian/getax/src/policyView.ts, crates/ax-web/src/vault.rs"),
        "{page}"
    );
    assert!(page.contains("ax_history query=\"obsidian\""), "{page}");
    assert!(!page.contains("commit everything"), "{page}");
    assert!(
        page.chars().count() <= SUBJECT_BUDGET_CHARS + 200,
        "{}",
        page.chars().count()
    );
    assert!(
        given.contains(&"s:sess-vault".to_string()) && given.contains(&"s:sess-plan".to_string())
    );
}

#[tokio::test]
async fn a_chat_gets_each_part_once_and_a_follow_up_gets_the_next() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    history(&db).await;
    let (pool, root) = (db.pool(), dir.path());
    let now = START + 200 * DAY;
    let first = subject_block(pool, root, "ga verder met obsidian", "chat-1", "", now)
        .await
        .unwrap();
    assert!(first.starts_with("Earlier work on \"obsidian\""), "{first}");
    // The prompt hook and the agent's own preflight ask the same within seconds.
    let again = subject_block(
        pool,
        root,
        "ga verder met obsidian",
        "chat-1",
        "",
        now + 5_000,
    )
    .await
    .unwrap();
    assert_eq!(first, again);
    // A follow-up names nothing: it is about what the chat named, and gets what
    // was not given yet.
    let more = subject_block(
        pool,
        root,
        "welke bestanden hadden we daarvoor aangepast?",
        "chat-1",
        "",
        now + 60_000,
    )
    .await
    .unwrap();
    assert!(
        more.starts_with(
            "More earlier work on \"obsidian\" (the first part is earlier in this chat):"
        ),
        "{more}"
    );
    assert!(
        more.contains("Turns of session sess-plan on it, newest first:"),
        "{more}"
    );
    for line in more.lines().filter(|l| l.starts_with("- ")) {
        let id = line
            .split_whitespace()
            .nth(2)
            .unwrap_or("")
            .trim_end_matches(':');
        assert!(
            !first.contains(&format!("{id}:")),
            "{id} given twice\n{first}\n{more}"
        );
    }
    // Until all of it is given; then nothing.
    // (The same prompt again within two minutes gets the same page: each
    // follow-up here is another one.)
    let mut pages = 2;
    while let Some(page) = subject_block(
        pool,
        root,
        &format!("en verder? ({pages})"),
        "chat-1",
        "",
        now + 120_000 + pages * 1_000,
    )
    .await
    {
        pages += 1;
        assert!(pages < 10, "the pages never end:\n{page}");
    }
    // Four pages at most by itself, then one line that says where the rest is.
    assert!(pages <= 5, "{pages} pages");
    // Another chat starts at the beginning.
    let other = subject_block(pool, root, "ga verder met obsidian", "chat-2", "", now)
        .await
        .unwrap();
    assert_eq!(other, first);
    // A prompt with no subject in a chat that named none gets nothing.
    assert!(
        subject_block(pool, root, "wat stond er nog open?", "chat-3", "", now)
            .await
            .is_none()
    );
    // A long new instruction stands on its own, also right after a subject.
    let long = "schrijf nu ".to_string() + &"een heel ander stuk tekst ".repeat(10);
    assert!(subject_block(pool, root, &long, "chat-2", "", now + 30_000)
        .await
        .is_none());
}

/// The prompt hook knows the chat by the host's id, the agent's own preflight
/// by another: the page the hook gave is not given again, and the chat goes on
/// from it.
#[tokio::test]
async fn the_hook_and_the_preflight_of_one_prompt_give_it_once() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    history(&db).await;
    let (pool, root) = (db.pool(), dir.path());
    let now = START + 200 * DAY;
    let hooked = subject_block(pool, root, "ga verder met obsidian", "host-id", "", now).await;
    assert!(hooked.is_some());
    assert!(subject_block(
        pool,
        root,
        "ga verder met obsidian",
        "agent-id",
        "",
        now + 3_000
    )
    .await
    .is_none());
    // The agent's chat goes on where the hook's page ended.
    let more = subject_block(
        pool,
        root,
        "en welke bestanden?",
        "agent-id",
        "",
        now + 60_000,
    )
    .await
    .unwrap();
    assert!(
        more.starts_with("More earlier work on \"obsidian\""),
        "{more}"
    );
    // The same prompt in another chat ten minutes later is another chat.
    let later = subject_block(
        pool,
        root,
        "ga verder met obsidian",
        "third-id",
        "",
        now + 600_000,
    )
    .await
    .unwrap();
    assert_eq!(Some(later), hooked);
}

/// The chat that asks has its own turns in its context: they are not given
/// back to it, and a subject only it worked on gives nothing.
#[tokio::test]
async fn the_chat_that_asks_does_not_get_its_own_turns() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    history(&db).await;
    let now = START + 200 * DAY;
    let block = subject_block(
        db.pool(),
        dir.path(),
        "ga verder met obsidian",
        "sess-vault",
        "",
        now,
    )
    .await
    .unwrap();
    assert!(!block.contains("session sess-vault"), "{block}");
    assert!(
        block.contains("session sess-plan, 4 turn(s) on it"),
        "{block}"
    );
    // Only one session worked on the replication spec: that session gets nothing.
    assert!(subject_block(
        db.pool(),
        dir.path(),
        "pas de headless replication aan",
        "sess-repl",
        "",
        now
    )
    .await
    .is_none());
}

#[tokio::test]
async fn a_session_the_preflight_already_names_is_not_given_twice() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    history(&db).await;
    let block = subject_block(
        db.pool(),
        dir.path(),
        "ga verder met obsidian",
        "chat-1",
        "Latest sessions: session sess-vault ended with the vault view.",
        START + 200 * DAY,
    )
    .await
    .unwrap();
    assert!(!block.contains("session sess-vault"), "{block}");
    assert!(
        block.contains("session sess-plan, 4 turn(s) on it"),
        "{block}"
    );
}

/// A chat of the session registry on the subject, as the caller hands it in:
/// its requests that hold the subject, each with how its answer ended.
/// A person asks for a subject at the start of a request. A name further
/// down a pasted plan is one of many, and a notice of the host is not what a
/// person asked: neither is shown as what was asked.
#[tokio::test]
async fn a_request_asks_for_a_subject_at_its_start() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    history(&db).await;
    // One turn that pasted a plan of many steps; Obsidian is named far down.
    let mut plan = String::from("make a plan for the admin from this:\n");
    for step in 0..70 {
        plan.push_str(&format!(
            "Step {step}: move the list one column to the left.\n"
        ));
    }
    plan.push_str("Later: read the obsidian vault too.");
    turn(
        &db,
        "turn-paste",
        "sess-paste",
        START + 70 * DAY,
        &plan,
        &["crates/ax-admin/src/list.rs"],
        "The plan has seventy steps.",
    )
    .await;
    // A session a notice started; the person names the plugin in its second turn.
    turn(
        &db,
        "turn-sync-0",
        "sess-sync",
        START + 75 * DAY,
        "<task-notification><task-id>t1</task-id><summary>obsidian build</summary></task-notification>",
        &["obsidian/getax/src/sync.ts"],
        "",
    )
    .await;
    turn(
        &db,
        "turn-sync-1",
        "sess-sync",
        START + 75 * DAY + 60_000,
        "sync the obsidian notes every hour",
        &["obsidian/getax/src/sync.ts"],
        "The sync runs every hour.",
    )
    .await;
    let history = history_of(db.pool(), &["obsidian".to_string()], "")
        .await
        .unwrap()
        .unwrap();
    let keys: Vec<&str> = history.sessions.iter().map(|s| s.key.as_str()).collect();
    // The pasted plan is a mention, with the commit that lists a file of it.
    assert_eq!(keys, ["sess-sync", "sess-plan", "sess-vault"]);
    assert_eq!(history.mentions, 2);
    let sync = &history.sessions[0];
    assert!(!sync.turns[0].asked && sync.turns[1].asked, "{sync:#?}");
    let (page, _) = format_page(&history, &Default::default(), &|_| false, 2_400).unwrap();
    assert!(!page.contains("sess-paste"), "{page}");
    assert!(!page.contains("task-notification"), "{page}");
    assert!(
        page.contains(
            "session sess-sync, 2 turn(s) on it. Asked: \"sync the obsidian notes every hour\""
        ),
        "{page}"
    );
}

fn recorded_chat(id: &str, at: i64, turns: &[(&str, &str, bool)]) -> SubjectSession {
    SubjectSession {
        key: id.into(),
        session: id.into(),
        began: "set up the sync of the notes".into(),
        turns: turns
            .iter()
            .enumerate()
            .map(|(i, (request, outcome, asked))| SubjectTurn {
                id: format!("{id}#{i}"),
                at_ms: at + i as i64 * 60_000,
                request: (*request).into(),
                outcome: (*outcome).into(),
                files: Vec::new(),
                asked: *asked,
            })
            .collect(),
        chat: true,
        alike: None,
    }
}

/// A session ax got no prompt of and no ending for says which files its last
/// turn changed: the line named its id and no more.
#[tokio::test]
async fn a_session_with_nothing_asked_names_the_files_of_its_last_turn() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    history(&db).await;
    for i in 0..3 {
        turn(
            &db,
            &format!("turn-agent-{i}"),
            "sess-agent",
            START + 100 * DAY + i * 60_000,
            "Agent turn changed 2 file(s)",
            &["obsidian/getax/sync.ts", "obsidian/getax/sync.test.ts"],
            "",
        )
        .await;
    }
    let h = history_of(db.pool(), &["obsidian".to_string()], "")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(h.sessions[0].key, "sess-agent");
    let (page, _) = format_page(&h, &Default::default(), &|_| false, SUBJECT_BUDGET_CHARS).unwrap();
    let line = page
        .lines()
        .find(|l| l.contains("session sess-agent"))
        .unwrap_or_else(|| panic!("{page}"));
    assert_eq!(
        line.split_once(", session ").map(|(_, rest)| rest),
        Some("sess-agent, 3 turn(s) on it. Files of its last turn: obsidian/getax/sync.ts, obsidian/getax/sync.test.ts. Turn: turn-agent-2."),
        "{page}"
    );
    assert!(!page.contains("Agent turn changed"), "{page}");
}

fn alike(key: &str, id: &str, request: &str, outcome: &str, like: f64, chat: bool) -> Asked {
    Asked {
        key: key.into(),
        id: id.into(),
        at_ms: START,
        request: request.into(),
        outcome: outcome.into(),
        chat,
        like,
        shared: Vec::new(),
    }
}

/// A session that worked on the subject and asked something like the prompt
/// comes first, with that request and how it ended; the sessions that asked
/// nothing alike are named with what they asked.
#[tokio::test]
async fn the_sessions_that_asked_something_like_the_prompt_come_first() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    history(&db).await;
    let subject = vec!["obsidian".to_string()];
    let mut h = history_of(db.pool(), &subject, "").await.unwrap().unwrap();
    let keys: Vec<&str> = h.sessions.iter().map(|s| s.key.as_str()).collect();
    assert_eq!(keys, ["sess-vault", "sess-plan"]);

    // A request less alike than the bar says nothing, whatever its session.
    rank_alike(
        &mut h,
        &[alike(
            "sess-plan",
            "turn-plan-0",
            "make a plan for a plugin that shows the notes in obsidian",
            "Step 0 of the plugin is done.",
            0.2,
            false,
        )],
    );
    assert!(h.sessions.iter().all(|s| s.alike.is_none()));
    assert_eq!(h.sessions[0].key, "sess-vault");

    // One of the turns on the subject reads like the prompt: its session is first.
    rank_alike(
        &mut h,
        &[
            alike(
                "sess-plan",
                "turn-plan-0",
                "make a plan for a plugin that shows the notes in obsidian",
                "Step 0 of the plugin is done. Reload Obsidian and open the list again.",
                0.31,
                false,
            ),
            // A request of a session that did not work on the subject.
            alike(
                "sess-fast",
                "turn-fast-0",
                "maak de lijst sneller",
                "Sneller.",
                0.9,
                false,
            ),
        ],
    );
    let keys: Vec<&str> = h.sessions.iter().map(|s| s.key.as_str()).collect();
    assert_eq!(keys, ["sess-plan", "sess-vault"]);
    assert_eq!(h.sessions[0].alike.as_ref().map(|a| a.like), Some(310));
    let (page, given) =
        format_page(&h, &Default::default(), &|_| false, SUBJECT_BUDGET_CHARS).unwrap();
    assert!(
        page.contains(
            "session sess-plan, 4 turn(s) on it. Asked there, like this prompt: \"make a plan for a plugin that shows the notes in obsidian\". It ended: \"Step 0 of the plugin is done. Reload Obsidian and open the list again.\". Turn: turn-plan-0."
        ),
        "{page}"
    );
    // The session that asked nothing alike is named with what it asked and
    // no more, though the subject was last worked on there.
    assert!(
        page.contains(
            "session sess-vault, 3 turn(s) on it: \"show the notes of a folder in one list\"."
        ),
        "{page}"
    );
    assert_eq!(page.matches("It ended: ").count(), 1, "{page}");
    assert!(given.contains(&"t:turn-plan-0".to_string()), "{given:?}");
    assert!(page.chars().count() <= SUBJECT_BUDGET_CHARS);

    // Another request of a session that worked on it counts too, also when a
    // recorded chat holds it under an importer's prefix; it has no turn memory.
    let mut h = history_of(db.pool(), &subject, "").await.unwrap().unwrap();
    rank_alike(
        &mut h,
        &[alike(
            "cur_sess-plan",
            "cur_sess-plan#7",
            "the notes plugin should also list the tags",
            "The tags are listed.",
            0.4,
            true,
        )],
    );
    assert_eq!(h.sessions[0].key, "sess-plan");
    let (page, _) = format_page(&h, &Default::default(), &|_| false, SUBJECT_BUDGET_CHARS).unwrap();
    let line = page
        .lines()
        .find(|l| l.contains("session sess-plan"))
        .unwrap_or_else(|| panic!("{page}"));
    assert!(
        line.contains("Asked there, like this prompt: \"the notes plugin should also list the tags\". It ended: \"The tags are listed.\"."),
        "{line}"
    );
    assert!(!line.contains("Turn:"), "{line}");

    // One request is one thing asked: two sessions that hold the same request
    // (a kept turn, and the recorded chat of it) do not both give it.
    let mut h = history_of(db.pool(), &subject, "").await.unwrap().unwrap();
    let request = "list the notes of the obsidian vault by folder";
    rank_alike(
        &mut h,
        &[
            alike(
                "sess-vault",
                "turn-vault-1",
                request,
                "Listed.",
                0.45,
                false,
            ),
            alike("cur_sess-plan", "cur_sess-plan#9", request, "", 0.45, true),
        ],
    );
    let with: Vec<&str> = h
        .sessions
        .iter()
        .filter(|s| s.alike.is_some())
        .map(|s| s.key.as_str())
        .collect();
    assert_eq!(with, ["sess-vault"]);
}

/// The registry holds chats ax kept no turn of: they are given with the kept
/// turns, and a chat or a turn both stores hold is given once.
#[tokio::test]
async fn the_chats_of_another_store_are_given_with_the_kept_turns() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    history(&db).await;
    let subject = vec!["obsidian".to_string()];
    let chats = vec![
        // A chat of another agent, a month after the kept sessions.
        recorded_chat(
            "cur_notes-sync",
            START + 90 * DAY,
            &[
                (
                    "sync the obsidian notes every hour",
                    "The sync runs every hour. Open: a note that is renamed is copied twice.",
                    true,
                ),
                (
                    "and show when it last ran",
                    "The Obsidian list shows the time of the last sync.",
                    false,
                ),
            ],
        ),
        // The kept turns have this session already.
        recorded_chat(
            "sess-plan",
            START,
            &[(
                "make a plan for a plugin that shows the notes in obsidian",
                "",
                true,
            )],
        ),
        // The same turn under another id: its request is a kept turn's.
        recorded_chat(
            "cur_copy",
            START + 60 * DAY,
            &[("show the notes of a folder in one list", "", false)],
        ),
        // One answer that names it in passing.
        recorded_chat(
            "cur_other",
            START + 80 * DAY,
            &[(
                "why is the build slow?",
                "The obsidian folder is built too.",
                false,
            )],
        ),
        // The registry writes an imported chat's id behind a prefix: this is
        // the kept session sess-vault.
        recorded_chat(
            "cur_sess-vault",
            START + 60 * DAY,
            &[("and the empty folder?", "It shows a spinner.", false)],
        ),
        // The same chat read by a second importer: one chat.
        recorded_chat(
            "curide_notes-sync",
            START + 90 * DAY,
            &[("sync the obsidian notes every hour", "", true)],
        ),
        // Two answers that name it, later than every other: no place it was left.
        recorded_chat(
            "cur_late",
            START + 95 * DAY,
            &[
                (
                    "clean up the build",
                    "The obsidian build is cleaned.",
                    false,
                ),
                ("and the cache?", "The obsidian cache is gone.", false),
            ],
        ),
    ];
    let history = history_with(db.pool(), &subject, &[], chats.clone())
        .await
        .unwrap()
        .unwrap();
    // Where it was last worked on first: the chat that asked for it, not the
    // later one that names it twice. Then the others by how much.
    let keys: Vec<&str> = history.sessions.iter().map(|s| s.key.as_str()).collect();
    assert_eq!(
        keys,
        ["cur_notes-sync", "sess-plan", "sess-vault", "cur_late"]
    );
    // The kept turn in passing and the chat's one answer are counted.
    assert_eq!((history.turns, history.mentions), (11, 2));
    let (page, given) = format_page(&history, &Default::default(), &|_| false, 2_400).unwrap();
    assert!(
        page.starts_with("Earlier work on \"obsidian\", from every kept turn and recorded chat: 11 turn(s) in 4 session(s) that worked on it"),
        "{page}"
    );
    // Three sessions are named: where it was last worked on in full, the next
    // two with what they asked. The fourth is counted.
    assert_eq!(
        page.lines().filter(|l| l.contains("turn(s) on it")).count(),
        3,
        "{page}"
    );
    assert_eq!(page.matches("It ended: ").count(), 1, "{page}");
    assert!(
        page.contains(
            "session sess-plan, 4 turn(s) on it: \"make a plan for a plugin that shows the notes in obsidian\"."
        ),
        "{page}"
    );
    assert!(
        page.contains("(1 more session(s) worked on it: later prompts on this give them.)"),
        "{page}"
    );
    // A chat is named by its id, with what was asked and how it ended; it has
    // no kept turn to point at.
    let line = page
        .lines()
        .find(|l| l.contains("chat cur_notes-sync"))
        .unwrap_or_else(|| panic!("{page}"));
    assert!(line.contains("2 turn(s) on it"), "{line}");
    assert!(
        line.contains("Asked: \"sync the obsidian notes every hour\""),
        "{line}"
    );
    assert!(
        line.contains("It ended: \"The Obsidian list shows the time of the last sync.\""),
        "{line}"
    );
    assert!(!line.contains("Turn:"), "{line}");
    assert!(
        page.ends_with("A session or a chat: ax_history fromSession=<id>."),
        "{page}"
    );
    assert!(given.contains(&"s:cur_notes-sync".to_string()), "{given:?}");
    assert!(!page.contains("curide_notes-sync"), "{page}");

    // Three sessions fit the page a preflight gives, however long they ended.
    let mut long = history.clone();
    for session in &mut long.sessions {
        for turn in &mut session.turns {
            turn.outcome = format!(
                "{} {}",
                "The list is built step by step.".repeat(30),
                turn.outcome
            );
        }
    }
    let (tight, _) =
        format_page(&long, &Default::default(), &|_| false, SUBJECT_BUDGET_CHARS).unwrap();
    assert_eq!(
        tight
            .lines()
            .filter(|l| l.contains("turn(s) on it"))
            .count(),
        3,
        "{tight}"
    );
    assert!(
        tight.chars().count() <= SUBJECT_BUDGET_CHARS,
        "{}",
        tight.chars().count()
    );

    // A follow-up gets the turns of the sessions it has before a fourth
    // session is named; the prompt after that gets that session.
    let shown: std::collections::BTreeSet<String> = given.into_iter().collect();
    let (turns, more) =
        ax_memory::subject::format_page_at(&history, &shown, &|_| false, 2_400, true).unwrap();
    assert!(
        turns.contains("Turns of session sess-plan on it, newest first:"),
        "{turns}"
    );
    assert!(!turns.contains("cur_late"), "{turns}");
    assert!(
        turns.contains("(1 more session(s) worked on it: the next prompt on this gives them.)"),
        "{turns}"
    );
    assert!(more.iter().all(|g| g.starts_with("t:")), "{more:?}");
    let mut shown = shown;
    shown.extend(more);
    let (rest, _) =
        ax_memory::subject::format_page_at(&history, &shown, &|_| false, 2_400, false).unwrap();
    assert!(rest.contains("chat cur_late, 2 turn(s) on it"), "{rest}");

    // One chat on the first page while kept sessions can fill it: two chats
    // with more on the subject than any kept session do not push those off.
    let mut busy = chats.clone();
    for id in ["cur_busy-one", "cur_busy-two"] {
        busy.push(recorded_chat(
            id,
            START + 85 * DAY,
            &[
                ("read the obsidian vault", "Read.", true),
                ("list the obsidian notes", "Listed.", true),
                ("count the obsidian notes", "Counted.", true),
                ("sort the obsidian notes", "Sorted.", true),
                ("tag the obsidian notes", "Tagged.", true),
            ],
        ));
    }
    let crowded = history_with(db.pool(), &subject, &[], busy)
        .await
        .unwrap()
        .unwrap();
    let keys: Vec<&str> = crowded.sessions.iter().map(|s| s.key.as_str()).collect();
    assert_eq!(
        keys,
        [
            "cur_notes-sync",
            "sess-plan",
            "sess-vault",
            "cur_busy-one",
            "cur_busy-two",
            "cur_late"
        ]
    );

    // Without a kept session the chats alone are the history.
    let only = history_with(db.pool(), &["sync".to_string()], &[], chats[..1].to_vec())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(only.sessions.len(), 1);
    assert!(only.sessions[0].chat);

    // A prompt that names a subject only the other store knows: the caller
    // says so, and a follow-up of the chat is about it.
    let root = dir.path();
    let block = subject_block_with(
        db.pool(),
        root,
        "ga verder met sync_job",
        "chat-new",
        "",
        START + 100 * DAY,
        vec!["sync job".to_string()],
        vec![recorded_chat(
            "cur_job",
            START + 95 * DAY,
            &[("make sync_job retry once", "It retries once.", true)],
        )],
        Vec::new(),
        &[],
    )
    .await
    .unwrap();
    assert!(block.contains("chat cur_job, 1 turn(s) on it"), "{block}");
    assert_eq!(
        carried_subject(
            root,
            "chat-new",
            "wat stond er nog open?",
            START + 100 * DAY + 1_000
        ),
        Some(vec!["sync job".to_string()])
    );
    assert_eq!(
        carried_subject(
            root,
            "chat-other",
            "wat stond er nog open?",
            START + 100 * DAY + 1_000
        ),
        None
    );
}

/// One chat has several ids: the host's, under which its hooks keep its
/// turns, ax's, under which the agent asks, and an importer's. Its own turns
/// are no earlier work of another session.
#[tokio::test]
async fn the_chat_that_asks_is_left_out_under_every_id_it_has() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    history(&db).await;
    let root = dir.path();
    let now = START + 100 * DAY;
    let subject = vec!["obsidian".to_string()];
    // The agent asks as "axs-new"; the host kept this chat's turns as
    // "sess-vault", and the caller found that id by the prompt it recorded.
    let block = subject_block_with(
        db.pool(),
        root,
        "ga verder met obsidian",
        "axs-new",
        "",
        now,
        subject.clone(),
        Vec::new(),
        vec!["sess-vault".to_string()],
        &[],
    )
    .await
    .unwrap();
    assert!(block.contains("session sess-plan, 4 turn(s)"), "{block}");
    assert!(!block.contains("sess-vault"), "{block}");
    assert!(block.contains("4 turn(s) in 1 session(s)"), "{block}");
    // A later prompt: the caller finds no other id this time, the chat
    // remembers the one it had.
    assert_eq!(
        ax_memory::subject::known_aliases(root, "axs-new"),
        vec!["sess-vault".to_string()]
    );
    if let Some(more) = subject_block_with(
        db.pool(),
        root,
        "wat stond er nog open?",
        "axs-new",
        "",
        now + 60_000,
        Vec::new(),
        Vec::new(),
        Vec::new(),
        &[],
    )
    .await
    {
        assert!(!more.contains("sess-vault"), "{more}");
    }
    // An imported chat is in the registry behind a prefix: the same chat.
    let block = subject_block_with(
        db.pool(),
        root,
        "ga verder met obsidian",
        "axs-other",
        "",
        now,
        subject,
        vec![recorded_chat(
            "cur_host-chat-0001",
            START + 99 * DAY,
            &[("sync the obsidian notes every hour", "It syncs.", true)],
        )],
        vec!["host-chat-0001".to_string()],
        &[],
    )
    .await
    .unwrap();
    assert!(!block.contains("cur_host-chat-0001"), "{block}");
    assert!(block.contains("session sess-vault"), "{block}");
}

/// Another process that changes the schema (the archive's vector index is
/// made on first use, `ANALYZE` makes its tables) fails the next read of an
/// FTS5 table on an open connection once, with SQLITE_SCHEMA. The subject is
/// found all the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_schema_change_elsewhere_does_not_lose_the_subject() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let dir = tempfile::tempdir().unwrap();
    let db = open_db(dir.path()).await;
    history(&db).await;
    let other = open_db(dir.path()).await;
    let stop = std::sync::Arc::new(AtomicBool::new(false));
    let changes = tokio::spawn({
        let (pool, stop) = (other.pool().clone(), stop.clone());
        async move {
            let mut n = 0;
            while !stop.load(Ordering::Relaxed) {
                sqlx::raw_sql("CREATE TABLE probe (x); DROP TABLE probe")
                    .execute(&pool)
                    .await
                    .unwrap();
                n += 1;
                tokio::time::sleep(std::time::Duration::from_millis(2)).await;
            }
            n
        }
    });
    let mut failed = Vec::new();
    for _ in 0..100 {
        match subject_of(db.pool(), "er zit nog een fout in obsidian").await {
            Ok(found) if found == ["obsidian"] => {}
            other => failed.push(format!("{other:?}")),
        }
    }
    stop.store(true, Ordering::Relaxed);
    assert!(changes.await.unwrap() > 0);
    assert!(failed.is_empty(), "{} of 100: {}", failed.len(), failed[0]);
}
