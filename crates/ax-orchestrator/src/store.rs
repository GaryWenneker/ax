//! Registry operations over the machine store and, optionally, one project store.

use crate::error::{Error, Result};
use crate::model::{
    canonical_json, content_hash, parse_definition, AgentDefinition, AgentKind, Patch, Scope,
};
use crate::resolve::{self, Layer, LayerKind, LayerRef, ResolvedAgent};
use crate::schema::ensure_schema;
use crate::validate;
use serde::Serialize;
use sqlx::sqlite::SqliteRow;
use sqlx::{Row, SqlitePool};
use std::collections::{BTreeMap, BTreeSet};

/// One stored revision with the state of its agent.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentRecord {
    pub scope: Scope,
    pub definition: AgentDefinition,
    pub version: i64,
    pub content_hash: String,
    pub based_on: Option<i64>,
    pub source: String,
    pub actor: String,
    pub created_at: i64,
    pub enabled: bool,
    pub archived: bool,
    pub cloned_from: Option<String>,
}

/// What an agent can reference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RefKind {
    Parent,
    Skill,
    Rule,
    Spec,
    Plan,
}

impl RefKind {
    /// The name stored in the `ref_kind` column.
    pub fn as_str(self) -> &'static str {
        match self {
            RefKind::Parent => "parent",
            RefKind::Skill => "skill",
            RefKind::Rule => "rule",
            RefKind::Spec => "spec",
            RefKind::Plan => "plan",
        }
    }
}

/// An agent that references something.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Dependent {
    pub scope: Scope,
    pub agent: String,
}

/// The machine store, and the project store when a project is open.
#[derive(Debug, Clone)]
pub struct Registry {
    global: SqlitePool,
    project: Option<SqlitePool>,
    /// Whether the orchestration module allows work; read on every check.
    module: std::sync::Arc<dyn crate::settings::ModuleSource>,
    /// The writer of project definitions: policy (SPEC-04 R1). Without one,
    /// project definitions are written to the orchestrator's own tables, as
    /// before the one registry; only tests and imports open it that way.
    definitions: Option<std::sync::Arc<dyn crate::policy_view::DefinitionWriter>>,
    /// The vendors a runtime exists for. A run of any other vendor is refused
    /// when it is queued (SPEC-05 X5).
    runtimes: std::sync::Arc<std::collections::BTreeSet<String>>,
    /// Who changes definitions through this registry. `None`: found out at
    /// the change (a run, or the owner), SPEC-05 X15.
    identity: Option<crate::gate::Identity>,
}

/// Everything one registry can see: the current revision of every agent and
/// this project's overrides of global agents.
#[derive(Debug, Clone, Default)]
struct View {
    agents: BTreeMap<String, AgentRecord>,
    overrides: BTreeMap<String, (i64, Patch)>,
    /// Policy agents whose frontmatter does not map to a definition, with
    /// the reason. They are left out of every list; asking for one by id
    /// returns the reason.
    problems: BTreeMap<String, Error>,
}

/// How a revision reaches the store.
enum Write<'a> {
    Create { cloned_from: Option<&'a str> },
    Update { based_on: i64 },
}

use crate::runs::now_ms;

fn record(row: &SqliteRow, scope: Scope) -> Result<AgentRecord> {
    let body: String = row.try_get("body")?;
    Ok(AgentRecord {
        scope,
        definition: parse_definition(&body)?,
        version: row.try_get("version")?,
        content_hash: row.try_get("content_hash")?,
        based_on: row.try_get("based_on")?,
        source: row.try_get("source")?,
        actor: row.try_get("actor")?,
        created_at: row.try_get("created_at")?,
        enabled: row.try_get::<i64, _>("enabled")? != 0,
        archived: row.try_get::<Option<i64>, _>("archived_at")?.is_some(),
        cloned_from: row.try_get("cloned_from")?,
    })
}

async fn load(pool: &SqlitePool, scope: Scope) -> Result<Vec<AgentRecord>> {
    // Reading creates nothing: a store without orchestration tables holds no
    // orchestrator agents (policy reads go through here with the module off).
    if !crate::schema::has_tables(pool).await? {
        return Ok(Vec::new());
    }
    ensure_schema(pool).await?;
    sqlx::query(
        "SELECT a.enabled, a.archived_at, a.cloned_from, r.version, r.body, r.content_hash,
                r.based_on, r.source, r.actor, r.created_at
         FROM orch_agents a
         JOIN orch_agent_revisions r ON r.agent_id = a.id AND r.version = a.current_version",
    )
    .fetch_all(pool)
    .await?
    .iter()
    .map(|row| record(row, scope))
    .collect()
}

async fn table_exists(pool: &SqlitePool, table: &str) -> Result<bool> {
    let found: Option<i64> =
        sqlx::query_scalar("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1")
            .bind(table)
            .fetch_optional(pool)
            .await?;
    Ok(found.is_some())
}

/// The layers of one agent for one vendor, lowest first: the parent chain,
/// this project's override of the agent, then each chain member's override
/// for the vendor.
fn layers(view: &View, chain: &[&AgentDefinition], vendor: Option<&str>) -> Vec<Layer> {
    let origin = |kind: LayerKind, definition: &AgentDefinition| {
        let record = &view.agents[&definition.id];
        LayerRef {
            kind,
            scope: record.scope,
            id: definition.id.clone(),
            version: record.version,
        }
    };
    let mut layers: Vec<Layer> = chain
        .iter()
        .map(|definition| Layer {
            origin: origin(LayerKind::Agent, definition),
            patch: definition.patch(),
        })
        .collect();
    let leaf = chain[chain.len() - 1];
    if let Some((version, patch)) = view
        .overrides
        .get(&leaf.id)
        .filter(|_| view.agents[&leaf.id].scope == Scope::Global)
    {
        layers.push(Layer {
            origin: LayerRef {
                kind: LayerKind::ProjectOverride,
                scope: Scope::Project,
                id: leaf.id.clone(),
                version: *version,
            },
            patch: patch.clone(),
        });
    }
    if let Some(vendor) = vendor {
        for definition in chain {
            if let Some(vendor_override) = definition.vendor_overrides.get(vendor) {
                layers.push(Layer {
                    origin: origin(LayerKind::VendorOverride, definition),
                    patch: vendor_override.patch(),
                });
            }
        }
    }
    layers
}

