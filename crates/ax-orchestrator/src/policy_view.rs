//! Policy agents as the one definition store (SPEC-04 R1, R2).
//!
//! A project agent is a policy agent: the file `.agents/agents/<id>.md` and
//! its `policy_agents` row, written by `ax-policy`. The orchestrator reads that
//! row and maps its frontmatter to the canonical [`AgentDefinition`]. The
//! policy `name` is the agent id.

use crate::error::{Error, Result};
use crate::model::{canonical_json, content_hash, parse_definition, AgentDefinition, Scope};
use crate::store::AgentRecord;
use serde_json::{json, Map, Value};
use sqlx::{Row, SqlitePool};

/// The frontmatter keys the orchestrator reads beyond the ones policy knows
/// (`name`, `description`, `model`, `tools`, `maxTurns`). They are stored as
/// policy properties and are never exported to a vendor file (SPEC-04 R9).
pub const ORCHESTRATION_KEYS: &[&str] = &[
    "displayName",
    "kind",
    "parent",
    "overrides",
    "vendor",
    "fallbacks",
    "budget",
    "permissions",
    "executionPolicy",
    "skills",
    "rules",
    "specs",
    "plans",
    "memory",
    "vendorOverrides",
    "listMode",
    "tags",
    "owner",
    "extra",
    "importedFrom",
    "disallowedTools",
    "grants",
    "context",
];

/// Keys passed to the definition as they are written.
const PASS_THROUGH: &[&str] = &[
    "kind",
    "parent",
    "vendor",
    "fallbacks",
    "permissions",
    "executionPolicy",
    "skills",
    "rules",
    "specs",
    "plans",
    "memory",
    "vendorOverrides",
    "listMode",
    "grants",
    "context",
];

/// One `policy_agents` row, as far as the orchestrator reads it.
#[derive(Debug, Clone, Default)]
pub struct PolicyRow {
    pub name: String,
    pub description: String,
    pub model: Option<String>,
    /// The `tools` column: the JSON of what was written (text or a list).
    pub tools: Option<String>,
    pub max_turns: Option<i64>,
    pub body: String,
    pub enabled: bool,
    pub status: String,
    /// The JSON object of every other frontmatter key.
    pub properties: String,
    pub version: i64,
    pub updated_at: i64,
}

/// A tool list as written: `Read, Grep` or `[Read, Grep]`.
fn tool_names(value: &Value) -> Option<Vec<String>> {
    let names: Vec<String> = match value {
        Value::String(text) => text
            .split(',')
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_string)
            .collect(),
        Value::Array(items) => items
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_string)
            .collect(),
        _ => return None,
    };
    Some(names)
}

