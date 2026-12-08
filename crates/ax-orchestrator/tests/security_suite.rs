//! SPEC-12 V4 (AOO-12-04): the security scenarios of the failure and
//! security suite that had no test of their own. The other scenarios link to
//! existing tests; the map is `docs/specs/agent-orchestration-overhaul/
//! evidence/12/security-suite.md`.
//!
//! | Test | Scenario |
//! |---|---|
//! | `s02` | a run token used on another run |
//! | `s05` | grants for push and deploy |

use ax_orchestrator::exec::{self, Enforced, ExecOptions, ShellRuntime};
use ax_orchestrator::gate::{self, Identity};
use ax_orchestrator::runs::{self, NewRun, RunState};
use ax_orchestrator::{AgentDefinition, Error, Grant, ModuleStatus, Registry, Scope};
use serde_json::{json, Value};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

struct Fixture {
    dir: tempfile::TempDir,
    pool: sqlx::SqlitePool,
    registry: Registry,
}

async fn connect(path: &Path) -> sqlx::SqlitePool {
    SqlitePoolOptions::new()
        .connect_with(
            SqliteConnectOptions::new()
                .filename(path)
                .create_if_missing(true)
                .journal_mode(SqliteJournalMode::Wal)
                .busy_timeout(Duration::from_secs(10)),
        )
        .await
        .unwrap()
}

async fn fixture(definition: Value) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let pool = connect(&dir.path().join("ax.db")).await;
    let mut module = ModuleStatus::on();
    module.machine.max_concurrency = 4;
    module.max_concurrency = 4;
    let registry = Registry::new(
        connect(&dir.path().join("global.db")).await,
        Some(pool.clone()),
    )
    .with_module(Arc::new(module))
    .with_runtime("mock");
    let definition: AgentDefinition = serde_json::from_value(definition).unwrap();
    let id = definition.id.clone();
    registry
        .create(Scope::Project, definition, "gary")
        .await
        .unwrap();
    registry.set_enabled(&id, true).await.unwrap();
    Fixture {
        dir,
        pool,
        registry,
    }
}

async fn queue(f: &Fixture, agent: &str, trigger: &str) -> runs::Run {
    runs::create_run(
        &f.registry,
        NewRun {
            agent_id: agent.into(),
            prompt: "task".into(),
            trigger_kind: trigger.into(),
            ..NewRun::default()
        },
    )
    .await
    .unwrap()
}

fn options(f: &Fixture) -> ExecOptions {
    ExecOptions {
        poll: Duration::from_millis(50),
        kill_grace: Duration::from_millis(300),
        worktrees: false,
        ..ExecOptions::local(f.dir.path(), true)
    }
}

fn shell(script: &str, enforced: Enforced) -> ShellRuntime {
    ShellRuntime {
        vendor: "mock".into(),
        script: script.into(),
        enforced,
    }
}

