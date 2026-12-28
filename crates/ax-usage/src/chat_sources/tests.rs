use std::path::{Path, PathBuf};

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
    "TOOL_CALL_TEXT",
    "TOOL_OUTPUT_TEXT",
    "STATUS_TEXT",
    "SUBAGENT_LIST_TEXT",
    "CHECKPOINT_TEXT",
];

fn fixture(name: &str) -> String {
    std::fs::read_to_string(Path::new(FIXTURES).join(name)).unwrap()
}

struct World {
    _dir: tempfile::TempDir,
    home: SourceHome,
    root: PathBuf,
    pool: SqlitePool,
}

impl World {
    fn codex_file(&self) -> PathBuf {
        self.home
            .home
            .join(".codex/sessions/2026/12/01/rollout-2026-12-01T10-00-00-0199-codex-1.jsonl")
    }

    fn cursor_file(&self) -> PathBuf {
        let folder = self.root.display().to_string().replace('/', "-");
        self.home.home.join(format!(
            ".cursor/projects/{}/agent-transcripts/cur-1/cur-1.jsonl",
            folder.trim_start_matches('-')
        ))
    }

    fn place(&self) -> impl Fn(&Path) -> (PathBuf, Option<String>) + Send + Sync + '_ {
        move |dir: &Path| {
            if dir.starts_with(&self.root) {
                (self.root.clone(), Some(dir.display().to_string()))
            } else {
                (dir.to_path_buf(), None)
            }
        }
    }

    async fn import(&self, dry_run: bool) -> ChatImportReport {
        let place = self.place();
        import_chats_into(
            &self.pool,
            &self.home,
            &ImportOptions {
                vendors: Vendor::supported_all(),
                dry_run,
                ..ImportOptions::default()
            },
            &place,
        )
        .await
        .unwrap()
    }

    async fn count(&self, sql: &str) -> i64 {
        sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(sql.to_string()))
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A home folder with one chat of every vendor, all in the project `repo`.
async fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let root = base.join("repo");
    std::fs::create_dir_all(root.join(".ax")).unwrap();
    let home = SourceHome::at(&base.join("home"));
    let root_text = root.display().to_string();
    let at_root = move |name: &str| fixture(name).replace("/work/app", &root_text);
    write(
        &home.claude_projects.join("-work-app/s-1.jsonl"),
        &at_root("claude.jsonl"),
    );
    let pool = crate::store::open_pool_at(&base.join("usage.db"))
        .await
        .unwrap();
    let world = World {
        _dir: dir,
        home,
        root,
        pool,
    };
    write(&world.codex_file(), &at_root("codex.jsonl"));
    write(
        &world
            .home
            .home
            .join(".codex/sessions/2026/12/01/rollout-2026-12-01T11-00-00-0199-codex-sub.jsonl"),
        &at_root("codex-subagent.jsonl"),
    );
    // Never read: a credential file next to the chats.
    write(
        &world.home.home.join(".codex/auth.json"),
        r#"{"OPENAI_API_KEY":"sk-test"}"#,
    );
    write(&world.cursor_file(), &fixture("cursor_cli.jsonl"));
    write(
        &world
            .home
            .home
            .join(".copilot/session-state/cp-1/events.jsonl"),
        &at_root("copilot_events.jsonl"),
    );
    let store = copilot_cli::store_db(&world.home);
    std::fs::create_dir_all(store.parent().unwrap()).unwrap();
    let db = crate::store::open_pool_at(&store).await;
    // open_pool_at adds ax's own schema; the vendor tables are what count.
    let db = db.unwrap();
    let sql = at_root("copilot_store.sql");
    for statement in sql.split(";\n") {
        if !statement.trim().is_empty() {
            sqlx::query(sqlx::AssertSqlSafe(statement.to_string()))
                .execute(&db)
                .await
                .unwrap();
        }
    }
    db.close().await;
    // VS Code Copilot Chat in a workspace of the project.
    let user = world.home.app_data.join("Code/User");
    write(
        &user.join("workspaceStorage/ws1/workspace.json"),
        &at_root("vscode_workspace.json"),
    );
    write(
        &user.join("workspaceStorage/ws1/chatSessions/vsc-1.jsonl"),
        &fixture("vscode_copilot.jsonl"),
    );
    // Gemini CLI.
    write(
        &world
            .home
            .home
            .join(".gemini/tmp/abc/chats/session-2026-12-02T09-00-g1.jsonl"),
        &at_root("gemini.jsonl"),
    );
    // Never read: Gemini's sign-in file.
    write(
        &world.home.home.join(".gemini/oauth_creds.json"),
        r#"{"access_token":"ya29.test"}"#,
    );
    // Cursor IDE: a plain sqlite file, as Cursor keeps it.
    let ide = cursor_ide::db_path(&world.home);
    std::fs::create_dir_all(ide.parent().unwrap()).unwrap();
    let ide_db = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            sqlx::sqlite::SqliteConnectOptions::new()
                .filename(&ide)
                .create_if_missing(true)
                .journal_mode(sqlx::sqlite::SqliteJournalMode::Delete),
        )
        .await
        .unwrap();
    for statement in at_root("cursor_ide.sql").split(";\n") {
        if !statement.trim().is_empty() {
            sqlx::query(sqlx::AssertSqlSafe(statement.to_string()))
                .execute(&ide_db)
                .await
                .unwrap();
        }
    }
    ide_db.close().await;
    world
}

