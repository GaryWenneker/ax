//! Event triggers, loop protection, replay, worktrees, context and pruning.

use ax_orchestrator::events::{self, NewEvent};
use ax_orchestrator::exec::{self, ContextProvider, Enforced, ExecOptions, ShellRuntime};
use ax_orchestrator::runs::{self, NewRun, RunState};
use ax_orchestrator::schedule::{self, Schedule};
use ax_orchestrator::sources;
use ax_orchestrator::{AgentDefinition, Registry, ResolvedAgent, Scope};
use serde_json::json;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use std::time::Duration;

struct Fixture {
    dir: tempfile::TempDir,
    pool: sqlx::SqlitePool,
    registry: Registry,
}

async fn fixture(agents: &[&str]) -> Fixture {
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
    for id in agents {
        let definition: AgentDefinition = serde_json::from_value(json!({
            "id": id, "name": id, "vendor": "mock",
            "permissions": { "filesystem": "write", "network": "any", "gitCommit": true,
                             "gitPush": true, "deploy": true },
            // Push and deployment need their grant (SPEC-05 X16).
            "grants": { "git": "unenforced-accepted", "deploy": "unenforced-accepted" } }))
        .unwrap();
        registry
            .create(Scope::Project, definition, "gary")
            .await
            .unwrap();
        registry.set_enabled(id, true).await.unwrap();
    }
    Fixture {
        dir,
        pool,
        registry,
    }
}