/// The canonical definition of a policy agent. An orchestration key with a
/// wrong shape is an error that names the agent and the key.
pub fn definition_from_policy(row: &PolicyRow) -> Result<AgentDefinition> {
    let invalid = |what: String| Error::Invalid(format!("policy agent {}: {what}", row.name));
    let properties: Map<String, Value> = if row.properties.trim().is_empty() {
        Map::new()
    } else {
        serde_json::from_str(&row.properties).map_err(|e| invalid(format!("properties: {e}")))?
    };
    let mut out = Map::new();
    out.insert("id".into(), json!(row.name));
    let name = match properties.get("displayName") {
        None | Some(Value::Null) => row.name.clone(),
        Some(Value::String(text)) if !text.trim().is_empty() => text.clone(),
        Some(_) => return Err(invalid("displayName must be text".into())),
    };
    out.insert("name".into(), json!(name));
    out.insert("description".into(), json!(row.description));
    if !row.body.trim().is_empty() {
        out.insert("instructions".into(), json!(row.body.trim()));
    }
    if let Some(model) = row.model.as_deref().filter(|m| !m.trim().is_empty()) {
        out.insert("model".into(), json!(model));
    }
    let mut tools = Map::new();
    if let Some(written) = &row.tools {
        let value: Value = serde_json::from_str(written).unwrap_or(Value::String(written.clone()));
        let names =
            tool_names(&value).ok_or_else(|| invalid("tools must be text or a list".into()))?;
        tools.insert("allow".into(), json!(names));
    }
    if let Some(deny) = properties.get("disallowedTools").filter(|v| !v.is_null()) {
        let names = tool_names(deny)
            .ok_or_else(|| invalid("disallowedTools must be text or a list".into()))?;
        tools.insert("deny".into(), json!(names));
    }
    if !tools.is_empty() {
        out.insert("tools".into(), Value::Object(tools));
    }
    let mut budget = match properties.get("budget") {
        None | Some(Value::Null) => Map::new(),
        Some(Value::Object(map)) => map.clone(),
        Some(_) => return Err(invalid("budget must be a map".into())),
    };
    if let Some(turns) = row.max_turns {
        budget.insert("maxTurns".into(), json!(turns));
    }
    if !budget.is_empty() {
        out.insert("budget".into(), Value::Object(budget));
    }
    for key in PASS_THROUGH {
        if let Some(value) = properties.get(*key).filter(|v| !v.is_null()) {
            // `memory` as text is Claude Code's own key, not a selector.
            if *key == "memory" && value.is_string() {
                continue;
            }
            out.insert((*key).into(), value.clone());
        }
    }
    let mut metadata = Map::new();
    for key in ["tags", "owner", "extra"] {
        if let Some(value) = properties.get(key).filter(|v| !v.is_null()) {
            metadata.insert(key.into(), value.clone());
        }
    }
    if !metadata.is_empty() {
        out.insert("metadata".into(), Value::Object(metadata));
    }
    let text = serde_json::to_string(&Value::Object(out)).map_err(|e| invalid(e.to_string()))?;
    parse_definition(&text).map_err(|error| match error {
        Error::Invalid(why) => invalid(why),
        other => other,
    })
}

/// The policy frontmatter (as one JSON object) and body of a definition: the
/// inverse of [`definition_from_policy`]. `enabled` is the stored switch.
pub fn policy_from_definition(
    definition: &AgentDefinition,
    enabled: bool,
) -> Result<(Value, String)> {
    let full = serde_json::to_value(definition).map_err(|e| Error::Invalid(e.to_string()))?;
    let full = full.as_object().cloned().unwrap_or_default();
    let mut out = Map::new();
    out.insert("name".into(), json!(definition.id));
    // Policy requires a description; the display name stands in for none.
    let description = if definition.description.trim().is_empty() {
        definition.name.clone()
    } else {
        definition.description.clone()
    };
    out.insert("description".into(), json!(description));
    if definition.name != definition.id {
        out.insert("displayName".into(), json!(definition.name));
    }
    if let Some(model) = &definition.model {
        out.insert("model".into(), json!(model));
    }
    if let Some(tools) = &definition.tools {
        if let Some(allow) = &tools.allow {
            out.insert("tools".into(), json!(allow));
        }
        if let Some(deny) = &tools.deny {
            out.insert("disallowedTools".into(), json!(deny));
        }
    }
    if let Some(Value::Object(mut budget)) = full.get("budget").cloned() {
        // A set turn limit is the policy `maxTurns`; a cleared one stays in
        // the budget map, where only the orchestrator reads it.
        if let Some(turns) = budget.get("maxTurns").and_then(Value::as_u64) {
            out.insert("maxTurns".into(), json!(turns));
            budget.remove("maxTurns");
        }
        if !budget.is_empty() {
            out.insert("budget".into(), Value::Object(budget));
        }
    }
    for key in PASS_THROUGH {
        if *key == "kind" && definition.kind == crate::model::AgentKind::Agent {
            continue;
        }
        if let Some(value) = full.get(*key) {
            out.insert((*key).into(), value.clone());
        }
    }
    if !definition.metadata.tags.is_empty() {
        out.insert("tags".into(), json!(definition.metadata.tags));
    }
    if let Some(owner) = &definition.metadata.owner {
        out.insert("owner".into(), json!(owner));
    }
    if !definition.metadata.extra.is_empty() {
        out.insert("extra".into(), json!(definition.metadata.extra));
    }
    out.insert("enabled".into(), json!(enabled));
    Ok((
        Value::Object(out),
        definition.instructions.clone().unwrap_or_default(),
    ))
}

