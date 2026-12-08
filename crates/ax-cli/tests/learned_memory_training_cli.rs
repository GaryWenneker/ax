//! `ax learned-memory hardware | train | feasibility` (AX-SPEC-INTELLIGENCE-001
//! P08, round P08-R05) through the real binary, each test with a home
//! directory of its own: training is refused while it is off (and a
//! project cannot switch it on), `hardware` reports the machine while it is
//! off, a dry run plans a job from the train and validation items only,
//! and, on unix, a real job runs with a small `/bin/sh` stub trainer named
//! in the isolated machine config (`--allow-unsupported-hardware`, since
//! the hardware is the real machine's).
//! Docs: docs/LEARNED_MEMORY.md (Training).

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{json, Value};

/// Verified, eligible decision memories `(id, body)`.
const MEMORIES: [(&str, &str); 8] = [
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
    (
        "m-cursor",
        "The events cursor advances in the same transaction as the invalidations",
    ),
    (
        "m-heldout",
        "Held-out questions are generated under their own seed for evaluation",
    ),
    (
        "m-owner",
        "Owner-only evidence stays out of datasets until per-user access rules arrive",
    ),
    (
        "m-leakage",
        "Leakage groups join reflections that share a knowledge id or a source",
    ),
];

const MODEL_ID: &str = "stub/base";
const REVISION: &str = "0123456789abcdef0123456789abcdef01234567";
const JOB: &str = "job_0123456789abcdef0123456789abcdef";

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
    parse(&out, &err)
}

fn parse(out: &str, err: &str) -> Value {
    serde_json::from_str(out)
        .unwrap_or_else(|error| panic!("not JSON ({error}): {out}\nstderr: {err}"))
}

fn init(home: &Path, root: &Path) {
    let (code, out, err) = ax(home, root, &["init", &root.display().to_string()]);
    assert_eq!(code, 0, "ax init failed\nstdout: {out}\nstderr: {err}");
}

fn write_config(home: &Path, config: &Value) {
    let path = home.join(".ax").join("config.json");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, serde_json::to_string_pretty(config).unwrap()).unwrap();
}

fn learned_on() -> Value {
    json!({ "memoryProviders": { "enabled": true, "providers": { "learned": true } } })
}

fn model_dir(home: &Path) -> PathBuf {
    home.join("models").join("base")
}

/// Learned memory and training on, with `trainer` and one base model.
fn training_on(home: &Path, trainer: &[String]) -> Value {
    std::fs::create_dir_all(model_dir(home)).unwrap();
    let mut config = learned_on();
    config["learnedMemory"] = json!({ "training": {
        "enabled": true,
        "trainer": { "command": trainer },
        "cancelGraceSeconds": 2,
        "baseModels": [{
            "id": MODEL_ID,
            "revision": REVISION,
            "licence": "apache-2.0",
            "path": model_dir(home),
            "parameters": 1000,
            "format": "safetensors"
        }]
    } });
    config
}

