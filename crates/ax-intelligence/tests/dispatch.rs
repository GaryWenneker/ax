//! The action table behind the CLI, the MCP tool and the REST routes.

use std::path::PathBuf;

use ax_intelligence::budget::{Ledger, ReserveRequest};
use ax_intelligence::credentials::{CredentialScope, Credentials, MemoryStore, Secret};
use ax_intelligence::dispatch::{self, Context, Paths, READ_ACTIONS, WRITE_ACTIONS};
use ax_intelligence::storage::{self, Scope};
use serde_json::{json, Value};
use sqlx::SqlitePool;

const NOW: i64 = 1_795_953_600_000;
const CANARY: &str = "sk-CANARY-7f3a9c0b1d2e4f56a7b8";

struct Home {
    dir: tempfile::TempDir,
    paths: Paths,
    root: PathBuf,
    store: MemoryStore,
    scopes: Vec<String>,
}

fn env(name: &str) -> Option<String> {
    (name == "AX_TEST_KEY").then(|| "value".to_string())
}

impl Home {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        std::fs::create_dir_all(&root).unwrap();
        let paths = Paths {
            user_config: dir.path().join("home/.ax/config.json"),
            user_db: dir.path().join("home/.ax/intelligence.db"),
        };
        Self {
            dir,
            paths,
            root,
            store: MemoryStore::default(),
            scopes: vec!["ax:context".into(), "ax:write".into(), "ax:admin".into()],
        }
    }

    fn context<'a>(&'a self, pool: Option<&'a SqlitePool>) -> Context<'a> {
        Context {
            root: &self.root,
            paths: &self.paths,
            project_db: pool,
            store: &self.store,
            env: &env,
            now_ms: NOW,
            principal: "gary",
            scopes: &self.scopes,
        }
    }

    async fn run(&self, action: &str, args: Value) -> Result<Value, String> {
        dispatch::handle(&self.context(None), action, &args)
            .await
            .map_err(|error| error.code().to_string())
    }

    async fn project_db(&self) -> SqlitePool {
        storage::open_user(&self.root.join("ax.db")).await.unwrap()
    }

    fn config_file(&self) -> Value {
        serde_json::from_str(&std::fs::read_to_string(&self.paths.user_config).unwrap()).unwrap()
    }
}

#[tokio::test]
async fn a2_status_on_an_unused_installation_reports_off_and_creates_nothing() {
    let home = Home::new();
    let status = home.run("status", json!({})).await.unwrap();
    assert_eq!(status["enabled"], false);
    assert_eq!(status["level"], 0);
    assert_eq!(
        status["schema"],
        json!({"project": 0, "user": 0, "current": {"project": 1, "user": 2}})
    );
    assert_eq!(status["budgets"], json!([]));
    assert_eq!(status["configError"], Value::Null);
    for action in [
        "provider_list",
        "capability_list",
        "credential_list",
        "budget_status",
        "usage",
        "cache_status",
        "audit",
    ] {
        home.run(action, json!({}))
            .await
            .unwrap_or_else(|e| panic!("{action}: {e}"));
    }
    assert!(
        !home.dir.path().join("home").exists(),
        "no file or directory was created"
    );
    assert_eq!(std::fs::read_dir(&home.root).unwrap().count(), 0);
}

#[tokio::test]
async fn enable_writes_only_the_intelligence_key_and_keeps_the_rest_of_the_file() {
    let home = Home::new();
    std::fs::create_dir_all(home.paths.user_config.parent().unwrap()).unwrap();
    std::fs::write(
        &home.paths.user_config,
        json!({"index": {"exclude": ["x"]}, "offload": {"url": "u"}}).to_string(),
    )
    .unwrap();
    let status = home.run("enable", json!({})).await.unwrap();
    assert_eq!(
        (status["enabled"].clone(), status["level"].clone()),
        (json!(true), json!(1)),
        "enable starts at level 1: local only"
    );
    assert_eq!(status["externalAllowed"], false);
    let file = home.config_file();
    assert_eq!(file["index"], json!({"exclude": ["x"]}));
    assert_eq!(file["offload"], json!({"url": "u"}));
    assert_eq!(file["intelligence"], json!({"enabled": true, "level": 1}));

    assert_eq!(
        home.run("set_level", json!({"level": 2})).await.unwrap()["level"],
        2
    );
    assert_eq!(
        home.run("set_offline", json!({"offline": true}))
            .await
            .unwrap()["offline"],
        true
    );
    assert_eq!(
        home.run("disable", json!({})).await.unwrap()["enabled"],
        false
    );
    assert_eq!(
        home.config_file()["intelligence"]["level"],
        2,
        "disable keeps the other settings"
    );
    let leftovers: Vec<_> = std::fs::read_dir(home.paths.user_config.parent().unwrap())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(leftovers, ["config.json"], "no temp file is left behind");
}

