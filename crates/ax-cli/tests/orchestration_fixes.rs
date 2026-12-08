//! The phase-12 fix batch (slice 12-I), as the headless binary does it:
//! - RD-1: a read while the module is off on a 2026.3.0 store lists what
//!   is stored, and neither upgrades it nor panics;
//! - RD-2: a Replica, or a node whose role cannot be read, executes no run
//!   that `ax agent run` or `ax run replay` starts;
//! - RD-5: `ax run replay --accept-unenforced` runs on a runtime that cannot
//!   enforce the agent's restrictions, without push or deploy.
//!
//! Each test has a home of its own: the replication role and the module
//! switch are machine settings.
#![cfg(feature = "orchestration")]

mod common;

use common::{isolation_env, run_ax_env};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

const FIRST_RELEASE: &str =
    include_str!("../../ax-orchestrator/tests/fixtures/orch_schema_2026_3_0.sql");

/// A machine (home) and a project of its own, with a stand-in `claude`
/// that writes a marker file each time it runs.
struct Machine {
    _dir: tempfile::TempDir,
    home: PathBuf,
    root: PathBuf,
    bin: PathBuf,
    marker: PathBuf,
}

impl Machine {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let root = dir.path().join("project");
        let bin = dir.path().join("bin");
        let marker = dir.path().join("claude-ran");
        for path in [&home, &root, &bin] {
            std::fs::create_dir_all(path).unwrap();
        }
        let claude = bin.join("claude");
        std::fs::write(
            &claude,
            format!(
                "#!/bin/sh\ncase \"$1\" in --version) echo '0.0.0 (stand-in)'; exit 0 ;; esac\n\
                 timeout 2 cat >/dev/null 2>&1\necho ran >> '{}'\n\
                 echo '{{\"type\":\"result\",\"subtype\":\"success\",\"result\":\"stand-in done\",\"total_cost_usd\":0,\"num_turns\":1}}'\n",
                marker.display()
            ),
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        Self {
            _dir: dir,
            home,
            root,
            bin,
            marker,
        }
    }

    fn global_db(&self) -> PathBuf {
        self.home.join("global.db")
    }

    fn ax(&self, args: &[&str]) -> (i32, String, String) {
        let path = std::env::join_paths(std::iter::once(self.bin.clone()).chain(
            std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()),
        ))
        .unwrap();
        let mut envs: Vec<(&str, OsString)> = isolation_env(&self.home);
        envs.push(("PATH", path));
        let envs: Vec<(&str, &std::ffi::OsStr)> =
            envs.iter().map(|(k, v)| (*k, v.as_os_str())).collect();
        run_ax_env(&self.root, args, None, &envs)
    }

    fn ok(&self, args: &[&str]) -> String {
        let (code, out, err) = self.ax(args);
        assert_eq!(code, 0, "ax {}: {out}{err}", args.join(" "));
        out
    }

    fn init(&self) {
        std::fs::write(self.root.join("README.md"), "fixes\n").unwrap();
        common::git_init_commit(&self.root);
        self.ok(&["init", &self.root.display().to_string()]);
    }

    fn marker_runs(&self) -> usize {
        std::fs::read_to_string(&self.marker)
            .map(|text| text.lines().count())
            .unwrap_or(0)
    }

    fn sql(&self, db: &Path, statements: &str) {
        let db = db.to_path_buf();
        let statements = statements.to_string();
        tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(async move {
                use sqlx::sqlite::SqliteConnectOptions;
                let pool = sqlx::SqlitePool::connect_with(
                    SqliteConnectOptions::new()
                        .filename(&db)
                        .create_if_missing(false),
                )
                .await
                .unwrap();
                for statement in statements.split(';').filter(|s| !s.trim().is_empty()) {
                    sqlx::query(sqlx::AssertSqlSafe(statement.to_string()))
                        .execute(&pool)
                        .await
                        .unwrap_or_else(|error| panic!("{statement}: {error}"));
                }
                pool.close().await;
            });
    }

    fn query(&self, db: &Path, sql: &str) -> Vec<String> {
        let db = db.to_path_buf();
        let sql = sql.to_string();
        tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(async move {
                use sqlx::sqlite::SqliteConnectOptions;
                let pool = sqlx::SqlitePool::connect_with(
                    SqliteConnectOptions::new()
                        .filename(&db)
                        .create_if_missing(false),
                )
                .await
                .unwrap();
                let rows: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
                    .fetch_all(&pool)
                    .await
                    .unwrap();
                pool.close().await;
                rows
            })
    }

    fn project_db(&self) -> PathBuf {
        self.root.join(".ax").join("ax.db")
    }

    /// An agent that runs on the stand-in Claude Code.
    fn agent(&self) {
        self.ok(&["settings", "set", "orchestration.enabled=true"]);
        let file = self.root.join("helper.json");
        std::fs::write(
            &file,
            r#"{"id": "helper", "name": "helper", "vendor": "claude", "instructions": "help"}"#,
        )
        .unwrap();
        self.ok(&["agent", "create", &file.to_string_lossy()]);
        self.ok(&["agent", "enable", "helper"]);
    }

    /// This machine's replication role, as `ax server` records it.
    fn role(&self, role: &str) {
        self.sql(
            &self.global_db(),
            &format!(
                "INSERT INTO local_replication_status (singleton, node_id, role, primary_url)
                 VALUES (1, 'node-a', '{role}', 'https://primary.invalid')
                 ON CONFLICT(singleton) DO UPDATE SET role = excluded.role"
            ),
        );
    }
}

