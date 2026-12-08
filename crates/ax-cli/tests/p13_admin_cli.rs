//! P13-R09 (AX-SPEC-INTELLIGENCE-001 P13.C and P13.G, plan decisions 4, 5
//! and 6): `ax admin log`, `ax admin governance` and `ax learned-memory list`
//! through the real binary.
//!
//! - `ax admin log` reads the admin log of one project from the global
//!   database: the admin namespaces only (settings, seeding, learned memory,
//!   admin), never an operational row, and a bad filter is `invalid` (exit 9).
//! - `ax admin governance` is `disabled` without `governance.stateFile`; with
//!   it, Pink Gate is PAUSED whatever the file says.
//! - `ax learned-memory list` is `prohibited` (exit 8) while learned memory is
//!   off, and pages the derived records once it is on.
//!
//! The admin-log rows are written in-process into the global database of the
//! shared temporary home (`common::isolated_home()`), which the child `ax`
//! reads as well.

mod common;

use std::path::Path;
use std::process::Command;

use serde_json::{json, Value};

/// Run `ax` in `root` with the shared temporary home of this binary.
fn ax(root: &Path, args: &[&str]) -> (i32, String, String) {
    let output = common::ax_command()
        .current_dir(root)
        .args(args)
        .output()
        .expect("spawn ax");
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// Run `ax` with `home` as its home directory.
fn ax_in(home: &Path, root: &Path, args: &[&str]) -> (i32, String, String) {
    let mut cmd = Command::new(common::ax_bin());
    common::isolate(&mut cmd, home);
    let output = cmd.current_dir(root).args(args).output().expect("spawn ax");
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// The JSON a successful command printed.
fn parsed(args: &[&str], (code, out, err): (i32, String, String)) -> Value {
    assert_eq!(code, 0, "{args:?} failed\nstdout: {out}\nstderr: {err}");
    serde_json::from_str(&out)
        .unwrap_or_else(|error| panic!("not JSON ({error}): {out}\nstderr: {err}"))
}

/// Writes one row the way the remote server does (`admin_audit`).
async fn record(pool: &sqlx::SqlitePool, entry: ax_mcp::admin_tool::AuditEntry, project: &str) {
    let mut details = entry.details;
    details["via"] = json!("remote-mcp");
    ax_global_db::access::audit(
        pool,
        None,
        None,
        &entry.event,
        entry.subject_type,
        project,
        &details,
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn admin_log_shows_the_admin_rows_of_one_project_only() {
    const PROJECT: &str = "p13cli";
    let global = common::isolated_home().join("global.db");
    let cwd = tempfile::tempdir().unwrap();
    let log = |extra: &[&str]| {
        let mut args = vec!["admin", "log", "--project", PROJECT];
        args.extend_from_slice(extra);
        args.push("--json");
        ax(cwd.path(), &args)
    };
    let log_json = |extra: &[&str]| {
        let out = log(extra);
        parsed(extra, out)
    };

    // Nothing recorded yet.
    let empty = log_json(&[]);
    assert_eq!(empty["rows"], json!([]), "{empty}");
    assert_eq!(empty["project"], PROJECT, "{empty}");

    let pool = ax_global_db::open_and_init(&global).await.unwrap();
    let set = ax_mcp::admin_tool::write_entry(
        "ax_settings",
        &json!({"action": "set", "values": {"memoryProviders.enabled": true}}),
        None,
        PROJECT,
    )
    .expect("a settings.set row");
    record(&pool, set, PROJECT).await;
    let denied = ax_mcp::admin_tool::denied_entry(
        "ax_settings",
        &json!({"action": "set", "values": {"learnedMemory.training.enabled": true}}),
        PROJECT,
    )
    .expect("a settings.denied row");
    record(&pool, denied, PROJECT).await;
    // An operational row of the same project, and an admin row of another
    // project: neither is in this project's admin log.
    ax_global_db::access::audit(
        &pool,
        None,
        None,
        "plugin.denied",
        "plugin",
        PROJECT,
        &json!({"project": PROJECT, "plugin": "x"}),
    )
    .await
    .unwrap();
    let other = ax_mcp::admin_tool::write_entry(
        "ax_settings",
        &json!({"action": "set", "values": {"memoryProviders.enabled": true}}),
        None,
        "p13cli-other",
    )
    .unwrap();
    record(&pool, other, "p13cli-other").await;
    pool.close().await;

    let page = log_json(&[]);
    let rows = page["rows"].as_array().expect("rows");
    let events: Vec<&str> = rows.iter().filter_map(|r| r["event"].as_str()).collect();
    assert_eq!(events, ["settings.denied", "settings.set"], "{page}");
    for row in rows {
        assert_eq!(row["details"]["project"], PROJECT, "{row}");
        assert_eq!(row["subjectType"], "settings", "{row}");
        assert!(!row.to_string().contains("training"), "{row}");
    }
    assert_eq!(
        rows[1]["details"]["keys"],
        json!(["memoryProviders.enabled"]),
        "{page}"
    );

    // One row per page: the next page starts before the last id.
    let first = log_json(&["--limit", "1"]);
    assert_eq!(first["rows"].as_array().map(Vec::len), Some(1), "{first}");
    let next = first["next"].as_i64().expect("next");
    let before = next.to_string();
    let second = log_json(&["--limit", "1", "--before", &before]);
    assert_eq!(second["rows"][0]["event"], "settings.set", "{second}");

    // A filter on a subject type that is not an admin namespace finds nothing.
    let plugin = log_json(&["--subject-type", "plugin"]);
    assert_eq!(plugin["rows"], json!([]), "{plugin}");

    // Bad filters are `invalid` (exit 9).
    for extra in [&["--subject-type", "Settings"][..], &["--limit", "0"][..]] {
        let (code, out, err) = log(extra);
        assert_eq!(code, 9, "{extra:?}\nstdout: {out}\nstderr: {err}");
        assert!(err.contains("invalid"), "{extra:?}: {err}");
    }
}

#[test]
fn governance_is_disabled_without_the_setting_and_pink_gate_is_always_paused() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    let (code, out, err) = ax(root, &["init", &root.display().to_string()]);
    assert_eq!(code, 0, "ax init failed\nstdout: {out}\nstderr: {err}");

    let args = ["admin", "governance", "--json"];
    let off = parsed(&args, ax(root, &args));
    assert_eq!(off["state"], "disabled", "{off}");
    assert_eq!(off["pinkGate"]["status"], "PAUSED", "{off}");

    let ax_json = root.join("ax.json");
    let mut config: Value = std::fs::read_to_string(&ax_json)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}));
    config["governance"] = json!({"stateFile": "gov/state.json"});
    std::fs::write(&ax_json, serde_json::to_string_pretty(&config).unwrap()).unwrap();
    std::fs::create_dir_all(root.join("gov")).unwrap();
    let state = json!({
        "phases": {"P13": {"title": "AX Admin", "status": "IMPLEMENTED"}},
        "owner_decisions": ["OD-35"],
        "pink_gate": {"status": "ACTIVE", "scoring_enabled": true}
    });
    let state_text = serde_json::to_string_pretty(&state).unwrap();
    std::fs::write(root.join("gov/state.json"), &state_text).unwrap();

    let on = parsed(&args, ax(root, &args));
    assert_eq!(on["state"], "enabled", "{on}");
    assert_eq!(on["pinkGate"]["status"], "PAUSED", "{on}");
    assert_eq!(on["pinkGate"]["scoringEnabled"], json!(false), "{on}");
    assert!(
        on["warnings"].as_array().is_some_and(|w| !w.is_empty()),
        "{on}"
    );
    // Read only.
    assert_eq!(
        std::fs::read_to_string(root.join("gov/state.json")).unwrap(),
        state_text
    );
}