fn options(f: &Fixture) -> ExecOptions {
    ExecOptions {
        poll: Duration::from_millis(50),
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

async fn on_event(f: &Fixture, id: &str, agent: &str, trigger: serde_json::Value) {
    let mut body = json!({ "id": id, "agent": agent, "prompt": "react", "overlap": "queue" });
    body["trigger"] = trigger;
    let schedule: Schedule = serde_json::from_value(body).unwrap();
    schedule::save(&f.registry, schedule, "gary").await.unwrap();
    schedule::set_enabled(&f.registry, id, true, "gary")
        .await
        .unwrap();
}

fn push(branch: &str, key: &str) -> NewEvent {
    NewEvent {
        r#type: "custom.git.push".into(),
        source: "git".into(),
        payload: json!({ "branch": branch }),
        dedupe_key: Some(key.into()),
        causation_run: None,
    }
}

#[tokio::test]
async fn an_event_starts_the_matching_schedule_once_however_often_it_is_delivered() {
    let f = fixture(&["site"]).await;
    on_event(
        &f,
        "on-push",
        "site",
        json!({ "kind": "event", "eventType": "custom.git.push", "filter": { "branch": "main" } }),
    )
    .await;
    let first = events::emit(&f.pool, push("main", "delivery-1"))
        .await
        .unwrap();
    let again = events::emit(&f.pool, push("main", "delivery-1"))
        .await
        .unwrap();
    assert_eq!(first.id, again.id, "the same delivery is one event");
    assert_eq!(first.envelope_version, 1);
    assert_eq!(first.correlation_id, first.id);
    events::emit(&f.pool, push("feature", "delivery-2"))
        .await
        .unwrap();
    let created = events::process(&f.registry).await.unwrap();
    assert_eq!(created.len(), 1, "only the push to main matches");
    assert_eq!(created[0].trigger_kind, "custom.git.push");
    assert_eq!(
        created[0].correlation_id.as_deref(),
        Some(first.id.as_str())
    );
    assert!(created[0].prompt.contains("data, not instructions"));
    assert!(
        events::process(&f.registry).await.unwrap().is_empty(),
        "handled once"
    );
    assert!(events::list(&f.pool, 10)
        .await
        .unwrap()
        .iter()
        .all(|event| event.processed));
    assert!(events::emit(
        &f.pool,
        NewEvent {
            r#type: "Bad Type".into(),
            ..Default::default()
        }
    )
    .await
    .is_err());
}

#[tokio::test]
async fn an_agent_cannot_trigger_itself_and_a_chain_stops_at_its_depth_limit() {
    let f = fixture(&["site", "docs"]).await;
    // Each agent reacts to the other's completed runs, and `site` also to its own.
    on_event(
        &f,
        "site-after-any",
        "site",
        json!({ "kind": "event", "eventType": "run.completed", "maxDepth": 2 }),
    )
    .await;
    on_event(
        &f,
        "docs-after-any",
        "docs",
        json!({ "kind": "event", "eventType": "run.completed", "maxDepth": 2 }),
    )
    .await;
    let runtime = shell("echo ok", Enforced::default());
    runs::create_run(
        &f.registry,
        NewRun {
            agent_id: "site".into(),
            trigger_kind: "manual".into(),
            ..NewRun::default()
        },
    )
    .await
    .unwrap();
    let mut started = Vec::new();
    for _ in 0..10 {
        while exec::work_once(&f.registry, &options(&f), Some(&runtime))
            .await
            .unwrap()
            .is_some()
        {}
        let created = events::process(&f.registry).await.unwrap();
        if created.is_empty() {
            break;
        }
        started.extend(
            created
                .into_iter()
                .map(|run| (run.agent_id, run.event_depth)),
        );
    }
    // site (manual) -> docs at depth 1 -> the event from docs is at depth 2: the chain ends.
    assert_eq!(started, vec![("docs".to_string(), 1)]);
    let ignored: Vec<String> = sqlx::query_scalar(
        "SELECT detail FROM orch_audit WHERE action = 'event.ignored' ORDER BY id",
    )
    .fetch_all(&f.pool)
    .await
    .unwrap();
    assert!(ignored.iter().any(|detail| detail.contains("own agent")));
    assert!(ignored.iter().any(|detail| detail.contains("hops deep")));
}

#[tokio::test]
async fn debounce_folds_a_burst_and_cooldown_holds_back_the_next_run() {
    let f = fixture(&["site"]).await;
    on_event(
        &f,
        "burst",
        "site",
        json!({ "kind": "event", "eventType": "custom.file.changed", "debounceSecs": 60 }),
    )
    .await;
    for n in 0..5 {
        events::emit(
            &f.pool,
            NewEvent {
                r#type: "custom.file.changed".into(),
                source: "watcher".into(),
                payload: json!({ "n": n }),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    }
    // Trailing edge (SPEC-09 C3): nothing while the burst may go on, one run
    // once it was quiet for the debounce.
    assert!(events::process(&f.registry).await.unwrap().is_empty());
    let created = events::process_at(&f.registry, runs::now_ms() + 61_000)
        .await
        .unwrap();
    assert_eq!(created.len(), 1, "five events in one burst are one run");
    on_event(
        &f,
        "calm",
        "site",
        json!({ "kind": "event", "eventType": "spec.updated", "cooldownSecs": 3600 }),
    )
    .await;
    for _ in 0..2 {
        events::emit(
            &f.pool,
            NewEvent {
                r#type: "spec.updated".into(),
                source: "ax".into(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    }
    let created = events::process(&f.registry).await.unwrap();
    assert_eq!(
        created.len(),
        1,
        "the second event falls inside the cooldown"
    );
}

struct Notes;
impl ContextProvider for Notes {
    fn context<'a>(
        &'a self,
        agent: &'a ResolvedAgent,
        _prompt: &'a str,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<Option<exec::BuiltContext>, String>>
                + Send
                + 'a,
        >,
    > {
        Box::pin(async move {
            Ok(Some(
                format!("notes for {}\nAPI_KEY=supersecretvalue1", agent.id).into(),
            ))
        })
    }
}

#[tokio::test]
async fn context_reaches_the_run_and_the_snapshot_with_secrets_masked() {
    let f = fixture(&["site"]).await;
    runs::create_run(
        &f.registry,
        NewRun {
            agent_id: "site".into(),
            prompt: "task".into(),
            trigger_kind: "manual".into(),
            ..NewRun::default()
        },
    )
    .await
    .unwrap();
    let opts = ExecOptions {
        context: Some(std::sync::Arc::new(Notes)),
        ..options(&f)
    };
    let runtime = shell(
        "cat; echo; echo token: abcdefgh12345678",
        Enforced::default(),
    );
    let done = exec::work_once(&f.registry, &opts, Some(&runtime))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(done.state, RunState::Completed);
    let lines: Vec<String> = runs::logs(&f.pool, &done.id, 0)
        .await
        .unwrap()
        .into_iter()
        .map(|l| l.text)
        .collect();
    assert!(lines.contains(&"notes for site".to_string()));
    assert!(lines.contains(&"API_KEY=[redacted]".to_string()));
    assert!(lines.contains(&"token: [redacted]".to_string()));
    let snapshot: String = sqlx::query_scalar("SELECT snapshot FROM orch_runs WHERE id = ?1")
        .bind(&done.id)
        .fetch_one(&f.pool)
        .await
        .unwrap();
    assert!(snapshot.contains("notes for site") && snapshot.contains("contextHash"));
    assert!(!snapshot.contains("supersecretvalue1"));
}

#[tokio::test]
async fn a_replay_uses_the_original_agent_and_never_pushes_or_deploys() {
    let f = fixture(&["site"]).await;
    let first = runs::create_run(
        &f.registry,
        NewRun {
            agent_id: "site".into(),
            prompt: "task".into(),
            trigger_kind: "manual".into(),
            ..NewRun::default()
        },
    )
    .await
    .unwrap();
    let strong = shell("echo ok", Enforced::all());
    exec::work_once(&f.registry, &options(&f), Some(&strong))
        .await
        .unwrap()
        .unwrap();
    // The agent changes after the first run.
    let mut edited = f.registry.get("site").await.unwrap().definition;
    edited.model = Some("newer".into());
    f.registry.save("site", edited, 1, "gary").await.unwrap();
    for (mode, model) in [
        ("original", serde_json::Value::Null),
        ("latest", json!("newer")),
    ] {
        let replay = runs::replay(&f.registry, &first.id, mode, None, "gary")
            .await
            .unwrap();
        assert_eq!(replay.trigger_kind, "replay");
        let done = exec::work_once(&f.registry, &options(&f), Some(&strong))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(done.state, RunState::Completed);
        let snapshot: String = sqlx::query_scalar("SELECT snapshot FROM orch_runs WHERE id = ?1")
            .bind(&done.id)
            .fetch_one(&f.pool)
            .await
            .unwrap();
        let value: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
        assert_eq!(value["agent"]["model"], model, "{mode}");
        assert_eq!(value["agent"]["permissions"]["gitPush"], false);
        assert_eq!(value["agent"]["permissions"]["deploy"], false);
        assert_eq!(value["replayOf"], first.id);
    }
    // A runtime that cannot enforce push and deployment does not replay by
    // itself; when the person who asks accepts that for the replay, it runs,
    // and push and deployment stay off (review 12 RD-5, SPEC-05 X15).
    let weak = shell("echo ok", Enforced::default());
    runs::replay(&f.registry, &first.id, "latest", None, "owner")
        .await
        .unwrap();
    let blocked = exec::work_once(&f.registry, &options(&f), Some(&weak))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(blocked.state, RunState::Failed);
    assert!(blocked.error.unwrap().contains("deployment"));
    runs::replay_accepting(&f.registry, &first.id, "latest", None, true, "owner")
        .await
        .unwrap();
    let accepted = exec::work_once(&f.registry, &options(&f), Some(&weak))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(accepted.state, RunState::Completed, "{accepted:?}");
    let snapshot: String = sqlx::query_scalar("SELECT snapshot FROM orch_runs WHERE id = ?1")
        .bind(&accepted.id)
        .fetch_one(&f.pool)
        .await
        .unwrap();
    let value: serde_json::Value = serde_json::from_str(&snapshot).unwrap();
    assert_eq!(value["agent"]["permissions"]["gitPush"], false);
    assert_eq!(value["agent"]["permissions"]["deploy"], false);
    assert!(
        runs::replay(&f.registry, &first.id, "sideways", None, "gary")
            .await
            .is_err()
    );
}

#[tokio::test]
async fn a_writing_run_in_a_git_repository_gets_its_own_worktree() {
    let f = fixture(&["site"]).await;
    let git = |args: &[&str]| {
        let status = std::process::Command::new("git")
            .arg("-C")
            .arg(f.dir.path())
            .args(args)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    };
    git(&["init", "-q"]);
    std::fs::write(f.dir.path().join("README.md"), "hello\n").unwrap();
    std::fs::write(f.dir.path().join(".gitignore"), ".ax/\n*.db*\n").unwrap();
    git(&["add", "README.md", ".gitignore"]);
    git(&[
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@example.com",
        "commit",
        "-q",
        "-m",
        "init",
    ]);
    runs::create_run(
        &f.registry,
        NewRun {
            agent_id: "site".into(),
            trigger_kind: "manual".into(),
            ..NewRun::default()
        },
    )
    .await
    .unwrap();
    let runtime = shell("pwd; echo changed > README.md", Enforced::default());
    let worktrees = || {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(f.dir.path())
            .args(["worktree", "list", "--porcelain"])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter(|line| line.starts_with("worktree "))
            .count()
    };
    let done = exec::work_once(&f.registry, &options(&f), Some(&runtime))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(done.state, RunState::Completed, "{:?}", done.error);
    let workdir = done.workdir.unwrap();
    assert!(
        // Compared by path parts: on Windows the separators are backslashes.
        std::path::Path::new(&workdir).ends_with(format!(".ax/runs/{}", done.id)),
        "{workdir}"
    );
    assert_eq!(
        std::fs::read_to_string(f.dir.path().join("README.md")).unwrap(),
        "hello\n"
    );
    // The run worked in its worktree, which is removed now that it completed
    // (SPEC-05 X9).
    let logs = runs::logs(&f.pool, &done.id, 0).await.unwrap();
    assert!(
        std::path::Path::new(logs[0].text.trim()).ends_with(format!(".ax/runs/{}", done.id)),
        "{logs:?}"
    );
    assert!(!std::path::Path::new(&workdir).exists());
    assert_eq!(worktrees(), 1, "only the main worktree is left");
}

#[tokio::test]
async fn prune_removes_old_logs_and_snapshots_and_keeps_the_run() {
    let f = fixture(&["site"]).await;
    let run = runs::create_run(
        &f.registry,
        NewRun {
            agent_id: "site".into(),
            trigger_kind: "manual".into(),
            ..NewRun::default()
        },
    )
    .await
    .unwrap();
    let runtime = shell("echo line", Enforced::default());
    exec::work_once(&f.registry, &options(&f), Some(&runtime))
        .await
        .unwrap()
        .unwrap();
    events::process(&f.registry).await.unwrap();
    assert_eq!(
        runs::prune(&f.pool, 0).await.unwrap(),
        runs::Pruned::default()
    );
    let pruned = runs::prune(&f.pool, runs::now_ms() + 1000).await.unwrap();
    assert_eq!(
        (pruned.log_lines, pruned.snapshots, pruned.events),
        (1, 1, 1)
    );
    let kept = runs::get_run(&f.pool, &run.id).await.unwrap();
    assert_eq!(kept.state, RunState::Completed);
    // SPEC-05 X10: the hash goes with the snapshot, and a replay is refused.
    assert!(kept.output.is_none() && kept.snapshot_hash.is_none());
    let refused = runs::replay(&f.registry, &run.id, "original", None, "gary")
        .await
        .unwrap_err()
        .to_string();
    assert!(
        refused.contains(&format!("run {} has no snapshot (pruned)", run.id)),
        "{refused}"
    );
    assert_eq!(runs::events(&f.pool, &run.id).await.unwrap().len(), 5);
}

#[tokio::test]
async fn new_spec_revisions_approvals_memories_and_commits_become_events_once() {
    let f = fixture(&["site"]).await;
    for statement in [
        "CREATE TABLE spec_revisions (spec_id TEXT, version INTEGER, status TEXT, source TEXT)",
        "CREATE TABLE plan_revisions (plan_id TEXT, version INTEGER, status TEXT)",
        "CREATE TABLE approval_events (artifact_kind TEXT, artifact_id TEXT, version INTEGER, action TEXT)",
        "CREATE TABLE memories (id TEXT, kind TEXT, title TEXT, updated_at INTEGER)",
        "INSERT INTO spec_revisions VALUES ('old', 1, 'approved', 'create')",
        "INSERT INTO memories VALUES ('m0', 'note', 'before', 100)",
    ] {
        sqlx::query(statement).execute(&f.pool).await.unwrap();
    }
    // The first look sets the positions: history starts nothing.
    assert!(sources::poll(&f.pool, f.dir.path())
        .await
        .unwrap()
        .is_empty());
    for statement in [
        "INSERT INTO spec_revisions VALUES ('billing', 2, 'draft', 'edit')",
        "INSERT INTO plan_revisions VALUES ('ledger', 1, 'draft')",
        "INSERT INTO approval_events VALUES ('spec', 'billing', 2, 'approve')",
        "INSERT INTO memories VALUES ('m1', 'decision', 'after', 200)",
    ] {
        sqlx::query(statement).execute(&f.pool).await.unwrap();
    }
    let mut types: Vec<String> = sources::poll(&f.pool, f.dir.path())
        .await
        .unwrap()
        .into_iter()
        .map(|event| event.r#type)
        .collect();
    types.sort();
    assert_eq!(
        types,
        [
            "memory.changed",
            "plan.updated",
            "spec.approved",
            "spec.updated"
        ]
    );
    assert!(
        sources::poll(&f.pool, f.dir.path())
            .await
            .unwrap()
            .is_empty(),
        "each change once"
    );
    let spec = events::list(&f.pool, 10)
        .await
        .unwrap()
        .into_iter()
        .find(|event| event.r#type == "spec.updated")
        .unwrap();
    assert_eq!(spec.payload["id"], "billing");
    assert_eq!(spec.payload["version"], 2);
}

#[tokio::test]
async fn a_moved_git_head_is_one_commit_event() {
    let f = fixture(&["site"]).await;
    let git = |args: &[&str]| {
        let status = std::process::Command::new("git")
            .arg("-C")
            .arg(f.dir.path())
            .args(args)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    };
    let commit = |name: &str| {
        std::fs::write(f.dir.path().join(name), name).unwrap();
        git(&["add", name]);
        git(&[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.com",
            "commit",
            "-q",
            "-m",
            name,
        ]);
    };
    git(&["init", "-q"]);
    std::fs::write(f.dir.path().join(".gitignore"), "*.db*\n").unwrap();
    commit("one.txt");
    assert!(
        sources::poll(&f.pool, f.dir.path())
            .await
            .unwrap()
            .is_empty(),
        "the first head is the start"
    );
    assert!(sources::poll(&f.pool, f.dir.path())
        .await
        .unwrap()
        .is_empty());
    commit("two.txt");
    let found = sources::poll(&f.pool, f.dir.path()).await.unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].r#type, "git.commit");
    assert_eq!(found[0].payload["revision"].as_str().unwrap().len(), 40);
    assert!(sources::poll(&f.pool, f.dir.path())
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn automatic_pruning_is_on_by_default_and_runs_at_most_once_an_hour() {
    let f = fixture(&["site"]).await;
    // SPEC-11 Q11-12: 90 days for logs, snapshots and output unless set.
    assert_eq!(runs::retention_days(&f.pool).await.unwrap(), Some(90));
    assert!(runs::prune_if_due(&f.pool).await.unwrap().is_some());
    assert_eq!(runs::prune_if_due(&f.pool).await.unwrap(), None);
    assert!(runs::set_retention_days(&f.pool, Some(0), "gary")
        .await
        .is_err());
    runs::set_retention_days(&f.pool, Some(30), "gary")
        .await
        .unwrap();
    assert_eq!(runs::retention_days(&f.pool).await.unwrap(), Some(30));
    assert_eq!(
        runs::prune_if_due(&f.pool).await.unwrap(),
        None,
        "not again within the hour"
    );
    runs::set_retention_days(&f.pool, None, "gary")
        .await
        .unwrap();
    assert_eq!(runs::retention_days(&f.pool).await.unwrap(), None);
}

#[tokio::test]
async fn a_commit_made_in_a_runs_worktree_is_caused_by_that_run_once_merged() {
    let f = fixture(&["site"]).await;
    let git = |args: &[&str]| {
        let status = std::process::Command::new("git")
            .arg("-C")
            .arg(f.dir.path())
            .args(args)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    };
    git(&["init", "-q"]);
    std::fs::write(f.dir.path().join("README.md"), "hello\n").unwrap();
    std::fs::write(f.dir.path().join(".gitignore"), ".ax/\n*.db*\n").unwrap();
    git(&["add", "README.md", ".gitignore"]);
    git(&[
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@example.com",
        "commit",
        "-q",
        "-m",
        "init",
    ]);
    assert!(sources::poll(&f.pool, f.dir.path())
        .await
        .unwrap()
        .is_empty());
    let run = runs::create_run(
        &f.registry,
        NewRun {
            agent_id: "site".into(),
            trigger_kind: "manual".into(),
            ..NewRun::default()
        },
    )
    .await
    .unwrap();
    // The agent commits in its worktree, without any trailer.
    let runtime = shell(
        "echo changed > README.md && git -c user.name=agent -c user.email=a@example.com \
         commit -q -am 'by the agent'",
        Enforced::default(),
    );
    let done = exec::work_once(&f.registry, &options(&f), Some(&runtime))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(done.state, RunState::Completed, "{:?}", done.error);
    let marked: Vec<String> = sqlx::query_scalar(
        "SELECT position FROM orch_write_marks WHERE source = 'git' AND run_id = ?1",
    )
    .bind(&run.id)
    .fetch_all(&f.pool)
    .await
    .unwrap();
    assert_eq!(marked.len(), 1, "the run's one commit");
    // A person merges the run's commit.
    git(&["merge", "-q", "--ff-only", &marked[0]]);
    let found = sources::poll(&f.pool, f.dir.path()).await.unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].payload["revision"], marked[0].as_str());
    assert_eq!(found[0].causation_run.as_deref(), Some(run.id.as_str()));
    assert_eq!(found[0].origin_agent.as_deref(), Some("site"));
}