#[test]
fn each_parser_keeps_requests_and_answers_only() {
    let claude = claude::turns_of(&fixture("claude.jsonl"));
    assert_eq!(claude.len(), 1);
    assert_eq!(claude[0].turn_key, "import-u1");
    assert_eq!(claude[0].session.as_deref(), Some("s-1"));
    assert_eq!(claude[0].answer, "The footer now shows both versions.");

    let codex = codex::parse_rollout(&fixture("codex.jsonl"));
    let keys: Vec<&str> = codex.iter().map(|t| t.turn_key.as_str()).collect();
    assert_eq!(keys, ["turn-a", "turn-b"]);
    assert_eq!(codex[0].prompt, "Add a dark mode toggle");
    assert_eq!(codex[0].answer, "The toggle is in the header.");
    assert_eq!(codex[1].prompt, "Now make it remember the choice");

    let cursor = cursor_cli::parse_transcript(&fixture("cursor_cli.jsonl"), 0);
    assert_eq!(cursor.len(), 2);
    assert_eq!(cursor[0].prompt, "Fix the flaky login test");
    assert_eq!(
        cursor[0].answer,
        "Looking at the test.\n\nThe wait was missing; it passes now."
    );
    // 10:12 PM at UTC+1 is 21:12 UTC.
    assert_eq!(cursor[0].at_ms, rfc3339_ms("2026-12-07T21:12:00Z").unwrap());

    let copilot = copilot_cli::parse_events(&fixture("copilot_events.jsonl"), 0);
    assert_eq!(copilot.len(), 1);
    assert_eq!(copilot[0].turn_key, "e1");
    assert_eq!(copilot[0].answer, "Renamed in 3 files.");

    let vsc = vscode_copilot::replay(&fixture("vscode_copilot.jsonl"));
    assert_eq!(
        vscode_copilot::title_of(&vsc).as_deref(),
        Some("Speed up the build")
    );
    let vsc = vscode_copilot::turns_of(&vsc);
    let keys: Vec<&str> = vsc.iter().map(|t| t.turn_key.as_str()).collect();
    assert_eq!(keys, ["request_a", "request_b"]);
    assert_eq!(vsc[0].answer, "Incremental builds are off.");
    assert_eq!(vsc[1].prompt, "Turn them on");
    assert_eq!(vsc[1].answer, "Done: incremental builds are on.");
    assert_eq!(vsc[1].end_ms, 1_796_120_070_000);

    let gem = gemini::parse_session(&fixture("gemini.jsonl"));
    assert_eq!(gem.title.as_deref(), Some("Open TODOs"));
    assert_eq!(gem.cwd.as_deref(), Some("/work/app"));
    let gem = gem.turns;
    let keys: Vec<&str> = gem.iter().map(|t| t.turn_key.as_str()).collect();
    assert_eq!(keys, ["m1", "m6"], "the rewound request is gone");
    assert_eq!(gem[0].answer, "There are three TODOs.");
    assert_eq!(gem[1].answer, "Fixed.");

    for turn in claude
        .iter()
        .chain(&codex)
        .chain(&cursor)
        .chain(&copilot)
        .chain(&vsc)
        .chain(&gem)
    {
        for marker in NOT_CHAT {
            assert!(!turn.prompt.contains(marker), "{marker} in {turn:?}");
            assert!(!turn.answer.contains(marker), "{marker} in {turn:?}");
        }
    }
}

#[test]
fn a_cursor_project_folder_is_read_back_as_a_path() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let deep = base.join("io").join("ax-wt").join("chat.import");
    std::fs::create_dir_all(&deep).unwrap();
    let name = deep.display().to_string().replace(['/', '.'], "-");
    assert_eq!(
        cursor_cli::folder_of(name.trim_start_matches('-')).as_deref(),
        Some(deep.to_str().unwrap())
    );
    assert_eq!(cursor_cli::folder_of("1787813251772"), None);
}

