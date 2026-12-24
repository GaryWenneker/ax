//! The new-chat block gives an outcome whole when the vault holds more of it
//! than the turns file does.

use ax_memory::intel;

async fn open() -> (tempfile::TempDir, ax_db::Database) {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join(".ax")).unwrap();
    let db = ax_db::Database::open(&tmp.path().join(".ax/ax.db"))
        .await
        .unwrap();
    (tmp, db)
}

/// A turn memory as an IDE hook writes it.
async fn turn_memory(db: &ax_db::Database, id: &str, session: &str, turn: &str, outcome: &str) {
    let body = format!(
        "Install the new build\n\nChat: {session}, turn {turn}{}{outcome}",
        ax_memory::OUTCOME_MARKER
    );
    sqlx::query(
        "INSERT INTO memories (id, kind, title, body, tags, files, confidence, source, created_at, updated_at, session_id, turn_id)
         VALUES (?, 'turn', 'Install the new build', ?, '[]', '[]', 1.0, 'turn-hook', 1, 1, ?, ?)",
    )
    .bind(id)
    .bind(body)
    .bind(session)
    .bind(turn)
    .execute(db.pool())
    .await
    .unwrap();
}

#[tokio::test]
async fn the_end_of_an_outcome_the_turns_file_cut_comes_from_the_vault() {
    let (tmp, db) = open().await;
    let root = tmp.path();
    let whole = format!(
        "Installed and restarted. {}Click Always Allow in the window. Will you tell me when that is done?",
        "The server answers. ".repeat(100)
    );
    // What a build before 2026.13.15 kept in the turns file: the first 1,200 characters.
    let cut: String = whole.chars().take(1_199).chain(['…']).collect();
    let now = intel::now_ms();
    intel::record_turn(
        root,
        intel::TurnEnd {
            turn_id: "100".into(),
            session_id: "chat-a".into(),
            session_name: "Install".into(),
            request: "Install the new build".into(),
            outcome: cut.clone(),
            at_ms: now - 1_000,
            ..Default::default()
        },
    )
    .unwrap();
    turn_memory(&db, "turn-a", "chat-a", "100", &whole).await;
    // Another chat's turn 100 says something else: never taken for this one.
    turn_memory(&db, "turn-b", "chat-b", "100", "Something else entirely.").await;

    let mut resume = intel::resume(root, "", &[], "me", 3, now, &intel::prompt_as_is).unwrap();
    assert!(resume.sessions[0].ended.ends_with('…'));
    intel::with_whole_outcomes(db.pool(), &mut resume).await;
    assert!(
        resume.sessions[0]
            .ended
            .ends_with("Will you tell me when that is done?"),
        "{}",
        resume.sessions[0].ended
    );
    let text = intel::format_resume(&resume, intel::RESUME_BUDGET_CHARS);
    assert!(
        text.contains("Ended (turn 100): Installed and restarted.")
            && text
                .contains("Click Always Allow in the window. Will you tell me when that is done?"),
        "{text}"
    );

    // The vault's turn does not start like the kept outcome: left alone.
    assert_eq!(
        intel::whole_outcome(db.pool(), "chat-b", "100", "Installed and restarted. More").await,
        None
    );
    // Nothing longer in the vault: left alone.
    assert_eq!(
        intel::whole_outcome(db.pool(), "chat-b", "100", "Something else entirely.").await,
        None
    );

    let mut detail = intel::resume_session(root, "chat-a", 3, &intel::prompt_as_is).unwrap();
    intel::with_whole_outcomes_of(db.pool(), &mut detail).await;
    assert!(
        intel::format_resume_session(&detail, intel::RESUME_SESSION_BUDGET_CHARS)
            .ends_with("Will you tell me when that is done?")
    );
}
