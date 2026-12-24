//! What a new, clean chat gets from the whole history
//! (specs/2026-12-23-long-memory): the whole of a period a question names,
//! and the sessions that worked on the subject a task names, however long ago.
use ax_core::Ax;
use ax_mcp::{server::handle_request, McpEngine};
use chrono::{Datelike, TimeZone};
use serde_json::json;

fn isolate() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let base = std::env::temp_dir().join(format!("ax-long-memory-{}", std::process::id()));
        std::fs::create_dir_all(base.join("home")).unwrap();
        std::env::set_var("AX_HOME_DIR", base.join("home"));
        std::env::set_var("AX_USAGE_DB", base.join("usage.db"));
        std::env::set_var("AX_INTEL_MODEL_SUMMARY", "0");
        std::env::set_var("AX_CHAT_IMPORT_ON_PREFLIGHT", "0");
    });
}

async fn preflight(engine: &mut McpEngine, session: &str, prompt: &str) -> String {
    let out = handle_request(
        engine,
        "tools/call",
        json!({"name":"ax_preflight", "arguments": { "session": session, "prompt": prompt }}),
    )
    .await
    .result
    .unwrap();
    assert_eq!(out["isError"], false, "{out}");
    out["content"][0]["text"].as_str().unwrap().to_string()
}

fn section<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let open = format!("<ax_section name=\"{name}\">");
    let rest = text.split(&open).nth(1)?;
    rest.split("</ax_section>").next()
}

async fn kept_turn(
    ax: &Ax,
    id: &str,
    session: &str,
    at: i64,
    request: &str,
    files: &[&str],
    outcome: &str,
) {
    let files: Vec<String> = files.iter().map(|f| f.to_string()).collect();
    let body = format!(
        "{request}\n\nFiles: {}{}{outcome}",
        files.join(", "),
        ax_memory::OUTCOME_MARKER
    );
    let record = ax_memory::TurnRecord {
        id: id.into(),
        title: request.into(),
        body,
        files,
    };
    assert!(ax_memory::save_turn(ax.db_pool(), &record, at)
        .await
        .unwrap());
    sqlx::query("UPDATE memories SET session_id = ? WHERE id = ?")
        .bind(session)
        .bind(id)
        .execute(ax.db_pool())
        .await
        .unwrap();
}

/// Sessions that worked on the Obsidian plugin three months ago, and forty
/// turns of other work since.
async fn old_work(ax: &Ax, now: i64) {
    const DAY: i64 = 86_400_000;
    for i in 0..4 {
        kept_turn(
            ax,
            &format!("turn-plan-{i}"),
            "sess-plan",
            now - 90 * DAY + i * 60_000,
            "make a plan for a plugin that shows the notes in obsidian",
            &["obsidian/getax/main.js", "obsidian/getax/src/api.ts"],
            &format!("Step {i} of the plugin is done. Reload Obsidian and open the list again."),
        )
        .await;
    }
    for i in 0..3 {
        kept_turn(
            ax,
            &format!("turn-vault-{i}"),
            "sess-vault",
            now - 40 * DAY + i * 60_000,
            "show the notes of a folder in one list",
            &["obsidian/getax/src/policyView.ts", "crates/ax-web/src/vault.rs"],
            &format!("Round {i}: the folder list is there. Open: the empty folder still shows a spinner."),
        )
        .await;
    }
    for i in 0..40 {
        kept_turn(
            ax,
            &format!("turn-admin-{i}"),
            &format!("sess-admin-{}", i / 5),
            now - 30 * DAY + i * 3_600_000,
            "change the admin page",
            &["crates/ax-admin/web-ui/src/pages/home.tsx"],
            "The page is changed and tested.",
        )
        .await;
    }
}