#[tokio::test]
async fn importing_twice_adds_nothing_the_second_time() {
    let w = world().await;
    let first = w.import(false).await;
    let by = |r: &ChatImportReport, v: &str| {
        r.vendors
            .iter()
            .find(|x| x.vendor == v)
            .map(|x| (x.sessions_found, x.new_turns))
            .unwrap()
    };
    assert_eq!(by(&first, "claude"), (1, 1), "{first:?}");
    assert_eq!(by(&first, "codex"), (1, 2), "{first:?}");
    assert_eq!(by(&first, "cursor-cli"), (1, 2), "{first:?}");
    assert_eq!(by(&first, "copilot-cli"), (2, 3), "{first:?}");
    assert_eq!(by(&first, "cursor-ide"), (1, 2), "{first:?}");
    assert_eq!(by(&first, "vscode-copilot"), (1, 2), "{first:?}");
    assert_eq!(by(&first, "gemini"), (1, 2), "{first:?}");
    assert_eq!(first.new_turns, 14);
    assert_eq!(w.count("SELECT COUNT(*) FROM ax_session_turn").await, 14);

    // An imported turn that has its answer is a kept turn of the project too,
    // so a chat no hook saw counts for where work was left.
    let kept = ax_memory::intel::all_turns(&w.root);
    assert!(
        !kept.is_empty(),
        "imported turns are kept for project intelligence"
    );
    assert!(
        kept.iter().all(|t| t.source.starts_with("import")
            && !t.outcome.trim().is_empty()
            && !t.request.trim().is_empty()),
        "{kept:?}"
    );
    let kept_before = kept.len();

    let again = w.import(false).await;
    assert_eq!(
        ax_memory::intel::all_turns(&w.root).len(),
        kept_before,
        "a second import keeps nothing twice"
    );
    assert_eq!(again.new_turns, 0, "{again:?}");
    assert_eq!(again.already_indexed, 14, "{again:?}");
    assert_eq!(w.count("SELECT COUNT(*) FROM ax_session_turn").await, 14);
    let unchanged: usize = again.vendors.iter().map(|v| v.unchanged_sessions).sum();
    assert_eq!(
        unchanged, 8,
        "the ledger skips every unchanged session: {again:?}"
    );

    // Session ids carry the vendor prefix; Claude keeps its own.
    let sessions: Vec<String> =
        sqlx::query_scalar("SELECT DISTINCT session_id FROM ax_session_turn ORDER BY 1")
            .fetch_all(&w.pool)
            .await
            .unwrap();
    assert_eq!(
        sessions,
        [
            "cpl_cp-1",
            "cpl_shim-1",
            "cur_cur-1",
            "curide_ide-1",
            "cx_0199-codex-1",
            "gem_session-2026-12-02T09-00-g1",
            "s-1",
            "vsc_vsc-1"
        ]
    );
    let (agent, source, origin): (String, String, String) = sqlx::query_as(
        "SELECT agent, t.source, t.origin FROM ax_session_turn t
         JOIN ax_session s USING (project_id, session_id) WHERE session_id = 'cur_cur-1' LIMIT 1",
    )
    .fetch_one(&w.pool)
    .await
    .unwrap();
    assert_eq!(
        (agent.as_str(), source.as_str(), origin.as_str()),
        ("cursor", "import:cursor-cli", "recovered")
    );
    let title: Option<String> =
        sqlx::query_scalar("SELECT title FROM ax_session WHERE session_id = 'cpl_shim-1'")
            .fetch_one(&w.pool)
            .await
            .unwrap();
    assert_eq!(title.as_deref(), Some("Explain the cache"));
}

#[tokio::test]
async fn non_chat_items_are_never_imported() {
    let w = world().await;
    w.import(false).await;
    let bodies: Vec<String> = sqlx::query_scalar(
        "SELECT body FROM ax_durable_entry
         UNION ALL SELECT prompt_summary FROM ax_session_turn
         UNION ALL SELECT COALESCE(title, '') FROM ax_session",
    )
    .fetch_all(&w.pool)
    .await
    .unwrap();
    assert!(bodies.len() >= 16, "{bodies:?}");
    for body in &bodies {
        for marker in NOT_CHAT {
            assert!(!body.contains(marker), "{marker} in {body}");
        }
        assert!(!body.contains("sk-test"), "{body}");
        assert!(!body.contains("ya29"), "{body}");
    }
}

#[tokio::test]
async fn an_appended_turn_is_imported_alone() {
    let w = world().await;
    w.import(false).await;
    let mut text = std::fs::read_to_string(w.codex_file()).unwrap();
    text.push_str(concat!(
        r#"{"timestamp":"2026-12-01T10:20:00.000Z","type":"event_msg","payload":{"type":"task_started","turn_id":"turn-c"}}"#, "\n",
        r#"{"timestamp":"2026-12-01T10:20:00.100Z","type":"event_msg","payload":{"type":"user_message","message":"Add a test for it"}}"#, "\n",
        r#"{"timestamp":"2026-12-01T10:20:09.000Z","type":"event_msg","payload":{"type":"agent_message","message":"Added."}}"#, "\n",
    ));
    std::fs::write(w.codex_file(), text).unwrap();
    let report = w.import(false).await;
    let codex = report.vendors.iter().find(|v| v.vendor == "codex").unwrap();
    assert_eq!(
        (codex.new_turns, codex.updated_sessions, codex.new_sessions),
        (1, 1, 0),
        "{codex:?}"
    );
    assert_eq!(codex.already_indexed, 2, "{codex:?}");
    assert_eq!(report.new_turns, 1, "{report:?}");
    let ids: Vec<String> = sqlx::query_scalar(
        "SELECT turn_id FROM ax_session_turn WHERE session_id = 'cx_0199-codex-1' ORDER BY seq",
    )
    .fetch_all(&w.pool)
    .await
    .unwrap();
    assert_eq!(ids, ["cx_turn-a", "cx_turn-b", "cx_turn-c"]);
}

