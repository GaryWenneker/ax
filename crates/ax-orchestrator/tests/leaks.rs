//! SPEC-05 X1, scenario 1: no secret reaches the orchestrator's storage.
//! A run whose prompt, output, error and events carry ten secret shapes, plus
//! every public writer of free text called directly, leave not one of them in
//! any text column of any `orch_*` table.

use ax_orchestrator::events::{self, NewEvent};
use ax_orchestrator::exec::{self, Enforced, ExecOptions, ShellRuntime};
use ax_orchestrator::runs::{self, NewRun, RunState};
use ax_orchestrator::workflow::{self, Workflow};
use ax_orchestrator::{AgentDefinition, Registry, Scope};
use serde_json::json;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use sqlx::Row;
use std::time::Duration;

/// Ten secret shapes, each written as it appears in text, with the part that
/// must never be stored.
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

/// Every text cell of every `orch_*` table that holds one of the secrets:
/// (table, column, secret).
async fn leaks(pool: &sqlx::SqlitePool) -> Vec<(String, String, String)> {
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name LIKE 'orch_%'",
    )
    .fetch_all(pool)
    .await
    .unwrap();
    let mut found = Vec::new();
    for table in tables {
        let columns: Vec<String> = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT name FROM pragma_table_info('{table}')"
        )))
        .fetch_all(pool)
        .await
        .unwrap()
        .iter()
        .map(|row| row.get::<String, _>(0))
        .collect();
        for column in columns {
            let cells: Vec<Option<String>> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
                "SELECT CAST(\"{column}\" AS TEXT) FROM \"{table}\""
            )))
            .fetch_all(pool)
            .await
            .unwrap();
            for cell in cells.into_iter().flatten() {
                for (_, secret) in SECRETS {
                    if cell.contains(secret) {
                        found.push((table.clone(), column.clone(), secret.to_string()));
                    }
                }
            }
        }
    }
    found
}

#[tokio::test]
async fn no_secret_reaches_the_orchestrator_store() {
    let dir = tempfile::tempdir().unwrap();
    let open = |name: &str| {
        SqlitePoolOptions::new().connect_with(
            SqliteConnectOptions::new()
                .filename(dir.path().join(name))
                .create_if_missing(true)
                .journal_mode(SqliteJournalMode::Wal),
        )
    };
    let pool = open("ax.db").await.unwrap();
    let registry = Registry::new(open("global.db").await.unwrap(), Some(pool.clone()))
        .with_module(std::sync::Arc::new(ax_orchestrator::ModuleStatus::on()))
        .with_runtime("mock");
    let definition: AgentDefinition = serde_json::from_value(json!({
        "id": "leaky", "name": "leaky", "vendor": "mock",
        "permissions": { "filesystem": "write", "network": "any" },
        "grants": { "git": "unenforced-accepted", "deploy": "unenforced-accepted" } }))
    .unwrap();
    registry
        .create(Scope::Project, definition, "gary")
        .await
        .unwrap();
    registry.set_enabled("leaky", true).await.unwrap();

    // A run: the secrets are in its prompt, its output, its stderr and the
    // failure message made from the last stderr line.
    let secrets = all_secrets();
    // The vendor prints them from a file of its own: what an agent reads
    // and prints never passed the redactor before.
    let secrets_file = dir.path().join("secrets.txt");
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
        ..ExecOptions::local(dir.path(), true)
    };
    let done = exec::work_once(&registry, &options, Some(&runtime))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(done.state, RunState::Failed, "{done:?}");
    // The run really ran: it stored output and logs, and failed on its exit.
    assert!(done.started_at.is_some(), "{done:?}");
    assert!(!runs::logs(&pool, &done.id, 0).await.unwrap().is_empty());

    // Every public writer of free text, called with the secrets.
    events::emit(
        &pool,
        NewEvent {
            r#type: "deploy.done".into(),
            source: "ci".into(),
            payload: json!({ "log": secrets, "token": "plain-token-value-123" }),
            ..NewEvent::default()
        },
    )
    .await
    .unwrap();
    runs::audit(&pool, "gary", "test.detail", "leaky", &secrets)
        .await
        .unwrap();
    // A worker's log batch, written with the fence of a fresh claim.
    let logged = runs::create_run(
        &registry,
        NewRun {
            agent_id: "leaky".into(),
            prompt: "log".into(),
            trigger_kind: "manual".into(),
            ..NewRun::default()
        },
    )
    .await
    .unwrap();
    let claimed = runs::claim(&pool, &logged.id, "w", 60_000).await.unwrap();
    runs::append_logs(
        &pool,
        &runs::Fence::of(&claimed).unwrap(),
        &[("stdout".into(), secrets.clone())],
    )
    .await
    .unwrap();

    // A workflow started with the secrets as its input; its first node's run
    // gets them in its prompt.
    let flow: Workflow = serde_json::from_value(json!({ "id": "ship", "name": "Ship", "nodes": [
        { "id": "plan", "kind": "agent", "agent": "leaky", "prompt": "plan {{input}}" }
    ]}))
    .unwrap();
    workflow::save(&registry, flow, "gary").await.unwrap();
    workflow::start(&registry, "ship", &secrets, "gary")
        .await
        .unwrap();

    let found = leaks(&pool).await;
    assert!(found.is_empty(), "secrets stored: {found:#?}");
}

