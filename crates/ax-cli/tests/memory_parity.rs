//! One memory, three doors: the library, the CLI, and the MCP tool.

mod common;

use common::{ax_command, isolated_home};

use serde_json::Value;

fn run_ax(root: &std::path::Path, args: &[&str]) -> Value {
    let out = ax_command()
        .current_dir(root)
        .args(args)
        .output()
        .expect("spawn ax");
    assert!(
        out.status.success(),
        "ax {args:?}\nstdout {}\nstderr {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|error| panic!("{error}: {}", String::from_utf8_lossy(&out.stdout)))
}

/// The isolated home is in place before any test thread starts, so no test
/// reads the real home while another one is still setting the variables.
#[test]
fn the_home_is_isolated_before_any_test_runs() {
    // Deliberately no call to `isolated_home()` before reading the environment.
    let home = std::env::var_os("AX_HOME_DIR").map(std::path::PathBuf::from);
    let no_update = std::env::var_os("AX_NO_UPDATE_CHECK");
    assert_eq!(home.as_deref(), Some(isolated_home()));
    assert_eq!(
        std::env::var_os("HOME").as_deref(),
        Some(isolated_home().as_os_str())
    );
    assert_eq!(no_update.as_deref(), Some(std::ffi::OsStr::new("1")));
}

#[tokio::test]
async fn cue_lookup_matches_across_library_cli_and_mcp() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let init = ax_command()
        .current_dir(root)
        .args(["init"])
        .output()
        .expect("spawn ax init");
    assert!(
        init.status.success(),
        "ax init\nstdout {}\nstderr {}",
        String::from_utf8_lossy(&init.stdout),
        String::from_utf8_lossy(&init.stderr)
    );
    let stored = run_ax(
        root,
        &[
            "remember",
            "Copy every ax binary after a build.",
            "--title",
            "Ship together",
            "--trigger",
            "reinstall-all",
            "--json",
        ],
    );
    let id = stored["id"].as_str().unwrap().to_string();

    let cli = run_ax(root, &["recall", "--cue", "reinstall-all", "--json"]);
    let cli_id = cli["matches"][0]["id"].as_str().unwrap();
    let cli_score = cli["matches"][0]["score"].as_f64().unwrap();
    assert_eq!(cli_id, id);

    let db = ax_db::Database::open(&root.join(".ax").join("ax.db"))
        .await
        .unwrap();
    let library = ax_memory::search(
        db.pool(),
        &ax_memory::SearchRequest {
            cue: Some("reinstall-all".into()),
            limit: 3,
            ..ax_memory::SearchRequest::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(library[0].memory.id, id);
    assert!((library[0].score - cli_score).abs() < 0.001);

    isolated_home();
    let mut engine = ax_mcp::McpEngine::with_project_root(root.to_path_buf());
    let mcp = ax_mcp::call_tool(
        &mut engine,
        "ax_recall",
        serde_json::json!({ "cue": "reinstall-all", "limit": 3 }),
    )
    .await
    .unwrap();
    let mcp_id = mcp["matches"][0]["id"].as_str().unwrap();
    let mcp_score = mcp["matches"][0]["score"].as_f64().unwrap();
    assert_eq!(mcp_id, id);
    assert!((mcp_score - cli_score).abs() < 0.001);
}

const DAY_MS: i64 = 86_400_000;

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

async fn init_project(root: &std::path::Path) -> ax_db::Database {
    let init = ax_command()
        .current_dir(root)
        .args(["init"])
        .output()
        .expect("spawn ax init");
    assert!(
        init.status.success(),
        "ax init\nstderr {}",
        String::from_utf8_lossy(&init.stderr)
    );
    ax_db::Database::open(&root.join(".ax").join("ax.db"))
        .await
        .unwrap()
}

/// A fresh project's required policy alone exceeds the default preflight budget,
/// which would drop the memory block and make these checks vacuous.
fn room_for_memories(root: &std::path::Path) {
    let config_path = root.join("ax.json");
    let mut config: Value = std::fs::read_to_string(&config_path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_else(|| serde_json::json!({}));
    // 300 is the reserved memory slice. A pass must not depend on a 200_000 ceiling.
    config["context"]["budgetTokens"] = serde_json::json!(300);
    std::fs::write(&config_path, config.to_string()).unwrap();
}

async fn mcp(root: &std::path::Path, tool: &str, args: Value) -> Value {
    isolated_home();
    let mut engine = ax_mcp::McpEngine::with_project_root(root.to_path_buf());
    ax_mcp::call_tool(&mut engine, tool, args).await.unwrap()
}

fn ids(value: &Value, list: &str) -> Vec<String> {
    value[list]
        .as_array()
        .unwrap_or_else(|| panic!("no {list} in {value}"))
        .iter()
        .map(|item| item["id"].as_str().unwrap().to_string())
        .collect()
}

fn scores(value: &Value) -> Vec<f64> {
    value["matches"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["score"].as_f64().unwrap())
        .collect()
}

async fn demoted_turn(db: &ax_db::Database, root: &std::path::Path) {
    ax_memory::save_turn(
        db.pool(),
        &ax_memory::TurnRecord {
            id: "turn-91".into(),
            title: "Retention policy".into(),
            body: "Retention policy\nfiles: src/cache.rs".into(),
            files: vec!["src/cache.rs".into()],
        },
        now_ms() - 91 * DAY_MS,
    )
    .await
    .unwrap();
    let pruned = ax_memory::prune_turns(db.pool(), now_ms(), 90, &root.join("backups"))
        .await
        .unwrap();
    assert_eq!(pruned, 1);
}

#[tokio::test]
async fn a_demoted_turn_is_fetchable_by_id_and_cue_on_every_door() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let db = init_project(root).await;
    demoted_turn(&db, root).await;
    room_for_memories(root);

    let preflight = mcp(
        root,
        "ax_preflight",
        serde_json::json!({ "prompt": "Retention policy" }),
    )
    .await;
    let omitted = &preflight["contextBudget"]["omitted"];
    assert!(!omitted.to_string().contains("memories"), "{omitted}");
    assert!(!preflight.to_string().contains("turn-91"), "{preflight}");

    let library = ax_memory::search(
        db.pool(),
        &ax_memory::SearchRequest {
            id: Some("turn-91".into()),
            ..ax_memory::SearchRequest::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(library[0].memory.id, "turn-91");
    assert_eq!(library[0].memory.tier, "t3");

    let cli = run_ax(root, &["recall", "--id", "turn-91", "--json"]);
    let by_id = mcp(root, "ax_recall", serde_json::json!({ "id": "turn-91" })).await;
    assert_eq!(ids(&cli, "matches"), vec!["turn-91"]);
    assert_eq!(ids(&by_id, "matches"), vec!["turn-91"]);
    assert_eq!(cli["matches"][0]["tier"], "t3");
    assert_eq!(by_id["matches"][0]["tier"], "t3");
    assert_eq!(cli["cues"], by_id["cues"]);

    let cli_cue = run_ax(root, &["recall", "--cue", "retention-policy", "--json"]);
    let mcp_cue = mcp(
        root,
        "ax_recall",
        serde_json::json!({ "cue": "retention-policy" }),
    )
    .await;
    assert_eq!(ids(&cli_cue, "matches"), vec!["turn-91"]);
    assert_eq!(ids(&mcp_cue, "matches"), vec!["turn-91"]);
}

#[tokio::test]
async fn archive_recall_returns_the_same_ids_and_scores_on_every_door() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let db = init_project(root).await;
    demoted_turn(&db, root).await;
    ax_memory::remember(
        db.pool(),
        ax_memory::RememberInput {
            title: "Retention hot note".into(),
            body: "Retention policy for the hot set.".into(),
            kind: Some("decision".into()),
            tags: vec![],
            files: vec![],
            source: Some("test".into()),
        },
    )
    .await
    .unwrap();

    let library = ax_memory::search(
        db.pool(),
        &ax_memory::SearchRequest {
            query: "Retention".into(),
            depth: ax_memory::Depth::Archive,
            limit: 5,
            ..ax_memory::SearchRequest::default()
        },
    )
    .await
    .unwrap();
    let library_ids: Vec<String> = library.iter().map(|hit| hit.memory.id.clone()).collect();
    assert!(
        library_ids.contains(&"turn-91".to_string()),
        "{library_ids:?}"
    );
    assert!(library.iter().all(|hit| hit.memory.tier == "t3"));

    let cli = run_ax(
        root,
        &["recall", "Retention", "--depth", "archive", "--json"],
    );
    let archive = mcp(
        root,
        "ax_recall",
        serde_json::json!({ "query": "Retention", "depth": "archive", "limit": 5 }),
    )
    .await;
    assert_eq!(ids(&cli, "matches"), library_ids);
    assert_eq!(ids(&archive, "matches"), library_ids);
    // Both doors weigh the library score by use (ax_usage::history_use), and
    // the first call counts a use, so the factor may differ a little.
    for ((cli_score, mcp_score), hit) in scores(&cli).iter().zip(scores(&archive)).zip(&library) {
        for score in [*cli_score, mcp_score] {
            let factor = score / hit.score;
            assert!((0.2..=1.2).contains(&factor), "{score} vs {}", hit.score);
        }
    }
}

#[tokio::test]
async fn archive_history_lists_the_same_graph_changes_on_every_door() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let db = init_project(root).await;
    sqlx::query(
        "INSERT INTO nodes (id, kind, name, qualified_name, file_path, language, start_line, end_line, start_column, end_column, signature, updated_at)
         VALUES ('sym-1', 'function', 'save_turn', 'turns::save_turn', 'src/turns.rs', 'rust', 1, 4, 0, 1, 'fn save_turn()', 1)",
    )
    .execute(db.pool())
    .await
    .unwrap();
    ax_memory::capture_graph_episodes(db.pool()).await.unwrap();
    sqlx::query("UPDATE nodes SET signature = 'fn save_turn(now: i64)' WHERE id = 'sym-1'")
        .execute(db.pool())
        .await
        .unwrap();
    assert_eq!(
        ax_memory::capture_graph_episodes(db.pool()).await.unwrap(),
        1
    );

    let library = ax_memory::history(
        db.pool(),
        root,
        &ax_memory::HistoryQuery {
            query: "save_turn".into(),
            since_ms: None,
            until_ms: None,
            limit: 20,
            archive: true,
        },
    )
    .await
    .unwrap();
    let library_ids: Vec<String> = library.iter().map(|entry| entry.id.clone()).collect();
    assert!(
        library_ids.iter().any(|id| id.starts_with("graph-")),
        "{library_ids:?}"
    );

    let cli = run_ax(
        root,
        &["history", "save_turn", "--depth", "archive", "--json"],
    );
    let tool = mcp(
        root,
        "ax_history",
        serde_json::json!({ "query": "save_turn", "depth": "archive" }),
    )
    .await;
    assert_eq!(ids(&cli, "entries"), library_ids);
    assert_eq!(ids(&tool, "entries"), library_ids);

    let hot = run_ax(root, &["history", "save_turn", "--json"]);
    assert!(ids(&hot, "entries")
        .iter()
        .all(|id| !id.starts_with("graph-")));

    // `backup` is accepted by both surfaces and searches like `hot`.
    let backup_cli = run_ax(
        root,
        &["history", "save_turn", "--depth", "backup", "--json"],
    );
    let backup_tool = mcp(
        root,
        "ax_history",
        serde_json::json!({ "query": "save_turn", "depth": "backup" }),
    )
    .await;
    assert_eq!(ids(&backup_cli, "entries"), ids(&hot, "entries"));
    assert_eq!(ids(&backup_tool, "entries"), ids(&hot, "entries"));
}

async fn candidate(db: &ax_db::Database, turn: &str) -> String {
    let row = ax_memory::remember(
        db.pool(),
        ax_memory::RememberInput {
            title: format!("Use cues {turn}"),
            body: format!("We decided {turn} fetches by cue because names are exact."),
            kind: Some("decision".into()),
            tags: vec![],
            files: vec![],
            source: Some("consolidation".into()),
        },
    )
    .await
    .unwrap();
    sqlx::query("UPDATE memories SET status = 'candidate' WHERE id = ?")
        .bind(&row.id)
        .execute(db.pool())
        .await
        .unwrap();
    row.id
}

async fn status(db: &ax_db::Database, id: &str) -> String {
    sqlx::query_scalar("SELECT status FROM memories WHERE id = ?")
        .bind(id)
        .fetch_one(db.pool())
        .await
        .unwrap()
}

#[tokio::test]
async fn confirm_activates_a_candidate_from_every_door() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let db = init_project(root).await;

    let first = candidate(&db, "turn-cli").await;
    assert_eq!(status(&db, &first).await, "candidate");
    let cli = run_ax(root, &["remember", "--confirm", &first, "--json"]);
    assert_eq!(
        cli,
        serde_json::json!({ "ok": true, "id": first, "confirmed": true })
    );
    assert_eq!(status(&db, &first).await, "active");

    let second = candidate(&db, "turn-mcp").await;
    assert_ne!(second, first);
    let tool = mcp(
        root,
        "ax_remember",
        serde_json::json!({ "action": "confirm", "id": second }),
    )
    .await;
    assert_eq!(
        tool,
        serde_json::json!({ "ok": true, "id": second, "confirmed": true })
    );
    assert_eq!(status(&db, &second).await, "active");

    let third = candidate(&db, "turn-lib").await;
    assert!(ax_memory::confirm_memory(db.pool(), &third).await.unwrap());
    assert_eq!(status(&db, &third).await, "active");
}

fn first_position(text: &str, needles: &[&str]) -> Vec<Option<usize>> {
    needles.iter().map(|needle| text.find(needle)).collect()
}

#[tokio::test]
async fn preflight_lists_the_cue_hit_first_on_cli_and_mcp() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let db = init_project(root).await;
    ax_memory::remember(
        db.pool(),
        ax_memory::RememberInput {
            title: "Cache eviction notes".into(),
            body: "The build cache is slow. Cache eviction keeps the build cache small.".into(),
            kind: Some("note".into()),
            tags: vec![],
            files: vec![],
            source: Some("test".into()),
        },
    )
    .await
    .unwrap();
    ax_memory::remember_with_triggers(
        db.pool(),
        ax_memory::RememberInput {
            title: "Ship together".into(),
            body: "Copy every ax binary after a build.".into(),
            kind: Some("decision".into()),
            tags: vec![],
            files: vec![],
            source: Some("test".into()),
        },
        &["reinstall-all".to_string()],
    )
    .await
    .unwrap();

    room_for_memories(root);
    let prompt = "reinstall-all after the build cache is slow and cache eviction";
    let cli = run_ax(root, &["preflight", "--prompt", prompt, "--json"]).to_string();
    let tool = mcp(
        root,
        "ax_preflight",
        serde_json::json!({ "prompt": prompt }),
    )
    .await
    .to_string();
    for text in [&cli, &tool] {
        let found = first_position(text, &["Ship together", "Cache eviction notes"]);
        let (Some(cue), Some(other)) = (found[0], found[1]) else {
            panic!("both memories should be listed: {text}");
        };
        assert!(cue < other, "the cue hit must come first: {text}");
    }
}

