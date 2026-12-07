//! `ax learned-memory` through the real binary, each test with a home
//! directory of its own (learned memory is switched on in the machine config).
//! Docs: docs/LEARNED_MEMORY.md.

mod common;

use std::path::Path;
use std::process::Command;

use serde_json::Value;

/// Run `ax` in `root` with `home` as its home directory.
fn ax(home: &Path, root: &Path, args: &[&str]) -> (i32, String, String) {
    let mut cmd = Command::new(common::ax_bin());
    common::isolate(&mut cmd, home);
    let output = cmd.current_dir(root).args(args).output().expect("spawn ax");
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// Run `ax` and parse its stdout as JSON; the command must succeed.
fn ax_json(home: &Path, root: &Path, args: &[&str]) -> Value {
    let (code, out, err) = ax(home, root, args);
    assert_eq!(code, 0, "{args:?} failed\nstdout: {out}\nstderr: {err}");
    serde_json::from_str(&out)
        .unwrap_or_else(|error| panic!("not JSON ({error}): {out}\nstderr: {err}"))
}

fn init(home: &Path, root: &Path) {
    let (code, out, err) = ax(home, root, &["init", &root.display().to_string()]);
    assert_eq!(code, 0, "ax init failed\nstdout: {out}\nstderr: {err}");
}

/// Switch learned memory on in `<home>/.ax/config.json`, keeping what is there.
fn enable(home: &Path) {
    let path = home.join(".ax").join("config.json");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut config = std::fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| serde_json::json!({}));
    config["memoryProviders"] = serde_json::json!({
        "enabled": true,
        "providers": { "learned": true }
    });
    std::fs::write(&path, serde_json::to_string_pretty(&config).unwrap()).unwrap();
}

#[test]
fn off_by_default_only_status_works_and_nothing_is_created() {
    let home = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    let (home, root) = (home.path(), project.path());
    init(home, root);

    let status = ax_json(home, root, &["learned-memory", "status", "--json"]);
    assert_eq!(status["enabled"], Value::Bool(false), "{status}");
    assert_eq!(status["store_exists"], Value::Bool(false), "{status}");
    assert!(status["limits"].is_object(), "{status}");
    assert!(status["warnings"].is_array(), "{status}");
    assert!(status["summary"].is_null(), "{status}");

    let refused: [&[&str]; 5] = [
        &["learned-memory", "consolidate"],
        &["learned-memory", "consolidate", "--dry-run", "--json"],
        &["learned-memory", "show", "knw_0123", "--json"],
        &["learned-memory", "conflicts", "--json"],
        &[
            "learned-memory",
            "conflicts",
            "resolve",
            "cnf_0123",
            "--resolution",
            "keep the first",
        ],
    ];
    for args in refused {
        let (code, out, err) = ax(home, root, args);
        assert_eq!(
            code, 8,
            "{args:?}: exit 8 (prohibited)\nstdout: {out}\nstderr: {err}"
        );
        assert!(err.contains("prohibited"), "{args:?}: {err}");
    }

    assert!(
        !home.join(".ax").join("learned-memory").exists(),
        "learned memory off creates no store"
    );
}

#[tokio::test]
async fn enabled_in_the_machine_config_consolidates_and_shows_a_memory() {
    let home = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    let (home, root) = (home.path(), project.path());
    init(home, root);

    let remembered = ax_json(
        home,
        root,
        &[
            "tool",
            "ax_remember",
            "--args",
            r#"{"kind":"decision","title":"Billing currency","body":"Invoices are issued monthly in euros."}"#,
            "--json",
        ],
    );
    assert!(!remembered.is_null());

    enable(home);
    let status = ax_json(home, root, &["learned-memory", "status", "--json"]);
    assert_eq!(status["enabled"], Value::Bool(true), "{status}");

    // A dry run reports what a run would do and creates nothing.
    let dry = ax_json(
        home,
        root,
        &["learned-memory", "consolidate", "--dry-run", "--json"],
    );
    assert_eq!(dry["report"]["dry_run"], Value::Bool(true), "{dry}");
    assert!(dry["report"]["created"].as_u64().unwrap_or(0) >= 1, "{dry}");
    assert!(
        !home.join(".ax").join("learned-memory").exists(),
        "a dry run creates no store"
    );

    let run = ax_json(home, root, &["learned-memory", "consolidate", "--json"]);
    let report = &run["report"];
    assert!(report["created"].as_u64().unwrap_or(0) >= 1, "{run}");
    assert!(report["by_kind"]["memory"].is_object(), "{run}");

    let status = ax_json(home, root, &["learned-memory", "status", "--json"]);
    assert_eq!(status["store_exists"], Value::Bool(true), "{status}");
    let key = status["project_key"]
        .as_str()
        .expect("project key")
        .to_string();
    let store_path = status["store_path"]
        .as_str()
        .expect("store path")
        .to_string();
    assert_eq!(run["project_key"].as_str(), Some(key.as_str()), "{run}");

    let dir = Path::new(&store_path).parent().unwrap();
    let project_key =
        ax_knowledge::ProjectKey::new(key, ax_knowledge::KeySource::OfflineIdentity, None).unwrap();
    let store = ax_knowledge::KnowledgeStore::open_existing_at(
        dir,
        &project_key,
        ax_knowledge::StoreLimits::default(),
    )
    .await
    .unwrap()
    .expect("the store exists");
    let records = store
        .records_unchecked(&ax_knowledge::RecordFilter::default())
        .await
        .unwrap();
    let record = records
        .iter()
        .find(|record| {
            record
                .statement
                .as_deref()
                .is_some_and(|statement| statement.contains("euros"))
        })
        .expect("a record from the memory");
    let id = record.knowledge_id.clone();
    drop(store);

    let shown = ax_json(home, root, &["learned-memory", "show", &id, "--json"]);
    assert_eq!(
        shown["record"]["knowledge_id"].as_str(),
        Some(id.as_str()),
        "{shown}"
    );
    let lineage = shown["lineage"].as_array().expect("lineage");
    assert!(
        lineage
            .iter()
            .any(|entry| entry["source"]["kind"] == Value::from("memory")),
        "{shown}"
    );

    let listed = ax_json(home, root, &["learned-memory", "conflicts", "--json"]);
    assert_eq!(listed["conflicts"], serde_json::json!([]), "{listed}");

    let (code, out, err) = ax(home, root, &["learned-memory", "show", "knw_missing"]);
    assert_eq!(
        code, 9,
        "not found is invalid (exit 9)\nstdout: {out}\nstderr: {err}"
    );
}
