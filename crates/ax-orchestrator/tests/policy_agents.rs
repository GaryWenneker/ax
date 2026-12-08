//! One agent registry (agent-orchestration-overhaul SPEC-04): an agent saved
//! as a policy agent is the definition the orchestrator reads and runs.

use ax_orchestrator::exec::{Enforced, ShellRuntime};
use ax_orchestrator::runs::{self, NewRun, RunState};
use ax_orchestrator::service::{self, ServiceOptions};
use ax_orchestrator::{Filesystem, ModuleStatus, Registry};
use ax_policy::AgentFrontmatter;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

struct Project {
    dir: tempfile::TempDir,
    db: ax_db::Database,
    global: sqlx::SqlitePool,
}

impl Project {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".ax")).unwrap();
        let db = ax_db::Database::open(&dir.path().join(".ax").join("ax.db"))
            .await
            .unwrap();
        let global = ax_db::Database::open(&dir.path().join("global.db"))
            .await
            .unwrap()
            .pool()
            .clone();
        Self { dir, db, global }
    }

    fn registry(&self) -> Registry {
        Registry::new(self.global.clone(), Some(self.db.pool().clone()))
            .with_module(Arc::new(ModuleStatus::on()))
            .with_runtime("mock")
    }

    async fn save(&self, frontmatter: Value, body: &str) {
        let frontmatter = AgentFrontmatter::from_json(&frontmatter).unwrap();
        ax_policy::save_agent(self.db.pool(), self.dir.path(), frontmatter, body)
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn p1_a_policy_agent_is_an_agent_of_the_registry() {
    let p = Project::new().await;
    p.save(
        json!({"name": "reviewer", "description": "Reviews diffs", "model": "sonnet",
               "tools": "Read, Grep", "maxTurns": 5,
               "vendor": "mock", "permissions": {"filesystem": "read"},
               "budget": {"maxCostUsd": 0.5}, "tags": ["quality"]}),
        "Review the diff.",
    )
    .await;
    let registry = p.registry();
    let record = registry.get("reviewer").await.unwrap();
    assert_eq!(record.source, "policy");
    assert!(record.enabled);
    let resolved = registry.resolve("reviewer", None).await.unwrap();
    assert_eq!(resolved.merged.instructions, "Review the diff.");
    assert_eq!(resolved.merged.vendor.as_deref(), Some("mock"));
    assert_eq!(resolved.merged.permissions.filesystem, Filesystem::Read);
    assert!(registry
        .list(false)
        .await
        .unwrap()
        .iter()
        .any(|r| r.definition.id == "reviewer"));
}

#[tokio::test]
async fn p2_a_policy_agent_runs() {
    let p = Project::new().await;
    p.save(
        // The shell runtime enforces nothing, so the agent grants everything
        // (a restriction it cannot enforce blocks the run, which is right).
        json!({"name": "runner", "description": "Runs", "vendor": "mock",
               "permissions": {"filesystem": "write", "network": "any", "gitCommit": true,
                               "gitPush": true, "deploy": true},
               "grants": {"git": "unenforced-accepted", "deploy": "unenforced-accepted"}}),
        "Say hello.",
    )
    .await;
    let registry = p.registry();
    let run = runs::create_run(
        &registry,
        NewRun {
            agent_id: "runner".into(),
            trigger_kind: "manual".into(),
            ..NewRun::default()
        },
    )
    .await
    .unwrap();
    let mut options = ServiceOptions::new(p.dir.path().to_path_buf(), "test");
    options.runtime = Some(Arc::new(ShellRuntime {
        vendor: "mock".into(),
        script: "echo hello".into(),
        enforced: Enforced::default(),
    }));
    options.exec.worktrees = false;
    options.exec.poll = Duration::from_millis(50);
    service::run_once(registry, options).await.unwrap();
    let done = runs::get_run(p.db.pool(), &run.id).await.unwrap();
    assert_eq!(done.state, RunState::Completed, "{done:?}");
}

#[tokio::test]
async fn p3_a_disabled_or_pending_policy_agent_does_not_run() {
    let p = Project::new().await;
    p.save(
        json!({"name": "quiet", "description": "Off", "vendor": "mock", "enabled": false}),
        "x",
    )
    .await;
    p.save(
        json!({"name": "waiting", "description": "Pending", "vendor": "mock", "status": "pending"}),
        "x",
    )
    .await;
    let registry = p.registry();
    for id in ["quiet", "waiting"] {
        assert!(!registry.get(id).await.unwrap().enabled, "{id}");
        let refused = runs::create_run(
            &registry,
            NewRun {
                agent_id: id.into(),
                trigger_kind: "manual".into(),
                ..NewRun::default()
            },
        )
        .await;
        assert!(refused.is_err(), "{id}: {refused:?}");
    }
}

#[tokio::test]
async fn p4_a_policy_agent_with_a_wrong_orchestration_key_is_named_and_hides_nothing_else() {
    let p = Project::new().await;
    p.save(
        json!({"name": "good", "description": "Fine", "vendor": "mock"}),
        "x",
    )
    .await;
    p.save(
        json!({"name": "broken", "description": "Bad", "permissions": {"filesystem": "everything"}}),
        "x",
    )
    .await;
    let registry = p.registry();
    let error = registry.get("broken").await.unwrap_err().to_string();
    assert!(error.contains("policy agent broken"), "{error}");
    let ids: Vec<String> = registry
        .list(false)
        .await
        .unwrap()
        .into_iter()
        .map(|r| r.definition.id)
        .collect();
    assert!(ids.contains(&"good".to_string()) && !ids.contains(&"broken".to_string()));
}
