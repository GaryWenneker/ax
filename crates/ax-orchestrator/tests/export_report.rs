//! SPEC-06 slice 06-E, scenario 7: an export names every property of the
//! agent that the vendor file cannot hold. Nothing is dropped silently.

use ax_orchestrator::vendor;
use ax_orchestrator::{AgentDefinition, Registry, Scope};
use serde_json::{json, Value};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions};
use std::collections::BTreeSet;
use std::path::Path;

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

/// Every property of an agent definition, each set.
fn full() -> Value {
    json!({
        "id": "full", "name": "Full Agent", "description": "Does all of it.",
        "kind": "template", "parent": "base", "instructions": "Be thorough.",
        "vendor": "claude", "model": "m",
        "fallbacks": [{ "vendor": "codex", "model": "m" }],
        "tools": { "allow": ["read"], "deny": ["rm"] },
        "skills": ["s"], "rules": ["r"], "specs": ["sp"], "plans": ["p"],
        "memory": { "tags": ["t"] },
        "permissions": { "filesystem": "read" },
        "budget": { "maxTurns": 3, "maxCostUsd": 1.0 },
        "executionPolicy": { "requiresApproval": true },
        "vendorOverrides": { "claude": { "model": "d" }, "codex": { "model": "x" } },
        "metadata": { "tags": ["a"] },
        "listMode": { "skills": "append" },
        "grants": { "network": "unenforced-accepted" },
        "context": { "maxTokens": 2000 }
    })
}

/// What the Claude Code file holds: the id as `name`, the description, the
/// body, the model, the tool allow list and `maxTurns`. Its place
/// (`.claude/agents/`) is the vendor.
const HELD: [&str; 5] = ["id", "description", "instructions", "vendor", "model"];

/// The report's name for a definition property that the file holds only in
/// part, or under another name.
fn reported_as(property: &str) -> &str {
    match property {
        "memory" => "memorySelectors",
        "tools" => "tools.deny",
        other => other,
    }
}

#[tokio::test]
async fn an_export_to_claude_code_reports_every_property_the_file_cannot_hold() {
    let dir = tempfile::tempdir().unwrap();
    let project = connect(&dir.path().join("ax.db")).await;
    // The policy items the agent references, as in tests/registry.rs.
    for statement in [
        "CREATE TABLE policy_skills (name TEXT PRIMARY KEY)",
        "CREATE TABLE policy_rules (id TEXT PRIMARY KEY)",
        "CREATE TABLE specs (id TEXT PRIMARY KEY)",
        "CREATE TABLE plans (id TEXT PRIMARY KEY)",
        "INSERT INTO policy_skills VALUES ('x'), ('s')",
        "INSERT INTO policy_rules VALUES ('r')",
        "INSERT INTO specs VALUES ('sp')",
        "INSERT INTO plans VALUES ('p')",
    ] {
        sqlx::query(statement).execute(&project).await.unwrap();
    }
    let registry = Registry::new(connect(&dir.path().join("global.db")).await, Some(project))
        .with_module(std::sync::Arc::new(ax_orchestrator::ModuleStatus::on()));
    let base: AgentDefinition = serde_json::from_value(json!({
        "id": "base", "name": "Base", "skills": ["x"],
        "permissions": { "filesystem": "write", "network": "any" } }))
    .unwrap();
    registry.create(Scope::Project, base, "gary").await.unwrap();
    let definition: AgentDefinition = serde_json::from_value(full()).unwrap();
    // Every property is set: the definition serializes back to all of them.
    let properties: BTreeSet<String> = serde_json::to_value(&definition)
        .unwrap()
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    let written: BTreeSet<String> = full().as_object().unwrap().keys().cloned().collect();
    assert_eq!(properties, written);
    registry
        .create(Scope::Project, definition, "gary")
        .await
        .unwrap();

    let resolved = registry.resolve("full", Some("claude")).await.unwrap();
    let file = vendor::adapter("claude")
        .unwrap()
        .export(&resolved)
        .unwrap();
    let report: BTreeSet<&str> = file
        .report
        .dropped
        .iter()
        .map(|d| d.field.as_str())
        .collect();

    for property in &properties {
        if HELD.contains(&property.as_str()) {
            assert!(!report.contains(property.as_str()), "{property} is held");
        } else {
            assert!(
                report.contains(reported_as(property)),
                "{property} is neither held nor reported: {report:?}"
            );
        }
    }
    // Nothing is reported that is not a property.
    let known: BTreeSet<&str> = properties.iter().map(|p| reported_as(p)).collect();
    for field in &report {
        assert!(known.contains(field), "{field} is not a property");
    }
    let memory = file
        .report
        .dropped
        .iter()
        .find(|d| d.field == "memorySelectors")
        .unwrap();
    assert_eq!(memory.reason, "not representable");
    // Only the other vendor's override is dropped; Claude's is in the file.
    let overrides = file
        .report
        .dropped
        .iter()
        .find(|d| d.field == "vendorOverrides")
        .unwrap();
    assert!(overrides.reason.contains("codex") && !overrides.reason.contains("claude,"));
    assert!(file.content.contains("model: d"), "{}", file.content);

    // Review round 1, finding 5: an agent of another vendor exported to
    // Claude Code says that its vendor is not kept.
    let other: AgentDefinition = serde_json::from_value(json!({
        "id": "other", "name": "other", "description": "Other.",
        "instructions": "Do it.", "vendor": "codex" }))
    .unwrap();
    registry
        .create(Scope::Project, other, "gary")
        .await
        .unwrap();
    let resolved = registry.resolve("other", Some("claude")).await.unwrap();
    let file = vendor::adapter("claude")
        .unwrap()
        .export(&resolved)
        .unwrap();
    let fields: Vec<&str> = file
        .report
        .dropped
        .iter()
        .map(|d| d.field.as_str())
        .collect();
    assert_eq!(fields, ["vendor"], "{:?}", file.report.dropped);
    assert!(file.report.dropped[0].reason.contains("codex"));

    // An agent with nothing beyond what the file holds reports nothing.
    let plain: AgentDefinition = serde_json::from_value(json!({
        "id": "plain", "name": "plain", "description": "Plain.",
        "instructions": "Do it.", "vendor": "claude", "model": "m" }))
    .unwrap();
    registry
        .create(Scope::Project, plain, "gary")
        .await
        .unwrap();
    let resolved = registry.resolve("plain", Some("claude")).await.unwrap();
    let file = vendor::adapter("claude")
        .unwrap()
        .export(&resolved)
        .unwrap();
    assert_eq!(file.report.dropped, vec![], "{:?}", file.report.dropped);
}