/// The view with `definition` in place of its stored revision, or added.
fn with_draft(view: &mut View, scope: Scope, definition: &AgentDefinition) {
    let base = view.agents.get(&definition.id).cloned();
    view.problems.remove(&definition.id);
    view.agents.insert(
        definition.id.clone(),
        AgentRecord {
            definition: definition.clone(),
            ..base.unwrap_or(AgentRecord {
                scope,
                definition: definition.clone(),
                version: 1,
                content_hash: String::new(),
                based_on: None,
                source: "policy".into(),
                actor: String::new(),
                created_at: 0,
                enabled: false,
                archived: false,
                cloned_from: None,
            })
        },
    );
}

/// One agent of `view` merged for one vendor, with the layers merged.
fn resolve_in(view: &View, id: &str, vendor: Option<&str>) -> Result<(ResolvedAgent, Vec<Layer>)> {
    let record = view
        .agents
        .get(id)
        .ok_or_else(|| Error::not_found("agent", id.to_string()))?;
    let definitions = definitions(view);
    let chain = resolve::chain(&definitions, id)?;
    let layers = layers(view, &chain, vendor);
    let merged = resolve::resolve_layers(&layers).map_err(widens(id))?;
    let definition = &record.definition;
    let agent = ResolvedAgent {
        id: definition.id.clone(),
        name: definition.name.clone(),
        description: definition.description.clone(),
        kind: definition.kind,
        metadata: definition.metadata.clone(),
        grants: definition.grants.clone(),
        context: definition.context.clone().unwrap_or_default(),
        override_vendors: chain
            .iter()
            .flat_map(|agent| agent.vendor_overrides.keys().cloned())
            .collect(),
        list_modes: chain
            .iter()
            .flat_map(|agent| agent.list_mode.keys().cloned())
            .collect(),
        merged,
    };
    Ok((agent, layers))
}

/// The sections of a patch whose fields are named one by one.
const SECTIONS: [&str; 5] = [
    "tools",
    "memory",
    "permissions",
    "budget",
    "executionPolicy",
];

/// Every layer that sets each field, lowest first, by dotted field name
/// (`model`, `permissions.network`). A single value comes from the last
/// layer; a list is merged from all of them as its `listMode` says.
fn origins(layers: &[Layer]) -> BTreeMap<String, Vec<LayerRef>> {
    let mut found: BTreeMap<String, Vec<LayerRef>> = BTreeMap::new();
    for layer in layers {
        let Ok(serde_json::Value::Object(fields)) = serde_json::to_value(&layer.patch) else {
            continue;
        };
        for (key, value) in fields {
            if key == "listMode" {
                continue;
            }
            let names: Vec<String> = match &value {
                serde_json::Value::Object(inner) if SECTIONS.contains(&key.as_str()) => {
                    inner.keys().map(|field| format!("{key}.{field}")).collect()
                }
                _ => vec![key],
            };
            for name in names {
                found.entry(name).or_default().push(layer.origin.clone());
            }
        }
    }
    found
}

/// What the agent editor's preview shows of the agent itself (SPEC-08 U4).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub resolved: ResolvedAgent,
    /// Every layer that sets each field, lowest first.
    pub origins: BTreeMap<String, Vec<LayerRef>>,
}

fn definitions(view: &View) -> BTreeMap<String, AgentDefinition> {
    view.agents
        .iter()
        .map(|(id, record)| (id.clone(), record.definition.clone()))
        .collect()
}

fn widens(agent: &str) -> impl Fn(resolve::Widening) -> Error + '_ {
    move |widening| Error::Widens {
        field: widening.field.to_string(),
        agent: agent.to_string(),
    }
}

/// Merge the layers of one agent for every vendor its chain names, and for
/// no vendor. Any widening is an error that names the agent.
fn check_narrowing(view: &View, chain: &[&AgentDefinition], agent: &str) -> Result<()> {
    let vendors: BTreeSet<&str> = chain
        .iter()
        .flat_map(|definition| definition.vendor_overrides.keys())
        .map(String::as_str)
        .collect();
    for vendor in std::iter::once(None).chain(vendors.into_iter().map(Some)) {
        resolve::resolve_layers(&layers(view, chain, vendor)).map_err(widens(agent))?;
    }
    Ok(())
}

/// Check the changed agent and every agent that inherits from it against a
/// view that already holds the change.
fn check(view: &View, changed: &str) -> Result<()> {
    let definitions = definitions(view);
    let chain = resolve::chain(&definitions, changed)?;
    if view.agents[changed].scope == Scope::Global
        && chain
            .iter()
            .any(|definition| view.agents[&definition.id].scope != Scope::Global)
    {
        return Err(Error::Invalid(
            "the parent chain of a global agent must be global".into(),
        ));
    }
    check_narrowing(view, &chain, changed)?;
    for id in definitions.keys().filter(|id| id.as_str() != changed) {
        match resolve::chain(&definitions, id) {
            Ok(chain) if chain.iter().any(|definition| definition.id == changed) => {
                check_narrowing(view, &chain, id)?;
            }
            Err(error @ Error::ChainTooLong(_)) => return Err(error),
            // Not a descendant, or broken before this change: not this save's concern.
            _ => {}
        }
    }
    Ok(())
}

impl Registry {
    /// A registry over the machine store and, when given, one project store.
    ///
    /// Without [`Registry::with_module`] the module counts as off: nothing that
    /// starts a run is allowed until a caller says where the setting is read.
    pub fn new(global: SqlitePool, project: Option<SqlitePool>) -> Self {
        Self {
            global,
            project,
            module: std::sync::Arc::new(crate::settings::ModuleStatus::off(
                "no module setting was given to this registry",
            )),
            definitions: None,
            runtimes: std::sync::Arc::new(
                crate::exec::RUNTIME_VENDORS
                    .iter()
                    .map(|vendor| vendor.to_string())
                    .collect(),
            ),
            identity: None,
        }
    }

    /// Write project definitions through `writer`: the policy store.
    pub fn with_definitions(
        mut self,
        writer: std::sync::Arc<dyn crate::policy_view::DefinitionWriter>,
    ) -> Self {
        self.definitions = Some(writer);
        self
    }

    /// The policy writer for a project agent, or `None` for the old tables.
    /// A project agent that only the old tables hold is not written once a
    /// writer is attached: it is moved by `ax agent migrate` first (R13).
    fn policy_writer(
        &self,
        scope: Scope,
        current: Option<&AgentRecord>,
    ) -> Result<Option<&std::sync::Arc<dyn crate::policy_view::DefinitionWriter>>> {
        let Some(writer) = &self.definitions else {
            return match current {
                Some(record) if record.source == "policy" => Err(Error::Invalid(format!(
                    "agent {} is a policy agent: save it through policy",
                    record.definition.id
                ))),
                _ => Ok(None),
            };
        };
        match (scope, current) {
            (Scope::Global, _) => Ok(None),
            (Scope::Project, Some(record)) if record.source != "policy" => {
                Err(Error::Invalid(format!(
                    "agent {} is still stored by the orchestrator: run `ax agent migrate` first",
                    record.definition.id
                )))
            }
            (Scope::Project, _) => Ok(Some(writer)),
        }
    }