fn run_ids(out: &str) -> Vec<String> {
    let value: serde_json::Value =
        serde_json::from_str(out).unwrap_or_else(|e| panic!("{e}: {out}"));
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|run| run["id"].as_str().unwrap().to_string())
        .collect()
}

/// The orchestration tables and their columns, and whether a schema step
/// is recorded, of one store.
fn shape(m: &Machine, db: &Path) -> Vec<String> {
    m.query(
        db,
        "SELECT m.name || '.' || c.name FROM sqlite_master AS m, pragma_table_info(m.name) AS c
         WHERE m.type = 'table' AND m.name LIKE 'orch_%' ORDER BY m.name, c.cid",
    )
}

/// RD-1 (lifecycle F1, AOO-02-04): on a project store that 2026.3.0 left,
/// with the module off, `ax run list` lists the stored runs, and the other
/// reads answer from what is stored. None panics, none fails, and none adds
/// a table or a column or records a schema step.
#[test]
fn rd1_a_read_while_off_on_an_old_store_lists_what_is_stored_and_changes_nothing() {
    let m = Machine::new();
    m.init();
    m.sql(&m.project_db(), FIRST_RELEASE);
    m.sql(
        &m.project_db(),
        "INSERT INTO orch_runs (id, agent_id, agent_version, vendor, state, trigger_kind,
             reserved_usd, cost_usd, cost_kind, output, created_at, started_at, ended_at)
           VALUES ('r-done','reviewer',2,'mock','completed','manual',4.0,1.5,'reported','all done',50,51,60);
         INSERT INTO orch_runs (id, agent_id, agent_version, vendor, state, trigger_kind,
             reserved_usd, error, created_at, started_at, ended_at)
           VALUES ('r-lost','reviewer',2,'mock','failed','manual',3.0,'exit 1',70,71,80)",
    );
    let before = shape(&m, &m.project_db());
    assert!(!before.is_empty());
    for args in [
        &["run", "list"][..],
        &["run", "list", "--json"],
        &["run", "show", "r-lost"],
        &["schedule", "list"],
        &["worker", "health"],
        &["agent", "list"],
    ] {
        let (code, out, err) = m.ax(args);
        let all = format!("{out}{err}");
        assert!(!all.contains("panicked"), "ax {}: {all}", args.join(" "));
        assert_eq!(code, 0, "ax {} while off: {all}", args.join(" "));
        match args {
            ["run", "list"] => {
                assert!(out.contains("r-done") && out.contains("r-lost"), "{all}")
            }
            ["run", "list", "--json"] => {
                let mut ids = run_ids(&out);
                ids.sort();
                assert_eq!(ids, ["r-done", "r-lost"], "{all}");
            }
            ["run", "show", _] => assert!(out.contains("r-lost of reviewer is failed"), "{all}"),
            _ => {}
        }
        assert_eq!(
            shape(&m, &m.project_db()),
            before,
            "ax {}: no table or column changed while off",
            args.join(" ")
        );
        assert!(
            m.query(
                &m.project_db(),
                "SELECT name FROM sqlite_master WHERE name = 'orch_schema_version'"
            )
            .is_empty(),
            "ax {}: no schema step recorded while off",
            args.join(" ")
        );
    }
    // On, the first read upgrades the store and lists both runs.
    m.ok(&["settings", "set", "orchestration.enabled=true"]);
    let (code, out, err) = m.ax(&["run", "list", "--json"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(!err.contains("panicked"), "{err}");
    let mut ids = run_ids(&out);
    ids.sort();
    assert_eq!(ids, ["r-done", "r-lost"], "{out}");
}

/// RD-1 on the machine store (FB-P3): with the module off, `ax agent list`
/// lists the global agents a 2026.3.0 `~/.ax/global.db` holds, and changes
/// nothing in it.
#[test]
fn rd1_agent_list_while_off_reads_an_old_machine_store() {
    let m = Machine::new();
    m.init();
    m.sql(&m.global_db(), FIRST_RELEASE);
    let definition: ax_orchestrator::AgentDefinition = serde_json::from_value(
        serde_json::json!({"id": "g-helper", "name": "Helper", "vendor": "mock"}),
    )
    .unwrap();
    let body = ax_orchestrator::canonical_json(&definition).unwrap();
    let hash = ax_orchestrator::content_hash(&body);
    m.sql(
        &m.global_db(),
        &format!(
            "INSERT INTO orch_agents (id, kind, parent, current_version, enabled, archived_at,
                 created_at, updated_at)
               VALUES ('g-helper', 'agent', NULL, 1, 1, NULL, 1000, 2000);
             INSERT INTO orch_agent_revisions
                 (agent_id, version, body, content_hash, based_on, source, actor, created_at)
               VALUES ('g-helper', 1, '{}', '{hash}', NULL, 'cli', 'person', 1000)",
            body.replace('\'', "''")
        ),
    );
    let before = shape(&m, &m.global_db());
    let (code, out, err) = m.ax(&["agent", "list", "--json"]);
    let all = format!("{out}{err}");
    assert_eq!(
        code, 0,
        "ax agent list while off on an old machine store: {all}"
    );
    assert!(out.contains("g-helper"), "{all}");
    assert_eq!(
        shape(&m, &m.global_db()),
        before,
        "no table or column changed"
    );
    assert!(m
        .query(
            &m.global_db(),
            "SELECT name FROM sqlite_master WHERE name = 'orch_schema_version'"
        )
        .is_empty());
}