/// A runtime that reports its cost as Claude Code does: one JSON line with
/// `total_cost_usd`.
struct Costing(ShellRuntime);

impl exec::VendorAdapter for Costing {
    fn id(&self) -> &str {
        self.0.id()
    }
    fn enforced(&self) -> Enforced {
        self.0.enforced()
    }
    fn execute(
        &self,
        agent: &ax_orchestrator::ResolvedAgent,
        prompt: &str,
    ) -> ax_orchestrator::Result<exec::CommandSpec> {
        self.0.execute(agent, prompt)
    }
    fn usage(&self, stdout: &str) -> ax_orchestrator::Result<ax_orchestrator::vendor::Usage> {
        let cost_usd = serde_json::from_str::<serde_json::Value>(stdout.trim())
            .ok()
            .and_then(|value| value.get("total_cost_usd")?.as_f64());
        Ok(ax_orchestrator::vendor::Usage {
            cost_usd,
            turns: None,
        })
    }
}

/// Review round 2, finding 1: redacting a key block in the logs must not
/// hide the cost the runtime reports. A result that quotes a key header is
/// still read for its cost, and the cost limit still holds.
#[tokio::test]
async fn a_quoted_key_header_does_not_hide_the_cost() {
    let dir = tempfile::tempdir().unwrap();
    let open = |name: &str| {
        SqlitePoolOptions::new().connect_with(
            SqliteConnectOptions::new()
                .filename(dir.path().join(name))
                .create_if_missing(true)
                .journal_mode(SqliteJournalMode::Wal),
        )
    };
    let pool = open("ax.db").await.unwrap();
    let registry = Registry::new(open("global.db").await.unwrap(), Some(pool.clone()))
        .with_module(std::sync::Arc::new(ax_orchestrator::ModuleStatus::on()))
        .with_runtime("mock");
    let definition: AgentDefinition = serde_json::from_value(json!({
        "id": "pricey", "name": "pricey", "vendor": "mock",
        "permissions": { "filesystem": "write", "network": "any" },
        "budget": { "maxCostUsd": 0.1 } }))
    .unwrap();
    registry
        .create(Scope::Project, definition, "gary")
        .await
        .unwrap();
    registry.set_enabled("pricey", true).await.unwrap();
    runs::create_run(
        &registry,
        NewRun {
            agent_id: "pricey".into(),
            prompt: "explain the fixture".into(),
            trigger_kind: "manual".into(),
            ..NewRun::default()
        },
    )
    .await
    .unwrap();
    let header = concat!("-----BEGIN RSA PRIV", "ATE KEY-----");
    let runtime = Costing(ShellRuntime {
        vendor: "mock".into(),
        script: format!(
            "cat > /dev/null; echo '{{\"result\":\"the fixture starts with {header}\",\"total_cost_usd\":0.5}}'"
        ),
        enforced: Enforced::all(),
    });
    let options = ExecOptions {
        poll: Duration::from_millis(50),
        ..ExecOptions::local(dir.path(), true)
    };
    let done = exec::work_once(&registry, &options, Some(&runtime))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(done.cost_usd, Some(0.5), "{done:?}");
    assert_eq!(done.state, RunState::BudgetExceeded, "{done:?}");
}