#[tokio::test]
async fn a_rewritten_file_is_caught_by_the_hash() {
    let w = world().await;
    w.import(false).await;
    // An earlier request changes; the last turn the ledger points at stays the same,
    // so resuming after it would miss the change.
    let text = std::fs::read_to_string(w.cursor_file())
        .unwrap()
        .replace("Fix the flaky login test", "Fix the flaky signup test");
    std::fs::write(w.cursor_file(), text).unwrap();
    let report = w.import(false).await;
    let cursor = report
        .vendors
        .iter()
        .find(|v| v.vendor == "cursor-cli")
        .unwrap();
    assert_eq!(cursor.new_turns, 1, "{cursor:?}");
    assert_eq!(cursor.already_indexed, 1, "{cursor:?}");
}

#[tokio::test]
async fn a_dry_run_writes_nothing() {
    let w = world().await;
    let dry = w.import(true).await;
    assert!(dry.dry_run);
    assert_eq!(dry.new_turns, 14, "{dry:?}");
    for table in [
        "ax_session_turn",
        "ax_session",
        "ax_durable_entry",
        "ax_chat_import_ledger",
        "ax_chat_import_run",
        "ax_import_unassigned",
    ] {
        assert_eq!(
            w.count(&format!("SELECT COUNT(*) FROM {table}")).await,
            0,
            "{table}"
        );
    }
    // And a real run afterwards finds the same.
    assert_eq!(w.import(false).await.new_turns, 14);
}

#[tokio::test]
async fn a_chat_in_no_project_waits_unassigned_and_can_be_assigned() {
    let w = world().await;
    let lost = w
        .home
        .home
        .join(".cursor/projects/nowhere-at-all/agent-transcripts/cur-2/cur-2.jsonl");
    write(&lost, &fixture("cursor_cli.jsonl"));
    let report = w.import(false).await;
    let cursor = report
        .vendors
        .iter()
        .find(|v| v.vendor == "cursor-cli")
        .unwrap();
    assert_eq!(cursor.unassigned_sessions, 1, "{cursor:?}");
    let (source, turns, body): (String, i64, String) = sqlx::query_as(
        "SELECT source, turns, body_json FROM ax_import_unassigned WHERE conversation_uuid = 'cur_cur-2'",
    )
    .fetch_one(&w.pool)
    .await
    .unwrap();
    assert_eq!((source.as_str(), turns), ("import:cursor-cli", 2));
    // Parked once: a second run adds nothing.
    let again = w.import(false).await;
    assert_eq!(again.new_turns, 0, "{again:?}");
    let body: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(write_parked(&w.pool, &w.root, &body).await.unwrap(), 2);
    assert_eq!(
        w.count("SELECT COUNT(*) FROM ax_session_turn WHERE session_id = 'cur_cur-2'")
            .await,
        2
    );
}

#[tokio::test]
async fn an_assigned_chat_keeps_its_project_when_it_grows() {
    let w = world().await;
    // The Codex chat ran in a folder that is no ax project.
    std::fs::remove_file(w.codex_file()).unwrap();
    let lost = w
        .home
        .home
        .join(".codex/sessions/2026/12/01/rollout-2026-12-01T10-00-00-0199-codex-1.jsonl");
    write(&lost, &fixture("codex.jsonl"));
    let report = w.import(false).await;
    assert!(report.parked_total >= 1, "{report:?}");
    assert!(format_report(&report).contains("wait under Unassigned"));
    let body: String = sqlx::query_scalar(
        "SELECT body_json FROM ax_import_unassigned WHERE conversation_uuid = 'cx_0199-codex-1'",
    )
    .fetch_one(&w.pool)
    .await
    .unwrap();
    let body: Value = serde_json::from_str(&body).unwrap();
    // Assigned, as `ax history assign` does it.
    assert_eq!(write_parked(&w.pool, &w.root, &body).await.unwrap(), 2);
    remember_assignment(&w.pool, &body, &w.root).await.unwrap();
    sqlx::query("DELETE FROM ax_import_unassigned WHERE conversation_uuid = 'cx_0199-codex-1'")
        .execute(&w.pool)
        .await
        .unwrap();
    // The chat goes on: its new turn joins the project, it is not parked again.
    let mut text = std::fs::read_to_string(&lost).unwrap();
    text.push_str(concat!(
        r#"{"timestamp":"2026-12-01T10:20:00.000Z","type":"event_msg","payload":{"type":"task_started","turn_id":"turn-c"}}"#, "\n",
        r#"{"timestamp":"2026-12-01T10:20:00.100Z","type":"event_msg","payload":{"type":"user_message","message":"Add a test for it"}}"#, "\n",
        r#"{"timestamp":"2026-12-01T10:20:09.000Z","type":"event_msg","payload":{"type":"agent_message","message":"Added."}}"#, "\n",
    ));
    std::fs::write(&lost, text).unwrap();
    let report = w.import(false).await;
    let codex = report.vendors.iter().find(|v| v.vendor == "codex").unwrap();
    assert_eq!(codex.unassigned_sessions, 0, "{codex:?}");
    assert_eq!(
        w.count(
            "SELECT COUNT(*) FROM ax_import_unassigned WHERE conversation_uuid = 'cx_0199-codex-1'"
        )
        .await,
        0
    );
    assert_eq!(
        w.count("SELECT COUNT(*) FROM ax_session_turn WHERE session_id = 'cx_0199-codex-1'")
            .await,
        3
    );
}

