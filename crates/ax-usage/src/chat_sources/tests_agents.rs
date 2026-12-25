//! The importers of the agents `ax install` connects beside the first seven:
//! opencode, Antigravity, Kiro, Continue, Zed, Hermes and JetBrains AI
//! Assistant. Every history here is invented.

use std::path::{Path, PathBuf};

use base64::Engine as _;

use super::*;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/chat_sources");

/// Text that is in the fixtures but never conversation text.
const NOT_CHAT: &[&str] = &[
    "SECRET_TOOL_INPUT",
    "TOOL_RESULT_TEXT",
    "THINKING_TEXT",
    "SUBAGENT_PROMPT",
    "SUMMARY_TEXT",
    "BASE_INSTRUCTIONS_TEXT",
    "ENVIRONMENT_TEXT",
    "REASONING_TEXT",
    "TOOL_OUTPUT_TEXT",
    "STATUS_TEXT",
    "CHECKPOINT_TEXT",
    "Rewound",
];

fn fixture(name: &str) -> String {
    std::fs::read_to_string(Path::new(FIXTURES).join(name)).unwrap()
}

/// A real path as an agent writes it down. Windows puts `\\?\` in front of
/// one, and no agent does.
fn as_written(path: &Path) -> PathBuf {
    let text = path.display().to_string();
    PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text))
}

/// A fixture with the project at `root` where it says `/work/app`, written as
/// each place asks: a `file://` address with forward slashes, a JSON string
/// with its backslashes doubled, SQL text and an XML value as they are.
fn fixture_at(name: &str, root: &str) -> String {
    let slashed = root.replace('\\', "/");
    let address = if slashed.starts_with('/') {
        format!("file://{slashed}")
    } else {
        format!("file:///{slashed}")
    };
    let quoted = if name.ends_with(".json") || name.ends_with(".jsonl") {
        serde_json::to_string(root).unwrap()
    } else {
        format!("\"{root}\"")
    };
    let text = fixture(name)
        .replace("file:///work/app", &address)
        .replace("'/work/app'", &format!("'{}'", root.replace('\'', "''")))
        .replace("\"/work/app\"", &quoted);
    assert!(
        !text.contains("/work/app"),
        "{name} names the project in a place this does not know"
    );
    text
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A plain SQLite file at `path`, as an agent keeps it, filled from `sql`.
async fn database(path: &Path, sql: &str) -> SqlitePool {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            sqlx::sqlite::SqliteConnectOptions::new()
                .filename(path)
                .create_if_missing(true)
                .journal_mode(sqlx::sqlite::SqliteJournalMode::Delete),
        )
        .await
        .unwrap();
    for statement in sql.split(";\n") {
        if !statement.trim().is_empty() {
            sqlx::query(sqlx::AssertSqlSafe(statement.to_string()))
                .execute(&pool)
                .await
                .unwrap();
        }
    }
    pool
}

fn no_leak(turns: &[ChatTurn]) {
    for turn in turns {
        for marker in NOT_CHAT {
            assert!(!turn.prompt.contains(marker), "{marker} in {turn:?}");
            assert!(!turn.answer.contains(marker), "{marker} in {turn:?}");
        }
    }
}

fn said(turns: &[ChatTurn]) -> Vec<(&str, &str)> {
    turns
        .iter()
        .map(|t| (t.prompt.as_str(), t.answer.as_str()))
        .collect()
}

const ZED_THREADS: &str = "CREATE TABLE threads (id TEXT PRIMARY KEY, summary TEXT NOT NULL, \
     updated_at TEXT NOT NULL, data_type TEXT NOT NULL, data BLOB NOT NULL, parent_id TEXT, \
     folder_paths TEXT, folder_paths_order TEXT, created_at TEXT)";

/// A thread as Zed writes it today, in the project at `folder`.
fn zed_thread(folder: &str) -> String {
    serde_json::json!({
        "version": "0.3.0",
        "title": "Fix the pagination offset",
        "updated_at": "2026-12-07T10:15:07Z",
        "initial_project_snapshot": {"worktree_snapshots": [{"worktree_path": folder}]},
        "messages": [
            {"User": {"id": "usr-1", "content": [
                {"Text": "Why does page 2 repeat the last row of page 1?"},
                {"Mention": {"uri": {"Selection": {"abs_path": "/x/page.rs"}}, "content": "ENVIRONMENT_TEXT"}},
                {"Image": {"source": "x"}}
            ]}},
            {"Agent": {"content": [
                {"Thinking": {"text": "THINKING_TEXT", "signature": null}},
                {"Text": "The offset is computed from page instead of page-1."},
                {"ToolUse": {"id": "tool-1", "name": "terminal", "input": {"command": "SECRET_TOOL_INPUT"}}}
            ], "tool_results": {"tool-1": {"tool_use_id": "tool-1", "tool_name": "terminal",
                "is_error": false, "content": {"Text": "TOOL_RESULT_TEXT"}, "output": "TOOL_OUTPUT_TEXT"}},
              "reasoning_details": null}},
            "Resume",
            {"Compaction": {"Summary": "SUMMARY_TEXT"}},
            {"User": {"id": "usr-2", "content": [{"Text": "Add a test for it"}]}},
            {"Agent": {"content": [{"Text": "Added second_page_starts_after_first."}], "tool_results": {}}}
        ]
    })
    .to_string()
}

