//! SPEC-05 slice 05-G, scenario 1 (the outside of the store): a run whose
//! prompt, output, error, events and workflow input carry ten secret shapes
//! leaves none of them in what ax hands out. That is every `ax_orchestration`
//! read answer (the remote answers and the local tool, which share one
//! function), the sealed snapshot, the policy file and the YAML and vendor
//! exports of the agent. Definitions are the owner's text and are not
//! redacted, so the export checks guard against run data, and the value of
//! a variable the agent is given, reaching an export. The store itself is scanned by
//! `ax-orchestrator/tests/leaks.rs`.
#![cfg(feature = "orchestration")]

use ax_mcp::orchestration_host::policy_definitions;
use ax_orchestrator::exec::{self, Enforced, ExecOptions, ShellRuntime};
use ax_orchestrator::gate::Identity;
use ax_orchestrator::runs::{self, NewRun, RunState};
use ax_orchestrator::workflow::{self, Workflow};
use ax_orchestrator::{events, vendor, yaml, AgentDefinition, ModuleStatus, Registry, Scope};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

/// The same ten shapes as the store scanner, with the part that must never
/// be handed out.
const SECRETS: [(&str, &str); 10] = [
    (
        "ghp_R8xKq2mZ7vLp4Ns9Tc3Wd6Yb1Hf5Jg0Ae2Q",
        "R8xKq2mZ7vLp4Ns9Tc3Wd6Yb1Hf5Jg0Ae2Q",
    ),
    ("AKIAIOSFODNN7EXAMPLE", "IOSFODNN7EXAMPLE"),
    (
        "sk-ant-api03-AbCdEfGhIjKlMnOpQrStUvWxYz0123456789",
        "AbCdEfGhIjKlMnOpQrStUvWxYz0123456789",
    ),
    (
        "Authorization: Bearer abcDEF123456ghiJKL789",
        "abcDEF123456ghiJKL789",
    ),
    (
        // A key body in lines of base64 with `+` and `/`, as a real key is.
        concat!(
            "-----BEGIN RSA PRIV",
            "ATE KEY-----\n",
            "MIIEpAIBAAKCAQEA3Tz2mr7SZiAMfQyuvBjM2O3Dpw/aLKRj+ucHL3w7r0cT/5fF\n",
            "q8Zz4mN+0yQ1x/9KbY3wP2hR7tLs6vUe4cXoA1dGfJ8kBnM5pQ2rS3tV4uW6xY7z\n",
            "-----END RSA PRIV",
            "ATE KEY-----"
        ),
        "Dpw/aLKRj+ucHL3w7r0cT",
    ),
    ("password=hunter2hunter2", "hunter2hunter2"),
    (
        "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U",
        "dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U",
    ),
    (
        // Split so that no complete token sits in the source.
        concat!("xox", "b-1234567890-0987654321-AbCdEfGhIjKlMnOpQrStUv"),
        "AbCdEfGhIjKlMnOpQrStUv",
    ),
    (
        "https://deploy:Sup3rS3cretPw@example.com/repo.git",
        "Sup3rS3cretPw",
    ),
    (concat!("glpat", "-xY7zQ2wV9uT4sR1pN6mK"), "xY7zQ2wV9uT4sR1pN6mK"),
];

fn all_secrets() -> String {
    SECRETS
        .iter()
        .map(|(text, _)| *text)
        .collect::<Vec<_>>()
        .join("\n")
}

/// The secrets found in `text`, by name of where it came from.
fn found_in(place: &str, text: &str) -> Vec<String> {
    SECRETS
        .iter()
        .filter(|(_, secret)| text.contains(secret))
        .map(|(_, secret)| format!("{place}: {secret}"))
        .collect()
}

/// The machine store and config of this test binary are temporary, and the
/// module is on for that machine.
fn isolate() {
    static HOME: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    let home = HOME.get_or_init(|| tempfile::tempdir().unwrap());
    std::env::set_var("AX_HOME_DIR", home.path());
    std::env::set_var("AX_USAGE_DB", home.path().join("usage.db"));
    let machine = home.path().join(".ax");
    std::fs::create_dir_all(&machine).unwrap();
    std::fs::write(
        machine.join("config.json"),
        r#"{"orchestration":{"enabled":true}}"#,
    )
    .unwrap();
}