#[tokio::test]
async fn a_chat_in_no_project_goes_to_the_default_project_when_one_is_set() {
    let w = world().await;
    let lost = w
        .home
        .home
        .join(".cursor/projects/nowhere-at-all/agent-transcripts/cur-2/cur-2.jsonl");
    write(&lost, &fixture("cursor_cli.jsonl"));
    let place = w.place();
    let report = import_chats_into(
        &w.pool,
        &w.home,
        &ImportOptions {
            vendors: vec![Vendor::CursorCli],
            default_project: Some(w.root.clone()),
            ..ImportOptions::default()
        },
        &place,
    )
    .await
    .unwrap();
    let cursor = &report.vendors[0];
    assert_eq!(cursor.unassigned_sessions, 0, "{cursor:?}");
    assert_eq!(cursor.default_project_sessions, 1, "{cursor:?}");
    assert!(format_report(&report).contains("went to the default project"));
    assert_eq!(
        w.count("SELECT COUNT(*) FROM ax_import_unassigned").await,
        0,
        "nothing parked"
    );
    // The chat is in History, in the default project.
    assert_eq!(
        w.count("SELECT COUNT(*) FROM ax_session_turn WHERE session_id = 'cur_cur-2'")
            .await,
        2
    );
    // Coverage per vendor: in History, parked, last import.
    let rows = coverage(&w.pool).await;
    let row = rows.iter().find(|r| r.vendor == "cursor-cli").unwrap();
    assert!(
        row.imported >= 1 && row.parked == 0 && row.last_import_ms.is_some(),
        "{row:?}"
    );
    let text = format_coverage(&rows, Some(&w.root));
    assert!(
        text.contains("Cursor CLI:") && text.contains("default project"),
        "{text}"
    );
    assert_eq!(parked_warning(PARKED_WARN_AT - 1), None);
    assert!(parked_warning(PARKED_WARN_AT)
        .unwrap()
        .contains("ax history default-project"));
}

#[test]
fn a_prompt_that_is_only_a_slash_command_is_kept() {
    assert_eq!(spoken_prompt("/review"), "/review");
    assert_eq!(
        spoken_prompt("/review\nlook at the footer"),
        "look at the footer"
    );
}

#[tokio::test]
async fn claude_turns_the_hooks_kept_are_not_imported_again() {
    let w = world().await;
    let project = crate::context_cache::project_scope(&w.root);
    // The hook logged the request under its own id, half a minute later.
    record_turn_start_with(
        &w.pool,
        &project,
        TurnStart {
            session_id: "s-1".into(),
            turn_id: "hook-turn".into(),
            prompt: "Put the ax and AX Admin versions in the footer".into(),
            agent: Some("claude".into()),
            agent_turn_id: None,
            source: "hook".into(),
            started_at_ms: rfc3339_ms("2026-12-10T21:00:30Z").unwrap(),
            origin: None,
            source_dir: None,
        },
    )
    .await
    .unwrap();
    let report = w.import(false).await;
    let claude = report
        .vendors
        .iter()
        .find(|v| v.vendor == "claude")
        .unwrap();
    assert_eq!(
        (claude.new_turns, claude.already_indexed),
        (0, 1),
        "{claude:?}"
    );
    // A turn an earlier import kept (import-<uuid>) is known by its id.
    let w2 = world().await;
    let project2 = crate::context_cache::project_scope(&w2.root);
    record_turn_start_with(
        &w2.pool,
        &project2,
        TurnStart {
            session_id: "s-1".into(),
            turn_id: "import-u1".into(),
            prompt: "an older summary".into(),
            agent: Some("claude".into()),
            agent_turn_id: None,
            source: "import".into(),
            started_at_ms: 1,
            origin: Some("recovered".into()),
            source_dir: None,
        },
    )
    .await
    .unwrap();
    let report = w2.import(false).await;
    let claude = report
        .vendors
        .iter()
        .find(|v| v.vendor == "claude")
        .unwrap();
    assert_eq!(claude.new_turns, 0, "{claude:?}");
}