    /// Validate a definition, its references and every narrowing rule as if
    /// it were saved, without saving it. Policy calls this before it writes
    /// an agent, so both interfaces are held to the same rules (R3).
    pub async fn check_definition(&self, scope: Scope, definition: &AgentDefinition) -> Result<()> {
        validate::definition(definition, scope)?;
        let mut view = self.view().await?;
        if let Some(existing) = view.agents.get(&definition.id) {
            if existing.scope != scope {
                return Err(Error::AlreadyExists {
                    id: definition.id.clone(),
                    scope: existing.scope,
                });
            }
        }
        self.check_references(scope, definition).await?;
        let base = view.agents.get(&definition.id).cloned();
        let none = BTreeMap::new();
        let before = base
            .as_ref()
            .map_or(&none, |record| &record.definition.grants);
        self.check_grants(before, &definition.grants).await?;
        with_draft(&mut view, scope, definition);
        check(&view, &definition.id)
    }

    /// The agents the orchestrator's own project tables hold, current
    /// revision each: what `ax agent migrate` moves into policy (SPEC-04 R12).
    pub async fn stored_project_agents(&self) -> Result<Vec<AgentRecord>> {
        match &self.project {
            Some(project) => load(project, Scope::Project).await,
            None => Ok(Vec::new()),
        }
    }

    /// Every revision of one agent in the orchestrator's project tables,
    /// oldest first.
    pub async fn stored_history(&self, id: &str) -> Result<Vec<AgentRecord>> {
        let Some(project) = &self.project else {
            return Ok(Vec::new());
        };
        if !crate::schema::has_tables(project).await? {
            return Ok(Vec::new());
        }
        sqlx::query(
            "SELECT a.enabled, a.archived_at, a.cloned_from, r.version, r.body, r.content_hash,
                    r.based_on, r.source, r.actor, r.created_at
             FROM orch_agent_revisions r JOIN orch_agents a ON a.id = r.agent_id
             WHERE r.agent_id = ?1 ORDER BY r.version",
        )
        .bind(id)
        .fetch_all(project)
        .await?
        .iter()
        .map(|row| record(row, Scope::Project))
        .collect()
    }

    /// This project's newest override of each global agent in the
    /// orchestrator's tables: `(agent id, version, patch)`.
    pub async fn stored_overrides(&self) -> Result<Vec<(String, i64, Patch)>> {
        let Some(project) = &self.project else {
            return Ok(Vec::new());
        };
        if !crate::schema::has_tables(project).await? {
            return Ok(Vec::new());
        }
        sqlx::query(
            "SELECT o.agent_id, o.version, o.body FROM orch_agent_overrides o
             WHERE o.version = (SELECT MAX(version) FROM orch_agent_overrides
                                WHERE agent_id = o.agent_id)",
        )
        .fetch_all(project)
        .await?
        .iter()
        .map(|row| {
            let body: String = row.try_get("body")?;
            let patch: Patch =
                serde_json::from_str(&body).map_err(|error| Error::Invalid(error.to_string()))?;
            Ok((row.try_get("agent_id")?, row.try_get("version")?, patch))
        })
        .collect()
    }

    /// Check this project's override of the global agent `id` as if it were
    /// saved, without saving it (policy saves an override file through here).
    pub async fn check_override(&self, id: &str, patch: &Patch) -> Result<()> {
        let mut view = self.view().await?;
        match view.agents.get(id) {
            Some(record) if record.scope == Scope::Global => {}
            Some(_) => {
                return Err(Error::Invalid(
                    "only a global agent takes a project override".into(),
                ))
            }
            None => return Err(Error::not_found("agent", id.to_string())),
        }
        validate::patch(patch)?;
        let version = view.overrides.get(id).map_or(1, |(version, _)| version + 1);
        view.overrides
            .insert(id.to_string(), (version, patch.clone()));
        check(&view, id)
    }

    /// What still runs this agent: schedules and event triggers that target
    /// it, and workflows with a node that runs it. Nothing when the module
    /// never created its tables.
    pub async fn usages(&self, id: &str) -> Result<Vec<String>> {
        let Some(project) = &self.project else {
            return Ok(Vec::new());
        };
        if !crate::schema::has_tables(project).await? {
            return Ok(Vec::new());
        }
        let mut found = Vec::new();
        for record in crate::schedule::list(project).await? {
            if record.schedule.agent == id {
                found.push(format!("schedule {}", record.schedule.id));
            }
        }
        for (workflow, _) in crate::workflow::list(project).await? {
            for node in &workflow.nodes {
                if let crate::workflow::NodeKind::Agent { agent, .. } = &node.kind {
                    if agent == id {
                        found.push(format!("workflow {} node {}", workflow.id, node.id));
                    }
                }
            }
        }
        Ok(found)
    }

    /// Read the module state from `source` for every check.
    pub fn with_module(
        mut self,
        source: std::sync::Arc<dyn crate::settings::ModuleSource>,
    ) -> Self {
        self.module = source;
        self
    }

    /// Also accept runs of `vendor`, for a host that executes it with its own
    /// runtime (tests, and executors outside ax).
    /// Changes through this registry are made by `identity` (a remote
    /// credential); without it, the process finds out who it is.
    pub fn with_identity(mut self, identity: crate::gate::Identity) -> Self {
        self.identity = Some(identity);
        self
    }

    /// Who changes definitions through this registry.
    pub async fn identity(&self) -> crate::gate::Identity {
        match &self.identity {
            Some(identity) => identity.clone(),
            None => crate::gate::detect_local(self.project.as_ref()).await,
        }
    }

    /// A save that adds a grant is an operator's (SPEC-05 X15): anyone else
    /// is refused, naming the grants, and the refusal is audited. Removing a
    /// grant narrows and is allowed.
    pub async fn check_grants(
        &self,
        before: &BTreeMap<String, crate::model::Grant>,
        after: &BTreeMap<String, crate::model::Grant>,
    ) -> Result<()> {
        let added: Vec<&str> = after
            .iter()
            .filter(|(key, grant)| before.get(*key) != Some(*grant))
            .map(|(key, _)| key.as_str())
            .collect();
        if added.is_empty() {
            return Ok(());
        }
        let identity = self.identity().await;
        crate::gate::check(
            self.project.as_ref(),
            &identity,
            crate::gate::Operation::ChangeGrant,
        )
        .await
        .map_err(|error| Error::Refused(format!("{error} (grants: {})", added.join(", "))))
    }

