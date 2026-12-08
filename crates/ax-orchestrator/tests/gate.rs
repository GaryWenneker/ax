//! SPEC-05 slice 05-D: the operation gate, the run token and the run
//! identity that survives unset variables (scenarios 15–17).

use ax_orchestrator::exec::{self, Enforced, ExecOptions, ShellRuntime};
use ax_orchestrator::gate::{self, Class, Identity, Operation};
use ax_orchestrator::runs::{self, NewRun, RunState};
use ax_orchestrator::{AgentDefinition, Error, Registry, Scope};
use serde_json::json;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use std::path::Path;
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
                .journal_mode(SqliteJournalMode::Wal),
        )
        .await
        .unwrap()
}

async fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let pool = connect(&dir.path().join("ax.db")).await;
    let registry = Registry::new(
        connect(&dir.path().join("global.db")).await,
        Some(pool.clone()),
    )
    .with_module(std::sync::Arc::new(ax_orchestrator::ModuleStatus::on()))
    .with_runtime("mock");
    let definition: AgentDefinition = serde_json::from_value(json!({
        "id": "worker", "name": "worker", "vendor": "mock",
        "permissions": { "filesystem": "write", "network": "any" } }))
    .unwrap();
    registry
        .create(Scope::Project, definition, "gary")
        .await
        .unwrap();
    registry.set_enabled("worker", true).await.unwrap();
    Fixture {
        dir,
        pool,
        registry,
    }
}

