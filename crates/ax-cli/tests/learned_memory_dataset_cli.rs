//! `ax learned-memory dataset` (AX-SPEC-INTELLIGENCE-001 P07, round P07-R05)
//! through the real binary, each test with a home directory of its own:
//! refused while learned memory is off, and `build`, `list`, `show` and
//! `validate` with `--json` on an enabled project.
//! Docs: docs/LEARNED_MEMORY.md.

mod common;

use std::path::Path;
use std::process::Command;

use serde_json::Value;

/// Verified, eligible decision memories `(id, body)`.
const MEMORIES: [(&str, &str); 4] = [
    (
        "m-store",
        "The reflections store lives beside the knowledge store on this machine",
    ),
    (
        "m-manifest",
        "Dataset manifests list every item hash together with its lineage",
    ),
    (
        "m-lock",
        "The build lock keeps one dataset build per project at a time",
    ),
    (
        "m-templates",
        "Template answers are rendered from verified statements without a model",
    ),
];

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

/// Write active, trusted, manual decision memories straight into the
/// project's `ax.db`, so they are verified and training-eligible.
async fn remember(root: &Path) {
    let db = ax_db::Database::open(&root.join(".ax").join("ax.db"))
        .await
        .expect("open ax.db");
    for (n, &(id, body)) in MEMORIES.iter().enumerate() {
        sqlx::query(
            "INSERT INTO memories
               (id, kind, title, body, tags, source, created_at, updated_at,
                status, enabled, trust_level, instruction_like, author)
             VALUES (?1, 'decision', '', ?2, '[]', 'manual', ?3, ?3,
                     'active', 1, 'trusted', 0, '')",
        )
        .bind(id)
        .bind(body)
        .bind(10 + n as i64)
        .execute(db.pool())
        .await
        .expect("insert memory");
    }
    db.pool().close().await;
}

#[test]
fn off_by_default_dataset_commands_are_refused_and_nothing_is_created() {
    let home = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    let (home, root) = (home.path(), project.path());
    init(home, root);

    let version = "ds_0123456789abcdef0123456789abcdef";
    let refused: [&[&str]; 6] = [
        &["learned-memory", "dataset", "list", "--json"],
        &["learned-memory", "dataset", "build", "--json"],
        &[
            "learned-memory",
            "dataset",
            "build",
            "--dry-run",
            "--seed",
            "3",
        ],
        &["learned-memory", "dataset", "validate", version, "--json"],
        &["learned-memory", "dataset", "show", version, "--json"],
        &["learned-memory", "dataset", "show", version, "--items", "5"],
    ];
    for args in refused {
        let (code, out, err) = ax(home, root, args);
        assert_eq!(
            code, 8,
            "{args:?}: exit 8 (prohibited)\nstdout: {out}\nstderr: {err}"
        );
        assert!(err.contains("prohibited"), "{args:?}: {err}");
    }

    // `status` still works.
    let status = ax_json(home, root, &["learned-memory", "status", "--json"]);
    assert_eq!(status["enabled"], Value::Bool(false), "{status}");
    assert!(
        !home.join(".ax").join("learned-memory").exists(),
        "learned memory off creates nothing"
    );
}