/// A trainer for the CLI run: protocol 1 in `/bin/sh`, run in the job
/// directory (the runner's default working directory), so the checkpoint
/// and output directories are `checkpoints/` and `output/`.
#[cfg(unix)]
fn sh_stub(home: &Path) -> Vec<String> {
    let script = home.join("stub-trainer.sh");
    std::fs::write(
        &script,
        concat!(
            "read -r request\n",
            "printf '%s\\n' '{\"type\":\"hello\",\"protocol_version\":1,\"runtime\":\"sh-stub\",\"runtime_version\":\"1\",\"methods\":[\"lora\"]}'\n",
            "printf 'checkpoint' > checkpoints/step-1\n",
            "printf '%s\\n' '{\"type\":\"checkpoint\",\"step\":1,\"path\":\"step-1\"}'\n",
            // A valid safetensors file (P14-R05 checks the content): the
            // 8-byte little-endian header length 2, then the header `{}`.
            "printf '\\002\\000\\000\\000\\000\\000\\000\\000{}' > output/adapter.bin\n",
            "printf '%s\\n' '{\"type\":\"artifact\",\"path\":\"adapter.bin\",\"format\":\"safetensors\"}'\n",
            "printf '%s\\n' '{\"type\":\"done\",\"steps\":1}'\n",
        ),
    )
    .unwrap();
    vec!["/bin/sh".to_string(), script.display().to_string()]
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

/// Consolidate and build a dataset; returns its version.
fn build_dataset(home: &Path, root: &Path) -> String {
    ax_json(home, root, &["learned-memory", "consolidate", "--json"]);
    let built = ax_json(
        home,
        root,
        &["learned-memory", "dataset", "build", "--json"],
    );
    built["outcome"]["dataset_version"]
        .as_str()
        .unwrap_or_else(|| panic!("a dataset version: {built}"))
        .to_string()
}

fn assert_prohibited(home: &Path, root: &Path, args: &[&str], why: &str) {
    let (code, out, err) = ax(home, root, args);
    assert_eq!(
        code, 8,
        "{args:?}: exit 8 (prohibited)\nstdout: {out}\nstderr: {err}"
    );
    assert!(err.contains("prohibited"), "{args:?}: {err}");
    assert!(err.contains(why), "{args:?}: {err}");
}

/// The per-method support entries of a `hardware` report.
fn assert_explicit_support(report: &Value) {
    let support = report["support"].as_array().expect("support");
    assert!(!support.is_empty(), "{report}");
    for method in support {
        assert_eq!(method["method"], "lora", "{report}");
        match method["state"].as_str() {
            Some("supported") => {}
            Some("unsupported") => assert!(
                method["reasons"]
                    .as_array()
                    .is_some_and(|reasons| !reasons.is_empty()),
                "{report}"
            ),
            other => panic!("an explicit state, not {other:?}: {report}"),
        }
    }
}

#[test]
fn off_by_default_training_is_refused_and_hardware_still_reports() {
    let home = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    let (home, root) = (home.path(), project.path());
    init(home, root);

    let report = ax_json(home, root, &["learned-memory", "hardware", "--json"]);
    assert_eq!(report["learned_memory_enabled"], json!(false), "{report}");
    assert_eq!(report["training_enabled"], json!(false), "{report}");
    assert!(
        report["training_off_reason"]
            .as_str()
            .is_some_and(|reason| reason.starts_with("learned memory is off")),
        "{report}"
    );
    assert!(
        report["hardware"]["cpu_cores"].as_u64().is_some(),
        "{report}"
    );
    assert_explicit_support(&report);
    let (code, text, err) = ax(home, root, &["learned-memory", "hardware"]);
    assert_eq!(code, 0, "{text}\n{err}");

    let refused: [&[&str]; 7] = [
        &["learned-memory", "train", "--json"],
        &["learned-memory", "train", "--dry-run", "--json"],
        &[
            "learned-memory",
            "train",
            "--dry-run",
            "--allow-unsupported-hardware",
        ],
        &["learned-memory", "train", "status", "--json"],
        &["learned-memory", "train", "cancel", JOB, "--json"],
        &["learned-memory", "feasibility", "--json"],
        &["learned-memory", "evaluate", "--json"],
    ];
    for args in refused {
        assert_prohibited(home, root, args, "learned memory is off");
    }
    assert!(
        !home.join(".ax").join("learned-memory").exists(),
        "nothing is created while off"
    );
}

#[tokio::test]
async fn learned_memory_alone_does_not_enable_training_and_a_project_cannot() {
    let home = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    let (home, root) = (home.path(), project.path());
    init(home, root);
    remember(root).await;
    write_config(home, &learned_on());

    let feasibility = ax_json(home, root, &["learned-memory", "feasibility", "--json"]);
    assert_eq!(feasibility["record"], Value::Null, "{feasibility}");
    assert!(feasibility["note"].is_string(), "{feasibility}");
    let status = ax_json(home, root, &["learned-memory", "train", "status", "--json"]);
    assert_eq!(status["jobs"], json!([]), "{status}");
    assert_eq!(status["training_enabled"], json!(false), "{status}");
    assert_prohibited(
        home,
        root,
        &["learned-memory", "train", "--dry-run", "--json"],
        "training is off",
    );

    // The project names a trainer and switches training on: ignored.
    std::fs::write(
        root.join("ax.json"),
        serde_json::to_string_pretty(&json!({ "learnedMemory": { "training": {
            "enabled": true,
            "trainer": { "command": ["/bin/true"] },
            "allowExternalTraining": true
        } } }))
        .unwrap(),
    )
    .unwrap();
    let report = ax_json(home, root, &["learned-memory", "hardware", "--json"]);
    assert_eq!(report["learned_memory_enabled"], json!(true), "{report}");
    assert_eq!(report["training_enabled"], json!(false), "{report}");
    assert!(
        report["warnings"]
            .as_array()
            .is_some_and(|warnings| warnings
                .iter()
                .filter_map(Value::as_str)
                .any(|warning| warning.contains("may only be set in the machine config"))),
        "{report}"
    );
    assert_prohibited(
        home,
        root,
        &["learned-memory", "train", "--dry-run", "--json"],
        "training is off",
    );
}

#[tokio::test]
async fn a_dry_run_plans_from_train_and_validation_items_and_a_job_runs_to_a_draft() {
    let home = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    let (home, root) = (home.path(), project.path());
    init(home, root);
    remember(root).await;
    #[cfg(unix)]
    let trainer = sh_stub(home);
    #[cfg(not(unix))]
    let trainer = vec!["trainer-not-started-by-a-dry-run".to_string()];
    write_config(home, &training_on(home, &trainer));
    let version = build_dataset(home, root);

    // A dry run on the real hardware: refused only for the hardware.
    let dry: [&str; 6] = [
        "learned-memory",
        "train",
        "--dry-run",
        "--seed",
        "3",
        "--json",
    ];
    let (code, out, err) = ax(home, root, &dry);
    let plan = parse(&out, &err);
    match plan["refused"].as_str() {
        None => assert_eq!(code, 0, "{plan}\n{err}"),
        Some(reason) => {
            assert!(reason.starts_with("unsupported_hardware"), "{plan}");
            assert_eq!(code, 8, "{plan}\n{err}");
        }
    }
    let job_id = plan["job_id"].as_str().expect("a job id").to_string();
    assert!(job_id.starts_with("job_"), "{plan}");
    assert_eq!(plan["existing_state"], Value::Null, "{plan}");
    assert_eq!(plan["hardware_overridden"], json!(false), "{plan}");
    let request = &plan["request"];
    assert_eq!(request["resume_from"], Value::Null, "{plan}");
    assert_eq!(request["attempt"], json!(1), "{plan}");
    assert_eq!(request["seed"], json!("3"), "{plan}");
    let dataset = &request["dataset"];
    assert_eq!(dataset["dataset_version"], json!(version), "{plan}");
    let train = PathBuf::from(dataset["train_items"].as_str().expect("train items"));
    assert!(
        train.ends_with(
            Path::new(&job_id)
                .join("inputs")
                .join("train")
                .join("items.jsonl")
        ),
        "{plan}"
    );
    if let Some(validation) = dataset["validation_items"].as_str() {
        assert!(
            Path::new(validation).ends_with(
                Path::new(&job_id)
                    .join("inputs")
                    .join("validation")
                    .join("items.jsonl")
            ),
            "{plan}"
        );
    }
    let inputs = dataset.to_string();
    assert!(!inputs.contains("held_out"), "{plan}");
    assert!(!request.to_string().contains("://"), "{plan}");

    // With the operator override the plan is not refused.
    let overridden = ax_json(
        home,
        root,
        &[
            "learned-memory",
            "train",
            "--dry-run",
            "--allow-unsupported-hardware",
            "--seed",
            "3",
            "--json",
        ],
    );
    assert_eq!(overridden["refused"], Value::Null, "{overridden}");
    assert_eq!(overridden["job_id"], json!(job_id), "{overridden}");
    let supported = overridden["support"]["state"] == "supported";
    assert_eq!(
        overridden["hardware_overridden"],
        json!(!supported),
        "{overridden}"
    );

    #[cfg(unix)]
    {
        let train_args: [&str; 6] = [
            "learned-memory",
            "train",
            "--allow-unsupported-hardware",
            "--seed",
            "3",
            "--json",
        ];
        let outcome = ax_json(home, root, &train_args);
        assert_eq!(outcome["record"]["job_id"], json!(job_id), "{outcome}");
        assert_eq!(outcome["record"]["state"], "succeeded", "{outcome}");
        assert_eq!(outcome["adapter"]["state"], "draft", "{outcome}");
        assert_eq!(
            outcome["adapter"]["may_transfer"],
            json!(false),
            "{outcome}"
        );
        assert_eq!(
            outcome["adapter"]["base_model"]["revision"],
            json!(REVISION),
            "{outcome}"
        );
        assert_eq!(
            outcome["adapter"]["dataset"]["dataset_version"],
            json!(version),
            "{outcome}"
        );

        let status = ax_json(home, root, &["learned-memory", "train", "status", "--json"]);
        let jobs = status["jobs"].as_array().expect("jobs");
        assert_eq!(jobs.len(), 1, "{status}");
        assert_eq!(jobs[0]["state"], "succeeded", "{status}");
        let one = ax_json(
            home,
            root,
            &["learned-memory", "train", "status", &job_id, "--json"],
        );
        assert!(
            one["events"]
                .as_array()
                .is_some_and(|events| !events.is_empty()),
            "{one}"
        );

        // An identical job is refused.
        let (code, out, err) = ax(home, root, &train_args);
        assert_ne!(code, 0, "{out}\n{err}");
        assert!(err.contains("duplicate"), "{err}");
        let (code, out, err) = ax(
            home,
            root,
            &[
                "learned-memory",
                "train",
                "--dry-run",
                "--allow-unsupported-hardware",
                "--seed",
                "3",
                "--json",
            ],
        );
        assert_ne!(code, 0, "{out}\n{err}");
        let plan = parse(&out, &err);
        assert_eq!(plan["existing_state"], "succeeded", "{plan}");
        assert!(
            plan["refused"]
                .as_str()
                .is_some_and(|reason| reason.contains("already succeeded")),
            "{plan}"
        );
        let (code, out, err) = ax(
            home,
            root,
            &["learned-memory", "train", "cancel", &job_id, "--json"],
        );
        assert_ne!(code, 0, "{out}\n{err}");
        assert!(err.contains("already succeeded"), "{err}");
    }

    let feasibility = ax_json(home, root, &["learned-memory", "feasibility", "--json"]);
    assert!(feasibility["project_key"].is_string(), "{feasibility}");
}