#[tokio::test]
async fn an_invalid_change_is_refused_and_not_written() {
    let home = Home::new();
    home.run("enable", json!({})).await.unwrap();
    let before = std::fs::read_to_string(&home.paths.user_config).unwrap();
    assert_eq!(
        home.run("set_level", json!({"level": 9}))
            .await
            .unwrap_err(),
        "config_invalid"
    );
    assert_eq!(
        home.run("set_level", json!({})).await.unwrap_err(),
        "config_invalid"
    );
    assert_eq!(
        home.run("capability_enable", json!({"name": "teleport"}))
            .await
            .unwrap_err(),
        "config_invalid"
    );
    assert_eq!(
        home.run(
            "capability_enable",
            json!({"name": "context", "profile": "wizard"})
        )
        .await
        .unwrap_err(),
        "config_invalid"
    );
    assert_eq!(
        home.run("provider_add", json!({"name": "p", "type": "skynet"}))
            .await
            .unwrap_err(),
        "config_invalid"
    );
    assert_eq!(
        home.run(
            "provider_add",
            json!({"name": "bad name", "type": "openai"})
        )
        .await
        .unwrap_err(),
        "config_invalid"
    );
    assert_eq!(
        home.run("provider_enable", json!({"name": "ghost"}))
            .await
            .unwrap_err(),
        "config_invalid"
    );
    assert_eq!(
        home.run("launch_missiles", json!({})).await.unwrap_err(),
        "config_invalid"
    );
    assert_eq!(
        std::fs::read_to_string(&home.paths.user_config).unwrap(),
        before
    );

    std::fs::write(&home.paths.user_config, "{broken").unwrap();
    assert_eq!(
        home.run("enable", json!({})).await.unwrap_err(),
        "config_invalid"
    );
    assert_eq!(
        std::fs::read_to_string(&home.paths.user_config).unwrap(),
        "{broken",
        "a file ax cannot read is not overwritten"
    );
    assert_eq!(
        home.run("status", json!({})).await.unwrap()["configError"]["code"],
        "config_invalid"
    );
}

