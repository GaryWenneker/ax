//! Phase G: what the admin page reads. Sync metrics, the last known state of
//! uploading clients, and the offline settings, through the same calls the
//! `ax_offline` tool makes.

use std::time::SystemTime;

use ax_memory::offline::project_identity;
use ax_offline::clients::{self, ClientReport};
use ax_offline::{Event, EventType, Limits, Spool, Trigger};
use serde_json::json;

fn usage_db_once() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let dir = tempfile::tempdir().unwrap().keep();
        std::env::set_var("AX_USAGE_DB", dir.join("usage.db").display().to_string());
    });
}

struct Project {
    _tmp: tempfile::TempDir,
    root: std::path::PathBuf,
    db: ax_db::Database,
    project: String,
}

async fn project(ax_json: Option<&str>) -> Project {
    usage_db_once();
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    std::fs::create_dir_all(root.join(".ax")).unwrap();
    if let Some(text) = ax_json {
        std::fs::write(root.join("ax.json"), text).unwrap();
    }
    let db = ax_db::Database::open(&root.join(".ax/ax.db"))
        .await
        .unwrap();
    let project = project_identity(db.pool()).await.unwrap();
    Project {
        _tmp: tmp,
        root,
        db,
        project,
    }
}

#[tokio::test]
async fn an_import_leaves_its_metrics_for_the_status() {
    let p = project(None).await;
    let before = ax_usage::offline::status_json(&p.root, Some(p.db.pool())).await;
    // No spool yet: nothing to report, and no invented zeros.
    assert!(before["status"].is_null(), "{before}");

    let (spool, _) = Spool::init(&p.root, Some(&p.project), Limits::default()).unwrap();
    let e = Event::new(
        EventType::DecisionRecorded,
        &p.project,
        "offline:a",
        0,
        "agent",
        json!({"body": "b"}),
    );
    spool.publish(&e).unwrap();
    ax_usage::offline::sync_for(&p.root, p.db.pool(), Trigger::Manual)
        .await
        .unwrap();

    let status = ax_usage::offline::status_json(&p.root, Some(p.db.pool())).await;
    let sync = &status["sync"];
    assert_eq!(sync["runs"], 1, "{status}");
    assert_eq!(sync["last_outcome"], "done");
    assert_eq!(sync["last_trigger"], "manual");
    assert_eq!(sync["last_counts"]["accepted"], 1);
    assert!(sync["last_success_at"].is_string());
    assert!(sync["last_error"].is_null());
    assert_eq!(status["triggers"]["autoSync"], true);
    // A write key may read the status; clients are not part of it.
    assert!(status.get("clients").is_none());
}

#[tokio::test]
async fn an_upload_keeps_the_clients_own_counts_as_last_known() {
    let server = project(None).await;
    let e = Event::new(
        EventType::DecisionRecorded,
        &server.project,
        "offline:c",
        0,
        "agent",
        json!({"body": "b"}),
    );
    let body = serde_json::to_string(&e).unwrap();
    let report = clients::parse_report(
        &json!({"client_id": "0123abcd0123abcd", "label": "ci runner", "pending": 4}),
    )
    .unwrap();
    ax_usage::offline::import_submitted_from(
        &server.root,
        server.db.pool(),
        &[(e.event_id.clone(), body)],
        Some(report),
        &ax_offline::Submitter::Local,
    )
    .await
    .unwrap();
    let spool = Spool::open(&server.root, Limits::default()).unwrap();
    let all = clients::list(&spool, SystemTime::now());
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].state, "RECENT");
    assert_eq!(all[0].report.pending, Some(4));
    // What the client did not say stays unknown.
    assert_eq!(all[0].report.conflicts, None);
    assert_eq!(
        all[0].report,
        ClientReport {
            client_id: "0123abcd0123abcd".into(),
            label: Some("ci runner".into()),
            pending: Some(4),
            ..Default::default()
        }
    );
}

#[tokio::test]
async fn settings_show_what_the_project_sets_and_a_save_takes_effect() {
    let p = project(Some(r#"{"offline": {"retention_days": 9}}"#)).await;
    let settings = ax_usage::offline::settings_json(&p.root);
    assert_eq!(settings["effective"]["retention_days"], 9);
    assert_eq!(settings["project"]["retention_days"], 9);

    let changes = json!({"auto_sync": false, "retention_days": 30});
    ax_offline::config::save_project(&p.root, changes.as_object().unwrap()).unwrap();
    let settings = ax_usage::offline::settings_json(&p.root);
    assert_eq!(settings["effective"]["retention_days"], 30);
    assert_eq!(settings["effective"]["auto_sync"], false);
    Spool::init(&p.root, Some(&p.project), Limits::default()).unwrap();
    let status = ax_usage::offline::status_json(&p.root, Some(p.db.pool())).await;
    assert_eq!(status["triggers"]["preflight"], false);
    assert_eq!(status["triggers"]["periodicSeconds"], 0);
}