#[tokio::test]
async fn enabled_build_list_show_and_validate_a_dataset_as_json() {
    let home = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    let (home, root) = (home.path(), project.path());
    init(home, root);
    remember(root).await;
    enable(home);

    // No knowledge store yet: nothing to build from.
    let (code, out, err) = ax(home, root, &["learned-memory", "dataset", "list", "--json"]);
    assert_eq!(
        code, 0,
        "list without a store\nstdout: {out}\nstderr: {err}"
    );
    let consolidated = ax_json(home, root, &["learned-memory", "consolidate", "--json"]);
    assert!(
        consolidated["report"]["created"].as_u64().unwrap_or(0) >= MEMORIES.len() as u64,
        "{consolidated}"
    );

    // A dry run predicts the version and writes nothing.
    let dry = ax_json(
        home,
        root,
        &["learned-memory", "dataset", "build", "--dry-run", "--json"],
    );
    let outcome = &dry["outcome"];
    assert_eq!(outcome["dry_run"], Value::Bool(true), "{dry}");
    assert_eq!(outcome["written"], Value::Bool(false), "{dry}");
    let predicted = outcome["dataset_version"]
        .as_str()
        .expect("a predicted version")
        .to_string();
    let listed = ax_json(home, root, &["learned-memory", "dataset", "list", "--json"]);
    assert_eq!(listed["datasets"], serde_json::json!([]), "{listed}");

    // Build.
    let built = ax_json(
        home,
        root,
        &["learned-memory", "dataset", "build", "--json"],
    );
    let outcome = &built["outcome"];
    assert_eq!(outcome["status"], "built", "{built}");
    assert_eq!(outcome["written"], Value::Bool(true), "{built}");
    assert_eq!(outcome["may_transfer"], Value::Bool(false), "{built}");
    assert_eq!(outcome["seed"], "0", "{built}");
    assert_eq!(
        outcome["report"]["leakage_ok"],
        Value::Bool(true),
        "{built}"
    );
    let version = outcome["dataset_version"]
        .as_str()
        .expect("a dataset version")
        .to_string();
    assert_eq!(version, predicted);
    assert!(version.starts_with("ds_"), "{version}");
    let items = outcome["report"]["items"].as_u64().expect("items");
    assert!(items > 0, "{built}");
    assert_eq!(built["project_key"], consolidated["project_key"], "{built}");

    // The same inputs and seed: unchanged.
    let again = ax_json(
        home,
        root,
        &["learned-memory", "dataset", "build", "--json"],
    );
    assert_eq!(again["outcome"]["status"], "unchanged", "{again}");
    assert_eq!(again["outcome"]["written"], Value::Bool(false), "{again}");
    assert_eq!(
        again["outcome"]["dataset_version"].as_str(),
        Some(version.as_str())
    );

    // List.
    let listed = ax_json(home, root, &["learned-memory", "dataset", "list", "--json"]);
    let datasets = listed["datasets"].as_array().expect("datasets");
    assert_eq!(datasets.len(), 1, "{listed}");
    let entry = &datasets[0];
    assert_eq!(entry["dataset_version"].as_str(), Some(version.as_str()));
    assert_eq!(entry["state"], "built", "{listed}");
    assert_eq!(entry["item_count"].as_u64(), Some(items), "{listed}");
    assert_eq!(entry["manifest_present"], Value::Bool(true), "{listed}");
    assert_eq!(entry["items_present"], Value::Bool(true), "{listed}");
    assert_eq!(listed["hidden"].as_u64(), Some(0), "{listed}");

    // Show: the manifest summary and the quality report, no text.
    let shown = ax_json(
        home,
        root,
        &["learned-memory", "dataset", "show", &version, "--json"],
    );
    assert_eq!(shown["dataset_version"].as_str(), Some(version.as_str()));
    assert_eq!(shown["state"]["state"], "built", "{shown}");
    let manifest = &shown["manifest"];
    assert_eq!(manifest["item_count"].as_u64(), Some(items), "{shown}");
    assert_eq!(manifest["may_transfer"], Value::Bool(false), "{shown}");
    assert_eq!(manifest["project_wide"], Value::Bool(true), "{shown}");
    assert!(manifest.get("items").is_none(), "no item list: {shown}");
    assert!(shown["build_summary"].is_object(), "{shown}");
    assert_eq!(shown["items"], serde_json::json!([]), "{shown}");
    for (_, body) in MEMORIES {
        assert!(!shown.to_string().contains(body), "no text without --items");
    }

    // Show with items: at most the number asked for, each with its text.
    let with_items = ax_json(
        home,
        root,
        &[
            "learned-memory",
            "dataset",
            "show",
            &version,
            "--items",
            "3",
            "--json",
        ],
    );
    let shown_items = with_items["items"].as_array().expect("items");
    assert!(shown_items.len() <= 3, "{with_items}");
    assert!(
        shown_items.len() as u64 + with_items["items_withheld"].as_u64().unwrap_or(0) > 0,
        "{with_items}"
    );
    for item in shown_items {
        assert!(item["question"].is_string(), "{item}");
        assert!(item["answer"].is_string(), "{item}");
        assert!(item["evidence_ids"].is_array(), "{item}");
    }

    // Validate.
    let checked = ax_json(
        home,
        root,
        &["learned-memory", "dataset", "validate", &version, "--json"],
    );
    assert_eq!(checked["ok"], Value::Bool(true), "{checked}");
    assert_eq!(checked["manifest_ok"], Value::Bool(true), "{checked}");
    assert_eq!(checked["items_ok"], Value::Bool(true), "{checked}");
    assert_eq!(checked["revoked"], Value::Bool(false), "{checked}");
    assert_eq!(
        checked["stale_evidence"],
        serde_json::json!([]),
        "{checked}"
    );

    // Another seed: another version.
    let seeded = ax_json(
        home,
        root,
        &[
            "learned-memory",
            "dataset",
            "build",
            "--seed",
            "5",
            "--json",
        ],
    );
    assert_eq!(seeded["outcome"]["status"], "built", "{seeded}");
    assert_eq!(seeded["outcome"]["seed"], "5", "{seeded}");
    assert_ne!(
        seeded["outcome"]["dataset_version"].as_str(),
        Some(version.as_str())
    );

    // A malformed version is invalid; an unknown one is not found, which
    // the CLI also exits with 9 (ErrorCode::from_knowledge_code).
    let (code, out, err) = ax(
        home,
        root,
        &["learned-memory", "dataset", "show", "nope", "--json"],
    );
    assert_eq!(code, 9, "malformed version\nstdout: {out}\nstderr: {err}");
    let (code, out, err) = ax(
        home,
        root,
        &[
            "learned-memory",
            "dataset",
            "validate",
            "ds_ffffffffffffffffffffffffffffffff",
        ],
    );
    assert_eq!(code, 9, "unknown version\nstdout: {out}\nstderr: {err}");
    assert!(err.contains("no dataset"), "{err}");
}
