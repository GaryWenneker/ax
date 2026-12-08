//! P13-C01 (AX-SPEC-INTELLIGENCE-001 P13.A, audit P13-R10 F02, SV-F01 and
//! SV-F05): a remote answer names no path or program of the server machine.
//!
//! - `ax_settings get` shows only whether the trainer command, its working
//!   folder and the base models are set; the CLI on the machine shows them.
//! - `ax_seeding` `instructions` and `repair` cut the reason of a surface
//!   outside the project (its absolute path and where its link leads) to
//!   that fact, in `surfaces[].issues` as in `kept`.
//! - `ax_seeding` `repair` with `dryRun` answers as `instructions` and leaves
//!   no admin-log row; a repair that wrote leaves one, never marked dry.
//!
//! This binary has a machine file of its own (`<isolated home>/.ax/
//! config.json`), written once before any call.
mod common;

use ax_mcp::remote::{
    auth::TokenVerifier,
    config::{Project, RemoteConfig},
    server::{router, RemoteState},
};
use axum::{http::StatusCode, Router};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;

const ADMIN_KEY: &str = "p13-redaction-admin-key";

/// The trainer of the machine file: a program, an argument and a folder
/// that must never reach a remote caller.
const TRAINER_PROGRAM: &str = "/opt/p13-hidden/bin/train";
const TRAINER_ARG: &str = "--p13-hidden-arg";

fn trainer_dir() -> PathBuf {
    common::isolate_process().join("p13-hidden-trainer-dir")
}

/// The isolated home, the global database and the machine file with a
/// trainer, once for the process.
fn isolate() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    let base = common::isolate_process();
    ONCE.call_once(|| {
        std::env::set_var("AX_GLOBAL_DB", base.join("global.db"));
        let ax = base.join("home").join(".ax");
        std::fs::create_dir_all(&ax).unwrap();
        let machine = json!({ "learnedMemory": { "training": { "trainer": {
            "command": [TRAINER_PROGRAM, TRAINER_ARG],
            "workingDir": trainer_dir()
        }}}});
        std::fs::write(ax.join("config.json"), machine.to_string()).unwrap();
    });
}

/// One project, alpha, with an admin key.
async fn fixture() -> (tempfile::TempDir, Router, PathBuf) {
    isolate();
    let dir = tempfile::tempdir().unwrap();
    let alpha: Project = common::indexed_project(dir.path(), "alpha").await;
    let root = alpha.root.clone();
    let mut config: RemoteConfig = common::remote_config(
        vec![alpha],
        vec![common::api_key("adm", ADMIN_KEY, "alpha", true, true)],
    );
    config.validate().unwrap();
    let config = Arc::new(config);
    let verifier = TokenVerifier::with_keys(
        config.clone(),
        common::signing().jwks.clone(),
        reqwest::Client::new(),
    );
    (dir, router(RemoteState::new(config, verifier)), root)
}

