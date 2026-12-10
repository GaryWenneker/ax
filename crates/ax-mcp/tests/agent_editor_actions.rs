//! SPEC-08 U3, U4, U9: the reads behind the structured agent editor:
//! `agentPreview`, `agentValidate` and `contextOptions` on `ax_orchestration`.
#![cfg(feature = "orchestration")]
#![allow(dead_code)]

use ax_mcp::remote::orchestration::tool;
use serde_json::{json, Value};

struct Project {
    dir: tempfile::TempDir,
    db: ax_db::Database,
}

impl Project {
    async fn new() -> Self {
        isolate();
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".ax")).unwrap();
        let db = ax_db::Database::open(&dir.path().join(".ax").join("ax.db"))
            .await
            .unwrap();
        Self { dir, db }
    }

    async fn call(&self, args: Value) -> Result<Value, String> {
        tool(self.dir.path(), &args, "gary").await
    }

    async fn ok(&self, args: Value) -> Value {
        self.call(args.clone())
            .await
            .unwrap_or_else(|error| panic!("{args}: {error}"))
    }

    async fn refused(&self, args: Value) -> String {
        match self.call(args.clone()).await {
            Ok(answer) => panic!("{args} was accepted: {answer}"),
            Err(error) => error,
        }
    }

    async fn sql(&self, statement: &str) {
        // A test helper: the statement lives for the test process.
        let statement: &'static str = Box::leak(statement.to_string().into_boxed_str());
        sqlx::raw_sql(statement)
            .execute(self.db.pool())
            .await
            .unwrap_or_else(|error| panic!("{statement}: {error}"));
    }

    /// One agent, so schedules and workflows have something to name.
    async fn agent(&self, id: &str) {
        self.ok(json!({"action": "agentSave", "body": {"id": id, "name": id, "vendor": "claude"}}))
            .await;
        // Run rows are written straight to the store below.
        ax_orchestrator::ensure_schema(self.db.pool())
            .await
            .unwrap();
    }

    /// A run row as a worker would leave it.
    async fn run(&self, id: &str, agent: &str, state: &str, cost: Option<f64>, created: i64) {
        let cost = cost.map_or("NULL".to_string(), |cost| cost.to_string());
        self.sql(&format!(
            "INSERT INTO orch_runs (id, agent_id, state, trigger_kind, cost_usd, created_at)
             VALUES ('{id}', '{agent}', '{state}', 'manual', {cost}, {created})"
        ))
        .await;
    }
}

/// The machine store lives in a temporary ax home, and the module is on for it.
fn isolate() {
    static HOME: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    let home = HOME.get_or_init(|| {
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(home.path().join(".ax")).unwrap();
        std::fs::write(
            home.path().join(".ax").join("config.json"),
            r#"{"orchestration":{"enabled":true,"defaultMaxTurns":17}}"#,
        )
        .unwrap();
        home
    });
    std::env::set_var("AX_HOME_DIR", home.path());
}