/// RD-2: `ax agent run` on a Replica is refused before anything runs: no
/// runtime starts and no run is executing or completed.
#[test]
fn rd2_a_replica_executes_no_run_started_from_the_cli() {
    let m = Machine::new();
    m.init();
    m.agent();
    m.role("replica");
    let (code, out, err) = m.ax(&[
        "agent",
        "run",
        "helper",
        "--prompt",
        "on a replica",
        "--accept-unenforced",
    ]);
    let all = format!("{out}{err}");
    assert_ne!(code, 0, "ax agent run on a Replica was accepted: {all}");
    assert!(all.contains("Replica"), "{all}");
    assert_eq!(m.marker_runs(), 0, "the runtime ran on a Replica: {all}");
    // Refused before anything is stored: there may be no run table at all.
    let stored = m.query(
        &m.project_db(),
        "SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'orch_runs'",
    );
    let states = if stored.is_empty() {
        Vec::new()
    } else {
        m.query(&m.project_db(), "SELECT state FROM orch_runs")
    };
    assert!(
        states
            .iter()
            .all(|state| !matches!(state.as_str(), "preparing" | "running" | "completed")),
        "{states:?}"
    );
}

/// RD-2, fail closed: a role that cannot be read is treated as not proven
/// Primary, and nothing runs.
#[test]
fn rd2_an_unreadable_role_executes_no_run() {
    let m = Machine::new();
    m.init();
    m.agent();
    m.sql(
        &m.global_db(),
        "ALTER TABLE local_replication_status RENAME COLUMN role TO role_unreadable",
    );
    let (code, out, err) = m.ax(&[
        "agent",
        "run",
        "helper",
        "--prompt",
        "role unknown",
        "--accept-unenforced",
    ]);
    let all = format!("{out}{err}");
    assert_ne!(code, 0, "accepted with an unreadable role: {all}");
    assert!(all.contains("replication role cannot be read"), "{all}");
    assert_eq!(m.marker_runs(), 0, "{all}");
}