    /// Write a change of an agent definition (created, revised, restored,
    /// removed) to the project's audit trail. Without an open project there is
    /// no trail to write to.
    async fn audit_definition(
        &self,
        actor: &str,
        action: &str,
        id: &str,
        detail: &str,
    ) -> Result<()> {
        let Some(pool) = &self.project else {
            return Ok(());
        };
        crate::runs::audit(pool, actor, action, id, detail).await
    }

    /// Write a change of grants to the audit trail (SPEC-05 X15).
    pub async fn audit_grants(
        &self,
        id: &str,
        before: &BTreeMap<String, crate::model::Grant>,
        after: &BTreeMap<String, crate::model::Grant>,
        actor: &str,
    ) -> Result<()> {
        if before == after {
            return Ok(());
        }
        let Some(pool) = &self.project else {
            return Ok(());
        };
        if !crate::schema::has_tables(pool).await? {
            return Ok(());
        }
        let list = |map: &BTreeMap<String, crate::model::Grant>,
                    other: &BTreeMap<String, crate::model::Grant>| {
            map.keys()
                .filter(|key| !other.contains_key(*key))
                .cloned()
                .collect::<Vec<_>>()
                .join(", ")
        };
        let detail = format!(
            "added: {}; removed: {}",
            list(after, before),
            list(before, after)
        );
        crate::runs::audit(pool, actor, "agent.grants", id, &detail).await
    }

    pub fn with_runtime(mut self, vendor: &str) -> Self {
        let mut runtimes = (*self.runtimes).clone();
        runtimes.insert(vendor.to_string());
        self.runtimes = std::sync::Arc::new(runtimes);
        self
    }

    /// Whether a runtime exists for `vendor`.
    pub fn has_runtime(&self, vendor: &str) -> bool {
        self.runtimes.contains(vendor)
    }

    /// The module state now.
    pub fn module(&self) -> crate::settings::ModuleStatus {
        self.module.status()
    }

    /// The module state now, or `Error::Disabled` when it does not allow `access`.
    pub fn require(
        &self,
        access: crate::settings::Access,
    ) -> Result<crate::settings::ModuleStatus> {
        let status = self.module();
        status.require(access)?;
        Ok(status)
    }

    /// The project store, when one is open.
    pub fn project(&self) -> Option<&SqlitePool> {
        self.project.as_ref()
    }

    /// The machine store.
    pub fn global(&self) -> &SqlitePool {
        &self.global
    }

    /// Store a new agent with a source other than `create`, such as `import`.
    pub async fn create_with_source(
        &self,
        scope: Scope,
        definition: AgentDefinition,
        actor: &str,
        source: &str,
    ) -> Result<AgentRecord> {
        self.create_from(scope, definition, actor, source, None, None)
            .await
    }

    fn pool(&self, scope: Scope) -> Result<&SqlitePool> {
        match scope {
            Scope::Global => Ok(&self.global),
            Scope::Project => self
                .project
                .as_ref()
                .ok_or_else(|| Error::Invalid("no project store is open".into())),
        }
    }

    async fn view(&self) -> Result<View> {
        let mut view = View::default();
        let mut records = load(&self.global, Scope::Global).await?;
        if let Some(project) = &self.project {
            // A project agent hides a global one with the same id.
            records.extend(load(project, Scope::Project).await?);
            let rows = if !crate::schema::has_tables(project).await? {
                Vec::new()
            } else {
                sqlx::query(
                    "SELECT o.agent_id, o.version, o.body FROM orch_agent_overrides o
                 WHERE o.version = (SELECT MAX(version) FROM orch_agent_overrides
                                    WHERE agent_id = o.agent_id)",
                )
                .fetch_all(project)
                .await?
            };
            for row in rows {
                let body: String = row.try_get("body")?;
                let patch: Patch = serde_json::from_str(&body)
                    .map_err(|error| Error::Invalid(error.to_string()))?;
                view.overrides
                    .insert(row.try_get("agent_id")?, (row.try_get("version")?, patch));
            }
        }
        for record in records {
            view.agents.insert(record.definition.id.clone(), record);
        }
        if let Some(project) = &self.project {
            // Policy agents are the definitions (SPEC-04 R1): one with the id
            // of a stored orchestrator agent hides it.
            for row in crate::policy_view::load_rows(project).await? {
                let global = view
                    .agents
                    .get(&row.name)
                    .is_some_and(|record| record.scope == Scope::Global);
                if crate::policy_view::is_override(&row) {
                    // This project's override of a global agent (R4).
                    match crate::policy_view::override_from_policy(&row) {
                        Ok(patch) if global => {
                            view.overrides
                                .insert(row.name.clone(), (row.version, patch));
                        }
                        Ok(_) => {
                            view.problems.insert(
                                row.name.clone(),
                                Error::Invalid(format!(
                                    "policy agent {} overrides a global agent that does not exist",
                                    row.name
                                )),
                            );
                        }
                        Err(error) => {
                            view.problems.insert(row.name.clone(), error);
                        }
                    }
                    continue;
                }
                if global {
                    view.problems.insert(
                        row.name.clone(),
                        Error::Invalid(format!(
                            "policy agent {} has the id of a global agent: add `overrides: global` to make it this project's override",
                            row.name
                        )),
                    );
                    continue;
                }
                match crate::policy_view::record_from_policy(&row) {
                    Ok(record) => {
                        view.agents.insert(row.name.clone(), record);
                    }
                    Err(error) => {
                        view.agents.remove(&row.name);
                        view.problems.insert(row.name.clone(), error);
                    }
                }
            }
        }
        Ok(view)
    }