async fn zed_insert(pool: &SqlitePool, id: &str, parent: Option<&str>, folder: &str, doc: &str) {
    sqlx::query("INSERT INTO threads VALUES (?, ?, ?, 'zstd', ?, ?, ?, '0', ?)")
        .bind(id)
        .bind("Fix the pagination offset")
        .bind("2026-12-07T10:15:07+00:00")
        .bind(zstd::stream::encode_all(doc.as_bytes(), 3).unwrap())
        .bind(parent)
        .bind(folder)
        .bind("2026-12-07T10:15:00+00:00")
        .execute(pool)
        .await
        .unwrap();
}

/// The task file of a JetBrains agent chat: a header, then one base64 line per event.
fn jetbrains_events() -> String {
    let engine = base64::engine::general_purpose::STANDARD;
    let mut out = String::from("AUI_EVENTS_V1\n");
    for line in fixture("jetbrains_events.jsonl").lines() {
        out.push_str(&engine.encode(line));
        out.push('\n');
    }
    out
}

struct World {
    _dir: tempfile::TempDir,
    home: SourceHome,
    root: PathBuf,
    pool: SqlitePool,
}

impl World {
    async fn import(&self, vendors: Vec<Vendor>) -> ChatImportReport {
        let root = self.root.clone();
        let place = move |dir: &Path| {
            if dir.starts_with(&root) {
                (root.clone(), Some(dir.display().to_string()))
            } else {
                (dir.to_path_buf(), None)
            }
        };
        import_chats_into(
            &self.pool,
            &self.home,
            &ImportOptions {
                vendors,
                ..ImportOptions::default()
            },
            &place,
        )
        .await
        .unwrap()
    }

    fn opencode_db(&self) -> PathBuf {
        self.home.xdg_data.join("opencode/opencode.db")
    }

    fn hermes_db(&self) -> PathBuf {
        self.home.home.join(".hermes/state.db")
    }

    fn zed_db(&self) -> PathBuf {
        zed::roots(&self.home).remove(0)
    }
}

const NEW_VENDORS: [Vendor; 7] = [
    Vendor::Opencode,
    Vendor::Antigravity,
    Vendor::Kiro,
    Vendor::Continue,
    Vendor::Zed,
    Vendor::Hermes,
    Vendor::Jetbrains,
];