/// SPEC-11 U4 (AOO-11-06): the export report names the per-run cost cap as
/// `cost cap (post-hoc)`, as `unenforced()` and the agent preview do: the
/// report lists it under `unenforced`, and the reason for the budget that
/// the file does not hold says that the cap is checked after the run. An
/// agent without a cost cap is not said to have one.
#[tokio::test]
async fn the_export_report_names_the_cost_cap_as_post_hoc() {
    let dir = tempfile::tempdir().unwrap();
    let project = connect(&dir.path().join("ax.db")).await;
    let registry = Registry::new(connect(&dir.path().join("global.db")).await, Some(project))
        .with_module(std::sync::Arc::new(ax_orchestrator::ModuleStatus::on()));
    for body in [
        json!({ "id": "capped", "name": "capped", "description": "Capped.",
                "instructions": "Do it.", "vendor": "claude",
                "budget": { "maxTurns": 3, "maxCostUsd": 2.5 } }),
        json!({ "id": "turns", "name": "turns", "description": "Turns.",
                "instructions": "Do it.", "vendor": "claude",
                "budget": { "maxTurns": 3, "maxDurationSecs": 60 } }),
    ] {
        let definition: AgentDefinition = serde_json::from_value(body).unwrap();
        registry
            .create(Scope::Project, definition, "tester")
            .await
            .unwrap();
    }
    let export = |id: &'static str| {
        let registry = registry.clone();
        async move {
            let resolved = registry.resolve(id, Some("claude")).await.unwrap();
            let file = vendor::adapter("claude")
                .unwrap()
                .export(&resolved)
                .unwrap();
            serde_json::to_value(&file.report).unwrap()
        }
    };
    let capped = export("capped").await;
    assert_eq!(
        capped["unenforced"],
        json!([ax_orchestrator::exec::POST_HOC_COST_CAP]),
        "{capped}"
    );
    let budget = capped["dropped"]
        .as_array()
        .unwrap()
        .iter()
        .find(|dropped| dropped["field"] == "budget")
        .unwrap_or_else(|| panic!("{capped}"));
    assert!(
        budget["reason"]
            .as_str()
            .unwrap()
            .contains("cost cap (post-hoc): checked after the run against the reported cost"),
        "{budget}"
    );
    let turns = export("turns").await;
    assert_eq!(turns["unenforced"], json!([]), "{turns}");
    assert!(!turns.to_string().contains("post-hoc"), "{turns}");
}