#[test]
fn learned_memory_list_is_prohibited_while_off_and_pages_once_on() {
    let home = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    let (home, root) = (home.path(), project.path());
    let (code, out, err) = ax_in(home, root, &["init", &root.display().to_string()]);
    assert_eq!(code, 0, "ax init failed\nstdout: {out}\nstderr: {err}");

    let (code, out, err) = ax_in(home, root, &["learned-memory", "list", "--json"]);
    assert_eq!(
        code, 8,
        "prohibited while off\nstdout: {out}\nstderr: {err}"
    );
    assert!(err.contains("prohibited"), "{err}");

    for (title, body) in [
        ("Billing currency", "Invoices are issued monthly in euros."),
        ("Log retention", "Request logs are kept for thirty days."),
    ] {
        let remember = json!({"kind": "decision", "title": title, "body": body}).to_string();
        let args = ["tool", "ax_remember", "--args", &remember, "--json"];
        parsed(&args, ax_in(home, root, &args));
    }
    let config = home.join(".ax").join("config.json");
    std::fs::create_dir_all(config.parent().unwrap()).unwrap();
    let mut machine: Value = std::fs::read_to_string(&config)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}));
    machine["memoryProviders"] = json!({"enabled": true, "providers": {"learned": true}});
    std::fs::write(&config, serde_json::to_string_pretty(&machine).unwrap()).unwrap();
    let args = ["learned-memory", "consolidate", "--json"];
    parsed(&args, ax_in(home, root, &args));

    let args = ["learned-memory", "list", "--limit", "1", "--json"];
    let page = parsed(&args, ax_in(home, root, &args));
    let records = page["records"].as_array().expect("records");
    assert!(records.len() <= 1, "{page}");
    assert_eq!(page["limit"], json!(1), "{page}");

    // A limit below 1 is a usage error (clap, exit 2).
    let (code, out, err) = ax_in(home, root, &["learned-memory", "list", "--limit", "0"]);
    assert_eq!(code, 2, "usage error\nstdout: {out}\nstderr: {err}");
}