    async fn check_references(&self, scope: Scope, definition: &AgentDefinition) -> Result<()> {
        let pool = self.pool(scope)?;
        let (skills, rules) = match scope {
            Scope::Project => (
                (
                    "policy_skills",
                    "SELECT 1 FROM policy_skills WHERE name = ?1 LIMIT 1",
                ),
                (
                    "policy_rules",
                    "SELECT 1 FROM policy_rules WHERE id = ?1 LIMIT 1",
                ),
            ),
            Scope::Global => (
                (
                    "global_policy_skills",
                    "SELECT 1 FROM global_policy_skills WHERE item_id = ?1 LIMIT 1",
                ),
                (
                    "global_policy_rules",
                    "SELECT 1 FROM global_policy_rules WHERE item_id = ?1 LIMIT 1",
                ),
            ),
        };
        let lookups = [
            (RefKind::Skill, &definition.skills, skills),
            (RefKind::Rule, &definition.rules, rules),
            (
                RefKind::Spec,
                &definition.specs,
                ("specs", "SELECT 1 FROM specs WHERE id = ?1 LIMIT 1"),
            ),
            (
                RefKind::Plan,
                &definition.plans,
                ("plans", "SELECT 1 FROM plans WHERE id = ?1 LIMIT 1"),
            ),
        ];
        for (kind, ids, (table, query)) in lookups {
            for id in ids.iter().flatten() {
                let found = table_exists(pool, table).await?
                    && sqlx::query_scalar::<_, i64>(query)
                        .bind(id)
                        .fetch_optional(pool)
                        .await?
                        .is_some();
                if !found {
                    return Err(Error::MissingReference {
                        kind: kind.as_str().into(),
                        id: id.clone(),
                    });
                }
            }
        }
        Ok(())
    }