#[tokio::test]
async fn an_import_joins_the_session_a_hook_registered_for_the_same_chat() {
    let w = world().await;
    let project = crate::context_cache::project_scope(&w.root);
    // The Copilot hook saw chat cp-1 first, under its own session id.
    register_session_with(
        &w.pool,
        &project,
        RegisterSession {
            session_id: "copilot-cp-1".into(),
            source: "cli".into(),
            agent: Some("copilot".into()),
            external_chat_id: Some("cp-1".into()),
            ..RegisterSession::default()
        },
    )
    .await
    .unwrap();
    record_turn_start_with(
        &w.pool,
        &project,
        TurnStart {
            session_id: "copilot-cp-1".into(),
            turn_id: "hook-turn".into(),
            prompt: "Rename the helper to formatDate".into(),
            agent: Some("copilot".into()),
            agent_turn_id: None,
            source: "cli".into(),
            started_at_ms: rfc3339_ms("2026-12-02T09:00:20Z").unwrap(),
            origin: None,
            source_dir: None,
        },
    )
    .await
    .unwrap();
    w.import(false).await;
    // One session for the chat, and the hook's turn is not repeated.
    assert_eq!(
        w.count("SELECT COUNT(*) FROM ax_session WHERE session_id = 'cpl_cp-1'")
            .await,
        0
    );
    assert_eq!(
        w.count("SELECT COUNT(*) FROM ax_session_turn WHERE session_id = 'copilot-cp-1' AND prompt_summary LIKE 'Rename the helper%'")
            .await,
        1
    );
    // A second run still adds nothing.
    let again = w.import(false).await;
    let copilot = again
        .vendors
        .iter()
        .find(|v| v.vendor == "copilot-cli")
        .unwrap();
    assert_eq!(copilot.new_turns, 0, "{copilot:?}");
    assert_eq!(
        w.count("SELECT COUNT(*) FROM ax_session WHERE session_id LIKE 'cpl_cp-1%'")
            .await,
        0
    );
}

#[tokio::test]
async fn an_imported_session_keeps_the_chat_id() {
    let w = world().await;
    w.import(false).await;
    assert_eq!(
        w.count("SELECT COUNT(*) FROM ax_session WHERE session_id = 'cpl_cp-1' AND external_chat_id = 'cp-1'")
            .await,
        1
    );
}

#[tokio::test]
async fn one_vendor_and_since_narrow_the_run() {
    let w = world().await;
    let place = w.place();
    let report = import_chats_into(
        &w.pool,
        &w.home,
        &ImportOptions {
            vendors: parse_vendors(Some("codex")).unwrap(),
            since_ms: rfc3339_ms("2026-12-01T10:01:00Z"),
            ..ImportOptions::default()
        },
        &place,
    )
    .await
    .unwrap();
    assert_eq!(report.vendors.len(), 1);
    assert_eq!(
        report.new_turns, 1,
        "only turn-b is that recent: {report:?}"
    );
    assert!(parse_vendors(Some("nope")).is_err());
    assert_eq!(parse_vendors(Some("all")).unwrap(), Vendor::supported_all());
}

#[test]
fn a_cursor_timestamp_reads_with_its_zone() {
    assert_eq!(
        wrapper_time_ms("<timestamp>Sat, Dec 12, 2026, 6:05 AM (UTC-05:30)</timestamp>"),
        rfc3339_ms("2026-12-12T11:35:00Z")
    );
    assert_eq!(wrapper_time_ms("no stamp"), None);
}

#[test]
fn codex_copies_of_other_tools_chats_are_left_out() {
    let text = concat!(
        r#"{"timestamp":"2026-10-11T14:20:39Z","type":"session_meta","payload":{"id":"x","cwd":"/w","source":"vscode"}}"#,
        "\n",
        r#"{"timestamp":"2026-10-11T14:20:39Z","type":"event_msg","payload":{"type":"task_started","turn_id":"external-import-turn-1"}}"#,
        "\n",
        r#"{"timestamp":"2026-10-11T14:20:39Z","type":"event_msg","payload":{"type":"user_message","message":"COPIED_PROMPT"}}"#,
        "\n",
        r#"{"timestamp":"2026-10-11T14:20:39Z","type":"event_msg","payload":{"type":"agent_message","message":"COPIED_ANSWER"}}"#,
        "\n",
        r#"{"timestamp":"2026-10-11T15:00:00Z","type":"event_msg","payload":{"type":"task_started","turn_id":"own-1"}}"#,
        "\n",
        r#"{"timestamp":"2026-10-11T15:00:01Z","type":"event_msg","payload":{"type":"user_message","message":"A real request"}}"#,
        "\n",
        r#"{"timestamp":"2026-10-11T15:00:09Z","type":"event_msg","payload":{"type":"agent_message","message":"A real answer"}}"#,
        "\n",
    );
    let turns = codex::parse_rollout(text);
    assert_eq!(turns.len(), 1, "{turns:?}");
    assert_eq!(
        (turns[0].prompt.as_str(), turns[0].answer.as_str()),
        ("A real request", "A real answer")
    );
}

#[tokio::test]
async fn a_request_logged_twice_is_one_turn_in_a_dry_run_and_a_real_one() {
    let w = world().await;
    let doubled = format!(
        "{}{}",
        fixture("cursor_cli.jsonl"),
        concat!(
            r#"{"role":"user","message":{"content":[{"type":"text","text":"<timestamp>Mon, Dec 7, 2026, 10:30 PM (UTC+1)</timestamp>\n<user_query>\nCommit it\n</user_query>"}]}}"#,
            "\n",
            r#"{"role":"assistant","message":{"content":[{"type":"text","text":"Pushed too."}]}}"#,
            "\n",
        )
    );
    std::fs::write(w.cursor_file(), doubled).unwrap();
    let cursor = |r: &ChatImportReport| {
        r.vendors
            .iter()
            .find(|v| v.vendor == "cursor-cli")
            .unwrap()
            .new_turns
    };
    assert_eq!(cursor(&w.import(true).await), 2);
    assert_eq!(cursor(&w.import(false).await), 2);
    let answers: Vec<String> = sqlx::query_scalar(
        "SELECT body FROM ax_durable_entry WHERE kind = 'assistant' ORDER BY id",
    )
    .fetch_all(&w.pool)
    .await
    .unwrap();
    assert!(
        answers.iter().any(|a| a == "Committed.\n\nPushed too."),
        "{answers:?}"
    );
}