#[tokio::test]
async fn depth_backup_and_feedback_keys_are_shared() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let init = ax_command()
        .current_dir(root)
        .args(["init"])
        .output()
        .expect("spawn ax init");
    assert!(init.status.success());
    let stored = run_ax(
        root,
        &[
            "remember",
            "Backup depth finds this unique phrase zztop",
            "--title",
            "BackupPhrase",
            "--json",
        ],
    );
    let id = stored["id"].as_str().unwrap().to_string();
    let db = ax_db::Database::open(&root.join(".ax").join("ax.db"))
        .await
        .unwrap();
    let _ = ax_memory::write_full_backup(db.pool(), root, 1)
        .await
        .unwrap();
    let backup = ax_memory::search(
        db.pool(),
        &ax_memory::SearchRequest {
            query: "zztop".into(),
            depth: ax_memory::Depth::Backup,
            limit: 5,
            ..ax_memory::SearchRequest::default()
        },
    )
    .await
    .unwrap();
    assert!(!backup.is_empty(), "backup depth should find the phrase");
    assert!(backup[0].why.is_some());
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    assert!(ax_memory::record_feedback(db.pool(), &id, true, now)
        .await
        .unwrap());
    db.close().await;
}

/// P14 plan decision 11 (finding F11, OD-37 answer 9): `ax remember --purge`
/// clears this project's reply caches, which may quote the purged memory,
/// and leaves another project's cached replies alone. The CLI door of the
/// R08 change; `ax_remember` and `ax_memory_manage` are tested in ax-mcp.
#[tokio::test]
async fn remember_purge_clears_the_project_reply_caches() {
    isolated_home();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let db = init_project(root).await;
    db.close().await;
    let other = tempfile::tempdir().unwrap();

    let secret = "Rotate the staging signing key every Friday.";
    let stored = run_ax(
        root,
        &["remember", secret, "--title", "Key rotation", "--json"],
    );
    let id = stored["id"].as_str().unwrap().to_string();

    // A reply that quoted the memory, in this project and in another one,
    // in the usage database the child `ax` shares with this process.
    let reply = format!("# Recall\n{secret}\n");
    let mine = ax_usage::stash_project_text(root, Some("ax_recall"), &reply)
        .await
        .unwrap();
    let theirs = ax_usage::stash_project_text(other.path(), Some("ax_recall"), &reply)
        .await
        .unwrap();
    assert!(ax_usage::expand_project_cached(root, &mine.id, 0, None)
        .await
        .is_ok());

    let purged = run_ax(root, &["remember", "--purge", &id, "--json"]);
    assert_eq!(purged["purged"], true, "{purged}");
    let cleared = &purged["replyCachesCleared"];
    assert!(
        cleared["contextRows"]
            .as_u64()
            .is_some_and(|rows| rows >= 1),
        "{purged}"
    );
    assert!(cleared["reuseRows"].as_u64().is_some(), "{purged}");
    assert!(
        ax_usage::expand_project_cached(root, &mine.id, 0, None)
            .await
            .is_err(),
        "the reply that quoted the purged memory is gone"
    );
    let kept = ax_usage::expand_project_cached(other.path(), &theirs.id, 0, None)
        .await
        .expect("another project's reply survives");
    assert!(kept.text.contains(secret));

    // Purging an id that is gone purges nothing and clears nothing.
    let again = run_ax(root, &["remember", "--purge", &id, "--json"]);
    assert_eq!(again["purged"], false, "{again}");
    assert!(again.get("replyCachesCleared").is_none(), "{again}");
}

