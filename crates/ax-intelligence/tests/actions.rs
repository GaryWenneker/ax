//! Every capability, reached the way a surface reaches it: one action name
//! and a JSON argument through the dispatch table.

use std::path::PathBuf;

use ax_intelligence::actions::{self, READ_ACTIONS, WRITE_ACTIONS};
use ax_intelligence::credentials::MemoryStore;
use ax_intelligence::dispatch::{self, Context, Paths};
use ax_intelligence::storage;
use serde_json::{json, Value};
use sqlx::SqlitePool;

const NOW: i64 = 1_795_953_600_000;

struct Home {
    _dir: tempfile::TempDir,
    paths: Paths,
    root: PathBuf,
    store: MemoryStore,
    pool: SqlitePool,
}

fn no_env(_: &str) -> Option<String> {
    None
}

impl Home {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        std::fs::create_dir_all(&root).unwrap();
        let paths = Paths {
            user_config: dir.path().join("home/.ax/config.json"),
            user_db: dir.path().join("home/.ax/intelligence.db"),
        };
        let pool = storage::open_user(&root.join("ax.db")).await.unwrap();
        Self {
            _dir: dir,
            paths,
            root,
            store: MemoryStore::default(),
            pool,
        }
    }

    async fn run_as(
        &self,
        scopes: &[&str],
        principal: &str,
        action: &str,
        args: Value,
    ) -> Result<Value, String> {
        let scopes: Vec<String> = scopes.iter().map(|s| s.to_string()).collect();
        let context = Context {
            root: &self.root,
            paths: &self.paths,
            project_db: Some(&self.pool),
            store: &self.store,
            env: &no_env,
            now_ms: NOW,
            principal,
            scopes: &scopes,
        };
        dispatch::handle(&context, action, &args)
            .await
            .map_err(|error| error.code().to_string())
    }

    async fn run(&self, action: &str, args: Value) -> Result<Value, String> {
        self.run_as(
            &["ax:context", "ax:write", "ax:admin"],
            "gary",
            action,
            args,
        )
        .await
    }
}