#[tokio::test]
async fn no_secret_leaves_through_an_answer_or_an_export() {
    isolate();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join(".ax")).unwrap();
    let db = ax_db::Database::open(&root.join(".ax").join("ax.db"))
        .await
        .unwrap();
    let pool = db.pool().clone();
    let global = ax_global_db::open_and_init(&ax_global_db::global_db_path().unwrap())
        .await
        .unwrap();
    // The registry the remote server opens, plus the test runtime.
    let registry = Registry::new(global, Some(pool.clone()))
        .with_module(Arc::new(ModuleStatus::on()))
        .with_definitions(policy_definitions(&pool, root))
        .with_runtime("mock");
    // The agent is given a variable whose value is a secret: no answer and
    // no export may resolve it to its value.
    std::env::set_var("DEPLOY_TOKEN", SECRETS[0].0);
    let definition: AgentDefinition = serde_json::from_value(json!({
        "id": "leaky", "name": "leaky", "description": "Deploys", "vendor": "mock",
        "permissions": { "filesystem": "write", "network": "any" },
        "executionPolicy": { "env": ["DEPLOY_TOKEN"] },
        "grants": { "env:DEPLOY_TOKEN": "unenforced-accepted", "git": "unenforced-accepted",
                    "deploy": "unenforced-accepted" } }))
    .unwrap();
    registry
        .create(Scope::Project, definition, "gary")
        .await
        .unwrap();
    registry.set_enabled("leaky", true).await.unwrap();

    // A run that gets the secrets in its prompt, prints them on stdout and
    // stderr, and fails with one of them in its last line.
    let secrets = all_secrets();
    // The vendor prints them from a file of its own: what an agent reads
    // and prints never passed the redactor before.
    let secrets_file = root.join("secrets.txt");
    std::fs::write(&secrets_file, format!("{secrets}\n")).unwrap();
    runs::create_run(
        &registry,
        NewRun {
            agent_id: "leaky".into(),
            prompt: format!("deploy with these\n{secrets}"),
            trigger_kind: "manual".into(),
            ..NewRun::default()
        },
    )
    .await
    .unwrap();
    let runtime = ShellRuntime {
        vendor: "mock".into(),
        script: format!(
            "cat > /dev/null; cat '{file}'; cat '{file}' >&2; \
             echo 'failed with password=hunter2hunter2' >&2; exit 1",
            file = secrets_file.display()
        ),
        enforced: Enforced::all(),
    };
    let options = ExecOptions {
        poll: Duration::from_millis(50),
        worktrees: false,
        ..ExecOptions::local(root, true)
    };
    let done = exec::work_once(&registry, &options, Some(&runtime))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(done.state, RunState::Failed, "{done:?}");
    assert!(
        !runs::logs(&pool, &done.id, 0).await.unwrap().is_empty(),
        "the run printed nothing"
    );
    // An event and a workflow that carry the secrets too.
    events::emit(
        &pool,
        events::NewEvent {
            r#type: "deploy.done".into(),
            source: "ci".into(),
            payload: json!({ "log": secrets }),
            ..events::NewEvent::default()
        },
    )
    .await
    .unwrap();
    let flow: Workflow = serde_json::from_value(json!({ "id": "ship", "name": "Ship", "nodes": [
        { "id": "plan", "kind": "agent", "agent": "leaky", "prompt": "plan {{input}}" }
    ]}))
    .unwrap();
    workflow::save(&registry, flow, "gary").await.unwrap();
    let flow_run = workflow::start(&registry, "ship", &secrets, "gary")
        .await
        .unwrap();

    // Every read answer, as a remote project admin and as the local owner.
    let mut found = Vec::new();
    let admin = Identity::ProjectAdmin {
        actor: "key:adm".into(),
    };
    let reads = [
        json!({ "action": "overview" }),
        json!({ "action": "agents" }),
        json!({ "action": "agent", "id": "leaky" }),
        json!({ "action": "agent", "id": "leaky", "resolved": true }),
        json!({ "action": "agentHistory", "id": "leaky" }),
        json!({ "action": "runs" }),
        json!({ "action": "runs", "id": "leaky" }),
        json!({ "action": "run", "id": done.id }),
        json!({ "action": "runSnapshot", "id": done.id }),
        json!({ "action": "events" }),
        json!({ "action": "workflows" }),
        json!({ "action": "workflowRuns" }),
        json!({ "action": "workflowRun", "id": flow_run.id }),
        json!({ "action": "limits" }),
    ];
    for args in &reads {
        let remote = ax_mcp::remote::orchestration::remote_tool(root, args, &admin)
            .await
            .unwrap_or_else(|error| panic!("{args}: {error}"));
        found.extend(found_in(&format!("remote {args}"), &remote.to_string()));
        let local = ax_mcp::remote::orchestration::tool(root, args, "gary")
            .await
            .unwrap_or_else(|error| panic!("{args}: {error}"));
        found.extend(found_in(&format!("local {args}"), &local.to_string()));
    }
    // The exports: the YAML of the definition, every vendor file and the
    // policy file on disk.
    let stored = registry.get("leaky").await.unwrap();
    found.extend(found_in(
        "yaml export",
        &yaml::to_yaml(&stored.definition).unwrap(),
    ));
    let mut exported = 0;
    for adapter in vendor::adapters() {
        let name = adapter.id();
        let resolved = registry.resolve("leaky", Some(name)).await.unwrap();
        let file = adapter.export(&resolved).unwrap();
        found.extend(found_in(&format!("{name} export"), &file.content));
        exported += 1;
    }
    assert!(exported > 0, "no vendor export was checked");
    let policy_file = std::fs::read_to_string(root.join(".agents/agents/leaky.md")).unwrap();
    found.extend(found_in("policy file", &policy_file));

    assert!(found.is_empty(), "secrets handed out: {found:#?}");

    // The answers really carry the run: its failure, its logs and the
    // sealed snapshot with the redacted prompt.
    let run = ax_mcp::remote::orchestration::remote_tool(
        root,
        &json!({ "action": "run", "id": done.id }),
        &admin,
    )
    .await
    .unwrap();
    let run_text = run.to_string();
    assert!(run_text.contains("[redacted]"), "{run_text}");
    assert!(run_text.contains("deploy with these"), "{run_text}");
    let snapshot = ax_mcp::remote::orchestration::remote_tool(
        root,
        &json!({ "action": "runSnapshot", "id": done.id }),
        &admin,
    )
    .await
    .unwrap();
    let body = snapshot_body(&snapshot);
    assert_eq!(body["runId"], json!(done.id), "{snapshot}");
    assert!(
        body["prompt"]
            .as_str()
            .unwrap_or_default()
            .contains("[redacted]"),
        "{snapshot}"
    );
}

/// The snapshot body inside an `ax_orchestration` answer.
fn snapshot_body(answer: &Value) -> Value {
    for key in ["data", "result"] {
        if let Some(inner) = answer.get(key) {
            if let Some(body) = inner.get("snapshot") {
                return body.clone();
            }
        }
    }
    answer
        .get("snapshot")
        .cloned()
        .unwrap_or_else(|| panic!("no snapshot in {answer}"))
}