/// F-018: a session deleted on purpose is not imported again from its chat.
#[tokio::test]
async fn a_deleted_session_is_not_imported_again() {
    let w = world().await;
    w.import(false).await;
    let project = crate::context_cache::project_scope(&w.root);
    let sessions: Vec<String> =
        sqlx::query_scalar("SELECT session_id FROM ax_session WHERE project_id = ?1")
            .bind(&project)
            .fetch_all(&w.pool)
            .await
            .unwrap();
    assert!(!sessions.is_empty());
    for id in &sessions {
        // What `ax sessions delete` leaves: no rows, a tombstone.
        for sql in [
            "DELETE FROM ax_session_turn WHERE project_id = ?1 AND session_id = ?2",
            "DELETE FROM ax_session WHERE project_id = ?1 AND session_id = ?2",
            "INSERT INTO ax_session_deleted (project_id, session_id, deleted_at_ms) VALUES (?1, ?2, 1)",
        ] {
            sqlx::query(sql)
                .bind(&project)
                .bind(id)
                .execute(&w.pool)
                .await
                .unwrap();
        }
    }
    // Read every chat again, as after a changed file.
    sqlx::query("DELETE FROM ax_chat_import_ledger")
        .execute(&w.pool)
        .await
        .unwrap();
    let again = w.import(false).await;
    assert_eq!(again.new_turns, 0, "{again:?}");
    assert_eq!(w.count("SELECT COUNT(*) FROM ax_session").await, 0);
    assert_eq!(w.count("SELECT COUNT(*) FROM ax_session_turn").await, 0);
}

#[tokio::test]
async fn the_report_names_the_last_import_per_vendor_and_the_automatic_run() {
    let w = world().await;
    let first = w.import(false).await;
    let now = now_ms();
    let text = format_report_at(&first, now);
    assert!(
        text.contains("Claude Code: 1 chat(s) found") && text.contains("never imported before"),
        "{text}"
    );
    assert!(text.contains("Automatic import:"), "{text}");
    assert!(text.contains("has not run yet"), "{text}");

    let again = w.import(false).await;
    let claude = again.vendors.iter().find(|v| v.vendor == "claude").unwrap();
    assert!(claude.last_import_ms.is_some(), "{again:?}");
    let text = format_report_at(&again, now + 12 * 60_000);
    assert!(text.contains("last import before this run "), "{text}");
    assert!(text.contains("(12 min ago)"), "{text}");

    // Doctor reads the same ledger without importing.
    ledger::claim_auto_run(&w.pool, now, 1).await;
    let runs = import_runs_in(&w.pool, &w.home).await;
    assert_eq!(runs.auto_last_ms, Some(now));
    let claude = runs.vendors.iter().find(|v| v.vendor == "claude").unwrap();
    assert!(
        claude.detected && claude.last_import_ms.is_some(),
        "{runs:?}"
    );
    assert!(runs.latest_ms().is_some());
}

#[test]
fn ago_reads_like_a_person_would_say_it() {
    assert_eq!(ago(0, 30_000), "just now");
    assert_eq!(ago(0, 5 * 60_000), "5 min ago");
    assert_eq!(ago(0, 3 * 3_600_000), "3 h ago");
    assert_eq!(ago(0, 3 * 86_400_000), "3 days ago");
}