/// One successful `tools/call` with the admin key over remote MCP in a
/// fresh session; its `structuredContent`.
async fn admin_call(app: &Router, tool: &str, args: Value) -> Value {
    let (status, headers, body) = common::post(
        app,
        "alpha",
        Some(ADMIN_KEY),
        None,
        common::initialize_request("p13-redaction-test"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let session = headers
        .get("mcp-session-id")
        .and_then(|v| v.to_str().ok())
        .expect("session id")
        .to_owned();
    let (status, _, body) = common::post(
        app,
        "alpha",
        Some(ADMIN_KEY),
        Some(&session),
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":tool,"arguments":args}}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{tool}: {body}");
    assert_ne!(body["result"]["isError"], json!(true), "{tool}: {body}");
    body["result"]["structuredContent"].clone()
}

/// Every form of `path` an answer could name: as given and canonical.
#[cfg(unix)]
fn forms(path: &std::path::Path) -> Vec<String> {
    let mut forms = vec![path.display().to_string()];
    if let Ok(real) = path.canonicalize() {
        forms.push(real.display().to_string());
    }
    forms
}

#[tokio::test]
async fn remote_settings_show_only_whether_the_trainer_is_set() {
    let (_dir, app, _root) = fixture().await;
    let out = admin_call(&app, "ax_settings", json!({})).await;
    let settings = &out["settings"];
    let set = "set on the server machine (not shown remotely)";
    assert_eq!(
        settings["learnedMemory.training.trainer.command"], set,
        "{out}"
    );
    assert_eq!(
        settings["learnedMemory.training.trainer.workingDir"], set,
        "{out}"
    );
    assert_eq!(settings["learnedMemory.training.baseModels"], "", "{out}");
    let text = out.to_string();
    for hidden in [TRAINER_PROGRAM, TRAINER_ARG, "p13-hidden-trainer-dir"] {
        assert!(!text.contains(hidden), "{hidden}: {text}");
    }
}

#[cfg(unix)]
#[tokio::test]
async fn remote_seeding_names_no_server_path_and_logs_no_dry_run() {
    let (_dir, app, root) = fixture().await;
    // AGENTS.md (a baseline surface) links to a file outside the project.
    let outside = tempfile::tempdir().unwrap();
    let target = outside.path().join("p13-outside-agents.md");
    std::fs::write(&target, "# Someone else's file\n").unwrap();
    let agents = root.join("AGENTS.md");
    let _ = std::fs::remove_file(&agents);
    std::os::unix::fs::symlink(&target, &agents).unwrap();
    let mut hidden = forms(outside.path());
    hidden.extend(forms(&root));

    let shown = "outside the project; not written";
    let check_surfaces = |answer: &Value| {
        let surfaces = answer["surfaces"].as_array().expect("surfaces");
        let agents = surfaces
            .iter()
            .find(|s| s["label"] == "AGENTS.md")
            .unwrap_or_else(|| panic!("AGENTS.md: {answer}"));
        assert_eq!(agents["outside"], true, "{agents}");
        assert_eq!(agents["issues"], json!([shown]), "{agents}");
        let text = answer.to_string();
        for path in &hidden {
            assert!(!text.contains(path.as_str()), "{path}: {text}");
        }
    };

    let checked = admin_call(&app, "ax_seeding", json!({"action": "instructions"})).await;
    check_surfaces(&checked);

    // A dry-run repair answers as instructions and is not logged.
    let dry = admin_call(
        &app,
        "ax_seeding",
        json!({"action": "repair", "dryRun": true}),
    )
    .await;
    assert_eq!(dry["action"], "instructions", "{dry}");
    assert_eq!(dry["dryRun"], true, "{dry}");
    assert!(dry.get("fixed").is_none(), "{dry}");
    check_surfaces(&dry);
    let log = |answer: Value| answer["rows"].as_array().cloned().unwrap_or_default();
    let rows = log(admin_call(
        &app,
        "ax_admin",
        json!({"action": "log", "event": "seeding.repair"}),
    )
    .await);
    assert!(rows.is_empty(), "a dry run is not logged: {rows:?}");

    // A repair keeps the outside file and names it without a path.
    let repaired = admin_call(&app, "ax_seeding", json!({"action": "repair"})).await;
    assert_eq!(repaired["action"], "repair", "{repaired}");
    check_surfaces(&repaired);
    assert!(
        repaired["kept"]
            .as_array()
            .unwrap()
            .iter()
            .any(|k| k == &json!(format!("AGENTS.md ({shown})"))),
        "{repaired}"
    );
    assert_eq!(
        std::fs::read_to_string(&target).unwrap(),
        "# Someone else's file\n"
    );
    let rows = log(admin_call(
        &app,
        "ax_admin",
        json!({"action": "log", "event": "seeding.repair"}),
    )
    .await);
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert!(rows[0]["details"].get("dryRun").is_none(), "{rows:?}");
}