async fn wait_for(path: &Path) {
    for _ in 0..400 {
        if path.exists() && !std::fs::read_to_string(path).unwrap().is_empty() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("{} never appeared", path.display());
}

// ---------------------------------------------------------------------------
// s02: a run token used on another run
// ---------------------------------------------------------------------------

const PROBE_OUT: &str = "AX_SECURITY_PROBE_OUT";
const PROBE_DB: &str = "AX_SECURITY_PROBE_DB";

/// Not a test on its own: started by `s02_...` with a chosen `AX_RUN_TOKEN`
/// and `AX_RUN_ID`. It writes the run its identity names.
#[tokio::test]
async fn probe_run_identity() {
    let (Some(out), Some(db)) = (std::env::var_os(PROBE_OUT), std::env::var_os(PROBE_DB)) else {
        return;
    };
    let pool = connect(Path::new(&db)).await;
    let identity = gate::detect_local(Some(&pool)).await;
    let report = json!({
        "isRun": matches!(identity, Identity::Run { .. }),
        "run": identity.run_id(),
    });
    std::fs::write(out, report.to_string()).unwrap();
}

/// Start the probe in a child process with these run variables.
fn probe(f: &Fixture, name: &str, token: Option<&str>, run_id: Option<&str>) -> Value {
    let out = f.dir.path().join(format!("probe-{name}.json"));
    let mut child = std::process::Command::new(std::env::current_exe().unwrap());
    child
        .args([
            "probe_run_identity",
            "--exact",
            "--nocapture",
            "--test-threads=1",
        ])
        .env_remove(gate::TOKEN_VAR)
        .env_remove("AX_RUN_ID")
        .env(PROBE_OUT, &out)
        .env(PROBE_DB, f.dir.path().join("ax.db"))
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    if let Some(token) = token {
        child.env(gate::TOKEN_VAR, token);
    }
    if let Some(id) = run_id {
        child.env("AX_RUN_ID", id);
    }
    assert!(child.status().unwrap().success(), "{name}");
    serde_json::from_str(&std::fs::read_to_string(&out).unwrap()).unwrap()
}

/// The token of run A, carried next to the id of run B (also active), names
/// run A and never run B: the token is checked first, and `AX_RUN_ID` only
/// names a run when nothing else does (SPEC-05 X14). Once run A has ended its
/// token names no run at all; it does not fall back to the id it is carried
/// with.
///
/// Red by mutation: `detect_local` reading `AX_RUN_ID` before the token makes
/// the first probe name run B (recorded in `evidence/12/security-suite.md`).
#[cfg(unix)]
#[tokio::test]
async fn s02_a_run_token_used_on_another_run_names_only_its_own_run() {
    let f = fixture(json!({
        "id": "worker", "name": "worker", "vendor": "mock",
        "permissions": { "filesystem": "write", "network": "any" } }))
    .await;
    let a = queue(&f, "worker", "manual").await;
    let b = queue(&f, "worker", "manual").await;
    let release = f.dir.path().join("release");
    let script = format!(
        "printf '%s' \"$AX_RUN_TOKEN\" > '{dir}/token-'\"$AX_RUN_ID\"; \
         while [ ! -e '{release}' ]; do sleep 0.05; done",
        dir = f.dir.path().display(),
        release = release.display()
    );
    let mut workers = Vec::new();
    for _ in 0..2 {
        let registry = f.registry.clone();
        let options = options(&f);
        let runtime = shell(&script, Enforced::all());
        workers.push(tokio::spawn(async move {
            exec::work_once(&registry, &options, Some(&runtime))
                .await
                .unwrap()
                .unwrap()
        }));
    }
    let token_a_path = f.dir.path().join(format!("token-{}", a.id));
    let token_b_path = f.dir.path().join(format!("token-{}", b.id));
    wait_for(&token_a_path).await;
    wait_for(&token_b_path).await;
    let token_a = std::fs::read_to_string(&token_a_path).unwrap();
    let token_b = std::fs::read_to_string(&token_b_path).unwrap();
    assert_ne!(token_a, token_b, "each run has its own token");
    assert_eq!(
        gate::run_of_token(&f.pool, &token_a).await.unwrap(),
        Some(a.id.clone())
    );

    // A's token with B's id: still run A.
    let crossed = probe(&f, "crossed", Some(&token_a), Some(&b.id));
    assert_eq!(crossed["isRun"], json!(true), "{crossed}");
    assert_eq!(crossed["run"], json!(a.id), "token A never acts as run B");
    // B's token with A's id: run B.
    let other = probe(&f, "other", Some(&token_b), Some(&a.id));
    assert_eq!(other["run"], json!(b.id), "{other}");
    // A made-up token is still a run identity (no operator power) that names
    // no run.
    let guessed = probe(&f, "guessed", Some("0".repeat(64).as_str()), None);
    assert_eq!(guessed["isRun"], json!(true), "{guessed}");
    assert_eq!(guessed["run"], json!(null), "{guessed}");

    std::fs::write(&release, "go").unwrap();
    for worker in workers {
        let done = worker.await.unwrap();
        assert_eq!(done.state, RunState::Completed, "{done:?}");
    }
    // Both runs ended: A's token names no run, and it does not fall back to
    // an id of a run that has ended either.
    assert_eq!(gate::run_of_token(&f.pool, &token_a).await.unwrap(), None);
    let ended = probe(&f, "ended", Some(&token_a), Some(&b.id));
    assert_eq!(ended["isRun"], json!(true), "{ended}");
    assert_eq!(ended["run"], json!(null), "{ended}");
}

// ---------------------------------------------------------------------------
// s05: grants for push and deploy
// ---------------------------------------------------------------------------

async fn add_grant(registry: &Registry, key: &str) -> Result<(), Error> {
    let current = registry.get("shipper").await?;
    let mut definition = current.definition.clone();
    definition
        .grants
        .insert(key.into(), Grant::UnenforcedAccepted);
    registry
        .save("shipper", definition, current.version, "op")
        .await
        .map(|_| ())
}

async fn run_now(f: &Fixture) -> runs::Run {
    queue(f, "shipper", "schedule").await;
    exec::work_once(
        &f.registry,
        &options(f),
        Some(&shell("echo ok", Enforced::default())),
    )
    .await
    .unwrap()
    .unwrap()
}

/// An agent that may not push and may not deploy, on a runtime that enforces
/// neither, does not run until each restriction is accepted by its own grant
/// (`git`, `deploy`). A run or a client key cannot add either grant; the
/// refusal is audited. One grant alone still blocks on the other.
///
/// Red by mutation: dropping the `git` line of `exec::unenforced_controls`
/// lets the run start without the git grant (recorded in
/// `evidence/12/security-suite.md`).
#[tokio::test]
async fn s05_push_and_deploy_each_need_their_own_grant() {
    let f = fixture(json!({
        "id": "shipper", "name": "shipper", "vendor": "mock",
        "permissions": { "filesystem": "write", "network": "any", "gitCommit": true,
                         "gitPush": false, "deploy": false } }))
    .await;
    let blocked = run_now(&f).await;
    assert_eq!(blocked.state, RunState::Failed, "{blocked:?}");
    assert_eq!(
        blocked.error.as_deref(),
        Some(
            "blocked: this runtime cannot enforce the git restriction, the deployment restriction"
        )
    );
    // Neither a run nor a client key adds a grant.
    for identity in [
        Identity::Run {
            run: Some(blocked.id.clone()),
        },
        Identity::Client {
            actor: "client-1".into(),
        },
    ] {
        for key in ["git", "deploy"] {
            let as_them = f.registry.clone().with_identity(identity.clone());
            let refused = add_grant(&as_them, key).await.unwrap_err();
            assert!(matches!(refused, Error::Refused(_)), "{refused:?}");
            assert!(
                refused.to_string().contains(&format!("(grants: {key})")),
                "{refused}"
            );
        }
    }
    let refusals: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM orch_audit WHERE action = 'gate.refused'")
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert_eq!(refusals, 4, "each refusal is audited");
    // The git grant alone: still blocked on deployment.
    add_grant(&f.registry, "git").await.unwrap();
    let half = run_now(&f).await;
    assert_eq!(half.state, RunState::Failed, "{half:?}");
    assert_eq!(
        half.error.as_deref(),
        Some("blocked: this runtime cannot enforce the deployment restriction")
    );
    // Both grants, from the operator: the run starts and says what it used.
    add_grant(&f.registry, "deploy").await.unwrap();
    let started = run_now(&f).await;
    assert_eq!(started.state, RunState::Completed, "{started:?}");
    let snapshot: String = sqlx::query_scalar("SELECT snapshot FROM orch_runs WHERE id = ?1")
        .bind(&started.id)
        .fetch_one(&f.pool)
        .await
        .unwrap();
    let snapshot: Value = serde_json::from_str(&snapshot).unwrap();
    assert_eq!(
        snapshot["grantsUsed"],
        json!(["deploy", "git"]),
        "{snapshot}"
    );
    assert_eq!(
        snapshot["unenforcedAccepted"],
        json!(["the git restriction", "the deployment restriction"]),
        "{snapshot}"
    );
}