/// Writes definitions to the one store: the host gives the registry a writer
/// over `ax-policy` (SPEC-04 R1). The orchestrator never writes policy rows
/// itself.
/// One revision of a policy agent, as its writer reads it back.
#[derive(Debug, Clone)]
pub struct PolicyRevision {
    pub version: i64,
    pub source: String,
    pub created_at: i64,
    pub row: PolicyRow,
}

pub trait DefinitionWriter: Send + Sync + std::fmt::Debug {
    /// Create or replace the agent.
    ///
    /// - `enabled`: the switch to write; `None` keeps the stored one.
    /// - `based_on`: the version the caller read (0 for a new agent). The
    ///   writer checks it under its lock and returns [`Error::Conflict`] when
    ///   the agent has moved on.
    fn save<'a>(
        &'a self,
        definition: &'a AgentDefinition,
        enabled: Option<bool>,
        based_on: Option<i64>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<()>> + Send + 'a>>;
    /// Create `definition` as a new, disabled agent (based on 0, as a create
    /// is) that keeps the keys the orchestrator does not know from the file
    /// of the agent `keys_from` (a copy, review 08-6).
    fn save_copy<'a>(
        &'a self,
        definition: &'a AgentDefinition,
        keys_from: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<()>> + Send + 'a>>;
    /// Every numbered revision of the agent, oldest first.
    fn revisions<'a>(
        &'a self,
        id: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Vec<PolicyRevision>>> + Send + 'a>>;
    /// Write revision `version` again as it was stored, unknown keys
    /// included; only the stored switch and review status stay. `based_on`
    /// is checked like [`DefinitionWriter::save`] checks it.
    fn restore<'a>(
        &'a self,
        id: &'a str,
        version: i64,
        based_on: i64,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<()>> + Send + 'a>>;
    /// Switch the agent on or off.
    fn set_enabled<'a>(
        &'a self,
        id: &'a str,
        enabled: bool,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<()>> + Send + 'a>>;
    /// Write this project's override of the global agent `id`: a policy file
    /// with `overrides: global` that holds only the patch (SPEC-04 R4).
    fn save_override<'a>(
        &'a self,
        id: &'a str,
        patch: &'a crate::model::Patch,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<()>> + Send + 'a>>;
    /// Remove the agent, its policy file and the vendor file Ax owns.
    fn delete<'a>(
        &'a self,
        id: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<()>> + Send + 'a>>;
}

/// `definition` as policy stores it and reads it back. Policy fills an empty
/// description from the display name and keeps the instructions trimmed, so
/// two definitions hold the same agent exactly when their stored forms are
/// equal.
pub fn as_stored(definition: &AgentDefinition) -> Result<AgentDefinition> {
    let (frontmatter, body) = policy_from_definition(definition, true)?;
    let map = frontmatter.as_object().cloned().unwrap_or_default();
    let text = |key: &str| map.get(key).and_then(Value::as_str).map(str::to_string);
    let properties: Map<String, Value> = map
        .iter()
        .filter(|(key, _)| {
            ![
                "name",
                "description",
                "model",
                "tools",
                "maxTurns",
                "enabled",
            ]
            .contains(&key.as_str())
        })
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    definition_from_policy(&PolicyRow {
        name: definition.id.clone(),
        description: text("description").unwrap_or_default(),
        model: text("model"),
        tools: map.get("tools").map(Value::to_string),
        max_turns: map.get("maxTurns").and_then(Value::as_i64),
        body,
        enabled: true,
        status: "approved".into(),
        properties: Value::Object(properties).to_string(),
        version: 1,
        updated_at: 0,
    })
}

/// Whether a policy row is this project's override of a global agent.
pub fn is_override(row: &PolicyRow) -> bool {
    serde_json::from_str::<Map<String, Value>>(&row.properties)
        .ok()
        .and_then(|map| map.get("overrides").cloned())
        == Some(json!("global"))
}