#[tokio::test]
async fn context_memory_spec_replay_code_prediction_and_agent_actions_answer_in_json() {
    let home = Home::new().await;

    let plan = home
        .run("context_analyse", json!({"task": "Fix the login handler session token", "budgetTokens": 5000, "blocks": [
            {"id": "required", "kind": "rule", "class": "mandatory", "text": "CRITICAL: never log tokens."},
            {"id": "m1", "kind": "memory", "class": "optional", "text": "The login handler refreshes the session token."},
            {"id": "m2", "kind": "memory", "class": "optional", "text": "Badges are square."}]}))
        .await
        .unwrap();
    assert_eq!(plan["relevant_context_ids"], json!(["required", "m1"]));
    assert_eq!(
        plan["dropped"],
        json!([{"id": "m2", "reason": "not relevant"}])
    );
    assert_eq!(
        home.run("context_analyse", json!({"blocks": []}))
            .await
            .unwrap_err(),
        "config_invalid"
    );
    assert_eq!(
        home.run(
            "context_analyse",
            json!({"task": "t", "blocks": [{"id": "x", "class": "urgent"}]})
        )
        .await
        .unwrap_err(),
        "config_invalid"
    );

    let records = json!([
        {"id": "m_a", "kind": "note", "body": "The login handler refreshes the session token after passkey authentication.", "createdAtMs": NOW - 100},
        {"id": "m_b", "kind": "note", "body": "The login handler refreshes the session token after passkey authentication.", "createdAtMs": NOW - 50}]);
    let analysed = home
        .run("memory_analyse", json!({"records": records}))
        .await
        .unwrap();
    assert_eq!(
        (
            analysed["findings"][0]["type"].clone(),
            analysed["findings"][0]["status"].clone(),
            analysed["proposalsStored"].clone()
        ),
        (json!("duplicate_memory"), json!("confirmed"), json!(0))
    );
    assert_eq!(
        home.run("proposal_list", json!({})).await.unwrap()["proposals"],
        json!([]),
        "analysing stores nothing"
    );

    let spec = json!({"id": "spec-x", "path": "docs/specs/x/SPEC.md", "text": "| A1 | given | then |\n- [x] done\n"});
    let report = home.run("spec_validate", json!({"spec": spec, "specVersion": 2, "plans": [{"id": "plan-1", "path": "docs/specs/x/PLAN.md", "text": "Covers A1.\n- [ ] open", "pinnedSpecVersion": 1}], "existingFiles": [], "testNames": ["a1_works"]})).await.unwrap();
    let kinds: Vec<&str> = report["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["type"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["checked_without_evidence", "stale_plan"]);
    assert_eq!(
        report["traces"],
        json!([{"requirement": "A1", "plans": ["plan-1"], "tests": ["a1_works"]}])
    );
    assert_eq!(
        report["progress"],
        json!([{"plan": "plan-1", "checked": 0, "total": 1}])
    );
    assert_eq!(
        home.run("plan_validate", json!({})).await.unwrap_err(),
        "config_invalid"
    );

    let session = json!({"sessionId": "s1", "chatId": "c1", "agent": "codex",
        "turns": [{"turnId": "t1", "role": "user", "text": "Add the feature."}],
        "entries": [{"id": "d1", "kind": "decision", "text": "Use a feature gate.", "turnId": "t1"}, {"id": "r1", "kind": "remaining", "text": "Write the docs."}],
        "references": [{"kind": "spec", "id": "spec-x", "version": 2, "hash": "abc"}, {"kind": "rule", "id": "r", "text": "CRITICAL: x", "mandatory": true}]});
    let replayed = home
        .run(
            "replay_validate",
            json!({"session": session, "summary": "A gate was used [entry:d1]. It is finished."}),
        )
        .await
        .unwrap();
    assert_eq!(
        replayed["verification"],
        json!({"expected": 8, "preserved": 8, "exact": true, "lost": []})
    );
    assert_eq!(
        replayed["unsupportedStatements"],
        json!(["It is finished."])
    );
    assert_eq!(replayed["package"]["sessionId"], "s1");
    assert!(replayed["markdown"]
        .as_str()
        .unwrap()
        .contains("- spec `spec-x` revision 2 hash `abc`"));
    assert_eq!(
        home.run(
            "replay_validate",
            json!({"session": {"sessionId": "s", "turns": "nope"}})
        )
        .await
        .unwrap_err(),
        "config_invalid"
    );

    let code = home.run("code_analyse", json!({"facts": {"cycles": [[{"name": "a", "file": "a.rs"}, {"name": "b", "file": "b.rs"}]], "unreferenced": [{"name": "old", "file": "u.rs"}], "specsByFile": {"a.rs": ["spec-x"]}}})).await.unwrap();
    assert_eq!(code["findings"][0]["type"], "circular_dependency");
    assert_eq!(
        (
            code["findings"][0]["files"].clone(),
            code["findings"][0]["specifications"].clone()
        ),
        (json!(["a.rs", "b.rs"]), json!(["spec-x"]))
    );
    assert!(code["findings"][1]["limitations"].as_str().unwrap().len() > 20);

    let predicted = home.run("predict", json!({"task": "login session", "history": {"recentFiles": ["a.rs"], "coChanges": [["a.rs", "a_test.rs", 4]], "neighbours": {"a.rs": ["b.rs"]}}})).await.unwrap();
    assert_eq!(predicted["predictions"][0]["id"], "a_test.rs");
    assert_eq!(predicted["hitRate"], Value::Null);

    let matched = home
        .run(
            "agent_match",
            json!({"needs": ["headless_cli", "mcp"], "installed": ["zed", "codex"]}),
        )
        .await
        .unwrap();
    assert_eq!(matched["matches"][0]["target"], "codex");
    assert_eq!(matched["matches"][0]["unverified"], json!(["mcp"]));
}

#[tokio::test]
async fn proposals_are_stored_listed_and_decided_with_the_callers_permissions() {
    let home = Home::new().await;
    let records = json!([
        {"id": "m_a", "body": "Same text in two memories about the gateway.", "createdAtMs": 1},
        {"id": "m_b", "body": "Same text in two memories about the gateway.", "createdAtMs": 2}]);
    let stored = home
        .run("memory_propose", json!({"records": records}))
        .await
        .unwrap();
    assert_eq!(stored["proposalsStored"], 1);
    assert_eq!(
        home.run("memory_propose", json!({"records": records}))
            .await
            .unwrap()["proposalsStored"],
        0
    );
    let listed = home
        .run("proposal_list", json!({"status": "pending"}))
        .await
        .unwrap();
    let id = listed["proposals"][0]["proposalId"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(
        home.run("proposal_inspect", json!({"id": id}))
            .await
            .unwrap()["targetId"],
        "m_b"
    );
    assert_eq!(
        home.run("proposal_inspect", json!({"id": "nope"}))
            .await
            .unwrap_err(),
        "storage"
    );

    assert_eq!(
        home.run_as(
            &["ax:context"],
            "agent",
            "proposal_approve",
            json!({"id": id})
        )
        .await
        .unwrap_err(),
        "permission_denied"
    );
    let approved = home
        .run_as(
            &["ax:context", "ax:write"],
            "gary",
            "proposal_approve",
            json!({"id": id}),
        )
        .await
        .unwrap();
    assert_eq!(approved["proposal"]["status"], "approved");
    assert!(approved["note"].as_str().unwrap().contains("Applying it"));
    assert_eq!(
        home.run("proposal_reject", json!({"id": id}))
            .await
            .unwrap_err(),
        "config_invalid"
    );
    assert_eq!(
        home.run("proposal_rollback", json!({"id": id}))
            .await
            .unwrap()["proposal"]["status"],
        "rolled_back"
    );
    assert_eq!(
        home.run("proposal_list", json!({"status": "pending"}))
            .await
            .unwrap()["proposals"],
        json!([])
    );
}

#[tokio::test]
async fn jobs_schedules_feedback_and_strategies_are_reachable() {
    let home = Home::new().await;
    let added = home.run("schedule_add", json!({"id": "nightly", "capability": "memory", "cron": "0 3 * * *", "utcOffsetMinutes": 60, "missed": "runOnce"})).await.unwrap();
    assert_eq!(
        added["nextRunMs"],
        NOW + 14 * 3_600_000,
        "03:00 at UTC+1 is 02:00 UTC tomorrow"
    );
    for bad in [
        json!({"id": "x", "capability": "memory"}),
        json!({"id": "x", "capability": "memory", "cron": "bad"}),
        json!({"id": "x", "capability": "memory", "everyMinutes": 0}),
        json!({"id": "x", "capability": "memory", "event": "full_moon"}),
        json!({"id": "x", "capability": "memory", "everyMinutes": 5, "missed": "sometimes"}),
    ] {
        assert_eq!(
            home.run("schedule_add", bad.clone()).await.unwrap_err(),
            "config_invalid",
            "{bad}"
        );
    }
    let listed = home.run("schedule_list", json!({})).await.unwrap();
    assert_eq!(
        listed["schedules"][0]["when"],
        json!({"cron": "0 3 * * *", "utcOffsetMinutes": 60})
    );
    assert!(listed["note"].as_str().unwrap().contains("daylight saving"));

    assert_eq!(
        home.run("job_run", json!({"capability": "memory"}))
            .await
            .unwrap(),
        json!({"queued": true})
    );
    let jobs = home.run("job_list", json!({})).await.unwrap();
    assert_eq!(
        (
            jobs["jobs"][0]["state"].clone(),
            jobs["jobs"][0]["capability"].clone()
        ),
        (json!("queued"), json!("memory"))
    );
    let job_id = jobs["jobs"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(
        home.run("job_cancel", json!({"id": job_id})).await.unwrap(),
        json!({"cancelled": true})
    );
    assert_eq!(
        home.run("job_cancel", json!({"id": job_id})).await.unwrap(),
        json!({"cancelled": false})
    );
    assert_eq!(
        home.run("schedule_remove", json!({"id": "nightly"}))
            .await
            .unwrap(),
        json!({"removed": 1})
    );

    home.run(
        "feedback",
        json!({"kind": "rejected", "itemIds": ["m2"], "requestId": "r1"}),
    )
    .await
    .unwrap();
    assert_eq!(
        home.run("feedback", json!({"kind": "liked"}))
            .await
            .unwrap_err(),
        "config_invalid"
    );
    let signals = home.run("signals", json!({})).await.unwrap();
    assert_eq!(
        (signals["rejected"].clone(), signals["weakItems"].clone()),
        (json!(1), json!([{"id": "m2", "count": 1}]))
    );
    assert_eq!(
        home.run("strategy_list", json!({"profile": "context.thresholds"}))
            .await
            .unwrap(),
        json!({"strategies": []})
    );
}

#[tokio::test]
async fn shared_collections_need_the_switch_and_admin_permission() {
    let home = Home::new().await;
    let share =
        json!({"collection": "conventions", "kind": "rule", "id": "r1", "body": {"text": "x"}});
    assert_eq!(
        home.run("shared_share", share.clone()).await.unwrap_err(),
        "permission_denied",
        "cross-project access is off by default"
    );
    assert_eq!(
        home.run("shared_discover", json!({})).await.unwrap_err(),
        "permission_denied"
    );
    home.run("enable", json!({})).await.unwrap();
    std::fs::write(&home.paths.user_config, json!({"intelligence": {"enabled": true, "level": 1, "security": {"crossProjectAccess": true}}}).to_string()).unwrap();
    assert_eq!(
        home.run_as(&["ax:write"], "gary", "shared_share", share.clone())
            .await
            .unwrap_err(),
        "permission_denied"
    );
    assert_eq!(
        home.run("shared_share", share).await.unwrap(),
        json!({"shared": true})
    );
    let found = home
        .run("shared_discover", json!({"kind": "rule"}))
        .await
        .unwrap();
    assert_eq!(
        (
            found["items"][0]["id"].clone(),
            found["items"][0]["sharedBy"].clone()
        ),
        (json!("r1"), json!("gary"))
    );
    assert_eq!(
        home.run(
            "shared_grant",
            json!({"collection": "conventions", "project": "/other/project"})
        )
        .await
        .unwrap(),
        json!({"granted": true})
    );
    assert_eq!(
        home.run(
            "shared_revoke",
            json!({"collection": "conventions", "project": "/other/project"})
        )
        .await
        .unwrap(),
        json!({"revoked": true})
    );
    assert_eq!(
        home.run(
            "shared_unshare",
            json!({"collection": "conventions", "kind": "rule", "id": "r1"})
        )
        .await
        .unwrap(),
        json!({"removed": true})
    );
}

#[tokio::test]
async fn the_context_evaluation_runs_and_reports_what_it_measured() {
    let home = Home::new().await;
    let development = home
        .run("evaluate", json!({"capability": "context"}))
        .await
        .unwrap();
    assert_eq!(
        (development["split"].clone(), development["stored"].clone()),
        (json!("development"), Value::Null)
    );
    assert_eq!(
        home.run("evaluation_list", json!({})).await.unwrap()["evaluations"],
        json!([]),
        "a development run stores nothing"
    );

    let holdout = home
        .run("benchmark", json!({"capability": "context"}))
        .await
        .unwrap();
    assert_eq!(holdout["split"], "holdout");
    let dev_n = development["summary"]["examples"].as_u64().unwrap();
    let hold_n = holdout["summary"]["examples"].as_u64().unwrap();
    assert_eq!(dev_n + hold_n, 12, "the two parts are the whole dataset");
    assert!(hold_n >= 2, "the holdout part is not empty: {hold_n}");
    for run in [&development, &holdout] {
        let summary = &run["summary"];
        assert_eq!(
            summary["mandatoryKept"].as_f64().unwrap_or(1.0),
            1.0,
            "every mandatory block is delivered"
        );
        assert!(summary["provenance"]
            .as_str()
            .unwrap()
            .contains("not independent evidence"));
        assert!(
            summary["tokensCandidate"].as_u64().unwrap()
                <= summary["tokensBaseline"].as_u64().unwrap()
        );
        assert!(["better", "worse", "no measured difference"]
            .contains(&run["comparison"]["verdict"].as_str().unwrap()));
    }
    let stored = home
        .run("evaluation_list", json!({"capability": "context"}))
        .await
        .unwrap();
    assert_eq!(
        (
            stored["evaluations"].as_array().unwrap().len(),
            stored["evaluations"][0]["split"].clone()
        ),
        (1, json!("holdout"))
    );
    assert_eq!(
        home.run("evaluate", json!({"capability": "memory"}))
            .await
            .unwrap_err(),
        "config_invalid"
    );
    // The measured numbers, for the record of this run.
    println!("CONTEXT-EVAL development {}", development["summary"]);
    println!(
        "CONTEXT-EVAL development verdict {} false_positive_rate {} abstention {}",
        development["comparison"]["verdict"],
        development["candidate"]["false_positive_rate"],
        development["candidate"]["abstention_accuracy"]
    );
    println!("CONTEXT-EVAL holdout {}", holdout["summary"]);
    println!(
        "CONTEXT-EVAL holdout verdict {} mrr base {} cand {}",
        holdout["comparison"]["verdict"], holdout["baseline"]["mrr"], holdout["candidate"]["mrr"]
    );
}

#[tokio::test]
async fn every_capability_action_is_listed_once_and_handled() {
    let home = Home::new().await;
    for action in READ_ACTIONS.iter().chain(WRITE_ACTIONS) {
        if let Err(code) = home.run(action, json!({})).await {
            assert!(
                ["config_invalid", "permission_denied", "storage"].contains(&code.as_str()),
                "{action}: {code}"
            );
        }
        assert!(
            !dispatch::READ_ACTIONS.contains(action) && !dispatch::WRITE_ACTIONS.contains(action),
            "{action} is listed twice"
        );
    }
    assert!(READ_ACTIONS
        .iter()
        .all(|action| !WRITE_ACTIONS.contains(action)));
    let context = Context {
        root: &home.root,
        paths: &home.paths,
        project_db: None,
        store: &home.store,
        env: &no_env,
        now_ms: NOW,
        principal: "gary",
        scopes: &[],
    };
    assert!(
        actions::handle(&context, "status", &json!({}))
            .await
            .is_none(),
        "an action of the base table is not claimed here"
    );
    assert!(actions::handle(&context, "launch_missiles", &json!({}))
        .await
        .is_none());
    assert_eq!(
        dispatch::handle(&context, "job_list", &json!({}))
            .await
            .unwrap_err()
            .code(),
        "storage",
        "no project database"
    );
}

/// `provider_test` and `model_list` call the provider: here an Ollama
/// stand-in on this machine. Nothing leaves it.
#[tokio::test]
async fn provider_test_and_model_list_reach_the_provider_and_report_the_outcome() {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming().take(2) {
            let mut stream = stream.unwrap();
            let mut buffer = [0u8; 4096];
            let _ = stream.read(&mut buffer);
            let body = r#"{"models":[{"name":"small:latest"},{"name":"big:latest"}]}"#;
            let _ = write!(stream, "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
        }
    });
    let home = Home::new().await;
    std::fs::create_dir_all(home.paths.user_config.parent().unwrap()).unwrap();
    std::fs::write(&home.paths.user_config, json!({"intelligence": {"enabled": true, "level": 1, "security": {"allowLoopback": true},
        "providers": {"local": {"type": "ollama", "endpoint": format!("http://127.0.0.1:{port}")}}}}).to_string()).unwrap();
    let health = home
        .run("provider_test", json!({"name": "local"}))
        .await
        .unwrap();
    assert_eq!(
        (
            health["provider"].clone(),
            health["reachable"].clone(),
            health["errorCode"].clone()
        ),
        (json!("local"), json!(true), Value::Null)
    );
    let models = home
        .run("model_list", json!({"name": "local"}))
        .await
        .unwrap();
    let names: Vec<&str> = models["models"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["model"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["big:latest", "small:latest"]);

    assert_eq!(
        home.run("provider_test", json!({"name": "ghost"}))
            .await
            .unwrap_err(),
        "config_invalid"
    );
    // A provider on this machine needs the loopback switch, even for a test.
    std::fs::write(&home.paths.user_config, json!({"intelligence": {"enabled": true, "level": 1,
        "providers": {"local": {"type": "ollama", "endpoint": format!("http://127.0.0.1:{port}")}}}}).to_string()).unwrap();
    assert_eq!(
        home.run("provider_test", json!({"name": "local"}))
            .await
            .unwrap_err(),
        "config_invalid"
    );
    // Offline: no test leaves the machine at all.
    std::fs::write(&home.paths.user_config, json!({"intelligence": {"enabled": true, "level": 1, "offline": true, "security": {"allowLoopback": true},
        "providers": {"local": {"type": "ollama", "endpoint": format!("http://127.0.0.1:{port}")}}}}).to_string()).unwrap();
    assert_eq!(
        home.run("provider_test", json!({"name": "local"}))
            .await
            .unwrap_err(),
        "offline_mode"
    );
    // A provider whose credential is missing reports it without a request.
    std::fs::write(&home.paths.user_config, json!({"intelligence": {"enabled": true, "level": 2, "security": {"externalProcessing": true},
        "providers": {"primary": {"type": "openai", "credentialRef": "env:NOT_SET"}}}}).to_string()).unwrap();
    assert_eq!(
        home.run("provider_test", json!({"name": "primary"}))
            .await
            .unwrap_err(),
        "credential_missing"
    );
}