#[tokio::test]
async fn hook_turns_the_transcript_does_not_have_are_marked_as_agent_prompts() {
    let w = world().await;
    let project = crate::context_cache::project_scope(&w.root);
    register_session_with(
        &w.pool,
        &project,
        RegisterSession {
            session_id: "copilot-cp-1".into(),
            source: "hook".into(),
            agent: Some("copilot".into()),
            external_chat_id: Some("cp-1".into()),
            ..RegisterSession::default()
        },
    )
    .await
    .unwrap();
    let hook_turn = |id: &str, prompt: &str, at: &str| TurnStart {
        session_id: "copilot-cp-1".into(),
        turn_id: id.into(),
        prompt: prompt.into(),
        agent: Some("copilot".into()),
        agent_turn_id: None,
        source: "hook".into(),
        started_at_ms: rfc3339_ms(at).unwrap(),
        origin: None,
        source_dir: None,
    };
    // The person's request, and a subagent prompt 24 s later the transcript lacks.
    for turn in [
        hook_turn(
            "user-turn",
            "Rename the helper to formatDate",
            "2026-12-02T09:00:01Z",
        ),
        hook_turn(
            "subagent-turn",
            "check PR 120501 readiness and publish",
            "2026-12-02T09:00:25Z",
        ),
    ] {
        record_turn_start_with(&w.pool, &project, turn)
            .await
            .unwrap();
    }
    let report = w.import(false).await;
    let copilot = report
        .vendors
        .iter()
        .find(|v| v.vendor == "copilot-cli")
        .unwrap();
    assert_eq!(copilot.agent_turns_marked, 1, "{copilot:?}");
    assert!(format_report(&report).contains("1 hook turn(s) the transcript does not have"));
    let origin = |id: &'static str| {
        let pool = w.pool.clone();
        async move {
            sqlx::query_scalar::<_, String>(
                "SELECT origin FROM ax_session_turn WHERE session_id = 'copilot-cp-1' AND turn_id = ?",
            )
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap()
        }
    };
    assert_eq!(
        origin("subagent-turn").await,
        "agent",
        "marked, not deleted"
    );
    assert_ne!(origin("user-turn").await, "agent");
    // History lists the person's requests only.
    let chats =
        crate::work_overview::chats_in_period_with(&w.pool, Some(&project), 0, i64::MAX, 100)
            .await
            .unwrap();
    let requests: Vec<&str> = chats
        .iter()
        .flat_map(|c| c.turns.iter().map(|t| t.request.as_str()))
        .collect();
    assert!(
        !requests.iter().any(|r| r.contains("120501")),
        "{requests:?}"
    );
    // A second run marks nothing again.
    let again = w.import(false).await;
    let copilot = again
        .vendors
        .iter()
        .find(|v| v.vendor == "copilot-cli")
        .unwrap();
    assert_eq!(copilot.agent_turns_marked, 0);
}

#[test]
fn a_hook_turn_matches_the_transcript_by_line_or_prefix_in_time() {
    let t = vec![(
        "Rename the helper to formatDate in every file".to_string(),
        1_000,
    )];
    assert!(hook_turn_in_transcript(
        "Rename the helper to formatDate in every file",
        2_000,
        &t
    ));
    assert!(hook_turn_in_transcript(
        "Rename the helper to formatDate",
        2_000,
        &t
    ));
    assert!(!hook_turn_in_transcript(
        "check PR readiness and publish",
        2_000,
        &t
    ));
    assert!(!hook_turn_in_transcript(
        "Rename the helper to formatDate in every file",
        1_000 + SAME_TURN_MS,
        &t
    ));
    assert!(
        hook_turn_in_transcript("", 2_000, &t),
        "an empty summary is never judged"
    );
}

/// Two lines of a Claude Code transcript: a shell call and its result.
fn shell_call(root: &Path, id: &str, command: &str, result: serde_json::Value) -> String {
    let line = |kind: &str, content: serde_json::Value| {
        serde_json::json!({
            "type": kind, "sessionId": "s-1", "timestamp": "2026-12-01T10:30:00.000Z",
            "cwd": root.display().to_string(), "gitBranch": "feature/ledger",
            "message": { "content": content },
        })
        .to_string()
    };
    let mut result = result;
    result["type"] = "tool_result".into();
    result["tool_use_id"] = id.into();
    format!(
        "\n{}\n{}",
        line(
            "assistant",
            serde_json::json!([{"type":"tool_use","id":id,"name":"Bash","input":{"command":command}}])
        ),
        line("user", serde_json::json!([result]))
    )
}

#[tokio::test]
async fn a_project_that_keeps_actions_gets_the_commands_of_its_claude_chats() {
    use ax_memory::intel::actions;
    let w = world().await;
    let file = w.home.claude_projects.join("-work-app/s-1.jsonl");
    let mut text = std::fs::read_to_string(&file).unwrap();
    text.push_str(&shell_call(
        &w.root,
        "toolu_a",
        "cargo test -p ledger",
        serde_json::json!({"is_error": true, "content": "Exit code 101\nerror: test failed"}),
    ));
    text.push_str(&shell_call(
        &w.root,
        "toolu_b",
        "git status --short",
        serde_json::json!({"is_error": false, "content": ""}),
    ));
    write(&file, &text);
    write(
        &w.root.join("ax.json"),
        r#"{"history":{"actions":"commands"}}"#,
    );

    // A dry run keeps nothing.
    w.import(true).await;
    assert!(actions::commands(&w.root).is_empty());

    w.import(false).await;
    let kept = actions::commands(&w.root);
    assert_eq!(kept.len(), 2, "{kept:?}");
    assert_eq!(kept[0].line, "cargo test -p ledger");
    assert_eq!(
        (kept[0].status, kept[0].exit),
        (actions::Status::Failed, Some(101))
    );
    assert_eq!(kept[1].status, actions::Status::Passed);
}

#[tokio::test]
async fn an_import_reads_no_tool_call_unless_the_project_asks() {
    use ax_memory::intel::actions;
    let w = world().await;
    let file = w.home.claude_projects.join("-work-app/s-1.jsonl");
    let mut text = std::fs::read_to_string(&file).unwrap();
    text.push_str(&shell_call(
        &w.root,
        "toolu_a",
        "cargo test -p ledger",
        serde_json::json!({"is_error": false, "content": "ok"}),
    ));
    write(&file, &text);
    w.import(false).await;
    assert!(actions::commands(&w.root).is_empty());
    assert!(!w.root.join(".ax/intel/commands.jsonl").exists());
}