/// SPEC-08 U4: a draft is previewed against the stored parent: each field
/// names the layers that set it, each control says whether the vendor
/// enforces it, the cost bound is the agent's, and an unsaved draft cannot run.
#[tokio::test]
async fn a_draft_is_previewed_with_origins_controls_cost_and_readiness() {
    let p = Project::new().await;
    p.ok(json!({"action": "agentSave", "body": {
        "id": "base", "name": "base", "vendor": "claude",
        "budget": {"maxCostUsd": 2.5}}}))
        .await;
    let draft = json!({"id": "child", "name": "child", "parent": "base",
        "model": "sonnet", "tools": {"allow": ["Read"]}});
    let shown = p
        .ok(json!({"action": "agentPreview", "body": draft, "prompt": "hello"}))
        .await;
    let origins = &shown["origins"];
    assert_eq!(origins["model"][0]["id"], json!("child"), "{origins}");
    assert_eq!(origins["vendor"][0]["id"], json!("base"), "{origins}");
    assert_eq!(
        origins["budget.maxCostUsd"][0]["id"],
        json!("base"),
        "{origins}"
    );
    assert_eq!(origins["tools.allow"][0]["id"], json!("child"), "{origins}");
    assert_eq!(shown["resolved"]["model"], json!("sonnet"));
    // SPEC-11 U4: the agent's cap is checked after the run.
    assert_eq!(
        shown["cost"],
        json!({"boundUsd": 2.5, "from": "agent", "cap": "post-hoc"})
    );
    let control = |key: &str| {
        shown["controls"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["key"] == json!(key))
            .cloned()
            .unwrap()
    };
    // The default network is none: a restriction the claude runtime does not enforce.
    assert_eq!(control("network")["restricted"], json!(true));
    assert_eq!(control("network")["enforced"], json!(false));
    // Claude applies the tool lists, as a claim until a recorded run shows it.
    assert_eq!(control("tools")["enforced"], json!(true));
    assert_eq!(control("tools")["claim"], json!("claimed, not verified"));
    let readiness = &shown["readiness"];
    assert_eq!(readiness["vendor"], json!("claude"));
    assert_eq!(readiness["runnable"], json!(false));
    assert!(
        readiness["blockers"].to_string().contains("not saved"),
        "{readiness}"
    );
    // The context is built, or the reason it is not is given: never an empty answer.
    let context = &shown["context"];
    assert!(
        context["built"] == json!(true) || context["error"].as_str().is_some_and(|e| !e.is_empty()),
        "{context}"
    );
    // A stored agent that is disabled names that.
    let stored = p.ok(json!({"action": "agentPreview", "id": "base"})).await;
    assert!(
        stored["readiness"]["blockers"]
            .to_string()
            .contains("disabled"),
        "{stored}"
    );
    assert_eq!(stored["version"], json!(1));
    let both = p
        .refused(json!({"action": "agentPreview", "id": "base", "body": draft}))
        .await;
    assert!(both.contains("not both"), "{both}");
    let missing = p
        .refused(json!({"action": "agentPreview", "id": "ghost"}))
        .await;
    assert!(missing.contains("ghost"), "{missing}");
}

/// SPEC-08 U9: `agentValidate` makes the checks of a save and stores nothing.
#[tokio::test]
async fn validate_makes_the_checks_of_a_save_and_stores_nothing() {
    let p = Project::new().await;
    let good = p
        .ok(json!({"action": "agentValidate", "body": {"id": "fresh", "name": "fresh"}}))
        .await;
    assert_eq!(good["valid"], json!(true), "{good}");
    let listed = p.ok(json!({"action": "agents"})).await;
    assert_eq!(listed["agents"], json!([]), "nothing is stored: {listed}");
    let orphan = p
        .ok(json!({"action": "agentValidate", "body": {"id": "fresh", "name": "fresh", "parent": "ghost"}}))
        .await;
    assert_eq!(orphan["valid"], json!(false), "{orphan}");
    assert!(
        orphan["problem"].as_str().unwrap().contains("ghost"),
        "{orphan}"
    );
    let unknown = p
        .ok(json!({"action": "agentValidate", "body": {"id": "fresh", "name": "fresh", "permissions": {"colour": "red"}}}))
        .await;
    assert_eq!(unknown["valid"], json!(false), "{unknown}");
    assert!(
        unknown["problem"]
            .as_str()
            .unwrap()
            .contains("permissions.colour"),
        "{unknown}"
    );
    // A save of the same body is refused with the same key named (SPEC-08 C5).
    let saved = p
        .refused(json!({"action": "agentSave", "body": {"id": "fresh", "name": "fresh", "permissions": {"colour": "red"}}}))
        .await;
    assert!(saved.contains("permissions.colour"), "{saved}");
}