/// `ax history import --vendor` and MCP `ax_history action=sources|import` give the
/// same fields and counts, and a second import adds nothing.
#[tokio::test]
async fn chat_import_counts_match_on_cli_and_mcp() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let init = ax_command()
        .current_dir(&root)
        .args(["init"])
        .output()
        .expect("spawn ax init");
    assert!(
        init.status.success(),
        "{}",
        String::from_utf8_lossy(&init.stderr)
    );
    // Other tests' history reads run the automatic import of the same home;
    // hold its throttle so only this test imports the chat below.
    let usage = ax_usage::open_pool().await.unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    sqlx::query(
        "INSERT OR REPLACE INTO ax_chat_import_run (vendor, last_run_ms) VALUES ('*auto', ?)",
    )
    .bind(now + 3_600_000)
    .execute(&usage)
    .await
    .unwrap();
    let session = format!("parity-{}", std::process::id());
    let rollout = isolated_home().join(format!(
        ".codex/sessions/2026/12/01/rollout-2026-12-01T10-00-00-{session}.jsonl"
    ));
    std::fs::create_dir_all(rollout.parent().unwrap()).unwrap();
    let lines = [
        serde_json::json!({"timestamp":"2026-12-01T10:00:00Z","type":"session_meta","payload":{"id": session,"cwd": root,"source":"cli"}}),
        serde_json::json!({"timestamp":"2026-12-01T10:00:01Z","type":"event_msg","payload":{"type":"task_started","turn_id":"t1"}}),
        serde_json::json!({"timestamp":"2026-12-01T10:00:02Z","type":"event_msg","payload":{"type":"user_message","message":"Parity request one"}}),
        serde_json::json!({"timestamp":"2026-12-01T10:00:09Z","type":"event_msg","payload":{"type":"agent_message","message":"Answer one"}}),
        serde_json::json!({"timestamp":"2026-12-01T10:30:01Z","type":"event_msg","payload":{"type":"task_started","turn_id":"t2"}}),
        serde_json::json!({"timestamp":"2026-12-01T10:30:02Z","type":"event_msg","payload":{"type":"user_message","message":"Parity request two"}}),
        serde_json::json!({"timestamp":"2026-12-01T10:30:09Z","type":"event_msg","payload":{"type":"agent_message","message":"Answer two"}}),
    ];
    let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
    std::fs::write(&rollout, text).unwrap();
    let project = root.display().to_string();

    let codex = |value: &Value| -> Value {
        value["vendors"]
            .as_array()
            .unwrap_or_else(|| panic!("no vendors in {value}"))
            .iter()
            .find(|v| v["vendor"] == "codex")
            .cloned()
            .unwrap()
    };
    let counts = |v: &Value| {
        (
            v["detected"].clone(),
            v["sessionsFound"].clone(),
            v["newSessions"].clone(),
            v["newTurns"].clone(),
            v["alreadyIndexed"].clone(),
        )
    };
    let cli = run_ax(
        &root,
        &[
            "history",
            "import",
            "--vendor",
            "codex",
            "--sources",
            "--project",
            &project,
            "--json",
        ],
    );
    let tool = mcp(
        &root,
        "ax_history",
        serde_json::json!({ "action": "sources", "vendor": "codex", "project": project }),
    )
    .await;
    assert_eq!(counts(&codex(&cli)), counts(&codex(&tool)), "{cli}\n{tool}");
    assert_eq!(codex(&cli)["newTurns"], 2, "{cli}");
    assert_eq!(codex(&cli)["alreadyIndexed"], 0, "{cli}");
    // Every field of the CLI answer is in the MCP answer, under the same name.
    for key in cli.as_object().unwrap().keys() {
        assert!(tool.get(key).is_some(), "MCP lacks {key}: {tool}");
    }

    // A dry run is a job: its preview rows are read a range at a time.
    let dry = mcp(
        &root,
        "ax_history",
        serde_json::json!({ "action": "import", "vendor": "codex", "dryRun": true, "project": project }),
    )
    .await;
    assert_eq!(dry["status"], "done", "{dry}");
    assert_eq!(codex(&dry)["newTurns"], 2, "{dry}");
    let page = mcp(
        &root,
        "ax_history",
        serde_json::json!({ "action": "import_status", "jobId": dry["jobId"], "offset": 0, "limit": 10 }),
    )
    .await;
    assert_eq!(page["preview"]["total"], 1, "{page}");
    let row = &page["preview"]["rows"][0];
    assert_eq!(row["vendor"], "codex", "{page}");
    assert_eq!(row["newTurns"], 2, "{page}");
    assert!(
        row["sessionId"].as_str().unwrap().starts_with("cx_"),
        "{page}"
    );

    let done = run_ax(
        &root,
        &[
            "history",
            "import",
            "--vendor",
            "codex",
            "--project",
            &project,
            "--json",
        ],
    );
    assert_eq!(codex(&done)["newTurns"], 2, "{done}");
    let again = mcp(
        &root,
        "ax_history",
        serde_json::json!({ "action": "import", "vendor": "codex", "project": project }),
    )
    .await;
    assert_eq!(codex(&again)["newTurns"], 0, "{again}");
    assert_eq!(codex(&again)["alreadyIndexed"], 2, "{again}");
    assert_eq!(again["status"], "done", "{again}");
    let missing = ax_mcp::call_tool(
        &mut ax_mcp::McpEngine::with_project_root(root.clone()),
        "ax_history",
        serde_json::json!({ "action": "import_status", "jobId": "cij_none" }),
    )
    .await;
    assert!(missing.is_err(), "{missing:?}");
    std::fs::remove_file(&rollout).unwrap();
}