/// The policy frontmatter and body of this project's override of the global
/// agent `id`. It is never exported: a patch is not an agent.
pub fn policy_from_override(id: &str, patch: &crate::model::Patch) -> Result<(Value, String)> {
    let mut value = serde_json::to_value(patch).map_err(|e| Error::Invalid(e.to_string()))?;
    let map = value.as_object_mut().expect("a patch is an object");
    map.insert("id".into(), json!(id));
    map.insert("name".into(), json!(id));
    map.insert(
        "description".into(),
        json!(format!("This project's override of the global agent {id}")),
    );
    let definition = parse_definition(&value.to_string())?;
    let (mut frontmatter, body) = policy_from_definition(&definition, false)?;
    let out = frontmatter.as_object_mut().expect("an object");
    out.insert("overrides".into(), json!("global"));
    out.remove("displayName");
    Ok((frontmatter, body))
}

/// The keys of `definition` that an override of a global agent cannot hold:
/// a patch has no place for them, so they come from the global agent.
pub fn override_dropped_keys(definition: &AgentDefinition) -> Vec<&'static str> {
    let mut dropped = Vec::new();
    if definition.kind != crate::model::AgentKind::default() {
        dropped.push("kind");
    }
    if definition.parent.is_some() {
        dropped.push("parent");
    }
    if definition.context.is_some() {
        dropped.push("context");
    }
    if !definition.grants.is_empty() {
        dropped.push("grants");
    }
    if !definition.vendor_overrides.is_empty() {
        dropped.push("vendorOverrides");
    }
    // Named by the keys a policy file holds (review 08-7).
    if !definition.metadata.tags.is_empty() {
        dropped.push("tags");
    }
    if definition.metadata.owner.is_some() {
        dropped.push("owner");
    }
    if !definition.metadata.extra.is_empty() {
        dropped.push("extra");
    }
    // A display name is read into `name`, which a patch does not hold.
    if definition.name != definition.id {
        dropped.push("displayName");
    }
    dropped
}

/// The refusal of an override that holds `dropped` keys.
pub fn override_dropped_error(dropped: &[&str]) -> Error {
    Error::Invalid(format!(
        "an override of a global agent cannot set {}: they come from the global agent (change it with ax agent update --global)",
        dropped.join(", ")
    ))
}

/// The patch a policy override row holds. A row with a key the patch cannot
/// hold is refused by name instead of read without it.
pub fn override_from_policy(row: &PolicyRow) -> Result<crate::model::Patch> {
    let definition = definition_from_policy(row)?;
    let dropped = override_dropped_keys(&definition);
    if !dropped.is_empty() {
        return Err(override_dropped_error(&dropped));
    }
    Ok(definition.patch())
}

/// The stored state of a policy agent as a registry record. It runs only
/// when it is enabled **and** approved.
pub fn record_from_policy(row: &PolicyRow) -> Result<AgentRecord> {
    let definition = definition_from_policy(row)?;
    let hash = content_hash(&canonical_json(&definition)?);
    Ok(AgentRecord {
        scope: Scope::Project,
        definition,
        version: row.version.max(1),
        content_hash: hash,
        based_on: None,
        source: "policy".into(),
        actor: String::new(),
        created_at: row.updated_at,
        enabled: row.enabled && row.status == "approved",
        archived: false,
        cloned_from: None,
    })
}

async fn has_column(pool: &SqlitePool, table: &str, column: &str) -> Result<bool> {
    let found: Option<i64> =
        sqlx::query_scalar("SELECT 1 FROM pragma_table_info(?1) WHERE name = ?2")
            .bind(table)
            .bind(column)
            .fetch_optional(pool)
            .await?;
    Ok(found.is_some())
}