#[tokio::test]
async fn a_task_on_an_old_subject_gets_the_sessions_that_worked_on_it() {
    isolate();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("lib.rs"), "pub fn plugin() {}\n").unwrap();
    let ax = Ax::init(dir.path()).await.unwrap();
    old_work(&ax, chrono::Utc::now().timestamp_millis()).await;
    drop(ax);
    let mut engine = McpEngine::with_project_root(dir.path().to_path_buf());

    let text = preflight(
        &mut engine,
        "chat-new",
        "er zit nog een fout in obsidian, zoek uit wat er mis is",
    )
    .await;
    let block = section(&text, "subject_history").unwrap_or_else(|| panic!("no section:\n{text}"));
    assert!(block.contains("Earlier work on \"obsidian\", from every kept turn: 7 turn(s) in 2 session(s) that worked on it"), "{block}");
    // Where it was last worked on, with how it ended; the other session is
    // named with what it asked, as nothing says it worked on what this prompt
    // asks.
    assert!(
        block.contains("session sess-vault, 3 turn(s) on it"),
        "{block}"
    );
    assert!(
        block.contains("Open: the empty folder still shows a spinner."),
        "{block}"
    );
    assert!(
        block.contains(
            "session sess-plan, 4 turn(s) on it: \"make a plan for a plugin that shows the notes in obsidian\"."
        ),
        "{block}"
    );
    assert_eq!(block.matches("It ended: ").count(), 1, "{block}");

    // A follow-up in the same chat names nothing and gets the next part.
    let text = preflight(
        &mut engine,
        "chat-new",
        "welke bestanden hadden we daarvoor aangepast?",
    )
    .await;
    let more = section(&text, "subject_history").unwrap_or_else(|| panic!("no section:\n{text}"));
    assert!(more.contains("More earlier work on \"obsidian\""), "{more}");
    assert!(
        more.contains("Files: obsidian/getax/main.js, obsidian/getax/src/api.ts"),
        "{more}"
    );

    // A prompt that names no subject of the history gets no such section.
    let text = preflight(&mut engine, "chat-other", "maak de lijst sneller").await;
    assert!(section(&text, "subject_history").is_none(), "{text}");
}

/// A task that names no subject by a name gets what the person asked before
/// in another chat when that reads like it, with how it ended; words that
/// most requests hold say nothing.
#[tokio::test]
async fn a_task_like_an_earlier_request_gets_that_request_and_how_it_ended() {
    isolate();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("lib.rs"), "pub fn receipt() {}\n").unwrap();
    let ax = Ax::init(dir.path()).await.unwrap();
    let now = chrono::Utc::now().timestamp_millis();
    old_work(&ax, now).await;
    const DAY: i64 = 86_400_000;
    kept_turn(
        &ax,
        "turn-receipt-0",
        "sess-receipt",
        now - 50 * DAY,
        "de korting ontbreekt op de laatste regel van de kassabon",
        &["crates/shop/src/receipt.rs"],
        "De korting staat nu op elke regel van de kassabon. Open: de pakbon heeft dezelfde fout.",
    )
    .await;
    kept_turn(
        &ax,
        "turn-drawer-0",
        "sess-drawer",
        now - 45 * DAY,
        "de lade van de kassa blijft dicht na een retour",
        &["crates/shop/src/drawer.rs"],
        "De lade gaat nu open na een retour.",
    )
    .await;
    drop(ax);
    let mut engine = McpEngine::with_project_root(dir.path().to_path_buf());

    let text = preflight(
        &mut engine,
        "chat-new",
        "op de kassabon ontbreekt de korting weer op de laatste regel",
    )
    .await;
    let block = section(&text, "asked_before").unwrap_or_else(|| panic!("no section:\n{text}"));
    assert!(
        block.contains("de korting ontbreekt op de laatste regel van de kassabon"),
        "{block}"
    );
    assert!(
        block.contains("Open: de pakbon heeft dezelfde fout."),
        "{block}"
    );
    assert!(block.contains("sess-receipt"), "{block}");
    // The other request shares no more than a word: it is not given.
    assert!(!block.contains("sess-drawer"), "{block}");

    // A chat gets a request once.
    let text = preflight(
        &mut engine,
        "chat-new",
        "op de kassabon ontbreekt de korting weer op de laatste regel, kijk ernaar",
    )
    .await;
    assert!(section(&text, "asked_before").is_none(), "{text}");

    // Words that most requests hold tell nothing.
    let text = preflight(&mut engine, "chat-other", "change the page of the footer").await;
    assert!(section(&text, "asked_before").is_none(), "{text}");
}