/// A home folder with a chat of each of the seven agents, all in the project `repo`.
async fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let base = as_written(&dir.path().canonicalize().unwrap());
    let root = base.join("repo");
    std::fs::create_dir_all(root.join(".ax")).unwrap();
    let home = SourceHome::at(&base.join("home"));
    let root_text = root.display().to_string();
    let at_root = |name: &str| fixture_at(name, &root_text);
    let pool = crate::store::open_pool_at(&base.join("usage.db"))
        .await
        .unwrap();
    let w = World {
        _dir: dir,
        home,
        root,
        pool,
    };
    let h = &w.home.home;

    database(&w.opencode_db(), &at_root("opencode_v2.sql"))
        .await
        .close()
        .await;
    // Never read: opencode's sign-in file beside the chats.
    write(
        &w.home.xdg_data.join("opencode/auth.json"),
        r#"{"anthropic":{"key":"sk-test"}}"#,
    );

    let agy = h.join(".gemini/antigravity");
    let logs = |id: &str| agy.join(format!("brain/{id}/.system_generated/logs"));
    write(
        &logs("agy-1").join("transcript.jsonl"),
        &at_root("antigravity.jsonl"),
    );
    write(
        &logs("agy-1").join("transcript_full.jsonl"),
        &at_root("antigravity_full.jsonl"),
    );
    write(
        &logs("agy-sub").join("transcript.jsonl"),
        r#"{"step_index":0,"source":"USER_EXPLICIT","type":"USER_INPUT","created_at":"2026-12-05T09:16:00Z","content":"SUBAGENT_PROMPT read the parser"}"#,
    );
    write(
        &agy.join("brain/agy-1/.system_generated/subagents/agy-sub.json"),
        r#"{"conversationId":"agy-sub","subagentDescriptor":{"typeName":"research"}}"#,
    );
    write(
        &agy.join("cache/conversation_metadata.json"),
        &at_root("antigravity_metadata.json"),
    );
    database(
        &agy.join("conversation_summaries.db"),
        "CREATE TABLE conversation_summaries(conversation_id text primary key, title text);\n\
         INSERT INTO conversation_summaries VALUES('agy-1', 'Importer empty-line handling')",
    )
    .await
    .close()
    .await;

    let kiro = h.join(".kiro/sessions");
    write(
        &kiro.join("cli/kiro-cli-1.jsonl"),
        &fixture("kiro_cli.jsonl"),
    );
    write(&kiro.join("cli/kiro-cli-1.json"), &at_root("kiro_cli.json"));
    write(
        &kiro.join("cli/kiro-cli-sub.jsonl"),
        r#"{"version":"v1","kind":"Prompt","data":{"message_id":"p","content":[{"kind":"text","data":"SUBAGENT_PROMPT"}]}}"#,
    );
    write(
        &kiro.join("cli/kiro-cli-sub.json"),
        r#"{"session_id":"kiro-cli-sub","parent_session_id":"kiro-cli-1"}"#,
    );
    write(
        &kiro.join("w-app/sess_kiro-ide-1/messages.jsonl"),
        &fixture("kiro_ide.jsonl"),
    );
    write(
        &kiro.join("w-app/sess_kiro-ide-1/session.json"),
        &at_root("kiro_ide_session.json"),
    );
    database(
        &w.home.local_data.join("kiro-cli/data.sqlite3"),
        &at_root("kiro_db.sql"),
    )
    .await
    .close()
    .await;

    let cont = h.join(".continue");
    write(
        &cont.join("sessions/cont-1.json"),
        &at_root("continue.json"),
    );
    write(
        &cont.join("sessions/sessions.json"),
        &at_root("continue_sessions.json"),
    );
    // Never read: Continue's settings, where model keys are.
    write(&cont.join("config.json"), r#"{"apiKey":"sk-test"}"#);

    let threads = database(&w.zed_db(), ZED_THREADS).await;
    zed_insert(&threads, "zed-1", None, &root_text, &zed_thread(&root_text)).await;
    let sub = r#"{"version":"0.3.0","messages":[{"User":{"id":"u","content":[{"Text":"SUBAGENT_PROMPT"}]}}]}"#;
    zed_insert(&threads, "zed-sub", Some("zed-1"), &root_text, sub).await;
    threads.close().await;

    database(&w.hermes_db(), &at_root("hermes.sql"))
        .await
        .close()
        .await;
    write(&h.join(".hermes/.env"), "OPENROUTER_API_KEY=sk-test");

    let ide = w.home.app_data.join("JetBrains/GoLand2026.1");
    write(
        &ide.join("workspace/3aB9cD2eF7gH1jK5mN8pQ4rS6tU.xml"),
        &fixture("jetbrains_workspace.xml"),
    );
    write(
        &ide.join("workspace/9zZ-no-chats.xml"),
        r#"<project version="4"><component name="Other"/></project>"#,
    );
    write(
        &ide.join("options/recentProjects.xml"),
        &at_root("jetbrains_recent_projects.xml"),
    );
    write(
        &ide.join("aia-task-history/jb-agent-1.events"),
        &jetbrains_events(),
    );
    write(
        &ide.join("aia-task-history/jb-codex-1.agentsession"),
        "acp.registry.codex-acp:0199-codex-1",
    );
    w
}

