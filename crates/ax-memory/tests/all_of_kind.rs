use ax_memory::{all_of_kind, remember, RememberInput};

/// T-012: a full listing of one kind is not capped like a ranked recall (25).
#[tokio::test]
async fn every_memory_of_a_kind_comes_back_past_the_recall_cap() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    std::fs::create_dir_all(root.join(".ax")).unwrap();
    let db = ax_db::Database::open(&root.join(".ax/ax.db"))
        .await
        .unwrap();
    for i in 0..60 {
        remember(
            db.pool(),
            RememberInput {
                title: format!("Decision number {i}"),
                body: format!("We chose option {i} because reason {i}."),
                kind: Some("decision".into()),
                ..RememberInput::default()
            },
        )
        .await
        .unwrap();
    }
    remember(
        db.pool(),
        RememberInput {
            title: "A fix".into(),
            body: "Something else entirely.".into(),
            kind: Some("fix".into()),
            ..RememberInput::default()
        },
    )
    .await
    .unwrap();

    let decisions = all_of_kind(db.pool(), "decision").await.unwrap();
    let fixes = all_of_kind(db.pool(), "fix").await.unwrap();
    let none = all_of_kind(db.pool(), "convention").await.unwrap();
    db.close().await;

    assert_eq!(decisions.len(), 60);
    assert!(decisions.iter().all(|m| m.memory.kind == "decision"));
    let mut titles: Vec<_> = decisions.iter().map(|m| m.memory.title.clone()).collect();
    titles.sort();
    titles.dedup();
    assert_eq!(titles.len(), 60, "no memory listed twice");
    assert_eq!(fixes.len(), 1);
    assert!(none.is_empty());
}