/// Of the sessions that worked on the subject, the one that asked something
/// like the task comes first, with that request and how it ended, and no
/// section says it again; the one the subject was last worked on is named
/// with what it asked.
#[tokio::test]
async fn a_session_that_asked_something_like_the_task_comes_first() {
    isolate();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("lib.rs"), "pub fn plugin() {}\n").unwrap();
    let ax = Ax::init(dir.path()).await.unwrap();
    old_work(&ax, chrono::Utc::now().timestamp_millis()).await;
    drop(ax);
    let mut engine = McpEngine::with_project_root(dir.path().to_path_buf());

    let text = preflight(
        &mut engine,
        "chat-new",
        "make a new plan for the obsidian plugin",
    )
    .await;
    let block = section(&text, "subject_history").unwrap_or_else(|| panic!("no section:\n{text}"));
    let lines: Vec<&str> = block.lines().filter(|l| l.starts_with("- 20")).collect();
    assert!(
        lines[0].contains("session sess-plan, 4 turn(s) on it. Asked there, like this prompt: \"make a plan for a plugin that shows the notes in obsidian\". It ended: \"Step 3 of the plugin is done."),
        "{block}"
    );
    assert!(lines[0].ends_with("Turn: turn-plan-3."), "{block}");
    // The session the subject was last worked on asked nothing alike: it is
    // named with what it asked and no more.
    assert!(
        lines[1].contains(
            "session sess-vault, 3 turn(s) on it: \"show the notes of a folder in one list\"."
        ),
        "{block}"
    );
    assert_eq!(block.matches("It ended: ").count(), 1, "{block}");
    assert!(
        section(&text, "asked_before").is_none_or(|b| !b.contains("sess-plan")),
        "{text}"
    );
}

/// The prompt hook gives that page first, under the id the host gives the
/// chat; the agent's own preflight of the same prompt then says neither the
/// page nor one of its sessions again.
#[tokio::test]
async fn the_hook_gives_the_alike_session_and_the_preflight_does_not_repeat_it() {
    isolate();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("lib.rs"), "pub fn plugin() {}\n").unwrap();
    let ax = Ax::init(dir.path()).await.unwrap();
    old_work(&ax, chrono::Utc::now().timestamp_millis()).await;
    let prompt = "make a new plan for the obsidian plugin";
    let hooked = ax_mcp::tools::hook_history(&ax, prompt, "host-chat", None).await;
    let block = section(&hooked, "subject_history").unwrap_or_else(|| panic!("{hooked}"));
    assert!(
        block.contains("session sess-plan, 4 turn(s) on it. Asked there, like this prompt:"),
        "{block}"
    );
    assert!(section(&hooked, "asked_before").is_none(), "{hooked}");
    drop(ax);
    let mut engine = McpEngine::with_project_root(dir.path().to_path_buf());
    let text = preflight(&mut engine, "chat-new", prompt).await;
    assert!(section(&text, "subject_history").is_none(), "{text}");
    assert!(section(&text, "asked_before").is_none(), "{text}");
}