async fn queue(f: &Fixture) -> runs::Run {
    runs::create_run(
        &f.registry,
        NewRun {
            agent_id: "worker".into(),
            prompt: "task".into(),
            trigger_kind: "manual".into(),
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
        ..ExecOptions::local(f.dir.path(), true)
    }
}

fn shell(script: &str) -> ShellRuntime {
    ShellRuntime {
        vendor: "mock".into(),
        script: script.into(),
        enforced: Enforced::all(),
    }
}

async fn wait_for(path: &Path) {
    for _ in 0..200 {
        if path.exists() && !std::fs::read_to_string(path).unwrap().is_empty() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("{} never appeared", path.display());
}

/// Scenario 15: every operation against every identity. A run reads, emits
/// its own events and stops; it changes nothing an operator decides. A
/// client key reads and stops. The owner and a project admin do everything.
#[tokio::test]
async fn the_gate_matrix() {
    use Operation::*;
    let run_may = [Read, EmitEvent, KillSwitchOn, Cancel];
    let client_may = [Read, KillSwitchOn, Cancel];
    let identities = [
        (Identity::Owner, Operation::ALL.to_vec()),
        (
            Identity::ProjectAdmin {
                actor: "adm".into(),
            },
            Operation::ALL.to_vec(),
        ),
        (
            Identity::Client {
                actor: "client-1".into(),
            },
            client_may.to_vec(),
        ),
        (
            Identity::Run {
                run: Some("r1".into()),
            },
            run_may.to_vec(),
        ),
    ];
    for (identity, allowed) in identities {
        for operation in Operation::ALL {
            let answer = gate::check(None, &identity, operation).await;
            assert_eq!(
                answer.is_ok(),
                allowed.contains(&operation),
                "{identity:?} {operation:?}: {answer:?}"
            );
        }
    }
    // The classes, as SPEC-05 X13 names them.
    let classes: Vec<(Operation, Class)> = Operation::ALL.iter().map(|o| (*o, o.class())).collect();
    for (operation, class) in classes {
        let expected = match operation {
            Read => Class::Read,
            ChangeAgent | ChangeWorkflow | StartRun => Class::Author,
            EmitEvent => Class::RunSelf,
            KillSwitchOn | Cancel => Class::Stop,
            _ => Class::Operator,
        };
        assert_eq!(class, expected, "{operation:?}");
    }
    // A refusal names the operation and is audited with the run.
    let f = fixture().await;
    let run = Identity::Run {
        run: Some("r1".into()),
    };
    let refused = gate::check(Some(&f.pool), &run, KillSwitchOff)
        .await
        .unwrap_err();
    assert!(matches!(refused, Error::Refused(_)), "{refused:?}");
    assert_eq!(
        refused.to_string(),
        "a run cannot turn the kill switch off; ask an operator"
    );
    let audit: Vec<(String, String, String, String)> = sqlx::query_as(
        "SELECT actor, action, subject, detail FROM orch_audit WHERE action = 'gate.refused'",
    )
    .fetch_all(&f.pool)
    .await
    .unwrap();
    assert_eq!(
        audit,
        vec![(
            "run:r1".to_string(),
            "gate.refused".to_string(),
            "turn the kill switch off".to_string(),
            "r1".to_string()
        )]
    );
}

/// The run token: the child gets it, only its hash is stored, it names the
/// run while the run is active, and it is gone when the run ends.
#[tokio::test]
async fn the_run_token_names_the_run_while_it_is_active() {
    let f = fixture().await;
    let queued = queue(&f).await;
    let seen = f.dir.path().join("token");
    let release = f.dir.path().join("release");
    let script = format!(
        "printf '%s' \"$AX_RUN_TOKEN\" > '{}'; while [ ! -e '{}' ]; do sleep 0.05; done",
        seen.display(),
        release.display()
    );
    let worker = {
        let registry = f.registry.clone();
        let options = options(&f);
        tokio::spawn(async move {
            exec::work_once(&registry, &options, Some(&shell(&script)))
                .await
                .unwrap()
                .unwrap()
        })
    };
    wait_for(&seen).await;
    let token = std::fs::read_to_string(&seen).unwrap();
    assert_eq!(token.len(), 64, "{token}");
    assert_eq!(
        gate::run_of_token(&f.pool, &token).await.unwrap(),
        Some(queued.id.clone())
    );
    assert_eq!(gate::run_of_token(&f.pool, "guess").await.unwrap(), None);
    let stored: Vec<String> = sqlx::query_scalar("SELECT hash FROM orch_run_tokens")
        .fetch_all(&f.pool)
        .await
        .unwrap();
    assert_eq!(stored.len(), 1);
    assert_ne!(stored[0], token, "the token itself is never stored");
    std::fs::write(&release, "go").unwrap();
    let done = worker.await.unwrap();
    assert_eq!(done.state, RunState::Completed, "{done:?}");
    assert_eq!(gate::run_of_token(&f.pool, &token).await.unwrap(), None);
    let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM orch_run_tokens")
        .fetch_one(&f.pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

/// Where the probe writes what it found.
const PROBE_OUT: &str = "AX_GATE_PROBE_OUT";
const PROBE_DB: &str = "AX_GATE_PROBE_DB";

/// Not a test on its own: started by
/// `a_run_with_its_variables_unset_is_still_a_run` from inside a run, with
/// `AX_RUN_ID` and `AX_RUN_TOKEN` unset. It tells who it is, then tries to
/// lift the kill switch the way `ax orch` does: gate first.
#[tokio::test]
async fn probe_identity_inside_a_run() {
    let (Some(out), Some(db)) = (std::env::var_os(PROBE_OUT), std::env::var_os(PROBE_DB)) else {
        return;
    };
    let pool = connect(Path::new(&db)).await;
    let identity = gate::detect_local(Some(&pool)).await;
    let without = gate::detect_without_store();
    let lifted = gate::check(Some(&pool), &identity, Operation::KillSwitchOff).await;
    let approve = gate::check(Some(&pool), &identity, Operation::Approve).await;
    let enable = gate::check(Some(&pool), &identity, Operation::EnableAgent).await;
    let pause = gate::check(Some(&pool), &identity, Operation::ChangeSchedule).await;
    let stop = gate::check(Some(&pool), &identity, Operation::KillSwitchOn).await;
    // An event it emits, as `ax event emit` does: its cause is the identity.
    let event = ax_orchestrator::events::emit(
        &pool,
        ax_orchestrator::events::NewEvent {
            r#type: "probe.ping".into(),
            source: "cli".into(),
            causation_run: identity.run_id().map(str::to_string),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let report = json!({
        "run": identity.run_id(),
        "isRun": matches!(identity, Identity::Run { .. }),
        "withoutStoreIsRun": matches!(without, Identity::Run { .. }),
        "lift": lifted.map_err(|e| e.to_string()).err(),
        "approve": approve.map_err(|e| e.to_string()).err(),
        "enable": enable.map_err(|e| e.to_string()).err(),
        "pause": pause.map_err(|e| e.to_string()).err(),
        "stopAllowed": stop.is_ok(),
        "eventCause": event.causation_run,
        "eventDepth": event.depth,
    });
    std::fs::write(out, report.to_string()).unwrap();
}

/// Scenario 16 and 17: a process in a run that unsets `AX_RUN_ID` and
/// `AX_RUN_TOKEN` is still that run. It cannot lift the kill switch, the
/// refusal is audited, and it knows its run id, which is what an event it
/// emits names as its cause.
#[cfg(unix)]
#[tokio::test]
async fn a_run_with_its_variables_unset_is_still_a_run() {
    let f = fixture().await;
    let queued = queue(&f).await;
    let out = f.dir.path().join("probe.json");
    let exe = std::env::current_exe().unwrap();
    let script = format!(
        "env -u AX_RUN_ID -u AX_RUN_TOKEN {probe_out}='{out}' {probe_db}='{db}' '{exe}' \
         probe_identity_inside_a_run --exact --nocapture --test-threads=1 >/dev/null 2>&1",
        probe_out = PROBE_OUT,
        probe_db = PROBE_DB,
        out = out.display(),
        db = f.dir.path().join("ax.db").display(),
        exe = exe.display(),
    );
    let done = exec::work_once(&f.registry, &options(&f), Some(&shell(&script)))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(done.state, RunState::Completed, "{done:?}");
    let report: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&out).unwrap()).unwrap();
    assert_eq!(report["isRun"], json!(true), "{report}");
    assert_eq!(report["withoutStoreIsRun"], json!(true), "{report}");
    assert_eq!(report["run"], json!(queued.id), "{report}");
    assert_eq!(
        report["lift"],
        json!("a run cannot turn the kill switch off; ask an operator"),
        "{report}"
    );
    for key in ["approve", "enable", "pause"] {
        assert!(
            report[key]
                .as_str()
                .is_some_and(|text| text.starts_with("a run cannot")),
            "{key}: {report}"
        );
    }
    assert_eq!(report["stopAllowed"], json!(true), "{report}");
    // Scenario 17: the event names the run as its cause, one level deeper.
    assert_eq!(report["eventCause"], json!(queued.id), "{report}");
    assert_eq!(report["eventDepth"], json!(1), "{report}");
    let audited: Vec<(String, String)> =
        sqlx::query_as("SELECT actor, detail FROM orch_audit WHERE action = 'gate.refused'")
            .fetch_all(&f.pool)
            .await
            .unwrap();
    assert_eq!(audited.len(), 4, "{audited:?}");
    assert!(audited
        .iter()
        .all(|row| row == &(format!("run:{}", queued.id), queued.id.clone())));
}

/// Scenario 17, the other way round: a process that is in no run cannot
/// borrow the id of a finished run through `AX_RUN_ID` to reset the depth of
/// the events it emits. It is still treated as a run.
#[cfg(unix)]
#[tokio::test]
async fn a_borrowed_run_id_names_no_run() {
    let f = fixture().await;
    let queued = queue(&f).await;
    let done = exec::work_once(&f.registry, &options(&f), Some(&shell("true")))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(done.state, RunState::Completed, "{done:?}");
    // Once as a plain child, once leading a process group of its own, whose
    // leader's environment then names the finished run.
    for own_group in [false, true] {
        use std::os::unix::process::CommandExt;
        let out = f.dir.path().join(format!("borrowed-{own_group}.json"));
        let mut probe = std::process::Command::new(std::env::current_exe().unwrap());
        probe
            .args([
                "probe_identity_inside_a_run",
                "--exact",
                "--nocapture",
                "--test-threads=1",
            ])
            .env_remove(gate::TOKEN_VAR)
            .env("AX_RUN_ID", &queued.id)
            .env(PROBE_OUT, &out)
            .env(PROBE_DB, f.dir.path().join("ax.db"))
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        if own_group {
            probe.process_group(0);
        }
        assert!(probe.status().unwrap().success());
        let report: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&out).unwrap()).unwrap();
        assert_eq!(report["isRun"], json!(true), "{own_group}: {report}");
        assert_eq!(report["run"], json!(null), "{own_group}: {report}");
        assert_eq!(report["eventCause"], json!(null), "{own_group}: {report}");
        assert_eq!(report["eventDepth"], json!(0), "{own_group}: {report}");
    }
}

/// Mark a queued run as running, as a worker does once it has started it,
/// without starting a process (so no process group is recorded for it).
async fn activate(f: &Fixture, run_id: &str) {
    sqlx::query("UPDATE orch_runs SET state = 'running' WHERE id = ?1")
        .bind(run_id)
        .execute(&f.pool)
        .await
        .unwrap();
}

/// A run whose id cannot be told is refused anything above `read` and
/// `run-self` like any run, with the run's refusal. Only `run-self` gets the
/// explanation that its id is unknown.
#[tokio::test]
async fn a_run_with_an_unknown_id_is_refused_operator_work_as_a_run() {
    let unknown = Identity::Run { run: None };
    for (operation, message) in [
        (
            Operation::KillSwitchOff,
            "a run cannot turn the kill switch off; ask an operator",
        ),
        (
            Operation::ChangeAgent,
            "a run cannot change an agent; ask an operator",
        ),
    ] {
        let refused = gate::check(None, &unknown, operation).await.unwrap_err();
        assert!(matches!(refused, Error::Refused(_)), "{refused:?}");
        assert_eq!(refused.to_string(), message);
    }
}

/// A process that carries the `AX_RUN_ID` of an active run, without a token
/// and outside that run's process group, is that run: nothing else names a
/// run, and the run is active. It may not lift the kill switch or do other
/// operator work, and an event it emits names the run as its cause.
#[tokio::test]
async fn a_process_carrying_the_id_of_an_active_run_is_that_run_and_may_not_lift_its_gates() {
    let f = fixture().await;
    let queued = queue(&f).await;
    activate(&f, &queued.id).await;
    let out = f.dir.path().join("carried.json");
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "probe_identity_inside_a_run",
            "--exact",
            "--nocapture",
            "--test-threads=1",
        ])
        .env_remove(gate::TOKEN_VAR)
        .env("AX_RUN_ID", &queued.id)
        .env(PROBE_OUT, &out)
        .env(PROBE_DB, f.dir.path().join("ax.db"))
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());
    let report: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&out).unwrap()).unwrap();
    assert_eq!(report["isRun"], json!(true), "{report}");
    assert_eq!(report["run"], json!(queued.id), "{report}");
    assert_eq!(
        report["lift"],
        json!("a run cannot turn the kill switch off; ask an operator"),
        "{report}"
    );
    assert_eq!(report["eventCause"], json!(queued.id), "{report}");
    assert_eq!(report["eventDepth"], json!(1), "{report}");
    for key in ["approve", "enable", "pause"] {
        assert!(
            report[key]
                .as_str()
                .is_some_and(|text| text.starts_with("a run cannot")),
            "{key}: {report}"
        );
    }
}