    /// Store one revision, its agent row and its references in one transaction.
    async fn write(
        &self,
        scope: Scope,
        definition: &AgentDefinition,
        write: Write<'_>,
        source: &str,
        actor: &str,
    ) -> Result<()> {
        let pool = self.pool(scope)?;
        ensure_schema(pool).await?;
        let body = canonical_json(definition)?;
        let id = definition.id.as_str();
        let now = now_ms();
        let mut tx = crate::schema::begin_write(pool).await?;
        // The agent row is written first, so the transaction starts by taking
        // the write lock and a second writer waits instead of reading stale state.
        let (version, based_on) = match write {
            Write::Create { cloned_from } => {
                sqlx::query(
                    "INSERT INTO orch_agents
                         (id, kind, parent, current_version, cloned_from, created_at, updated_at)
                     VALUES (?1, ?2, ?3, 1, ?4, ?5, ?5)",
                )
                .bind(id)
                .bind(definition.kind.as_str())
                .bind(&definition.parent)
                .bind(cloned_from)
                .bind(now)
                .execute(&mut *tx)
                .await
                .map_err(|error| {
                    if error
                        .as_database_error()
                        .is_some_and(|database| database.is_unique_violation())
                    {
                        Error::AlreadyExists {
                            id: id.to_string(),
                            scope,
                        }
                    } else {
                        error.into()
                    }
                })?;
                (1, None)
            }
            Write::Update { based_on } => {
                let updated = sqlx::query(
                    "UPDATE orch_agents
                     SET current_version = ?1, kind = ?2, parent = ?3, updated_at = ?4
                     WHERE id = ?5 AND current_version = ?6 AND archived_at IS NULL",
                )
                .bind(based_on + 1)
                .bind(definition.kind.as_str())
                .bind(&definition.parent)
                .bind(now)
                .bind(id)
                .bind(based_on)
                .execute(&mut *tx)
                .await?
                .rows_affected();
                if updated == 0 {
                    let current: Option<i64> =
                        sqlx::query_scalar("SELECT current_version FROM orch_agents WHERE id = ?1")
                            .bind(id)
                            .fetch_optional(&mut *tx)
                            .await?;
                    return Err(match current {
                        Some(current) => Error::Conflict { current, based_on },
                        None => Error::not_found("agent", id.to_string()),
                    });
                }
                (based_on + 1, Some(based_on))
            }
        };
        sqlx::query(
            "INSERT INTO orch_agent_revisions
                 (agent_id, version, body, content_hash, based_on, source, actor, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        )
        .bind(id)
        .bind(version)
        .bind(&body)
        .bind(content_hash(&body))
        .bind(based_on)
        .bind(source)
        .bind(actor)
        .bind(now)
        .execute(&mut *tx)
        .await?;
        sqlx::query("DELETE FROM orch_references WHERE owner_kind = 'agent' AND owner_id = ?1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        let lists = [
            (RefKind::Skill, &definition.skills),
            (RefKind::Rule, &definition.rules),
            (RefKind::Spec, &definition.specs),
            (RefKind::Plan, &definition.plans),
        ];
        // Collected first: a lazy iterator with closures cannot be held across an await.
        let references: Vec<(RefKind, &String)> = definition
            .parent
            .iter()
            .map(|parent| (RefKind::Parent, parent))
            .chain(
                lists
                    .iter()
                    .flat_map(|(kind, ids)| ids.iter().flatten().map(|id| (*kind, id))),
            )
            .collect();
        for (kind, reference) in references {
            sqlx::query(
                "INSERT OR IGNORE INTO orch_references (owner_kind, owner_id, ref_kind, ref_id)
                 VALUES ('agent', ?1, ?2, ?3)",
            )
            .bind(id)
            .bind(kind.as_str())
            .bind(reference)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    async fn create_from(
        &self,
        scope: Scope,
        definition: AgentDefinition,
        actor: &str,
        source: &str,
        cloned_from: Option<&str>,
        keys_from: Option<&str>,
    ) -> Result<AgentRecord> {
        self.pool(scope)?;
        validate::definition(&definition, scope)?;
        let mut view = self.view().await?;
        if let Some(existing) = view.agents.get(&definition.id) {
            return Err(Error::AlreadyExists {
                id: definition.id,
                scope: existing.scope,
            });
        }
        self.check_references(scope, &definition).await?;
        let none = BTreeMap::new();
        self.check_grants(&none, &definition.grants).await?;
        let id = definition.id.clone();
        view.agents.insert(
            id.clone(),
            AgentRecord {
                scope,
                definition: definition.clone(),
                version: 1,
                content_hash: String::new(),
                based_on: None,
                source: source.to_string(),
                actor: actor.to_string(),
                created_at: 0,
                enabled: false,
                archived: false,
                cloned_from: None,
            },
        );
        check(&view, &id)?;
        if let Some(writer) = self.policy_writer(scope, None)? {
            // A new agent waits to be switched on, as it always did (R7). A
            // create that lost the race for its id is `exists`, not a
            // conflict over an agent the caller never read (review 08-2).
            let saved = match keys_from {
                Some(keys_from) => writer.save_copy(&definition, keys_from).await,
                None => writer.save(&definition, Some(false), Some(0)).await,
            };
            saved.map_err(|error| match error {
                Error::Conflict { based_on: 0, .. } => Error::AlreadyExists {
                    id: definition.id.clone(),
                    scope,
                },
                error => error,
            })?;
        } else {
            self.write(
                scope,
                &definition,
                Write::Create { cloned_from },
                source,
                actor,
            )
            .await?;
        }
        self.audit_grants(&id, &none, &definition.grants, actor)
            .await?;
        let created = self.get(&id).await?;
        self.audit_definition(
            actor,
            "agent.create",
            &id,
            &format!("version {} ({source})", created.version),
        )
        .await?;
        Ok(created)
    }

    /// Store a new agent at version 1, disabled.
    pub async fn create(
        &self,
        scope: Scope,
        definition: AgentDefinition,
        actor: &str,
    ) -> Result<AgentRecord> {
        self.create_from(scope, definition, actor, "create", None, None)
            .await
    }

    async fn revise(
        &self,
        id: &str,
        definition: AgentDefinition,
        based_on: i64,
        actor: &str,
        source: &str,
        restore_of: Option<i64>,
    ) -> Result<AgentRecord> {
        let mut view = self.view().await?;
        let current = view
            .agents
            .get(id)
            .cloned()
            .ok_or_else(|| Error::not_found("agent", id.to_string()))?;
        if current.archived {
            return Err(Error::Archived(id.to_string()));
        }
        if definition.id != id {
            return Err(Error::Invalid("the id of an agent cannot change".into()));
        }
        validate::definition(&definition, current.scope)?;
        let writer = self.policy_writer(current.scope, Some(&current))?;
        // A policy restore also brings back keys the definition does not
        // hold, so an equal definition is not yet the same file.
        let policy_restore = writer.is_some() && restore_of.is_some();
        // A restore names the version it was asked from: a stale one is a
        // conflict even when it would change nothing (review 08-6).
        if source == "restore" && based_on != current.version {
            return Err(Error::Conflict {
                current: current.version,
                based_on,
            });
        }
        if !policy_restore && content_hash(&canonical_json(&definition)?) == current.content_hash {
            return Ok(current);
        }
        if based_on != current.version {
            return Err(Error::Conflict {
                current: current.version,
                based_on,
            });
        }
        self.check_references(current.scope, &definition).await?;
        self.check_grants(&current.definition.grants, &definition.grants)
            .await?;
        view.agents.insert(
            id.to_string(),
            // Only the body matters to the checks; the version is assigned by the write.
            AgentRecord {
                definition: definition.clone(),
                ..current.clone()
            },
        );
        check(&view, id)?;
        if let Some(writer) = writer {
            match restore_of {
                Some(version) => writer.restore(id, version, based_on).await?,
                // The stored switch stays: `current.enabled` is the run gate,
                // which is also off while the agent waits for review.
                None => writer.save(&definition, None, Some(based_on)).await?,
            }
        } else {
            self.write(
                current.scope,
                &definition,
                Write::Update { based_on },
                source,
                actor,
            )
            .await?;
        }
        self.audit_grants(id, &current.definition.grants, &definition.grants, actor)
            .await?;
        let saved = self.get(id).await?;
        let action = if source == "restore" {
            "agent.restore"
        } else {
            "agent.update"
        };
        let detail = match restore_of {
            Some(version) => format!("version {} (restore of version {version})", saved.version),
            None => format!("version {} (was {})", saved.version, current.version),
        };
        self.audit_definition(actor, action, id, &detail).await?;
        Ok(saved)
    }

    /// Append a revision. `based_on` must be the current version; the same
    /// body as the current revision adds nothing.
    pub async fn save(
        &self,
        id: &str,
        definition: AgentDefinition,
        based_on: i64,
        actor: &str,
    ) -> Result<AgentRecord> {
        self.revise(id, definition, based_on, actor, "edit", None)
            .await
    }

    /// A save as MCP `agentSave` asks it (SPEC-07 U4): `New` creates in the
    /// project (a taken id is refused); `Any` creates when the agent cannot
    /// be read, else saves on the stored version; `Version` saves on that
    /// version, and an agent that cannot be read is a missing reference.
    pub async fn save_expected(
        &self,
        definition: AgentDefinition,
        expect: crate::Expect,
        actor: &str,
    ) -> Result<AgentRecord> {
        use crate::Expect;
        let id = definition.id.clone();
        match (expect, self.get(&id).await) {
            (Expect::New, _) | (Expect::Any, Err(_)) => {
                self.create(Scope::Project, definition, actor).await
            }
            (Expect::Any, Ok(current)) => self.save(&id, definition, current.version, actor).await,
            (Expect::Version(based_on), Ok(_)) => self.save(&id, definition, based_on, actor).await,
            (Expect::Version(_), Err(_)) => Err(Error::MissingReference {
                kind: "agent".into(),
                id,
            }),
        }
    }

    /// A save as `ax agent update` asks it: on `based_on`, or, without one,
    /// on the stored version.
    pub async fn update(
        &self,
        id: &str,
        definition: AgentDefinition,
        based_on: Option<i64>,
        actor: &str,
    ) -> Result<AgentRecord> {
        let based_on = match based_on {
            Some(version) => version,
            None => self.get(id).await?.version,
        };
        self.save(id, definition, based_on, actor).await
    }

    /// [`Registry::set_enabled`], with the change in the project's audit
    /// trail as `action` (MCP `agentEnable` and `agentDisable`).
    pub async fn set_enabled_audited(
        &self,
        id: &str,
        enabled: bool,
        actor: &str,
        action: &str,
    ) -> Result<()> {
        self.set_enabled(id, enabled).await?;
        let pool = self
            .project()
            .ok_or_else(|| Error::Invalid("no project store is open".into()))?;
        crate::runs::audit(pool, actor, action, id, "").await
    }

    /// The current revision of one agent.
    pub async fn get(&self, id: &str) -> Result<AgentRecord> {
        let mut view = self.view().await?;
        if let Some(problem) = view.problems.remove(id) {
            return Err(problem);
        }
        view.agents
            .remove(id)
            .ok_or_else(|| Error::not_found("agent", id.to_string()))
    }

    /// What is stored for `id`: the record the view holds, and the problem a
    /// stored file of that id has. A global agent shadowed by a project file
    /// that conflicts with it has both (review 08-5); an unreadable project
    /// agent has only the problem.
    pub async fn lookup(&self, id: &str) -> Result<(Option<AgentRecord>, Option<Error>)> {
        let mut view = self.view().await?;
        Ok((view.agents.remove(id), view.problems.remove(id)))
    }

    /// Every stored revision of one agent, oldest first.
    pub async fn history(&self, id: &str) -> Result<Vec<AgentRecord>> {
        let current = self.get(id).await?;
        if current.source == "policy" {
            return self.policy_history(&current).await;
        }
        sqlx::query(
            "SELECT a.enabled, a.archived_at, a.cloned_from, r.version, r.body, r.content_hash,
                    r.based_on, r.source, r.actor, r.created_at
             FROM orch_agent_revisions r JOIN orch_agents a ON a.id = r.agent_id
             WHERE r.agent_id = ?1 ORDER BY r.version",
        )
        .bind(id)
        .fetch_all(self.pool(current.scope)?)
        .await?
        .iter()
        .map(|row| record(row, current.scope))
        .collect()
    }

    /// The revisions of a policy agent, from policy (SPEC-04 R6).
    async fn policy_history(&self, current: &AgentRecord) -> Result<Vec<AgentRecord>> {
        let writer = self.definitions.as_ref().ok_or_else(|| {
            Error::Storage("the history of a policy agent needs the policy store".into())
        })?;
        writer
            .revisions(&current.definition.id)
            .await?
            .into_iter()
            .map(|revision| {
                let mut record = crate::policy_view::record_from_policy(&revision.row)?;
                record.version = revision.version;
                record.source = revision.source;
                record.created_at = revision.created_at;
                record.enabled = current.enabled;
                Ok(record)
            })
            .collect()
    }

    /// The agents this registry sees, by id. Archived agents only on request.
    pub async fn list(&self, include_archived: bool) -> Result<Vec<AgentRecord>> {
        Ok(self
            .view()
            .await?
            .agents
            .into_values()
            .filter(|record| include_archived || !record.archived)
            .collect())
    }

    /// Write the body of an earlier version as a new revision.
    pub async fn restore(&self, id: &str, version: i64, actor: &str) -> Result<AgentRecord> {
        self.restore_based_on(id, version, None, actor).await
    }

    /// [`Registry::restore`], refused with a conflict when `based_on` is
    /// given and the agent is at another version (SPEC-08 U10).
    pub async fn restore_based_on(
        &self,
        id: &str,
        version: i64,
        based_on: Option<i64>,
        actor: &str,
    ) -> Result<AgentRecord> {
        let current = self.get(id).await?;
        let based_on = based_on.unwrap_or(current.version);
        if current.source == "policy" {
            let old = self
                .policy_history(&current)
                .await?
                .into_iter()
                .find(|record| record.version == version)
                .ok_or_else(|| Error::not_found("agent", format!("{id}@{version}")))?;
            return self
                .revise(
                    id,
                    old.definition,
                    based_on,
                    actor,
                    "restore",
                    Some(version),
                )
                .await;
        }
        let body: Option<String> = sqlx::query_scalar(
            "SELECT body FROM orch_agent_revisions WHERE agent_id = ?1 AND version = ?2",
        )
        .bind(id)
        .bind(version)
        .fetch_optional(self.pool(current.scope)?)
        .await?;
        let body = body.ok_or_else(|| Error::not_found("agent", format!("{id}@{version}")))?;
        self.revise(
            id,
            parse_definition(&body)?,
            based_on,
            actor,
            "restore",
            None,
        )
        .await
    }

    /// Copy the current revision of `source` to a new, disabled agent.
    pub async fn clone_agent(
        &self,
        source: &str,
        new_id: &str,
        scope: Scope,
        actor: &str,
    ) -> Result<AgentRecord> {
        let original = self.get(source).await?;
        let definition = AgentDefinition {
            id: new_id.to_string(),
            ..original.definition
        };
        let cloned_from = format!("{source}@{}", original.version);
        let mut copy = self
            .create_from(
                scope,
                definition,
                actor,
                "clone",
                Some(&cloned_from),
                // A policy file's keys the orchestrator does not know go along.
                (original.source == "policy").then_some(source),
            )
            .await?;
        // A policy file does not keep where it came from; the answer still
        // names it.
        copy.cloned_from.get_or_insert(cloned_from);
        Ok(copy)
    }

    /// Enabling is refused for a template and for an archived agent.
    pub async fn set_enabled(&self, id: &str, enabled: bool) -> Result<()> {
        let current = self.get(id).await?;
        if enabled && current.archived {
            return Err(Error::Archived(id.to_string()));
        }
        if enabled && current.definition.kind == AgentKind::Template {
            return Err(Error::Invalid("a template cannot be enabled".into()));
        }
        // Switching off is a stop, and a stop is never refused: an agent the
        // old tables still hold is switched off there (R13).
        let stop_in_old_tables = !enabled && current.source != "policy";
        if !stop_in_old_tables {
            if let Some(writer) = self.policy_writer(current.scope, Some(&current))? {
                return writer.set_enabled(id, enabled).await;
            }
        }
        sqlx::query("UPDATE orch_agents SET enabled = ?1, updated_at = ?2 WHERE id = ?3")
            .bind(i64::from(enabled))
            .bind(now_ms())
            .bind(id)
            .execute(self.pool(current.scope)?)
            .await?;
        Ok(())
    }

    /// Archive: disabled, hidden from the default list, still readable.
    pub async fn archive(&self, id: &str) -> Result<()> {
        let current = self.get(id).await?;
        // Archiving stops the agent, so the old tables accept it too (R13).
        if current.source == "policy" {
            if let Some(writer) = self.policy_writer(current.scope, Some(&current))? {
                // A policy agent has no archived state: archiving switches it off.
                return writer.set_enabled(id, false).await;
            }
        }
        sqlx::query(
            "UPDATE orch_agents
             SET enabled = 0, archived_at = COALESCE(archived_at, ?1), updated_at = ?1
             WHERE id = ?2",
        )
        .bind(now_ms())
        .bind(id)
        .execute(self.pool(current.scope)?)
        .await?;
        Ok(())
    }

    /// Unarchive leaves the agent disabled.
    pub async fn unarchive(&self, id: &str) -> Result<()> {
        let current = self.get(id).await?;
        if self.policy_writer(current.scope, Some(&current))?.is_some() {
            return Ok(());
        }
        sqlx::query("UPDATE orch_agents SET archived_at = NULL, updated_at = ?1 WHERE id = ?2")
            .bind(now_ms())
            .bind(id)
            .execute(self.pool(current.scope)?)
            .await?;
        Ok(())
    }

    /// Remove an archived agent that no other agent names as its parent.
    pub async fn delete(&self, id: &str) -> Result<()> {
        let current = self.get(id).await?;
        let actor = self.identity().await.actor("local");
        let detail = format!("version {}", current.version);
        // Nothing may lose the agent it runs (R11).
        let usages = self.usages(id).await?;
        if !usages.is_empty() {
            return Err(Error::Referenced {
                id: id.to_string(),
                dependents: usages,
            });
        }
        if let Some(writer) = self.policy_writer(current.scope, Some(&current))? {
            let children: Vec<String> = definitions(&self.view().await?)
                .into_values()
                .filter(|definition| definition.parent.as_deref() == Some(id))
                .map(|definition| definition.id)
                .collect();
            if !children.is_empty() {
                return Err(Error::Referenced {
                    id: id.to_string(),
                    dependents: children,
                });
            }
            writer.delete(id).await?;
            return self
                .audit_definition(&actor, "agent.delete", id, &detail)
                .await;
        }
        if !current.archived {
            return Err(Error::NotArchived(id.to_string()));
        }
        let dependents = self.dependents(RefKind::Parent, id).await?;
        if !dependents.is_empty() {
            return Err(Error::Referenced {
                id: id.to_string(),
                dependents: dependents.into_iter().map(|found| found.agent).collect(),
            });
        }
        if let (Scope::Global, Some(project)) = (current.scope, &self.project) {
            // This project's override would otherwise apply to a later agent with the same id.
            sqlx::query("DELETE FROM orch_agent_overrides WHERE agent_id = ?1")
                .bind(id)
                .execute(project)
                .await?;
        }
        let mut tx = crate::schema::begin_write(self.pool(current.scope)?).await?;
        for statement in [
            "DELETE FROM orch_agents WHERE id = ?1",
            "DELETE FROM orch_agent_revisions WHERE agent_id = ?1",
            "DELETE FROM orch_references WHERE owner_kind = 'agent' AND owner_id = ?1",
        ] {
            sqlx::query(statement).bind(id).execute(&mut *tx).await?;
        }
        sqlx::query(
            "INSERT OR REPLACE INTO orch_tombstones (kind, id, deleted_at) VALUES ('agent', ?1, ?2)",
        )
        .bind(id)
        .bind(now_ms())
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        self.audit_definition(&actor, "agent.delete", id, &detail)
            .await
    }

    /// Set this project's override of a global agent. Returns its version;
    /// the same override again returns the current version.
    pub async fn set_project_override(&self, id: &str, patch: Patch, actor: &str) -> Result<i64> {
        let project = self.pool(Scope::Project)?;
        if self.definitions.is_none() {
            ensure_schema(project).await?;
        }
        let mut view = self.view().await?;
        let agent = view
            .agents
            .get(id)
            .ok_or_else(|| Error::not_found("agent", id.to_string()))?;
        if agent.scope != Scope::Global {
            return Err(Error::Invalid(
                "only a global agent takes a project override".into(),
            ));
        }
        validate::patch(&patch)?;
        let version = match view.overrides.get(id) {
            Some((version, current)) if current == &patch => return Ok(*version),
            Some((version, _)) => version + 1,
            None => 1,
        };
        view.overrides
            .insert(id.to_string(), (version, patch.clone()));
        check(&view, id)?;
        if let Some(writer) = &self.definitions {
            // The override is a policy file of this project (R4).
            writer.save_override(id, &patch).await?;
            return Ok(self
                .view()
                .await?
                .overrides
                .get(id)
                .map_or(version, |(stored, _)| *stored));
        }
        let body = canonical_json(&patch)?;
        sqlx::query(
            "INSERT INTO orch_agent_overrides
                 (agent_id, version, body, content_hash, actor, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )
        .bind(id)
        .bind(version)
        .bind(&body)
        .bind(content_hash(&body))
        .bind(actor)
        .bind(now_ms())
        .execute(project)
        .await?;
        Ok(version)
    }

    /// The agent as it runs: its layers merged for one vendor, or for none.
    /// A stack that widens is an error here too, whatever was stored.
    pub async fn resolve(&self, id: &str, vendor: Option<&str>) -> Result<ResolvedAgent> {
        resolve_in(&self.view().await?, id, vendor).map(|(agent, _)| agent)
    }

    /// The stored agent as [`Registry::resolve`] merges it, with the layers
    /// that set each field (SPEC-08 U4).
    pub async fn preview(&self, id: &str, vendor: Option<&str>) -> Result<Preview> {
        let (resolved, layers) = resolve_in(&self.view().await?, id, vendor)?;
        Ok(Preview {
            origins: origins(&layers),
            resolved,
        })
    }

    /// A definition that is not stored, merged as if it were saved in
    /// `scope`: its parents, overrides and vendor override are the stored
    /// ones. Nothing is written.
    pub async fn preview_draft(
        &self,
        scope: Scope,
        definition: &AgentDefinition,
        vendor: Option<&str>,
    ) -> Result<Preview> {
        let mut view = self.view().await?;
        with_draft(&mut view, scope, definition);
        let (resolved, layers) = resolve_in(&view, &definition.id, vendor)?;
        Ok(Preview {
            origins: origins(&layers),
            resolved,
        })
    }

    /// The global agent `id` with `patch` as this project's override in place
    /// of the stored one, merged as a run would merge it, with the stored
    /// override's patch (`None` when there is none). Nothing is written
    /// (review 08-2: the preview of an `overrides: global` draft).
    pub async fn preview_override(
        &self,
        id: &str,
        patch: &Patch,
        vendor: Option<&str>,
    ) -> Result<(Preview, Option<Patch>)> {
        let mut view = self.view().await?;
        if !view
            .agents
            .get(id)
            .is_some_and(|record| record.scope == Scope::Global)
        {
            return Err(Error::Invalid(format!(
                "policy agent {id} overrides a global agent that does not exist"
            )));
        }
        let stored = view.overrides.get(id).cloned();
        let version = stored.as_ref().map_or(0, |(version, _)| *version);
        view.overrides
            .insert(id.to_string(), (version, patch.clone()));
        let (resolved, layers) = resolve_in(&view, id, vendor)?;
        Ok((
            Preview {
                origins: origins(&layers),
                resolved,
            },
            stored.map(|(_, patch)| patch),
        ))
    }

    /// The agents whose current revision references `ref_id`.
    pub async fn dependents(&self, kind: RefKind, ref_id: &str) -> Result<Vec<Dependent>> {
        let mut found = Vec::new();
        let pools = [
            (Scope::Global, Some(&self.global)),
            (Scope::Project, self.project.as_ref()),
        ];
        for (scope, pool) in pools {
            let Some(pool) = pool else { continue };
            ensure_schema(pool).await?;
            let owners: Vec<String> = sqlx::query_scalar(
                "SELECT owner_id FROM orch_references
                 WHERE owner_kind = 'agent' AND ref_kind = ?1 AND ref_id = ?2 ORDER BY owner_id",
            )
            .bind(kind.as_str())
            .bind(ref_id)
            .fetch_all(pool)
            .await?;
            found.extend(owners.into_iter().map(|agent| Dependent { scope, agent }));
        }
        Ok(found)
    }
}