/// SPEC-08 U3: the pickers' items: rules, skills, specs, plans and the
/// memory tags in use with their counts.
#[tokio::test]
async fn context_options_list_what_an_agent_can_select() {
    let p = Project::new().await;
    let rules = p.dir.path().join(".agents/rules");
    std::fs::create_dir_all(&rules).unwrap();
    std::fs::write(
        rules.join("tidy.mdc"),
        "---\nid: tidy\nlevel: WARNING\ndescription: tidy\ntriggers: [\"tidy up\"]\n---\nKeep it tidy.\n",
    )
    .unwrap();
    let skill = p.dir.path().join(".agents/skills/release");
    std::fs::create_dir_all(&skill).unwrap();
    std::fs::write(
        skill.join("SKILL.md"),
        "---\nname: release\ndescription: Cut a release\n---\nSteps.\n",
    )
    .unwrap();
    ax_policy::index_policy(p.db.pool(), p.dir.path(), true)
        .await
        .unwrap();
    for (title, tags) in [("one", vec!["ops"]), ("two", vec!["ops", "docs"])] {
        ax_memory::remember(
            p.db.pool(),
            ax_memory::RememberInput {
                title: title.into(),
                body: format!("{title} body"),
                kind: Some("note".into()),
                tags: tags.into_iter().map(str::to_string).collect(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    }
    let options = p.ok(json!({"action": "contextOptions"})).await;
    assert!(
        options["rules"]
            .as_array()
            .unwrap()
            .iter()
            .any(|rule| rule["id"] == json!("tidy")),
        "{options}"
    );
    assert!(
        options["skills"]
            .as_array()
            .unwrap()
            .iter()
            .any(|skill| skill["name"] == json!("release")),
        "{options}"
    );
    assert_eq!(options["specs"], json!([]), "{options}");
    assert_eq!(options["plans"], json!([]), "{options}");
    assert_eq!(
        options["memoryTags"],
        json!([{"tag": "docs", "count": 1}, {"tag": "ops", "count": 2}]),
        "{options}"
    );
}

/// SPEC-08 U7: `agentClone {id, newId}` copies an agent to a new, disabled
/// one; a taken id is refused.
#[tokio::test]
async fn clone_copies_an_agent_to_a_new_disabled_one() {
    let p = Project::new().await;
    p.ok(json!({"action": "agentSave", "body": {"id": "base", "name": "base", "vendor": "claude", "model": "sonnet"}}))
        .await;
    let copy = p
        .ok(json!({"action": "agentClone", "id": "base", "newId": "base-copy"}))
        .await;
    assert_eq!(copy["definition"]["id"], json!("base-copy"), "{copy}");
    assert_eq!(copy["definition"]["model"], json!("sonnet"), "{copy}");
    assert_eq!(copy["enabled"], json!(false), "{copy}");
    // Review 08-5: the answer names the copied version, also for a policy agent.
    assert_eq!(copy["clonedFrom"], json!("base@1"), "{copy}");
    let taken = p
        .refused(json!({"action": "agentClone", "id": "base", "newId": "base-copy"}))
        .await;
    assert!(taken.contains("exists:"), "{taken}");
    let missing = p
        .refused(json!({"action": "agentClone", "id": "base"}))
        .await;
    assert!(missing.contains("newId"), "{missing}");
}

/// SPEC-08 U10: `agentRestore {id, version, basedOn}` writes an earlier
/// version as a new revision, and is refused when the agent moved on.
#[tokio::test]
async fn restore_writes_an_earlier_version_and_checks_based_on() {
    let p = Project::new().await;
    let agent = |model: &str| json!({"action": "agentSave", "body": {"id": "base", "name": "base", "model": model}});
    p.ok(agent("one")).await;
    let blind = p.refused(agent("two")).await;
    assert!(
        blind.contains("conflict:") && blind.contains("basedOn"),
        "{blind}"
    );
    p.ok(json!({"action": "agentSave", "basedOn": 1, "body": {"id": "base", "name": "base", "model": "two"}}))
        .await;
    let stale = p
        .refused(json!({"action": "agentRestore", "id": "base", "version": 1, "basedOn": 1}))
        .await;
    assert!(
        stale.contains("conflict:") && stale.contains("version 2"),
        "{stale}"
    );
    let restored = p
        .ok(json!({"action": "agentRestore", "id": "base", "version": 1, "basedOn": 2}))
        .await;
    assert_eq!(restored["version"], json!(3), "{restored}");
    assert_eq!(restored["definition"]["model"], json!("one"), "{restored}");
    let gone = p
        .refused(json!({"action": "agentRestore", "id": "base", "version": 9, "basedOn": 3}))
        .await;
    assert!(gone.contains("base@9"), "{gone}");
}

/// SPEC-08 U7: `templateInstall {id, newId}` installs under the chosen id.
#[tokio::test]
async fn a_template_is_installed_under_a_new_id() {
    let p = Project::new().await;
    let listed = p.ok(json!({"action": "templates"})).await;
    let template = listed["templates"][0]["id"].as_str().unwrap().to_string();
    let installed = p
        .ok(json!({"action": "templateInstall", "id": template, "newId": "mine"}))
        .await;
    assert_eq!(installed["definition"]["id"], json!("mine"), "{installed}");
    let again = p
        .refused(json!({"action": "templateInstall", "id": template, "newId": "mine"}))
        .await;
    assert!(again.contains("mine"), "{again}");
}

/// SPEC-08 U9: `runStart` takes `vendor` and `acceptUnenforced`; a vendor
/// without a runtime is refused before anything is stored, and an accepted
/// run records it.
#[tokio::test]
async fn run_start_takes_a_vendor_and_accept_unenforced() {
    let p = Project::new().await;
    p.ok(json!({"action": "agentSave", "body": {"id": "worker", "name": "worker", "vendor": "claude"}}))
        .await;
    p.ok(json!({"action": "agentEnable", "id": "worker"})).await;
    let refused = p
        .refused(json!({"action": "runStart", "id": "worker", "vendor": "cursor", "prompt": "x"}))
        .await;
    assert!(
        refused.contains("no runtime for vendor 'cursor'"),
        "{refused}"
    );
    let run = p
        .ok(json!({"action": "runStart", "id": "worker", "vendor": "claude", "prompt": "x", "acceptUnenforced": true}))
        .await;
    assert_eq!(run["vendor"], json!("claude"), "{run}");
    assert_eq!(run["acceptUnenforced"], json!(true), "{run}");
    let audit = p.ok(json!({"action": "audit"})).await;
    assert!(
        audit.to_string().contains("run.accept_unenforced"),
        "{audit}"
    );
    let wrong = p
        .refused(json!({"action": "agentSave", "acceptUnenforced": true, "body": {"id": "x", "name": "x"}}))
        .await;
    assert!(
        wrong.contains("acceptUnenforced is not an argument of agentSave"),
        "{wrong}"
    );
}

/// SPEC-08 U5 (Q8-4): readiness per vendor: installed, runnable here, the
/// matrix state, and authentication not checked. Only claude can run.
#[tokio::test]
async fn vendors_report_readiness_without_an_authentication_probe() {
    let p = Project::new().await;
    let vendors = p.ok(json!({"action": "vendors"})).await;
    let readiness = vendors["readiness"].as_array().expect("readiness");
    let row = |id: &str| {
        readiness
            .iter()
            .find(|row| row["vendor"] == json!(id))
            .cloned()
            .unwrap()
    };
    assert_eq!(row("claude")["runtime"], json!(true), "{vendors}");
    assert_eq!(row("cursor")["runtime"], json!(false), "{vendors}");
    assert_eq!(row("cursor")["runnable"], json!(false), "{vendors}");
    for entry in readiness {
        assert_eq!(entry["authentication"], json!("not checked"), "{entry}");
        assert_eq!(entry["verified"], json!(false), "{entry}");
        assert!(entry["installed"].is_boolean(), "{entry}");
        assert_eq!(
            entry["runnable"],
            json!(entry["installed"] == json!(true) && entry["runtime"] == json!(true)),
            "{entry}"
        );
    }
}

// SPEC-08 U4, U9: the editor's draft is the policy frontmatter and body it
// saves. Preview and validate take that same item, mapped as a save maps it.
#[tokio::test]
async fn preview_and_validate_take_the_policy_item_the_editor_saves() {
    let project = Project::new().await;
    let item = json!({
        "frontmatter": {
            "name": "drafted",
            "description": "Reviews drafts",
            "vendor": "claude",
            "maxTurns": 7,
            "permissions": { "network": "none", "filesystem": "read" },
            "budget": { "maxCostUsd": 0.25 },
            "x-team": "kept, not read",
        },
        "body": "You review drafts.",
    });
    let shown = project
        .ok(json!({"action": "agentPreview", "item": item, "prompt": "review it"}))
        .await;
    assert_eq!(shown["resolved"]["id"], "drafted");
    assert_eq!(shown["resolved"]["instructions"], "You review drafts.");
    assert_eq!(shown["limits"]["maxTurns"], 7);
    assert_eq!(shown["cost"]["boundUsd"], 0.25);
    assert!(shown["readiness"]["blockers"]
        .as_array()
        .unwrap()
        .iter()
        .any(|b| b == "this definition is not saved"));
    // The checks of a save: a valid item, and one that names a missing skill.
    let valid = project
        .ok(json!({"action": "agentValidate", "item": item}))
        .await;
    assert_eq!(valid["valid"], true, "{valid}");
    let mut missing = item.clone();
    missing["frontmatter"]["skills"] = json!(["no-such-skill"]);
    let invalid = project
        .ok(json!({"action": "agentValidate", "item": missing}))
        .await;
    assert_eq!(invalid["valid"], false);
    assert!(
        invalid["problem"]
            .as_str()
            .unwrap()
            .contains("no-such-skill"),
        "{invalid}"
    );
    // A key inside a section that ax does not know is named.
    let mut nested = item.clone();
    nested["frontmatter"]["permissions"]["colour"] = json!("red");
    let refused = project
        .ok(json!({"action": "agentValidate", "item": nested}))
        .await;
    assert!(
        refused["problem"].as_str().unwrap().contains("colour"),
        "{refused}"
    );
    // One subject at a time; item belongs to these two reads only.
    assert!(project
        .refused(json!({"action": "agentPreview", "item": item, "id": "drafted"}))
        .await
        .contains("not both"));
    assert!(project
        .refused(json!({"action": "agents", "item": item}))
        .await
        .contains("item is not an argument of agents"));
    // Nothing was stored.
    assert!(project
        .refused(json!({"action": "agent", "id": "drafted"}))
        .await
        .contains("drafted"));
}

// SPEC-08 U4: a draft of a stored agent says whether it differs from the
// stored version, since a run uses the stored one.
#[tokio::test]
async fn a_draft_of_a_stored_agent_says_whether_it_has_unsaved_changes() {
    let project = Project::new().await;
    project.agent("stored").await;
    let record = project.ok(json!({"action": "agent", "id": "stored"})).await;
    let definition = record["agent"]["definition"].clone();
    assert!(definition.is_object(), "{record}");
    let blockers = |shown: &Value| -> Vec<String> {
        shown["readiness"]["blockers"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| b.as_str().unwrap().to_string())
            .collect()
    };
    let same = project
        .ok(json!({"action": "agentPreview", "body": definition}))
        .await;
    assert!(
        !blockers(&same).iter().any(|b| b.contains("not saved")),
        "{same}"
    );
    assert_eq!(same["version"], record["agent"]["version"], "{same}");
    let mut changed = definition.clone();
    changed["model"] = json!("another-model");
    let shown = project
        .ok(json!({"action": "agentPreview", "body": changed}))
        .await;
    assert!(
        blockers(&shown)
            .iter()
            .any(|b| b.contains("changes that are not saved")),
        "{shown}"
    );
}

/// SPEC-08 U9: the run dialog asks to accept the controls a run would be
/// refused on: restricted, not enforced by the runtime, and not granted. A
/// grant on the stored agent covers its control; push and deployment without
/// a grant are switched off first, as a run switches them off.
#[tokio::test]
async fn a_preview_names_the_unenforced_controls_a_run_would_be_refused_on() {
    let p = Project::new().await;
    p.ok(json!({"action": "agentSave", "body": {"id": "guarded", "name": "guarded", "vendor": "claude"}}))
        .await;
    p.ok(json!({"action": "agentSave", "body": {
        "id": "trusted", "name": "trusted", "vendor": "claude",
        "grants": {"network": "unenforced-accepted", "filesystem": "unenforced-accepted"}}}))
        .await;
    let row = |shown: &Value, key: &str| {
        shown["controls"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["key"] == json!(key))
            .cloned()
            .unwrap()
    };
    let guarded = p
        .ok(json!({"action": "agentPreview", "id": "guarded"}))
        .await;
    assert_eq!(
        row(&guarded, "network")["granted"],
        json!(false),
        "{guarded}"
    );
    let unaccepted = guarded["readiness"]["unaccepted"].as_array().unwrap();
    assert!(unaccepted.contains(&json!("network")), "{guarded}");
    for key in unaccepted {
        let control = row(&guarded, key.as_str().unwrap());
        assert_eq!(control["restricted"], json!(true), "{control}");
        assert_eq!(control["enforced"], json!(false), "{control}");
    }
    let trusted = p
        .ok(json!({"action": "agentPreview", "id": "trusted"}))
        .await;
    assert_eq!(
        row(&trusted, "network")["granted"],
        json!(true),
        "{trusted}"
    );
    let unaccepted = trusted["readiness"]["unaccepted"].as_array().unwrap();
    assert!(!unaccepted.contains(&json!("network")), "{trusted}");
    assert!(!unaccepted.contains(&json!("filesystem")), "{trusted}");
    // Push and deployment are switched off without their grant, as a run does;
    // claude does not enforce that, so a run is refused on them unless accepted.
    assert!(unaccepted.contains(&json!("git")), "{trusted}");
    assert!(unaccepted.contains(&json!("deploy")), "{trusted}");
}

/// Review 08-1: the preview resolves the agent for the vendor a run would
/// use, so that vendor's overrides are in it even when no vendor is asked for.
#[tokio::test]
async fn a_preview_without_a_vendor_applies_the_overrides_of_the_vendor_a_run_uses() {
    let p = Project::new().await;
    p.ok(json!({"action": "agentSave", "body": {
        "id": "wide", "name": "wide", "vendor": "claude",
        "permissions": {"network": "any", "filesystem": "write", "gitCommit": true, "gitPush": true, "deploy": true},
        "grants": {"git": "unenforced-accepted", "deploy": "unenforced-accepted"},
        "vendorOverrides": {"claude": {"permissions": {"network": "none"}}}}}))
        .await;
    let shown = p.ok(json!({"action": "agentPreview", "id": "wide"})).await;
    let network = shown["controls"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["key"] == json!("network"))
        .cloned()
        .unwrap();
    assert_eq!(network["restricted"], json!(true), "{shown}");
    assert_eq!(
        shown["resolved"]["permissions"]["network"],
        json!("none"),
        "{shown}"
    );
    assert!(
        shown["readiness"]["unaccepted"]
            .as_array()
            .unwrap()
            .contains(&json!("network")),
        "{shown}"
    );
}

/// Review 08-1: the limits are the run's: an agent that sets no turn limit or
/// timeout gets the machine's defaults, and the preview says so.
#[tokio::test]
async fn the_preview_limits_are_the_ones_a_run_gets() {
    let p = Project::new().await;
    p.ok(json!({"action": "agentSave", "body": {"id": "plain", "name": "plain", "vendor": "claude"}}))
        .await;
    p.ok(json!({"action": "agentSave", "body": {
        "id": "capped", "name": "capped", "vendor": "claude",
        "budget": {"maxTurns": 4}, "executionPolicy": {"timeoutSecs": 120}}}))
        .await;
    let plain = p.ok(json!({"action": "agentPreview", "id": "plain"})).await;
    assert_eq!(plain["limits"]["maxTurns"], json!(17), "{plain}");
    assert_eq!(
        plain["limits"]["maxTurnsFrom"],
        json!("machine default"),
        "{plain}"
    );
    assert_eq!(plain["limits"]["timeoutSecs"], json!(900), "{plain}");
    assert_eq!(
        plain["limits"]["timeoutFrom"],
        json!("machine default"),
        "{plain}"
    );
    let capped = p
        .ok(json!({"action": "agentPreview", "id": "capped"}))
        .await;
    assert_eq!(capped["limits"]["maxTurns"], json!(4), "{capped}");
    assert_eq!(capped["limits"]["maxTurnsFrom"], json!("agent"), "{capped}");
    assert_eq!(capped["limits"]["timeoutSecs"], json!(120), "{capped}");
    assert_eq!(capped["limits"]["timeoutFrom"], json!("agent"), "{capped}");
}

/// Review 08-1: an acceptance of unenforced controls that cannot be audited
/// leaves no run behind: the run is cancelled and the refusal says so, so a
/// retry does not start a second run next to an unaudited one.
#[tokio::test]
async fn an_acceptance_that_cannot_be_audited_cancels_its_run() {
    let p = Project::new().await;
    p.ok(json!({"action": "agentSave", "body": {"id": "audited", "name": "audited", "vendor": "claude"}}))
        .await;
    p.ok(json!({"action": "agentEnable", "id": "audited"}))
        .await;
    p.sql(
        "CREATE TRIGGER no_acceptance BEFORE INSERT ON orch_audit
         WHEN NEW.action = 'run.accept_unenforced'
         BEGIN SELECT RAISE(ABORT, 'e2e: the audit trail is full'); END",
    )
    .await;
    let refused = p
        .refused(json!({"action": "runStart", "id": "audited", "vendor": "claude", "prompt": "x", "acceptUnenforced": true}))
        .await;
    assert!(refused.contains("could not be audited"), "{refused}");
    assert!(refused.contains("cancelled"), "{refused}");
    let runs = p.ok(json!({"action": "runs"})).await;
    let states: Vec<String> = runs["runs"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|run| run["agentId"] == json!("audited"))
        .map(|run| run["state"].as_str().unwrap_or_default().to_string())
        .collect();
    assert_eq!(states, ["cancelled"], "{runs}");
}

/// Review 08-2: a run started without a vendor is gated with the overrides of
/// the vendor it will run with, as the preview shows: an approval or a cost cap
/// that only the vendor's override sets is not skipped.
#[tokio::test]
async fn a_run_without_a_vendor_is_gated_with_the_overrides_of_its_vendor() {
    let p = Project::new().await;
    p.ok(json!({"action": "agentSave", "body": {
        "id": "gated", "name": "gated", "vendor": "claude",
        "vendorOverrides": {"claude": {"executionPolicy": {"requiresApproval": true}}}}}))
        .await;
    p.ok(json!({"action": "agentEnable", "id": "gated"})).await;
    let shown = p.ok(json!({"action": "agentPreview", "id": "gated"})).await;
    assert_eq!(shown["limits"]["requiresApproval"], json!(true), "{shown}");
    let started = p
        .ok(json!({"action": "runStart", "id": "gated", "prompt": "x"}))
        .await;
    assert_eq!(started["state"], json!("waiting_for_approval"), "{started}");
}

/// Review 08-2: an argument that cannot be used is refused, not ignored: an
/// empty or non-text `newId`, and `body` with `item` in agentValidate.
#[tokio::test]
async fn arguments_that_cannot_be_used_are_refused() {
    let p = Project::new().await;
    for new_id in [json!(""), json!(7)] {
        let refused = p
            .refused(json!({"action": "templateInstall", "id": "code-reviewer", "newId": new_id}))
            .await;
        assert!(refused.contains("newId"), "{refused}");
    }
    let refused = p
        .refused(json!({"action": "agentValidate",
            "body": {"id": "both", "name": "both"},
            "item": {"frontmatter": {"name": "both", "description": "x"}, "body": ""}}))
        .await;
    assert!(refused.contains("not both"), "{refused}");
}

/// Review 08-2: agentValidate {item} gives the verdict of its save: a scope
/// other than project and a rootId are refused there, so they are not valid.
#[tokio::test]
async fn validate_of_an_item_refuses_what_its_save_refuses() {
    let p = Project::new().await;
    for frontmatter in [
        json!({"name": "scoped", "description": "x", "scope": "global"}),
        json!({"name": "rooted", "description": "x", "rootId": "elsewhere"}),
    ] {
        let verdict = p
            .ok(json!({"action": "agentValidate", "item": {"frontmatter": frontmatter, "body": ""}}))
            .await;
        assert_eq!(verdict["valid"], json!(false), "{frontmatter}: {verdict}");
    }
}

/// Review 08-2: concurrent copies to one new id: one is stored, every other
/// one is refused with `exists`, never with a conflict over an agent the
/// caller never opened.
#[tokio::test]
async fn concurrent_copies_to_one_id_are_refused_with_exists() {
    let p = Project::new().await;
    p.agent("source").await;
    let clone = || p.call(json!({"action": "agentClone", "id": "source", "newId": "copy"}));
    let (a, b, c, d, e, f) = tokio::join!(clone(), clone(), clone(), clone(), clone(), clone());
    let answers = [a, b, c, d, e, f];
    let stored = answers.iter().filter(|answer| answer.is_ok()).count();
    assert_eq!(stored, 1, "{answers:?}");
    for refused in answers.iter().filter_map(|answer| answer.as_ref().err()) {
        assert!(refused.contains("exists"), "{refused}");
    }
}

/// Review 08-4: a stored agent that cannot be read (a hand-edited file with an
/// unknown key) can be previewed from a draft that fixes it; the preview says
/// the stored agent cannot be read instead of answering with its error.
#[tokio::test]
async fn a_draft_that_fixes_an_unreadable_agent_is_previewed() {
    let p = Project::new().await;
    let folder = p.dir.path().join(".agents/agents");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("broken.md"),
        "---\nname: broken\ndescription: d\nvendor: claude\npermissions:\n  colour: 1\n---\n\nBody.\n",
    )
    .unwrap();
    let shown = p
        .ok(json!({"action": "agentPreview", "item": {
            "frontmatter": {"name": "broken", "description": "d", "vendor": "claude"},
            "body": "Body."}}))
        .await;
    assert!(
        shown["readiness"]["blockers"]
            .to_string()
            .contains("cannot be read"),
        "{shown}"
    );
    assert_eq!(shown["resolved"]["id"], json!("broken"), "{shown}");
}

/// Review 08-5: agentValidate of a body judges the body, not the stored file:
/// a correct body for an agent whose stored file cannot be read is valid, as
/// `ax agent validate` and the preview say.
#[tokio::test]
async fn validate_of_a_body_judges_the_body_not_an_unreadable_stored_file() {
    let p = Project::new().await;
    let folder = p.dir.path().join(".agents/agents");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("bad.md"),
        "---\nname: bad\ndescription: d\nbudget: 5\n---\n\nBody.\n",
    )
    .unwrap();
    let verdict = p
        .ok(json!({"action": "agentValidate", "body": {"id": "bad", "name": "bad", "vendor": "claude"}}))
        .await;
    assert_eq!(verdict["valid"], json!(true), "{verdict}");
}

/// Review 08-5: a restore writes the earlier version as it was, also the keys
/// the orchestrator does not know (here Claude Code's `permissionMode`).
#[tokio::test]
async fn a_restore_brings_back_the_keys_the_orchestrator_does_not_know() {
    let p = Project::new().await;
    p.ok(json!({"action": "agentSave", "body": {"id": "base", "name": "base"}}))
        .await;
    let pool = p.db.pool();
    let root = p.dir.path();
    let write = |mode: &'static str| async move {
        let agent = ax_policy::get_agent(pool, root, "base")
            .await
            .unwrap()
            .unwrap();
        let mut frontmatter = agent.frontmatter;
        frontmatter
            .properties
            .insert("permissionMode".into(), json!(mode));
        ax_policy::save_agent(pool, root, frontmatter, &agent.body)
            .await
            .unwrap()
    };
    let plan = write("plan").await;
    let bypass = write("bypassPermissions").await;
    p.ok(json!({"action": "agentRestore", "id": "base", "version": plan.version, "basedOn": bypass.version}))
        .await;
    let restored = ax_policy::get_agent(pool, root, "base")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        restored.frontmatter.properties.get("permissionMode"),
        Some(&json!("plan")),
        "{:?}",
        restored.frontmatter.properties
    );
}

/// Review 08-6: a copy of a project agent keeps the keys the orchestrator
/// does not know (here Claude Code's `permissionMode`), as a restore does.
#[tokio::test]
async fn a_clone_keeps_the_keys_the_orchestrator_does_not_know() {
    let p = Project::new().await;
    p.ok(json!({"action": "agentSave", "body": {"id": "base", "name": "base"}}))
        .await;
    let pool = p.db.pool();
    let root = p.dir.path();
    let agent = ax_policy::get_agent(pool, root, "base")
        .await
        .unwrap()
        .unwrap();
    let mut frontmatter = agent.frontmatter;
    frontmatter
        .properties
        .insert("permissionMode".into(), json!("plan"));
    ax_policy::save_agent(pool, root, frontmatter, &agent.body)
        .await
        .unwrap();
    p.ok(json!({"action": "agentClone", "id": "base", "newId": "base-copy"}))
        .await;
    let copy = ax_policy::get_agent(pool, root, "base-copy")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        copy.frontmatter.properties.get("permissionMode"),
        Some(&json!("plan")),
        "{:?}",
        copy.frontmatter.properties
    );
    assert!(!copy.frontmatter.enabled);
}