/// Start the identity probe from `script`, run by `sh` as the leader of a
/// process group of its own whose environment carries `run_id` as
/// `AX_RUN_ID`. The probe itself runs with both run variables unset.
#[cfg(target_os = "linux")]
fn lead_group(f: &Fixture, run_id: &str, out: &Path, script: &str) -> std::process::Child {
    use std::os::unix::process::CommandExt;
    std::process::Command::new("sh")
        .args(["-c", script])
        .env_remove(gate::TOKEN_VAR)
        .env("AX_RUN_ID", run_id)
        .env(PROBE_OUT, out)
        .env(PROBE_DB, f.dir.path().join("ax.db"))
        .process_group(0)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap()
}

/// The probe, started by a shell with both run variables unset.
#[cfg(target_os = "linux")]
fn probe_command() -> String {
    format!(
        "env -u AX_RUN_ID -u AX_RUN_TOKEN '{}' probe_identity_inside_a_run --exact --nocapture \
         --test-threads=1 >/dev/null 2>&1",
        std::env::current_exe().unwrap().display()
    )
}

/// A process with both run variables unset, in a process group whose leader
/// was started with the id of an active run, is that run even when no group
/// is recorded for the run (as before a worker records it): the leader's
/// environment names it and the store says the run is active.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_process_led_by_an_active_runs_runtime_is_that_run_with_its_variables_unset() {
    let f = fixture().await;
    let queued = queue(&f).await;
    activate(&f, &queued.id).await;
    let out = f.dir.path().join("led.json");
    // `; status=$?` keeps the shell from replacing itself with the probe, so
    // the leader keeps its environment.
    let script = format!("{}; status=$?; exit $status", probe_command());
    let status = lead_group(&f, &queued.id, &out, &script).wait().unwrap();
    assert!(status.success());
    let report: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&out).unwrap()).unwrap();
    assert_eq!(report["isRun"], json!(true), "{report}");
    assert_eq!(report["run"], json!(queued.id), "{report}");
    assert_eq!(report["eventCause"], json!(queued.id), "{report}");
}