#[tokio::test]
async fn every_connected_agent_is_imported_once_into_its_project() {
    let w = world().await;
    let first = w.import(Vendor::supported_all()).await;
    let turns = |r: &ChatImportReport, v: &str| {
        r.vendors
            .iter()
            .find(|x| x.vendor == v)
            .map(|x| x.new_turns)
            .unwrap()
    };
    assert_eq!(turns(&first, "opencode"), 2, "{first:?}");
    assert_eq!(turns(&first, "antigravity"), 2, "{first:?}");
    assert_eq!(turns(&first, "kiro"), 5, "{first:?}");
    assert_eq!(turns(&first, "continue"), 2, "{first:?}");
    assert_eq!(turns(&first, "zed"), 2, "{first:?}");
    assert_eq!(turns(&first, "hermes"), 3, "{first:?}");
    assert_eq!(turns(&first, "jetbrains"), 2, "{first:?}");
    assert_eq!(first.new_turns, 18, "{first:?}");
    assert!(
        first.vendors.iter().all(|v| v.unassigned_sessions == 0),
        "every chat names the project it ran in: {first:?}"
    );

    // Subagent chats, a schedule's runs and a chat Codex keeps itself are not there.
    let sessions: Vec<String> =
        sqlx::query_scalar("SELECT DISTINCT session_id FROM ax_session_turn ORDER BY 1")
            .fetch_all(&w.pool)
            .await
            .unwrap();
    assert_eq!(
        sessions,
        [
            "agy_agy-1",
            "cont_cont-1",
            "her_20261203_101500_ab12cd",
            "her_20261203_120000_branch",
            "jb_jb-agent-1",
            "jb_jb-chat-1",
            "kiro_kiro-cli-1",
            "kiro_kiro-db-1",
            "kiro_sess_kiro-ide-1",
            "oc_ses_two1",
            "zed_zed-1",
        ]
    );
    let rows: Vec<(String, String, String, Option<String>)> = sqlx::query_as(
        "SELECT s.session_id, s.agent, t.source, s.title FROM ax_session s
         JOIN ax_session_turn t USING (project_id, session_id)
         GROUP BY s.session_id ORDER BY s.session_id",
    )
    .fetch_all(&w.pool)
    .await
    .unwrap();
    let row = |id: &str| rows.iter().find(|r| r.0 == id).unwrap();
    assert_eq!(row("oc_ses_two1").1, "opencode");
    assert_eq!(row("oc_ses_two1").2, "import:opencode");
    assert_eq!(
        row("oc_ses_two1").3.as_deref(),
        Some("Paginate the orders page")
    );
    assert_eq!(
        row("agy_agy-1").3.as_deref(),
        Some("Importer empty-line handling")
    );
    assert_eq!(
        row("kiro_sess_kiro-ide-1").3.as_deref(),
        Some("Retry the upload")
    );
    assert_eq!(row("cont_cont-1").3.as_deref(), Some("Find the slow query"));
    assert_eq!(
        row("zed_zed-1").3.as_deref(),
        Some("Fix the pagination offset")
    );
    assert_eq!(
        row("her_20261203_101500_ab12cd").3.as_deref(),
        Some("Ledger import skips a row")
    );
    assert_eq!(
        row("jb_jb-agent-1").3.as_deref(),
        Some("Ledger import drops a row")
    );
    assert_eq!(row("jb_jb-agent-1").1, "jetbrains");

    // Nothing but what was said is kept, and no sign-in file was opened.
    let bodies: Vec<String> = sqlx::query_scalar(
        "SELECT body FROM ax_durable_entry
         UNION ALL SELECT prompt_summary FROM ax_session_turn
         UNION ALL SELECT COALESCE(title, '') FROM ax_session",
    )
    .fetch_all(&w.pool)
    .await
    .unwrap();
    assert!(bodies.len() >= 18, "{bodies:?}");
    for body in &bodies {
        for marker in NOT_CHAT {
            assert!(!body.contains(marker), "{marker} in {body}");
        }
        assert!(!body.contains("sk-test"), "{body}");
    }

    let again = w.import(Vendor::supported_all()).await;
    assert_eq!(again.new_turns, 0, "{again:?}");
    assert_eq!(again.already_indexed, 18, "{again:?}");
    assert_eq!(w.count().await, 18);
}

impl World {
    async fn count(&self) -> i64 {
        sqlx::query_scalar("SELECT COUNT(*) FROM ax_session_turn")
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }
}

#[test]
fn the_seven_agents_are_vendors_with_a_name_a_prefix_and_an_agent() {
    assert_eq!(Vendor::ALL.len(), 14);
    for vendor in NEW_VENDORS {
        assert!(vendor.supported(), "{vendor:?}");
        assert_eq!(Vendor::parse(vendor.name()), Some(vendor));
        assert!(vendor.session_prefix().ends_with('_'), "{vendor:?}");
    }
    let prefixes: std::collections::HashSet<&str> =
        Vendor::ALL.iter().map(|v| v.session_prefix()).collect();
    assert_eq!(prefixes.len(), 14, "no two vendors share a prefix");
    assert_eq!(
        parse_vendors(Some("opencode, zed,jetbrains")).unwrap(),
        [Vendor::Opencode, Vendor::Zed, Vendor::Jetbrains]
    );
    assert!(parse_vendors(Some("windsurf")).is_err());
}

#[tokio::test]
async fn an_opencode_1_store_gives_the_text_parts_of_each_message() {
    let w = world().await;
    std::fs::remove_file(w.opencode_db()).unwrap();
    database(&w.opencode_db(), &fixture("opencode_v1.sql"))
        .await
        .close()
        .await;
    let found = scan(Vendor::Opencode, &w.home, None).await.unwrap();
    let ids: Vec<&str> = found.iter().map(|s| s.external_id.as_str()).collect();
    assert_eq!(
        ids,
        ["ses_new1", "ses_old1"],
        "the subagent's chat is left out"
    );
    assert_eq!(found[0].title, None, "a placeholder is no title");
    assert_eq!(found[1].title.as_deref(), Some("Cache test fails on CI"));
    assert_eq!(found[1].cwd.as_deref(), Some("/work/app"));
    let turns = read(Vendor::Opencode, &found[1]).await.unwrap().turns;
    assert_eq!(
        said(&turns),
        [(
            "Why does the cache test fail on CI?",
            "The TTL is read before the clock is mocked.\n\nMocking the clock first fixes it."
        )]
    );
    assert_eq!(turns[0].turn_key, "msg_a1");
    assert_eq!(turns[0].at_ms, 1_796_119_201_000);
    no_leak(&turns);
    assert!(read(Vendor::Opencode, &found[0])
        .await
        .unwrap()
        .turns
        .is_empty());
}

