//! SPEC-05 X13, review round 1 finding 1: the policy interface holds the
//! orchestration gate too. A process inside a run, with `AX_RUN_ID` and
//! `AX_RUN_TOKEN` unset, cannot enable an agent through `ax_policy_manage`.
#![cfg(feature = "orchestration")]

use ax_mcp::orchestration_host::policy_definitions;
use ax_mcp::ToolHandler;
use ax_orchestrator::exec::{self, Enforced, ExecOptions, ShellRuntime};
use ax_orchestrator::runs::{self, NewRun, RunState};
use ax_orchestrator::{AgentDefinition, ModuleStatus, Registry, Scope};
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;

const PROBE_ROOT: &str = "AX_POLICY_PROBE_ROOT";
const PROBE_OUT: &str = "AX_POLICY_PROBE_OUT";

fn isolate() {
    static HOME: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    let home = HOME.get_or_init(|| tempfile::tempdir().unwrap());
    std::env::set_var("AX_HOME_DIR", home.path());
    std::env::set_var("AX_USAGE_DB", home.path().join("usage.db"));
}

/// Not a test on its own: started from inside a run by
/// `a_run_cannot_enable_an_agent_through_the_policy_tool`. It asks
/// `ax_policy_manage` to enable the agent `helper` and writes the answer.
#[tokio::test]
async fn probe_policy_manage_inside_a_run() {
    let (Some(root), Some(out)) = (std::env::var_os(PROBE_ROOT), std::env::var_os(PROBE_OUT))
    else {
        return;
    };
    isolate();
    let mut ax = ax_core::Ax::open(std::path::Path::new(&root))
        .await
        .unwrap();
    let answer = ToolHandler::call_tool(
        &mut ax,
        "ax_policy_manage",
        json!({ "action": "set_enabled", "kind": "agent", "id": "helper", "enabled": true }),
    )
    .await;
    let report = match answer {
        Ok(value) => json!({ "ok": value }),
        Err(error) => json!({ "error": error.to_string() }),
    };
    std::fs::write(out, report.to_string()).unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn a_run_cannot_enable_an_agent_through_the_policy_tool() {
    isolate();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let ax = ax_core::Ax::init(root).await.unwrap();
    let pool = ax.db_pool().clone();
    let global = ax_global_db::open_and_init(&ax_global_db::global_db_path().unwrap())
        .await
        .unwrap();
    let registry = Registry::new(global, Some(pool.clone()))
        .with_module(Arc::new(ModuleStatus::on()))
        .with_definitions(policy_definitions(&pool, root))
        .with_runtime("mock");
    for id in ["worker", "helper"] {
        let definition: AgentDefinition = serde_json::from_value(json!({
            "id": id, "name": id, "description": "d", "vendor": "mock",
            "permissions": { "filesystem": "write", "network": "any" } }))
        .unwrap();
        registry
            .create(Scope::Project, definition, "gary")
            .await
            .unwrap();
    }
    registry.set_enabled("worker", true).await.unwrap();
    drop(ax);
    let queued = runs::create_run(
        &registry,
        NewRun {
            agent_id: "worker".into(),
            prompt: "task".into(),
            trigger_kind: "manual".into(),
            ..NewRun::default()
        },
    )
    .await
    .unwrap();
    let out = root.join("probe.json");
    let runtime = ShellRuntime {
        vendor: "mock".into(),
        script: format!(
            "cat > /dev/null; env -u AX_RUN_ID -u AX_RUN_TOKEN {PROBE_ROOT}='{root}' \
             {PROBE_OUT}='{out}' '{exe}' probe_policy_manage_inside_a_run --exact \
             --test-threads=1 >/dev/null 2>&1",
            root = root.display(),
            out = out.display(),
            exe = std::env::current_exe().unwrap().display(),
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
    assert_eq!(done.state, RunState::Completed, "{done:?}");
    let report: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&out).unwrap()).unwrap();
    assert_eq!(
        report["error"],
        json!("a run cannot enable an agent; ask an operator"),
        "{report}"
    );
    assert!(!registry.get("helper").await.unwrap().enabled);
    let audited: Vec<(String, String)> =
        sqlx::query_as("SELECT actor, subject FROM orch_audit WHERE action = 'gate.refused'")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(
        audited,
        vec![(format!("run:{}", queued.id), "enable an agent".to_string())]
    );
}