/// Every policy agent of a project store, each mapped or with the reason it
/// cannot be. Nothing when the store has no policy agents table.
pub async fn load_rows(pool: &SqlitePool) -> Result<Vec<PolicyRow>> {
    if !has_column(pool, "policy_agents", "name").await? {
        return Ok(Vec::new());
    }
    let sql = if has_column(pool, "policy_agents", "version").await? {
        "SELECT name, description, model, tools, max_turns, body, enabled, status, properties,
                version, updated_at FROM policy_agents ORDER BY name"
    } else {
        "SELECT name, description, model, tools, max_turns, body, enabled, status, properties,
                1 AS version, updated_at FROM policy_agents ORDER BY name"
    };
    sqlx::query(sql)
        .fetch_all(pool)
        .await?
        .iter()
        .map(|row| {
            Ok(PolicyRow {
                name: row.try_get("name")?,
                description: row.try_get("description")?,
                model: row.try_get("model")?,
                tools: row.try_get("tools")?,
                max_turns: row.try_get("max_turns")?,
                body: row.try_get("body")?,
                enabled: row.try_get::<i64, _>("enabled")? != 0,
                status: row.try_get("status")?,
                properties: row.try_get("properties")?,
                version: row.try_get("version")?,
                updated_at: row.try_get("updated_at")?,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AgentKind, Filesystem};

    fn row(properties: Value) -> PolicyRow {
        PolicyRow {
            name: "reviewer".into(),
            description: "Reviews diffs".into(),
            model: Some("sonnet".into()),
            tools: Some(json!("Read, Grep").to_string()),
            max_turns: Some(12),
            body: "Review the diff.\n".into(),
            enabled: true,
            status: "approved".into(),
            properties: properties.to_string(),
            version: 3,
            updated_at: 7,
        }
    }

    #[test]
    fn a_plain_policy_agent_maps_to_a_definition() {
        let d = definition_from_policy(&row(json!({}))).unwrap();
        assert_eq!(d.id, "reviewer");
        assert_eq!(d.name, "reviewer");
        assert_eq!(d.instructions.as_deref(), Some("Review the diff."));
        assert_eq!(d.model.as_deref(), Some("sonnet"));
        let allow = d.tools.unwrap().allow.unwrap();
        assert!(allow.contains("Read") && allow.contains("Grep"));
        assert_eq!(d.budget.unwrap().max_turns, Some(Some(12)));
        assert_eq!(d.kind, AgentKind::Agent);
    }

    #[test]
    fn orchestration_keys_map_to_their_fields() {
        let d = definition_from_policy(&row(json!({
            "displayName": "Reviewer",
            "kind": "template",
            "parent": "base",
            "vendor": "claude-code",
            "disallowedTools": ["Bash"],
            "budget": {"maxCostUsd": 1.5},
            "permissions": {"filesystem": "read"},
            "executionPolicy": {"timeoutSecs": 60},
            "skills": ["tdd"],
            "tags": ["quality"],
            "owner": "team",
            "vendorOverrides": {"claude-code": {"model": "opus"}},
            "someoneElsesKey": 1
        })))
        .unwrap();
        assert_eq!(d.name, "Reviewer");
        assert_eq!(d.kind, AgentKind::Template);
        assert_eq!(d.parent.as_deref(), Some("base"));
        assert_eq!(d.vendor.as_deref(), Some("claude-code"));
        assert!(d
            .tools
            .as_ref()
            .unwrap()
            .deny
            .as_ref()
            .unwrap()
            .contains("Bash"));
        let budget = d.budget.unwrap();
        assert_eq!(budget.max_turns, Some(Some(12)));
        assert_eq!(budget.max_cost_usd, Some(Some(1.5)));
        assert_eq!(d.permissions.unwrap().filesystem, Some(Filesystem::Read));
        assert_eq!(d.skills, Some(vec!["tdd".to_string()]));
        assert_eq!(d.metadata.tags, vec!["quality".to_string()]);
        assert_eq!(
            d.vendor_overrides["claude-code"].model.as_deref(),
            Some("opus")
        );
    }

    #[test]
    fn a_definition_survives_the_round_trip_through_policy() {
        let original = definition_from_policy(&row(json!({
            "displayName": "Reviewer", "parent": "base", "vendor": "claude-code",
            "disallowedTools": ["Bash"], "budget": {"maxCostUsd": 1.5, "maxTurns": null},
            "permissions": {"filesystem": "read", "network": {"allowlist": ["a.example"]}},
            "executionPolicy": {"timeoutSecs": 60}, "skills": ["tdd"], "tags": ["q"],
            "owner": "team", "extra": {"k": "v"}, "listMode": {"skills": "append"},
            "vendorOverrides": {"claude-code": {"model": "opus"}}
        })))
        .unwrap();
        assert_eq!(round_trip(&original), original);
    }

    /// The definition read back after writing it as policy frontmatter and body.
    fn round_trip(original: &AgentDefinition) -> AgentDefinition {
        as_stored(original).unwrap()
    }

    mod property {
        use super::*;
        use proptest::prelude::*;

        fn maybe(value: Value) -> impl Strategy<Value = Option<Value>> {
            prop_oneof![Just(None), Just(Some(value))]
        }

        prop_compose! {
            fn frontmatter()(
                display in maybe(json!("Shown name")),
                kind in maybe(json!("template")),
                parent in maybe(json!("base")),
                vendor in maybe(json!("claude-code")),
                fallbacks in maybe(json!([{"vendor": "codex", "model": "o4"}])),
                deny in maybe(json!(["Bash", "Write"])),
                max_cost in maybe(json!(2.5)),
                max_tokens in maybe(json!(1000)),
                duration in maybe(json!(600)),
                filesystem in prop_oneof![Just(None), Just(Some("read")), Just(Some("write"))],
                network in maybe(json!({"allowlist": ["a.example", "b.example"]})),
                commit in maybe(json!(true)),
                timeout in maybe(json!(90)),
                retries in maybe(json!(2)),
                skills in maybe(json!(["tdd", "review"])),
                rules in maybe(json!(["english-only"])),
                specs in maybe(json!(["SPEC-04"])),
                plans in maybe(json!(["aoo-plan-04"])),
                memory in maybe(json!({"tags": ["aoo"], "maxItems": 5})),
                tags in maybe(json!(["quality"])),
                owner in maybe(json!("team")),
                overrides in maybe(json!({"claude-code": {"model": "opus"}})),
                unknown in maybe(json!({"nested": [1, 2]})),
            ) -> Value {
                let mut out = Map::new();
                let mut put = |key: &str, value: Option<Value>| {
                    if let Some(value) = value {
                        out.insert(key.into(), value);
                    }
                };
                put("displayName", display);
                put("kind", kind);
                put("parent", parent);
                put("vendor", vendor);
                put("fallbacks", fallbacks);
                put("disallowedTools", deny);
                let mut budget = Map::new();
                for (key, value) in [("maxCostUsd", max_cost), ("maxOutputTokens", max_tokens),
                                     ("maxDurationSecs", duration)] {
                    if let Some(value) = value { budget.insert(key.into(), value); }
                }
                if !budget.is_empty() { put("budget", Some(Value::Object(budget))); }
                let mut permissions = Map::new();
                if let Some(fs) = filesystem { permissions.insert("filesystem".into(), json!(fs)); }
                if let Some(net) = network { permissions.insert("network".into(), net); }
                if let Some(commit) = commit { permissions.insert("gitCommit".into(), commit); }
                if !permissions.is_empty() { put("permissions", Some(Value::Object(permissions))); }
                let mut policy = Map::new();
                if let Some(t) = timeout { policy.insert("timeoutSecs".into(), t); }
                if let Some(r) = retries { policy.insert("maxRetries".into(), r); }
                if !policy.is_empty() { put("executionPolicy", Some(Value::Object(policy))); }
                put("skills", skills);
                put("rules", rules);
                put("specs", specs);
                put("plans", plans);
                put("memory", memory);
                put("tags", tags);
                put("owner", owner);
                put("vendorOverrides", overrides);
                put("x-unknown", unknown);
                Value::Object(out)
            }
        }

        proptest! {
            #![proptest_config(ProptestConfig::with_cases(512))]

            /// AOO-04-03: every orchestration field, in any combination,
            /// survives the round trip through policy frontmatter.
            #[test]
            fn any_definition_survives_the_round_trip(properties in frontmatter()) {
                let original = definition_from_policy(&row(properties)).unwrap();
                prop_assert_eq!(round_trip(&original), original);
            }
        }
    }

    #[test]
    fn a_wrong_shape_names_the_agent() {
        let error = definition_from_policy(&row(json!({"permissions": {"filesystem": "all"}})))
            .unwrap_err();
        assert!(
            error.to_string().contains("policy agent reviewer"),
            "{error}"
        );
    }

    #[test]
    fn an_agent_runs_only_when_enabled_and_approved() {
        let mut pending = row(json!({}));
        pending.status = "pending".into();
        assert!(!record_from_policy(&pending).unwrap().enabled);
        let record = record_from_policy(&row(json!({}))).unwrap();
        assert!(record.enabled);
        assert_eq!(record.version, 3);
        assert_eq!(record.source, "policy");
    }
}