#[tokio::test]
async fn an_upgraded_opencode_store_is_read_from_the_newer_tables() {
    let w = world().await;
    std::fs::remove_file(w.opencode_db()).unwrap();
    // The upgrade copies a chat into the new tables and leaves the old ones.
    let sql = format!(
        "{};\n{};\n{}",
        fixture("opencode_v1.sql").trim().trim_end_matches(';'),
        fixture("opencode_v2.sql").trim().trim_end_matches(';'),
        "INSERT INTO session_v2 VALUES('ses_old1','prj_1',NULL,'old','/work/app','Cache test fails on CI','2.4.2',1796119200000,1796119260000)"
    );
    database(&w.opencode_db(), &sql).await.close().await;
    let found = scan(Vendor::Opencode, &w.home, None).await.unwrap();
    let ids: Vec<&str> = found.iter().map(|s| s.external_id.as_str()).collect();
    assert_eq!(ids, ["ses_old1", "ses_two1", "ses_new1"], "each chat once");
    let new = read(Vendor::Opencode, &found[1]).await.unwrap().turns;
    assert_eq!(
        said(&new),
        [
            ("Paginate the orders page", "It pages by offset now."),
            (
                "Use a cursor instead of an offset",
                "The page takes a cursor now.\n\nThe tests pass."
            ),
        ]
    );
    assert_eq!(new[1].turn_key, "msg_t5");
    no_leak(&new);
    // A chat with no messages in the new tables is still read from the old ones.
    let old = read(Vendor::Opencode, &found[0]).await.unwrap().turns;
    assert_eq!(old.len(), 1);
    assert_eq!(old[0].prompt, "Why does the cache test fail on CI?");
}

#[test]
fn an_antigravity_transcript_keeps_requests_and_the_agents_own_words() {
    let full = fixture("antigravity_full.jsonl");
    let whole = |wanted: &std::collections::HashSet<(i64, String)>| {
        assert_eq!(wanted.len(), 1, "only the cut step is asked for");
        full.lines()
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .filter_map(|s| {
                let key = (s["step_index"].as_i64()?, s["type"].as_str()?.to_string());
                wanted
                    .contains(&key)
                    .then(|| (key, s["content"].as_str().unwrap().to_string()))
            })
            .collect()
    };
    let turns = antigravity::parse_transcript(&fixture("antigravity.jsonl"), &whole);
    assert_eq!(
        said(&turns),
        [
            (
                "Why does the importer skip empty lines?",
                "Empty lines are dropped by the trim that runs before read_line."
            ),
            ("Keep them instead", "Empty lines are kept now."),
        ],
        "a plan approval is no request"
    );
    assert_eq!(turns[0].turn_key, "s0");
    assert_eq!(turns[1].turn_key, "s6");
    assert_eq!(turns[0].at_ms, rfc3339_ms("2026-12-05T09:15:00Z").unwrap());
    assert_eq!(turns[0].end_ms, rfc3339_ms("2026-12-05T09:15:09Z").unwrap());
    no_leak(&turns);

    // Without the full log the cut text stays.
    let none = |_: &std::collections::HashSet<(i64, String)>| std::collections::HashMap::new();
    let cut = antigravity::parse_transcript(&fixture("antigravity.jsonl"), &none);
    assert!(cut[0].answer.contains("<truncated 31 bytes>"), "{cut:?}");
}

#[test]
fn a_kiro_cli_answer_written_in_pieces_is_one_answer() {
    let turns = kiro::parse_cli(&fixture("kiro_cli.jsonl"));
    assert_eq!(
        said(&turns),
        [
            (
                "Why does the importer skip empty lines?",
                "Empty lines are dropped by the trim in read_line."
            ),
            ("Keep them instead", "Empty lines are kept now."),
        ]
    );
    assert_eq!(turns[0].turn_key, "p-1");
    assert_eq!(turns[0].at_ms, 1_796_378_400_250);
    assert_eq!(turns[1].at_ms, 1_796_378_460_000);
    no_leak(&turns);
}

#[test]
fn a_kiro_ide_chat_leaves_reasoning_tools_and_the_system_prompt_out() {
    let turns = kiro::parse_messages(&fixture("kiro_ide.jsonl"));
    assert_eq!(
        said(&turns),
        [
            (
                "Add a retry to the upload",
                "The upload retries three times."
            ),
            ("Make it five", "Five retries now."),
        ]
    );
    assert_eq!(turns[0].turn_key, "u-1");
    assert_eq!(turns[0].end_ms, rfc3339_ms("2026-12-04T11:00:09Z").unwrap());
    no_leak(&turns);
}

#[tokio::test]
async fn a_kiro_chat_without_a_window_is_read_from_its_row() {
    let w = world().await;
    let found = scan(Vendor::Kiro, &w.home, None).await.unwrap();
    let ids: Vec<&str> = found.iter().map(|s| s.external_id.as_str()).collect();
    assert_eq!(
        ids,
        ["kiro-cli-1", "sess_kiro-ide-1", "kiro-db-1", "kiro-db-2"],
        "the subagent's chat is left out: {found:?}"
    );
    let turns = read(Vendor::Kiro, &found[2]).await.unwrap().turns;
    assert_eq!(
        said(&turns),
        [(
            "List the open TODOs",
            "Searching the tree.\n\nThere are three TODOs."
        )]
    );
    assert_eq!(turns[0].at_ms, rfc3339_ms("2026-12-04T12:00:00Z").unwrap());
    no_leak(&turns);
    // A row that is not JSON is an empty chat, not an error.
    assert!(read(Vendor::Kiro, &found[3])
        .await
        .unwrap()
        .turns
        .is_empty());
}

