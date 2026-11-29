use ax_pi::read_guard_ids;

#[test]
fn the_read_guard_uses_the_current_turn_and_keeps_the_placeholder_without_one() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join(".ax")).unwrap();
    let db = root.join(".ax/ax.db");
    std::fs::write(&db, "").unwrap();

    assert_eq!(
        read_guard_ids(&db, "caller"),
        ("caller".to_string(), "read-guard".to_string())
    );

    std::fs::create_dir_all(root.join(".ax/turns")).unwrap();
    std::fs::write(
        root.join(".ax/turns/current.json"),
        r#"{"session_id":"conv-1","turn_id":"gen-1"}"#,
    )
    .unwrap();
    assert_eq!(
        read_guard_ids(&db, "caller"),
        ("conv-1".to_string(), "gen-1".to_string())
    );
}

#[tokio::test]
async fn note_read_guard_records_advice_under_the_current_turn() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join(".ax/ax.db");

    // No database: nothing is created.
    ax_pi::note_read_guard(
        &db,
        "caller",
        "rg",
        serde_json::json!({"pattern": "UserService", "path": "src/"}),
        vec!["UserService".into()],
        Vec::new(),
    )
    .await
    .unwrap();
    assert!(!db.exists());

    std::fs::create_dir_all(dir.path().join(".ax/turns")).unwrap();
    std::fs::write(&db, "").unwrap();
    std::fs::write(
        dir.path().join(".ax/turns/current.json"),
        r#"{"session_id":"conv-1","turn_id":"gen-1"}"#,
    )
    .unwrap();
    ax_pi::note_read_guard(
        &db,
        "caller",
        "rg",
        serde_json::json!({"pattern": "UserService", "path": "src/"}),
        vec!["UserService".into()],
        Vec::new(),
    )
    .await
    .unwrap();

    let (text, json) = ax_pi::read_optimization(&db).await.unwrap();
    let items = json["items"].as_array().expect("items");
    assert_eq!(items.len(), 1, "{json}");
    assert!(text.contains("ax_explore"), "{text}");
    let (_, economics) = ax_pi::read_economics(&db, Some("conv-1"), "USD", None)
        .await
        .unwrap();
    assert_eq!(economics["session_id"], "conv-1", "{economics}");
}

async fn guarded_read(db: &std::path::Path, path: &std::path::Path) {
    let shown = path.display().to_string();
    ax_pi::note_read_guard(
        db,
        "caller",
        "read",
        serde_json::json!({ "path": shown }),
        Vec::new(),
        vec![shown.clone()],
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn a_guarded_read_records_the_size_of_the_file_it_would_have_read() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".ax")).unwrap();
    let db = dir.path().join(".ax/ax.db");
    std::fs::write(&db, "").unwrap();
    let big = dir.path().join("big.rs");
    std::fs::write(&big, "x".repeat(8_000)).unwrap();
    guarded_read(&db, &big).await;

    let (text, json) = ax_pi::read_optimization(&db).await.unwrap();
    let items = json["items"].as_array().expect("items");
    assert_eq!(items.len(), 1, "{json}");
    let item = &items[0];
    assert_eq!(item["label"], "read");
    assert_eq!(item["alternative"], "ax_node");
    assert_eq!(item["source"], "read-guard");
    assert_eq!(item["rule"], "indexed-read");
    assert_eq!(item["calls"], 1);
    // 8,000 bytes / 4 = 2,000 tokens; the graph answer is estimated at 640.
    assert_eq!(item["tokens"], 2_000);
    assert_eq!(item["avoidable_tokens"], 1_360);
    assert_eq!(item["measured"], true);
    assert_eq!(json["total_estimated_avoidable_tokens"], 1_360);
    assert!(text.contains("1. read\n   use: ax_node"), "{text}");
}

#[tokio::test]
async fn a_guarded_read_rounds_the_size_up_and_never_estimates_the_alternative_above_it() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".ax")).unwrap();
    let db = dir.path().join(".ax/ax.db");
    std::fs::write(&db, "").unwrap();
    let small = dir.path().join("small.rs");
    std::fs::write(&small, "x".repeat(401)).unwrap();
    guarded_read(&db, &small).await;

    let (_, json) = ax_pi::read_optimization(&db).await.unwrap();
    let item = &json["items"][0];
    // 401 bytes round up to 101 tokens, under the 640 of a graph answer: nothing to avoid.
    assert_eq!(item["tokens"], 101);
    assert_eq!(item["avoidable_tokens"], 0);
    assert_eq!(item["measured"], true);
}

#[tokio::test]
async fn a_guarded_read_of_a_missing_file_and_a_search_stay_unmeasured() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".ax")).unwrap();
    let db = dir.path().join(".ax/ax.db");
    std::fs::write(&db, "").unwrap();
    guarded_read(&db, &dir.path().join("gone.rs")).await;
    ax_pi::note_read_guard(
        &db,
        "caller",
        "rg",
        serde_json::json!({"pattern": "UserService"}),
        vec!["UserService".into()],
        Vec::new(),
    )
    .await
    .unwrap();

    let (text, json) = ax_pi::read_optimization(&db).await.unwrap();
    let items = json["items"].as_array().expect("items");
    assert_eq!(items.len(), 2, "{json}");
    for item in items {
        assert_eq!(item["tokens"], 0, "{item}");
        assert_eq!(item["measured"], false, "{item}");
    }
    assert!(text.contains("size not measured"), "{text}");
}

#[tokio::test]
async fn a_guarded_read_of_a_folder_stays_unmeasured() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".ax")).unwrap();
    let db = dir.path().join(".ax/ax.db");
    std::fs::write(&db, "").unwrap();
    guarded_read(&db, dir.path()).await;

    let (_, json) = ax_pi::read_optimization(&db).await.unwrap();
    let item = &json["items"][0];
    assert_eq!(item["label"], "read");
    assert_eq!(item["tokens"], 0);
    assert_eq!(item["measured"], false);
}

/// The only test in this file that reads the usage database, so it may point
/// `AX_USAGE_DB` at its own file for the life of the process.
#[tokio::test]
async fn read_advice_joins_the_stored_advice_with_the_call_log() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".ax")).unwrap();
    let db = dir.path().join(".ax/ax.db");
    std::fs::write(&db, "").unwrap();
    let big = dir.path().join("big.rs");
    std::fs::write(&big, "x".repeat(8_000)).unwrap();
    guarded_read(&db, &big).await;

    std::env::set_var("AX_USAGE_DB", dir.path().join("usage.db"));
    let pool = ax_usage::open_pool().await.unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    sqlx::query(
        "INSERT INTO mcp_call_log (tool, project, response_chars, response_tokens_est, ok, created_at)
         VALUES ('ax_explore', '/p', 0, 6000, 1, ?)",
    )
    .bind(now - 1_000)
    .execute(&pool)
    .await
    .unwrap();

    let (text, json, error) = ax_pi::read_advice(&db, "/p").await.unwrap();
    assert_eq!(error, None);
    let seen: Vec<(&str, &str, u64)> = json["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| {
            (
                i["label"].as_str().unwrap(),
                i["source"].as_str().unwrap(),
                i["avoidable_tokens"].as_u64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        seen,
        vec![
            ("ax_explore", "call-log", 4_000),
            ("read", "read-guard", 1_360)
        ]
    );
    assert_eq!(json["total_estimated_avoidable_tokens"], 5_360);
    assert!(
        text.contains("1. ax_explore") && text.contains("2. read"),
        "{text}"
    );
}