/// A question about a period in words ax does not know as a question about
/// work gets the work of that period, without the chat that asks: its own
/// question is no work of today, under whichever id the host recorded it.
#[tokio::test]
async fn an_open_question_about_a_period_gets_it_without_the_chat_that_asks() {
    isolate();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("lib.rs"), "pub fn work() {}\n").unwrap();
    let ax = Ax::init(dir.path()).await.unwrap();
    let now = chrono::Utc::now().timestamp_millis();
    let question = "wat heb ik vandaag allemaal uitgespookt?";
    for (session, prompt, ago) in [
        (
            "axs-one",
            "zet de export van de notities om naar een lijst per dag",
            3_000,
        ),
        (
            "axs-two",
            "de zoekbalk van de notities moet ook op labels zoeken",
            2_000,
        ),
        // The host's hook recorded the question a moment ago under its own id.
        ("host-77", question, 500),
    ] {
        ax_usage::record_turn_start(
            dir.path(),
            ax_usage::TurnStart {
                session_id: session.into(),
                turn_id: format!("trn_{session}"),
                prompt: prompt.into(),
                source: "hook".into(),
                started_at_ms: now - ago,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    }
    drop(ax);
    let mut engine = McpEngine::with_project_root(dir.path().to_path_buf());
    let text = preflight(&mut engine, "chat-ask", question).await;
    let block = text
        .split("<ax_period_history>")
        .nth(1)
        .and_then(|rest| rest.split("</ax_period_history>").next())
        .unwrap_or_else(|| panic!("no period block:\n{text}"));
    assert!(
        block.contains("zet de export van de notities om naar een lijst per dag"),
        "{block}"
    );
    assert!(
        block.contains("de zoekbalk van de notities moet ook op labels zoeken"),
        "{block}"
    );
    assert!(block.contains("2 request(s) in 2 chat(s)"), "{block}");
    assert!(!block.contains("uitgespookt"), "{block}");
    assert!(!block.contains("host-77"), "{block}");

    // A task that names a period is no question about it.
    let text = preflight(
        &mut engine,
        "chat-task",
        "maak de lijst van vandaag korter dan die van gisteren",
    )
    .await;
    assert!(!text.contains("<ax_period_history>"), "{text}");
}

/// An agent that never calls preflight gets the subject through the prompt hook.
#[tokio::test]
async fn the_prompt_hook_gives_the_subject_too() {
    isolate();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("lib.rs"), "pub fn plugin() {}\n").unwrap();
    let ax = Ax::init(dir.path()).await.unwrap();
    old_work(&ax, chrono::Utc::now().timestamp_millis()).await;
    let text = ax_mcp::tools::hook_history(&ax, "ga verder met obsidian", "host-chat", None).await;
    let block = section(&text, "subject_history").unwrap_or_else(|| panic!("no section:\n{text}"));
    assert!(
        block.contains("session sess-plan, 4 turn(s) on it"),
        "{block}"
    );
    // A finished background task names no subject.
    let notice = "Background command \"cargo test obsidian\" completed (exit code 0)";
    let text = ax_mcp::tools::hook_history(&ax, notice, "host-chat-2", None).await;
    assert!(section(&text, "subject_history").is_none(), "{text}");
}

/// One entry of a chat's transcript in the session registry: what the chat
/// import and the hooks record of every agent's chat.
async fn recorded(engine: &mut McpEngine, chat: &str, kind: &str, body: &str) {
    let out = handle_request(
        engine,
        "tools/call",
        json!({"name":"ax_durable", "arguments": {
            "action": "append", "session": chat, "kind": kind, "body": body,
        }}),
    )
    .await
    .result
    .unwrap();
    assert_eq!(out["isError"], false, "{out}");
}