#[test]
fn a_continue_chat_is_spread_from_its_start_and_never_past_its_last_change() {
    let start = rfc3339_ms("2026-12-06T10:15:00Z").unwrap();
    let data = continue_dev::parse_session(&fixture("continue.json"), start, start + 3_600_000);
    assert_eq!(data.title.as_deref(), Some("Find the slow query"));
    assert_eq!(data.cwd.as_deref(), Some("/work/app"));
    assert_eq!(
        said(&data.turns),
        [
            (
                "Which query makes the orders page slow?",
                "Checking the handler first.\n\nThe N+1 is in list_orders."
            ),
            ("Fix it with a join", "It is one query with a join now."),
        ]
    );
    // The second message of the history, a second after the start.
    assert_eq!(data.turns[0].at_ms, start + 1000);
    assert_eq!(data.turns[1].at_ms, start + 6000);
    no_leak(&data.turns);

    // A copied chat has a new start and an old last change: no turn is after it.
    let close = continue_dev::parse_session(&fixture("continue.json"), start, start + 700);
    assert!(
        close.turns.iter().all(|t| t.end_ms <= start + 700),
        "{close:?}"
    );
    assert!(close.turns[0].at_ms < close.turns[1].at_ms);

    let untitled = r#"{"title":"New Session","history":[]}"#;
    assert_eq!(continue_dev::parse_session(untitled, 0, 0).title, None);
}

#[tokio::test]
async fn a_continue_chat_takes_its_start_from_the_list() {
    let w = world().await;
    let found = scan(Vendor::Continue, &w.home, None).await.unwrap();
    assert_eq!(
        found.len(),
        1,
        "sessions.json is the list, not a chat: {found:?}"
    );
    let data = read(Vendor::Continue, &found[0]).await.unwrap();
    let start = rfc3339_ms("2026-12-06T10:15:00Z").unwrap();
    assert_eq!(data.turns[0].at_ms, start + 1000);
    // The address has forward slashes on every system: the folders are compared.
    assert_eq!(data.cwd.as_deref().map(Path::new), Some(w.root.as_path()));
}

#[test]
fn a_windows_folder_goes_into_each_fixture_in_a_form_that_reads_back() {
    let root = r"C:\Users\dev\src\app";
    for name in [
        "antigravity_metadata.json",
        "kiro_cli.json",
        "kiro_ide_session.json",
        "continue.json",
        "continue_sessions.json",
    ] {
        let text = fixture_at(name, root);
        serde_json::from_str::<serde_json::Value>(&text).unwrap_or_else(|e| panic!("{name}: {e}"));
    }
    for line in fixture_at("antigravity.jsonl", root).lines() {
        serde_json::from_str::<serde_json::Value>(line).unwrap_or_else(|e| panic!("{line}: {e}"));
    }
    let kiro: serde_json::Value = serde_json::from_str(&fixture_at("kiro_cli.json", root)).unwrap();
    assert_eq!(kiro["cwd"], root);
    let cont: serde_json::Value = serde_json::from_str(&fixture_at("continue.json", root)).unwrap();
    assert_eq!(cont["workspaceDirectory"], "file:///C:/Users/dev/src/app");
    assert_eq!(
        folder_of("file:///C:/Users/dev/src/app").as_deref(),
        Some("C:/Users/dev/src/app")
    );
    assert!(fixture_at("hermes.sql", root).contains(r"'C:\Users\dev\src\app'"));
    assert!(
        fixture_at("jetbrains_recent_projects.xml", root).contains(r#"key="C:\Users\dev\src\app""#)
    );
    // A folder of Linux or macOS goes in as it did.
    assert_eq!(
        fixture_at("continue.json", "/tmp/x/repo"),
        fixture("continue.json").replace("/work/app", "/tmp/x/repo")
    );
}

#[tokio::test]
async fn a_zed_store_of_an_older_version_is_read_too() {
    let w = world().await;
    std::fs::remove_file(w.zed_db()).unwrap();
    // The first five columns only, and a thread in the older shape kept as JSON.
    let pool = database(
        &w.zed_db(),
        "CREATE TABLE threads (id TEXT PRIMARY KEY, summary TEXT NOT NULL, \
         updated_at TEXT NOT NULL, data_type TEXT NOT NULL, data BLOB NOT NULL)",
    )
    .await;
    let old = r#"{"version":"0.2.0","summary":"Old thread","updated_at":"2026-11-10T08:00:02Z",
        "initial_project_snapshot":{"worktree_snapshots":[{"worktree_path":"/work/app"}]},
        "messages":[{"id":1,"role":"system","segments":[{"type":"text","text":"BASE_INSTRUCTIONS_TEXT"}]},
        {"id":2,"role":"user","segments":[{"type":"text","text":"Does the old shape load?"}]},
        {"id":3,"role":"assistant","segments":[{"type":"thinking","text":"THINKING_TEXT"},{"type":"text","text":"Yes."}]}]}"#;
    sqlx::query("INSERT INTO threads VALUES ('old-1', '', '2026-11-10T08:00:02+00:00', 'json', ?)")
        .bind(old.as_bytes())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO threads VALUES ('odd-1', 'x', '2026-11-10T08:00:02+00:00', 'lz4', x'00')",
    )
    .execute(&pool)
    .await
    .unwrap();
    pool.close().await;
    let found = scan(Vendor::Zed, &w.home, None).await.unwrap();
    assert_eq!(found.len(), 2);
    let data = read(Vendor::Zed, &found[1]).await.unwrap();
    assert_eq!(said(&data.turns), [("Does the old shape load?", "Yes.")]);
    assert_eq!(data.turns[0].turn_key, "m2");
    assert_eq!(data.title.as_deref(), Some("Old thread"));
    assert_eq!(data.cwd.as_deref(), Some("/work/app"));
    no_leak(&data.turns);
    assert!(
        read(Vendor::Zed, &found[0]).await.is_err(),
        "a thread packed another way is reported, not guessed at"
    );
}