/// RD-2 and RD-5: a replay with `--accept-unenforced` runs on the stand-in
/// Claude Code on a Primary (it could not before: a replay forced push and
/// deploy off and then required them enforced), and the same replay on a
/// Replica is refused before anything runs.
///
/// Unix only: the stand-in `claude` is a `sh` script without an extension,
/// which Windows does not start. The replay with the acceptance runs on
/// every platform in `ax-orchestrator/tests/grants.rs`
/// (`a_replay_never_uses_a_git_grant`).
#[cfg(unix)]
#[test]
fn rd5_a_replay_runs_with_accept_unenforced_and_rd2_never_on_a_replica() {
    let m = Machine::new();
    m.init();
    m.agent();
    m.ok(&[
        "agent",
        "run",
        "helper",
        "--prompt",
        "first",
        "--accept-unenforced",
    ]);
    assert_eq!(m.marker_runs(), 1, "the first run ran");
    let first = run_ids(&m.ok(&["run", "list", "--json"]))
        .into_iter()
        .next()
        .unwrap();

    // Without the acceptance the replay is blocked, naming what is missing.
    let (_, out, err) = m.ax(&["run", "replay", &first]);
    assert!(
        format!("{out}{err}").contains("cannot enforce"),
        "{out}{err}"
    );
    assert_eq!(m.marker_runs(), 1);

    // With it, the replay runs, without push or deploy.
    let out = m.ok(&["run", "replay", &first, "--accept-unenforced", "--json"]);
    let replay: serde_json::Value =
        serde_json::from_str(&out).unwrap_or_else(|e| panic!("{e}: {out}"));
    assert_eq!(replay["state"], "completed", "{out}");
    assert_eq!(replay["replayOf"], first.as_str(), "{out}");
    assert_eq!(m.marker_runs(), 2, "the replay ran");
    let snapshot = m.ok(&["run", "snapshot", replay["id"].as_str().unwrap()]);
    let snapshot: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
    let text = snapshot.to_string();
    assert!(!text.contains("\"gitPush\":true"), "{text}");
    assert!(!text.contains("\"deploy\":true"), "{text}");
    let audit = m.ok(&["audit", "--json", "--limit", "5"]);
    assert!(audit.contains("run.accept_unenforced"), "{audit}");

    // On a Replica the replay is refused before anything is stored or runs.
    m.role("replica");
    let (code, out, err) = m.ax(&["run", "replay", &first, "--accept-unenforced"]);
    let all = format!("{out}{err}");
    assert_ne!(code, 0, "a replay on a Replica was accepted: {all}");
    assert!(all.contains("Replica"), "{all}");
    assert_eq!(m.marker_runs(), 2, "the runtime ran on a Replica: {all}");
}