/// The registry holds the chats ax kept no turn of (another agent's, an
/// imported one): a new chat gets them with the kept sessions, and a name
/// only those chats know is a subject too.
#[tokio::test]
async fn a_recorded_chat_on_the_subject_is_given_too() {
    isolate();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("lib.rs"), "pub fn plugin() {}\n").unwrap();
    let ax = Ax::init(dir.path()).await.unwrap();
    old_work(&ax, chrono::Utc::now().timestamp_millis()).await;
    drop(ax);
    let mut engine = McpEngine::with_project_root(dir.path().to_path_buf());
    recorded(
        &mut engine,
        "cur_sync",
        "user",
        "Sync the obsidian notes every hour",
    )
    .await;
    recorded(
        &mut engine,
        "cur_sync",
        "assistant",
        "The sync runs every hour. Open: a note that is renamed is copied twice.",
    )
    .await;
    for request in [
        "Make the label_printer print the price in two sizes",
        "The label_printer must also print the shelf code",
        "Why does label_printer skip the last line?",
    ] {
        recorded(&mut engine, "cur_labels", "user", request).await;
        recorded(
            &mut engine,
            "cur_labels",
            "assistant",
            "Done. Open: the small size cuts off prices above 999.",
        )
        .await;
    }

    let text = preflight(
        &mut engine,
        "chat-new",
        "er zit nog een fout in obsidian, zoek uit wat er mis is",
    )
    .await;
    let block = section(&text, "subject_history").unwrap_or_else(|| panic!("no section:\n{text}"));
    assert!(
        block.contains(
            "from every kept turn and recorded chat: 8 turn(s) in 3 session(s) that worked on it"
        ),
        "{block}"
    );
    assert!(block.contains("chat cur_sync, 1 turn(s) on it"), "{block}");
    assert!(
        block.contains("Asked: \"Sync the obsidian notes every hour\""),
        "{block}"
    );
    assert!(
        block.contains("a note that is renamed is copied twice."),
        "{block}"
    );
    assert!(
        block.contains("A session or a chat: ax_history fromSession=<id>."),
        "{block}"
    );

    // No kept turn holds this name: the chats know it. The host's hook has
    // recorded this very prompt a moment ago under the host's own id: that
    // is this chat, not earlier work.
    recorded(
        &mut engine,
        "cur_host-chat-0001",
        "user",
        "ga verder met label_printer",
    )
    .await;
    let text = preflight(&mut engine, "chat-labels", "ga verder met label_printer").await;
    let block = section(&text, "subject_history").unwrap_or_else(|| panic!("no section:\n{text}"));
    assert!(!block.contains("cur_host-chat-0001"), "{block}");
    assert!(
        block.contains("Earlier work on \"label printer\", from every kept turn and recorded chat: 3 turn(s) in 1 session(s)"),
        "{block}"
    );
    assert!(
        block.contains("chat cur_labels, 3 turn(s) on it"),
        "{block}"
    );
    // The chat that asks does not get itself.
    let text = preflight(&mut engine, "cur_labels", "ga verder met label_printer").await;
    assert!(section(&text, "subject_history").is_none(), "{text}");

    // A name most kept turns hold is no subject, also when few chats hold it:
    // the kept turns have judged it.
    for request in [
        "Why is ax-admin slow to start?",
        "Make ax-admin start faster",
        "Does ax-admin cache the page?",
    ] {
        recorded(&mut engine, "cur_admin", "user", request).await;
        recorded(
            &mut engine,
            "cur_admin",
            "assistant",
            "See crates/ax-admin/src/server.rs.",
        )
        .await;
    }
    let text = preflight(&mut engine, "chat-admin", "er zit een fout in ax-admin").await;
    assert!(section(&text, "subject_history").is_none(), "{text}");
}

#[tokio::test]
async fn a_month_ago_is_answered_with_every_day_of_that_month() {
    isolate();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("lib.rs"), "pub fn work() {}\n").unwrap();
    let ax = Ax::init(dir.path()).await.unwrap();
    // Fifteen days of last month, three chats a day with long requests: far
    // more than the block holds as a list of every request.
    let today = chrono::Local::now().date_naive();
    let first = today
        .with_day(1)
        .unwrap()
        .pred_opt()
        .unwrap()
        .with_day(1)
        .unwrap();
    let mut days = Vec::new();
    for d in 0..15u32 {
        let day = first + chrono::Duration::days(d as i64);
        let noon = chrono::Local
            .from_local_datetime(&day.and_hms_opt(12, 0, 0).unwrap())
            .earliest()
            .unwrap()
            .timestamp_millis();
        days.push(day.format("%Y-%m-%d").to_string());
        for chat in 0..3 {
            for turn in 0..(if chat == 0 { 6 } else { 2 }) {
                ax_usage::record_turn_start(
                    dir.path(),
                    ax_usage::TurnStart {
                        session_id: format!("axs-{d:02}-{chat}"),
                        turn_id: format!("trn_{d:02}_{chat}_{turn}"),
                        prompt: format!(
                            "day {d} chat {chat}: work the export of the notes out further and check after that whether every test still passes, step {turn}"
                        ),
                        source: "hook".into(),
                        started_at_ms: noon + (chat * 600_000 + turn * 60_000) as i64,
                        ..Default::default()
                    },
                )
                .await
                .unwrap();
            }
        }
    }
    drop(ax);
    let mut engine = McpEngine::with_project_root(dir.path().to_path_buf());
    for question in [
        "wat heb ik een maand geleden gedaan?",
        &format!(
            "waar was ik in {} mee bezig?",
            first.format("%B").to_string().to_lowercase()
        ),
    ] {
        let text = preflight(&mut engine, &format!("chat-{}", question.len()), question).await;
        let block = text
            .split("<ax_period_history>")
            .nth(1)
            .and_then(|rest| rest.split("</ax_period_history>").next())
            .unwrap_or_else(|| panic!("no period block for {question:?}:\n{text}"));
        assert!(
            block.contains(&format!("Work from {} – ", days[0])),
            "{block}"
        );
        assert!(
            block.contains("150 request(s) in 45 chat(s) on 15 day(s)"),
            "{block}"
        );
        for day in &days {
            assert!(
                block.contains(&format!("## {day}")),
                "{day} is missing for {question:?}:\n{block}"
            );
        }
        // The chat that asked most on a day, by its id.
        assert!(block.contains("- 6×, chat axs-00-0"), "{block}");
        assert!(block.chars().count() <= 4_600, "{}", block.chars().count());
    }
}