#[test]
fn a_zed_thread_keeps_text_blocks_only() {
    let start = rfc3339_ms("2026-12-07T10:15:00Z").unwrap();
    let data = zed::parse_thread(&zed_thread("/work/app"), start, start + 7000);
    assert_eq!(
        said(&data.turns),
        [
            (
                "Why does page 2 repeat the last row of page 1?",
                "The offset is computed from page instead of page-1."
            ),
            ("Add a test for it", "Added second_page_starts_after_first."),
        ]
    );
    assert_eq!(data.turns[0].turn_key, "usr-1");
    assert_eq!(
        data.turns[1].end_ms,
        start + 7000,
        "the last answer ends at the last change"
    );
    assert_eq!(data.cwd.as_deref(), Some("/work/app"));
    no_leak(&data.turns);
}

fn hermes_row(id: i64, role: &str, content: &str, archived: bool) -> hermes::Row {
    hermes::Row {
        id,
        role: role.into(),
        content: content.into(),
        timestamp: 1_796_292_900.0 + id as f64,
        archived,
    }
}

#[test]
fn what_a_hermes_compaction_wrote_back_is_read_once() {
    let rows = [
        hermes_row(1, "user", "Why is the build slow?", true),
        hermes_row(2, "assistant", "The cache is cold.", true),
        hermes_row(3, "user", "Warm it in CI", true),
        hermes_row(4, "assistant", "CI warms the cache now.", true),
        // The compaction: a summary, then the tail it kept, as new rows.
        hermes_row(
            5,
            "user",
            "[CONTEXT COMPACTION] SUMMARY_TEXT\n--- END OF CONTEXT SUMMARY ---\nAnd time the build",
            false,
        ),
        hermes_row(6, "user", "Warm it in CI", false),
        hermes_row(7, "assistant", "CI warms the cache now.", false),
        hermes_row(8, "assistant", "The build takes 40 s now.", false),
        hermes_row(9, "assistant", "[CONTEXT SUMMARY]: SUMMARY_TEXT", false),
    ];
    let turns = hermes::turns_of(&rows);
    assert_eq!(
        said(&turns),
        [
            ("Why is the build slow?", "The cache is cold."),
            ("Warm it in CI", "CI warms the cache now."),
            ("And time the build", "The build takes 40 s now."),
        ]
    );
    assert_eq!(
        turns[1].turn_key, "m3",
        "the first row of a request names it"
    );
    no_leak(&turns);
}

#[tokio::test]
async fn hermes_leaves_rewound_turns_subagents_and_scheduled_runs_out() {
    let w = world().await;
    // A profile's store is read beside the main one.
    database(
        &w.home.home.join(".hermes/profiles/work/state.db"),
        "CREATE TABLE messages (id INTEGER PRIMARY KEY, session_id TEXT, role TEXT, content TEXT, timestamp REAL);\n\
         INSERT INTO messages VALUES (1, 'old-1', 'user', 'An old store has five columns', 1796300000);\n\
         INSERT INTO messages VALUES (2, 'old-1', 'assistant', 'And no sessions table.', 1796300005)",
    )
    .await
    .close()
    .await;
    let found = scan(Vendor::Hermes, &w.home, None).await.unwrap();
    let ids: Vec<&str> = found.iter().map(|s| s.external_id.as_str()).collect();
    assert_eq!(
        ids,
        ["20261203_101500_ab12cd", "20261203_120000_branch", "old-1"]
    );
    assert_eq!(
        found[1].cwd.as_deref(),
        w.root.to_str(),
        "a branch runs where the chat it came from ran"
    );
    let main = read(Vendor::Hermes, &found[0]).await.unwrap().turns;
    assert_eq!(
        said(&main),
        [
            (
                "Why does the ledger import skip the last row?",
                "The reader stops one line early: the file has no trailing newline."
            ),
            (
                "Does this screenshot show the same bug?",
                "Yes, it is the same missing newline."
            ),
        ]
    );
    assert_eq!(main[0].at_ms, 1_796_292_900_250);
    no_leak(&main);
    let old = read(Vendor::Hermes, &found[2]).await.unwrap().turns;
    assert_eq!(
        said(&old),
        [("An old store has five columns", "And no sessions table.")]
    );
}