#[tokio::test]
async fn providers_and_capabilities_are_configured_by_reference_only() {
    let home = Home::new();
    let literal = home.context(None);
    let error = dispatch::handle(
        &literal,
        "provider_add",
        &json!({"name": "p", "type": "openai", "credentialRef": CANARY}),
    )
    .await
    .unwrap_err();
    assert_eq!(error.code(), "config_invalid");
    assert!(!format!("{error} {error:?} {}", dispatch::error_json(&error)).contains("CANARY"));
    assert!(!home.paths.user_config.exists());

    home.run("provider_add", json!({"name": "primary", "type": "openai", "credentialRef": "env:AX_TEST_KEY", "enabled": true})).await.unwrap();
    home.run(
        "provider_add",
        json!({"name": "absent", "type": "anthropic", "credentialRef": "env:NOT_SET"}),
    )
    .await
    .unwrap();
    home.run(
        "provider_add",
        json!({"name": "local", "type": "ollama", "endpoint": "http://127.0.0.1:11434"}),
    )
    .await
    .unwrap();
    let list = home.run("provider_list", json!({})).await.unwrap();
    let row = |name: &str| {
        list["providers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["name"] == name)
            .unwrap()
            .clone()
    };
    assert_eq!(
        row("primary"),
        json!({"name": "primary", "type": "openai", "enabled": true, "local": false, "endpoint": null, "credential": "env", "credentialPresent": true})
    );
    assert_eq!(
        (
            row("absent")["credentialPresent"].clone(),
            row("absent")["enabled"].clone()
        ),
        (json!(false), json!(false))
    );
    assert_eq!(
        (
            row("local")["local"].clone(),
            row("local")["credential"].clone(),
            row("local")["credentialPresent"].clone()
        ),
        (json!(true), json!("none"), Value::Null)
    );

    let credentials = home.run("credential_list", json!({})).await.unwrap();
    assert_eq!(
        credentials["credentials"],
        json!([{"provider": "absent", "kind": "env", "state": "missing"}, {"provider": "primary", "kind": "env", "state": "present"}])
    );
    assert!(
        !format!("{list} {credentials}").contains("AX_TEST_KEY"),
        "the name of the variable is not shown either"
    );

    assert_eq!(
        home.run("provider_disable", json!({"name": "primary"}))
            .await
            .unwrap()["providers"]["primary"]["enabled"],
        false
    );
    home.run("provider_remove", json!({"name": "absent"}))
        .await
        .unwrap();
    assert_eq!(
        home.run("provider_list", json!({})).await.unwrap()["providers"]
            .as_array()
            .unwrap()
            .len(),
        2
    );

    let capabilities = home.run("capability_list", json!({})).await.unwrap();
    assert_eq!(capabilities["capabilities"].as_array().unwrap().len(), 12);
    assert!(
        capabilities["capabilities"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["enabled"] == false),
        "every capability is off by default"
    );
    home.run(
        "capability_enable",
        json!({"name": "context", "profile": "fast"}),
    )
    .await
    .unwrap();
    let capabilities = home.run("capability_list", json!({})).await.unwrap();
    let context = capabilities["capabilities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "context")
        .unwrap();
    assert_eq!(
        (context["enabled"].clone(), context["profile"].clone()),
        (json!(true), json!("fast"))
    );
    home.run("capability_disable", json!({"name": "context"}))
        .await
        .unwrap();
    assert_eq!(
        home.config_file()["intelligence"]["capabilities"]["context"],
        json!({"enabled": false, "profile": "fast"})
    );
}

#[tokio::test]
async fn a_credential_value_never_passes_through_dispatch() {
    let home = Home::new();
    let error = dispatch::handle(
        &home.context(None),
        "credential_set",
        &json!({"name": "work", "value": CANARY}),
    )
    .await
    .unwrap_err();
    assert_eq!(error.code(), "config_invalid");
    assert!(error.to_string().contains("ax intelligence credential set"));
    assert!(home.store.ids().is_empty());

    // The CLI stores it; dispatch can remove it.
    let no_env = |_: &str| None;
    Credentials {
        store: &home.store,
        env: &no_env,
        project_root: None,
        project_id: None,
    }
    .set("work", CredentialScope::User, &Secret::new(CANARY))
    .unwrap();
    assert_eq!(
        home.run("credential_remove", json!({"name": "work"}))
            .await
            .unwrap(),
        json!({"removed": true})
    );
    assert_eq!(
        home.run("credential_remove", json!({"name": "work"}))
            .await
            .unwrap(),
        json!({"removed": false})
    );
    assert_eq!(
        home.run("credential_remove", json!({})).await.unwrap_err(),
        "config_invalid"
    );
}

#[tokio::test]
async fn budgets_are_set_reported_simulated_and_removed() {
    let home = Home::new();
    let set = home
        .run("budget_set", json!({"limit": 10.0}))
        .await
        .unwrap();
    assert_eq!(
        set["budgets"],
        json!([{"scope": "user", "scopeId": "*", "period": "month", "limit": 10.0, "committed": 0.0, "remaining": 10.0, "currency": "EUR", "hard": true}])
    );
    home.run("budget_set", json!({"scope": "capability", "id": "context", "period": "day", "limit": 0.5, "hard": false})).await.unwrap();
    for bad in [
        json!({"limit": -1}),
        json!({"limit": "ten"}),
        json!({"scope": "galaxy", "limit": 1}),
        json!({"scope": "project", "limit": 1}),
        json!({"limit": 1, "period": "year"}),
    ] {
        assert_eq!(
            home.run("budget_set", bad.clone()).await.unwrap_err(),
            "config_invalid",
            "{bad}"
        );
    }
    let pool = storage::open_user(&home.paths.user_db).await.unwrap();
    Ledger::new(&pool)
        .reserve(&ReserveRequest {
            request_id: "r1".into(),
            project_id: "p".into(),
            capability: "context".into(),
            provider_id: "primary".into(),
            model_id: "m".into(),
            micros: 250_000,
            currency: "EUR".into(),
            pricing_version: "v".into(),
            max_task_micros: None,
            now_ms: NOW,
        })
        .await
        .unwrap();
    let status = home.run("budget_status", json!({})).await.unwrap();
    let rows = status["budgets"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(
        (
            rows[0]["scope"].clone(),
            rows[0]["committed"].clone(),
            rows[0]["remaining"].clone()
        ),
        (json!("capability"), json!(0.25), json!(0.25))
    );
    assert_eq!(
        (rows[1]["committed"].clone(), rows[1]["remaining"].clone()),
        (json!(0.25), json!(9.75))
    );
    assert!(status["note"]
        .as_str()
        .unwrap()
        .contains("not a provider invoice"));
    assert_eq!(
        home.run("status", json!({})).await.unwrap()["budgets"]
            .as_array()
            .unwrap()
            .len(),
        2
    );

    let removed = home
        .run(
            "budget_remove",
            json!({"scope": "capability", "id": "context", "period": "day"}),
        )
        .await
        .unwrap();
    assert_eq!(
        (
            removed["removed"].clone(),
            removed["budgets"].as_array().unwrap().len()
        ),
        (json!(1), 1)
    );

    let simulation = home.run("budget_simulate", json!({"inputTokens": 2000, "outputTokens": 300, "inputPrice": 1.0, "outputPrice": 4.0})).await.unwrap();
    assert_eq!(simulation["rows"].as_array().unwrap().len(), 16);
    assert_eq!(
        simulation["rows"][0],
        json!({"cyclesPerDay": 50, "externalPercent": 5, "externalCallsPerMonth": 75, "monthlyCost": 0.24, "withinBudget": true})
    );
    assert_eq!(
        simulation["rows"][15]["withinBudget"], false,
        "500 cycles at 50 percent is 24.00, above 10.00"
    );
    assert!(simulation["note"]
        .as_str()
        .unwrap()
        .contains("Not a provider invoice"));
    assert_eq!(
        home.run("budget_simulate", json!({})).await.unwrap_err(),
        "price_unknown"
    );
}

#[tokio::test]
async fn usage_is_paged_and_exported_with_estimated_and_actual_apart() {
    let home = Home::new();
    let pool = storage::open_user(&home.paths.user_db).await.unwrap();
    storage::migrate(&pool, Scope::User).await.unwrap();
    let ledger = Ledger::new(&pool);
    for i in 0..5 {
        ledger
            .reserve(&ReserveRequest {
                request_id: format!("r{i}"),
                project_id: "p".into(),
                capability: "context".into(),
                provider_id: "primary".into(),
                model_id: "m".into(),
                micros: 6_000,
                currency: "EUR".into(),
                pricing_version: "v".into(),
                max_task_micros: None,
                now_ms: NOW + i,
            })
            .await
            .unwrap();
    }
    ledger
        .reconcile("r0", (1_000, 100, 0), Some(2_800), NOW)
        .await
        .unwrap();
    ledger.reconcile("r1", (0, 0, 0), None, NOW).await.unwrap();

    let first = home.run("usage", json!({"limit": 2})).await.unwrap();
    assert_eq!(
        (
            first["rows"].as_array().unwrap().len(),
            first["total"].clone(),
            first["nextCursor"].clone()
        ),
        (2, json!(5), json!(2))
    );
    assert_eq!(first["rows"][0]["estimatedCost"], 0.006);
    assert_eq!(first["rows"][0]["actualCost"], 0.0028);
    assert_eq!(
        (
            first["rows"][1]["state"].clone(),
            first["rows"][1]["actualCost"].clone()
        ),
        (json!("estimated"), Value::Null)
    );
    assert!(first.get("csv").is_none());
    let last = home
        .run("usage", json!({"limit": 2, "cursor": 4, "format": "csv"}))
        .await
        .unwrap();
    assert_eq!(
        (
            last["rows"].as_array().unwrap().len(),
            last["nextCursor"].clone()
        ),
        (1, Value::Null)
    );
    assert_eq!(last["csv"].as_str().unwrap().lines().count(), 6);
    assert_eq!(
        home.run("usage", json!({"fromMs": NOW + 3})).await.unwrap()["total"],
        2
    );
}

#[tokio::test]
async fn schema_cache_and_audit_actions_work_on_the_project_database() {
    let home = Home::new();
    assert_eq!(
        home.run("schema_migrate", json!({})).await.unwrap_err(),
        "storage",
        "no project database, no migration"
    );
    let pool = home.project_db().await;
    let context = home.context(Some(&pool));
    let run = |action: &'static str, args: Value| {
        let context = &context;
        async move {
            dispatch::handle(context, action, &args)
                .await
                .map_err(|e| e.code().to_string())
        }
    };
    assert_eq!(
        run("schema_status", json!({})).await.unwrap(),
        json!({"scope": "project", "version": 0, "current": 1})
    );
    assert_eq!(run("cache_status", json!({})).await.unwrap()["entries"], 0);
    assert_eq!(
        run("audit", json!({})).await.unwrap(),
        json!({"events": [], "nextCursor": null})
    );
    assert_eq!(
        run("cache_clear", json!({})).await.unwrap(),
        json!({"removed": 0})
    );
    assert_eq!(
        storage::version(&pool, Scope::Project).await.unwrap(),
        0,
        "reading created no table"
    );

    assert_eq!(
        run("schema_migrate", json!({})).await.unwrap()["version"],
        1
    );
    for i in 0..5 {
        let event = json!({"schemaVersion": 1, "requestId": format!("r{i}"), "projectId": "p", "principal": "gary", "task": "context_validation", "endedAtStep": "audit", "outcome": "completed", "atMs": NOW + i});
        sqlx::query("INSERT INTO intelligence_audit (request_id, project_id, event_json, at_ms) VALUES (?, 'p', ?, ?)")
            .bind(format!("r{i}"))
            .bind(event.to_string())
            .bind(NOW + i)
            .execute(&pool)
            .await
            .unwrap();
    }
    let page = run("audit", json!({"limit": 2})).await.unwrap();
    assert_eq!(
        page["events"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["requestId"].as_str().unwrap().to_string())
            .collect::<Vec<_>>(),
        ["r4", "r3"],
        "newest first"
    );
    let next = run("audit", json!({"limit": 2, "cursor": page["nextCursor"]}))
        .await
        .unwrap();
    assert_eq!(next["events"][0]["requestId"], "r2");
    let rest = run("audit", json!({"limit": 500, "cursor": next["nextCursor"]}))
        .await
        .unwrap();
    assert_eq!(
        (
            rest["events"].as_array().unwrap().len(),
            rest["nextCursor"].clone()
        ),
        (1, Value::Null)
    );

    sqlx::query("INSERT INTO intelligence_results (identity, project_id, task_type, bytes, created_at_ms, expires_at_ms) VALUES ('i', 'p', 't', 10, 0, 9)")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        run("cache_clear", json!({})).await.unwrap(),
        json!({"removed": 1})
    );
    assert_eq!(
        run("schema_rollback", json!({})).await.unwrap_err(),
        "config_invalid"
    );
    assert_eq!(
        run("schema_rollback", json!({"to": 0})).await.unwrap()["version"],
        0
    );
    assert_eq!(
        run("schema_status", json!({"scope": "user"}))
            .await
            .unwrap()["scope"],
        "user"
    );
    assert_eq!(
        run("schema_status", json!({"scope": "moon"}))
            .await
            .unwrap_err(),
        "config_invalid"
    );
}

#[tokio::test]
async fn every_action_is_listed_as_read_or_write_and_none_as_both() {
    let home = Home::new();
    for action in READ_ACTIONS.iter().chain(WRITE_ACTIONS) {
        // A listed action is known: it may fail for missing arguments or a
        // missing database, never as an unknown action.
        if let Err(error) = dispatch::handle(&home.context(None), action, &json!({})).await {
            assert!(
                !error.to_string().contains("is not an action"),
                "{action} is listed and not handled"
            );
        }
    }
    assert!(READ_ACTIONS
        .iter()
        .all(|action| !WRITE_ACTIONS.contains(action)));
    let all: std::collections::BTreeSet<_> = READ_ACTIONS.iter().chain(WRITE_ACTIONS).collect();
    assert_eq!(all.len(), READ_ACTIONS.len() + WRITE_ACTIONS.len());
    assert!(!all.contains(&"credential_set"));
    assert_eq!(
        dispatch::error_json(&ax_intelligence::IntelligenceError::OfflineMode),
        json!({"error": {"code": "offline_mode", "message": "offline mode: nothing leaves this machine"}})
    );
}