/// When the leader of the group has exited, a live member of the group that
/// was started with the run's id names the run. A process of that group with
/// both run variables unset is that run, never the owner.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_process_whose_group_leader_is_gone_is_the_run_its_group_members_name() {
    let f = fixture().await;
    let queued = queue(&f).await;
    activate(&f, &queued.id).await;
    let out = f.dir.path().join("orphaned.json");
    let go = f.dir.path().join("go");
    let done = f.dir.path().join("done");
    // A member that keeps the run id, and the probe, which starts only once
    // the leader is gone.
    let script = format!(
        "sleep 30 & (while [ ! -e '{go}' ]; do sleep 0.05; done; {probe}; echo done > '{done}') & exit 0",
        go = go.display(),
        done = done.display(),
        probe = probe_command()
    );
    let mut leader = lead_group(&f, &queued.id, &out, &script);
    let group = leader.id();
    assert!(leader.wait().unwrap().success());
    assert!(!Path::new(&format!("/proc/{group}")).exists());
    std::fs::write(&go, "go").unwrap();
    wait_for(&done).await;
    let _ = std::process::Command::new("kill")
        .args(["-KILL", "--", &format!("-{group}")])
        .status();
    let report: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&out).unwrap()).unwrap();
    assert_eq!(report["isRun"], json!(true), "{report}");
    assert_eq!(report["run"], json!(queued.id), "{report}");
    assert_eq!(
        report["lift"],
        json!("a run cannot turn the kill switch off; ask an operator"),
        "{report}"
    );
}

/// Outside a run, without the variables, the owner is the owner.
#[tokio::test]
async fn outside_a_run_the_owner_is_the_owner() {
    if std::env::var_os("AX_RUN_ID").is_some() || std::env::var_os(gate::TOKEN_VAR).is_some() {
        return;
    }
    let f = fixture().await;
    assert_eq!(gate::detect_local(Some(&f.pool)).await, Identity::Owner);
    assert_eq!(gate::detect_without_store(), Identity::Owner);
}