#[test]
fn a_jetbrains_workspace_file_holds_one_chat_per_serialized_chat() {
    let chats = jetbrains::parse_workspace(&fixture("jetbrains_workspace.xml"));
    let uids: Vec<&str> = chats.iter().map(|c| c.uid.as_str()).collect();
    assert_eq!(uids, ["jb-chat-1", "jb-agent-1", "jb-codex-1"]);
    let chat = &chats[0];
    assert!(!chat.agent);
    assert_eq!(chat.title.as_deref(), Some("A small comparison"));
    assert_eq!(
        said(&chat.turns),
        [(
            "Is 3 < 5 & why?\nAnswer in one line.",
            "Yes: three is less than five."
        )],
        "what is shown is kept, not what was sent with it"
    );
    assert_eq!(chat.turns[0].turn_key, "m-1001");
    assert_eq!(chat.turns[0].at_ms, 1_796_551_200_000);
    assert_eq!(chat.turns[0].end_ms, 1_796_551_260_000);
    assert!(chats[1].agent && chats[2].agent);
    assert_eq!(
        chats[1].turns[0].answer, "",
        "an agent's words are in its task file"
    );
    assert!(
        jetbrains::parse_workspace("<project><component name=\"Other\"/></project>").is_empty()
    );
    assert!(jetbrains::parse_workspace("not xml").is_empty());
}

#[test]
fn a_jetbrains_task_file_joins_the_pieces_of_a_block() {
    let turns = jetbrains::parse_events(&jetbrains_events(), 1_796_551_400_000);
    assert_eq!(
        said(&turns),
        [(
            "Why does the ledger import skip the last row?",
            "The reader stops one line early because the file has no trailing newline.\n\nFixed in the reader."
        )]
    );
    no_leak(&turns);
    // A line that is not an event is passed over.
    let broken = format!("{}%%%\n\n", jetbrains_events());
    assert_eq!(jetbrains::parse_events(&broken, 0).len(), 1);
}

#[test]
fn a_jetbrains_project_is_found_by_its_workspace_id() {
    let text = fixture("jetbrains_recent_projects.xml").replace("/work/app", "$USER_HOME$/src/app");
    let folders = jetbrains::projects(&text, Path::new("/home/sam"));
    assert_eq!(
        folders
            .get("3aB9cD2eF7gH1jK5mN8pQ4rS6tU")
            .map(String::as_str),
        Some("/home/sam/src/app")
    );
}

#[test]
fn a_folder_is_read_from_an_address_or_a_path() {
    for (text, folder) in [
        ("/w/api", Some("/w/api")),
        ("file:///Users/alex/My%20Repo", Some("/Users/alex/My Repo")),
        ("FILE:///tmp/proj", Some("/tmp/proj")),
        ("file:///C:/work/app", Some("C:/work/app")),
        ("C:\\work\\app", Some("C:\\work\\app")),
        ("file://server/share/proj", Some("//server/share/proj")),
        ("relative/dir", None),
        ("", None),
    ] {
        assert_eq!(folder_of(text).as_deref(), folder, "{text:?}");
    }
}

#[test]
fn a_time_is_read_whatever_unit_the_agent_wrote_it_in() {
    let ms = 1_796_119_200_000;
    assert_eq!(epoch_ms(1_796_119_200.0), Some(ms));
    assert_eq!(epoch_ms(1_796_119_200_000.0), Some(ms));
    assert_eq!(epoch_ms(1_796_119_200_000_000.0), Some(ms));
    assert_eq!(epoch_ms(0.0), None);
    assert_eq!(stamp_ms("1796119200000"), Some(ms));
    assert_eq!(stamp_ms(" 2026-12-01T10:00:00.000Z "), Some(ms));
    assert_eq!(stamp_ms("soon"), None);
}

#[test]
fn every_store_of_the_seven_agents_is_under_the_home_folder() {
    let home = SourceHome::at(Path::new("/h"));
    for vendor in NEW_VENDORS {
        let paths = source_paths(vendor, &home);
        assert!(!paths.is_empty(), "{vendor:?}");
        assert!(
            paths.iter().all(|p| p.starts_with("/h")),
            "{vendor:?}: {paths:?}"
        );
        assert!(!detect(vendor, &home), "nothing is there: {vendor:?}");
    }
}