/// A month too busy to list by day is given by week, from the requests
/// alone, and each week says which of its days had work: every day of the
/// month is named.
#[tokio::test]
async fn a_busy_month_names_every_day_with_work() {
    isolate();
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("src/lib.rs"), "pub fn run() {}\n").unwrap();
    let ax = Ax::init(dir.path()).await.unwrap();
    let today = chrono::Local::now().date_naive();
    let first = today
        .with_day(1)
        .unwrap()
        .pred_opt()
        .unwrap()
        .with_day(1)
        .unwrap();
    // Twenty-eight days, two chats a day, seven requests each.
    for d in 0..28u32 {
        let day = first + chrono::Duration::days(d as i64);
        let noon = chrono::Local
            .from_local_datetime(&day.and_hms_opt(12, 0, 0).unwrap())
            .earliest()
            .unwrap()
            .timestamp_millis();
        for chat in 0..2 {
            for turn in 0..7 {
                ax_usage::record_turn_start(
                    dir.path(),
                    ax_usage::TurnStart {
                        session_id: format!("axs-{d:02}-{chat}"),
                        turn_id: format!("trn_{d:02}_{chat}_{turn}"),
                        prompt: format!(
                            "day {d} chat {chat}: make the stock list sort, step {turn}"
                        ),
                        source: "hook".into(),
                        started_at_ms: noon + (chat * 600_000 + turn * 60_000) as i64,
                        ..Default::default()
                    },
                )
                .await
                .unwrap();
            }
        }
    }
    drop(ax);
    let mut engine = McpEngine::with_project_root(dir.path().to_path_buf());
    let text = preflight(
        &mut engine,
        "chat-busy",
        "wat heb ik een maand geleden gedaan?",
    )
    .await;
    let block = text
        .split("<ax_period_history>")
        .nth(1)
        .and_then(|rest| rest.split("</ax_period_history>").next())
        .unwrap_or_else(|| panic!("no period block:\n{text}"));
    assert!(
        block.contains("392 request(s) in 56 chat(s) on 28 day(s)"),
        "{block}"
    );
    let weeks = block
        .lines()
        .filter(|l| l.starts_with("## week of "))
        .count();
    assert!((4..=5).contains(&weeks), "{block}");
    let mut named: Vec<u32> = block
        .lines()
        .filter_map(|l| l.strip_prefix("Days with work: "))
        .flat_map(|list| {
            list.split(", ")
                .filter_map(|n| n.parse::<u32>().ok())
                .collect::<Vec<_>>()
        })
        .collect();
    named.sort_unstable();
    assert_eq!(named, (1..=28).collect::<Vec<u32>>(), "{block}");
    assert!(block.chars().count() <= 4_600, "{}", block.chars().count());
}
