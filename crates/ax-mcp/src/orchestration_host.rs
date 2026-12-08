//! Hosting the orchestration service in a long-running ax process.
//!
//! `ax mcp remote serve` and `ax server run` start one supervisor per project
//! they serve (agent-orchestration-overhaul SPEC-03). The supervisor follows
//! the module setting itself: nothing runs, and no orchestration table is
//! touched, while Agent orchestration is off.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ax_orchestrator::exec::ContextProvider;
use ax_orchestrator::service::{ServiceOptions, Supervisor};
use ax_orchestrator::{ConfigFiles, ModuleSource, Registry, ResolvedAgent};

/// Project context for one run, built by the preflight engine (the function
/// behind `ax_preflight`) with the agent's rules, skills, specs, plans and
/// memory selector, without a chat (agent-orchestration-overhaul SPEC-05
/// X19). The same provider serves the service and `ax agent run`.
pub struct AxContext {
    pub root: PathBuf,
}

/// What an agent asks of the preflight engine.
pub fn selectors(agent: &ResolvedAgent) -> crate::tools::RunSelectors {
    let merged = &agent.merged;
    crate::tools::RunSelectors {
        rules: merged.rules.clone(),
        skills: merged.skills.clone(),
        specs: merged.specs.clone(),
        plans: merged.plans.clone(),
        memory_tags: merged.memory.tags.clone(),
        memory_max_items: merged.memory.max_items.map(|max| max as usize),
        max_tokens: agent
            .context
            .max_tokens
            .unwrap_or(ax_orchestrator::DEFAULT_CONTEXT_TOKENS),
        matching: agent.context.matching.unwrap_or(false),
        skip_project_memory: !merged.memory.scopes.is_empty()
            && !merged
                .memory
                .scopes
                .contains(&ax_orchestrator::MemoryScope::Project),
    }
}

impl ContextProvider for AxContext {
    fn context<'a>(
        &'a self,
        agent: &'a ResolvedAgent,
        prompt: &'a str,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<
                    Output = Result<Option<ax_orchestrator::exec::BuiltContext>, String>,
                > + Send
                + 'a,
        >,
    > {
        Box::pin(async move {
            // An empty task still gets what the agent names and the rules
            // that always apply: they do not depend on the text (review 08-1).
            let task = format!("{}\n{}", agent.description, prompt);
            let mut ax = ax_core::Ax::open(&self.root)
                .await
                .map_err(|e| format!("the project index cannot be opened: {e}"))?;
            let built = crate::tools::run_context(&mut ax, &task, &selectors(agent)).await?;
            Ok(Some(ax_orchestrator::exec::BuiltContext {
                text: built.text,
                matched_rules: built.matched_rules,
                matched_skills: built.matched_skills,
                budget: built.budget,
            }))
        })
    }
}

/// Project agents are policy agents (agent-orchestration-overhaul SPEC-04):
/// the registry writes them through `ax-policy`, which keeps the file
/// `.agents/agents/<id>.md`, its row, its revisions and the vendor export.
#[derive(Debug, Clone)]
pub struct PolicyDefinitions {
    pub pool: sqlx::SqlitePool,
    pub root: PathBuf,
}

fn policy_error(error: String) -> ax_orchestrator::Error {
    ax_orchestrator::Error::Invalid(error)
}

/// A version conflict from policy is the registry's conflict.
fn save_error(error: String) -> ax_orchestrator::Error {
    match ax_policy::parse_version_conflict(&error) {
        Some((current, based_on)) => ax_orchestrator::Error::Conflict { current, based_on },
        None => policy_error(error),
    }
}

impl PolicyDefinitions {
    /// Write `definition` to policy. The switch (when `enabled` is `None`)
    /// and the review status come from its own stored file; the keys the
    /// orchestrator does not know come from the file of `keys_from` (the
    /// agent itself, or the original of a copy).
    async fn write_agent(
        &self,
        definition: &ax_orchestrator::AgentDefinition,
        enabled: Option<bool>,
        based_on: Option<i64>,
        keys_from: &str,
    ) -> ax_orchestrator::Result<()> {
        let existing = ax_policy::get_agent(&self.pool, &self.root, &definition.id)
            .await
            .map_err(policy_error)?;
        // `None` keeps the stored switch, not the run gate (which is also
        // off while the agent waits for review).
        let enabled = enabled
            .or_else(|| existing.as_ref().map(|e| e.frontmatter.enabled))
            .unwrap_or(false);
        let (frontmatter, body) =
            ax_orchestrator::policy_view::policy_from_definition(definition, enabled)?;
        let mut frontmatter = frontmatter;
        // Keys the orchestrator does not know stay as they are (a copy
        // takes them from its original), and so does the review status.
        let keys = if keys_from == definition.id {
            existing.clone()
        } else {
            ax_policy::get_agent(&self.pool, &self.root, keys_from)
                .await
                .map_err(policy_error)?
        };
        let map = frontmatter.as_object_mut().expect("an object");
        if let Some(keys) = &keys {
            for (key, value) in &keys.frontmatter.properties {
                // Claude Code's `memory` (text) is not the orchestrator's
                // selector (a map), so it is kept like an unknown key.
                let vendor_memory = key == "memory" && value.is_string();
                if vendor_memory
                    || !ax_orchestrator::policy_view::ORCHESTRATION_KEYS.contains(&key.as_str())
                {
                    map.entry(key.clone()).or_insert_with(|| value.clone());
                }
            }
        }
        if let Some(existing) = &existing {
            map.insert("status".into(), existing.frontmatter.status.clone().into());
        }
        let frontmatter =
            ax_policy::AgentFrontmatter::from_json(&frontmatter).map_err(policy_error)?;
        match based_on {
            Some(based_on) => {
                ax_policy::save_agent_based_on(&self.pool, &self.root, frontmatter, &body, based_on)
                    .await
                    .map_err(save_error)?
            }
            None => ax_policy::save_agent(&self.pool, &self.root, frontmatter, &body)
                .await
                .map_err(policy_error)?,
        };
        Ok(())
    }
}

impl ax_orchestrator::policy_view::DefinitionWriter for PolicyDefinitions {
    fn save<'a>(
        &'a self,
        definition: &'a ax_orchestrator::AgentDefinition,
        enabled: Option<bool>,
        based_on: Option<i64>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ax_orchestrator::Result<()>> + Send + 'a>>
    {
        Box::pin(self.write_agent(definition, enabled, based_on, &definition.id))
    }

    fn save_copy<'a>(
        &'a self,
        definition: &'a ax_orchestrator::AgentDefinition,
        keys_from: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ax_orchestrator::Result<()>> + Send + 'a>>
    {
        Box::pin(self.write_agent(definition, Some(false), Some(0), keys_from))
    }

    fn revisions<'a>(
        &'a self,
        id: &'a str,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<
                    Output = ax_orchestrator::Result<
                        Vec<ax_orchestrator::policy_view::PolicyRevision>,
                    >,
                > + Send
                + 'a,
        >,
    > {
        Box::pin(async move {
            let revisions = ax_policy::agent_revisions(&self.pool, id)
                .await
                .map_err(|e| ax_orchestrator::Error::Storage(e.to_string()))?;
            revisions
                .into_iter()
                .map(|revision| {
                    let (frontmatter, body) =
                        ax_policy::parse_agent(&revision.body).map_err(|e| {
                            policy_error(format!("revision {} of {id}: {e}", revision.version))
                        })?;
                    Ok(ax_orchestrator::policy_view::PolicyRevision {
                        version: revision.version,
                        source: revision.source,
                        created_at: revision.created_at,
                        row: policy_row(&frontmatter, &body, revision.version),
                    })
                })
                .collect()
        })
    }

    fn restore<'a>(
        &'a self,
        id: &'a str,
        version: i64,
        based_on: i64,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ax_orchestrator::Result<()>> + Send + 'a>>
    {
        Box::pin(async move {
            let revision = ax_policy::agent_revisions(&self.pool, id)
                .await
                .map_err(|e| ax_orchestrator::Error::Storage(e.to_string()))?
                .into_iter()
                .find(|revision| revision.version == version)
                .ok_or_else(|| {
                    ax_orchestrator::Error::not_found("agent", format!("{id}@{version}"))
                })?;
            let (mut frontmatter, body) = ax_policy::parse_agent(&revision.body)
                .map_err(|e| policy_error(format!("revision {version} of {id}: {e}")))?;
            // The switch and the review status are not part of a version.
            if let Some(existing) = ax_policy::get_agent(&self.pool, &self.root, id)
                .await
                .map_err(policy_error)?
            {
                frontmatter.enabled = existing.frontmatter.enabled;
                frontmatter.status = existing.frontmatter.status;
            }
            ax_policy::save_agent_based_on(&self.pool, &self.root, frontmatter, &body, based_on)
                .await
                .map_err(save_error)?;
            Ok(())
        })
    }

    fn save_override<'a>(
        &'a self,
        id: &'a str,
        patch: &'a ax_orchestrator::Patch,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ax_orchestrator::Result<()>> + Send + 'a>>
    {
        Box::pin(async move {
            let (frontmatter, body) =
                ax_orchestrator::policy_view::policy_from_override(id, patch)?;
            let frontmatter =
                ax_policy::AgentFrontmatter::from_json(&frontmatter).map_err(policy_error)?;
            ax_policy::save_agent(&self.pool, &self.root, frontmatter, &body)
                .await
                .map_err(policy_error)?;
            Ok(())
        })
    }

    fn set_enabled<'a>(
        &'a self,
        id: &'a str,
        enabled: bool,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ax_orchestrator::Result<()>> + Send + 'a>>
    {
        Box::pin(async move {
            ax_policy::set_agent_enabled(&self.pool, &self.root, id, enabled)
                .await
                .map_err(policy_error)?
                .ok_or_else(|| ax_orchestrator::Error::not_found("agent", id.to_string()))?;
            Ok(())
        })
    }

    fn delete<'a>(
        &'a self,
        id: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ax_orchestrator::Result<()>> + Send + 'a>>
    {
        Box::pin(async move {
            ax_policy::delete_agent(&self.pool, &self.root, id)
                .await
                .map_err(policy_error)?
                .ok_or_else(|| ax_orchestrator::Error::not_found("agent", id.to_string()))?;
            Ok(())
        })
    }
}

/// Read `.agents/agents` into policy before the orchestration interfaces
/// read agents, so a file added or changed by hand (or by a pull) is the
/// agent they see. The same index pass `ax policy index` runs.
///
/// A failed pass does not stop orchestration: it goes on with the agents
/// policy holds already. The failure is logged and returned as a warning,
/// which every interface shows with its answer, so a list read after a failed
/// pass is never taken for "no agents".
pub async fn refresh_policy_agents(pool: &sqlx::SqlitePool, root: &Path) -> Option<String> {
    match ax_policy::list_agents(pool, root).await {
        Ok(_) => None,
        Err(error) => {
            let warning = format!(
                "the agent files in .agents/agents could not be read in ({error}); using the agents indexed before"
            );
            tracing::warn!("{warning}");
            Some(warning)
        }
    }
}

/// The policy writer for the project at `root`, over its store.
pub fn policy_definitions(
    pool: &sqlx::SqlitePool,
    root: &Path,
) -> Arc<dyn ax_orchestrator::policy_view::DefinitionWriter> {
    Arc::new(PolicyDefinitions {
        pool: pool.clone(),
        root: root.to_path_buf(),
    })
}

/// The canonical definition of a policy agent as it would be saved.
pub fn definition_of(
    frontmatter: &ax_policy::AgentFrontmatter,
    body: &str,
) -> ax_orchestrator::Result<ax_orchestrator::AgentDefinition> {
    ax_orchestrator::policy_view::definition_from_policy(&policy_row(frontmatter, body, 1))
}

/// The row policy keeps for an agent with this frontmatter and body.
fn policy_row(
    frontmatter: &ax_policy::AgentFrontmatter,
    body: &str,
    version: i64,
) -> ax_orchestrator::policy_view::PolicyRow {
    ax_orchestrator::policy_view::PolicyRow {
        name: frontmatter.name.clone(),
        description: frontmatter.description.clone(),
        model: frontmatter.model.clone(),
        tools: frontmatter.tools.as_ref().map(ToString::to_string),
        max_turns: frontmatter.max_turns.map(i64::from),
        body: body.to_string(),
        enabled: frontmatter.enabled,
        status: frontmatter.status.clone(),
        properties: serde_json::to_string(&frontmatter.properties).unwrap_or_else(|_| "{}".into()),
        version,
        updated_at: 0,
    }
}

tokio::task_local! {
    /// Who makes the current tool call, when it is not the person at this
    /// machine: the remote server sets it around each call (review 08-6).
    static CALLER: ax_orchestrator::gate::Identity;
}

/// Run `call` as `identity`: the agent checks and audits that policy tools
/// make on the way (grants above all, SPEC-05 X15) judge that caller, not
/// the process that serves it.
pub async fn as_caller<F: std::future::Future>(
    identity: ax_orchestrator::gate::Identity,
    call: F,
) -> F::Output {
    CALLER.scope(identity, call).await
}

async fn registry_over(pool: &sqlx::SqlitePool, root: &Path) -> Result<Registry, String> {
    let global_path = ax_global_db::global_db_path().map_err(|e| e.to_string())?;
    let global = ax_global_db::open_and_init(&global_path)
        .await
        .map_err(|e| e.to_string())?;
    let registry = Registry::new(global, Some(pool.clone())).with_module(module_source(root));
    Ok(match CALLER.try_with(Clone::clone) {
        Ok(identity) => registry.with_identity(identity),
        Err(_) => registry,
    })
}

/// Kept in [`crate::tools`]: `ax_policy_manage` needs it in every build.
pub use crate::tools::save_shape_problem;

/// Whether a project agent with this id is stored: in the orchestrator's own
/// tables (not yet migrated), or as a file that cannot be read. A `create`
/// of that id is refused with `exists`, as `agentSave {create}` refuses it
/// (reviews 08-4 and 08-6).
pub async fn project_agent_stored(
    pool: &sqlx::SqlitePool,
    root: &Path,
    id: &str,
) -> Result<bool, String> {
    let registry = registry_over(pool, root).await?;
    // A stored agent whose file cannot be read takes its id all the same
    // (review 08-6).
    match registry.lookup(id).await.map_err(|e| e.to_string())? {
        (Some(record), _) if record.scope == ax_orchestrator::Scope::Project => Ok(true),
        (_, Some(_)) => Ok(true),
        _ => Ok(false),
    }
}

/// Before policy saves an agent: its orchestration keys must map, its
/// references must exist, and it must not widen what its parent or the
/// global agent allows (SPEC-04 R3). The same check the orchestration
/// interfaces run.
pub async fn check_policy_agent(
    pool: &sqlx::SqlitePool,
    root: &Path,
    frontmatter: &ax_policy::AgentFrontmatter,
    body: &str,
) -> Result<(), String> {
    let registry = registry_over(pool, root).await?;
    check_policy_item(&registry, frontmatter, body)
        .await
        .map_err(|e| e.to_string())
}

/// The check of [`check_policy_agent`] on an open registry, with the error
/// kept typed: a store that cannot be read is told apart from a refusal
/// (SPEC-08 U9, `agentValidate`).
pub async fn check_policy_item(
    registry: &Registry,
    frontmatter: &ax_policy::AgentFrontmatter,
    body: &str,
) -> ax_orchestrator::Result<()> {
    let definition = definition_of(frontmatter, body)?;
    if frontmatter.properties.get("overrides") == Some(&serde_json::json!("global")) {
        // A key the patch cannot hold would be saved and then ignored: it is
        // refused by name (reviews 08-4 and 08-5). These come from the global agent.
        let dropped = ax_orchestrator::policy_view::override_dropped_keys(&definition);
        if !dropped.is_empty() {
            return Err(ax_orchestrator::policy_view::override_dropped_error(
                &dropped,
            ));
        }
        // This project's override of a global agent: a patch over it (R4).
        return registry
            .check_override(&definition.id, &definition.patch())
            .await;
    }
    registry
        .check_definition(ax_orchestrator::Scope::Project, &definition)
        .await
}

/// The grants an agent holds now; none when it does not exist or cannot be
/// read (SPEC-05 X15).
pub async fn grants_of(
    pool: &sqlx::SqlitePool,
    root: &Path,
    id: &str,
) -> std::collections::BTreeMap<String, ax_orchestrator::Grant> {
    match registry_over(pool, root).await {
        Ok(registry) => registry
            .get(id)
            .await
            .map(|record| record.definition.grants)
            .unwrap_or_default(),
        Err(_) => Default::default(),
    }
}

/// After policy saved an agent: a change of its grants goes to the audit
/// trail, as whoever made it (SPEC-05 X15).
pub async fn audit_policy_grants(
    pool: &sqlx::SqlitePool,
    root: &Path,
    id: &str,
    before: &std::collections::BTreeMap<String, ax_orchestrator::Grant>,
) -> Result<(), String> {
    let registry = registry_over(pool, root).await?;
    let after = registry
        .get(id)
        .await
        .map(|record| record.definition.grants)
        .unwrap_or_default();
    let actor = registry.identity().await.actor("policy");
    registry
        .audit_grants(id, before, &after, &actor)
        .await
        .map_err(|e| e.to_string())
}

/// Before policy deletes an agent: what still runs it (SPEC-04 R11).
pub async fn agent_usages(
    pool: &sqlx::SqlitePool,
    root: &Path,
    id: &str,
) -> Result<Vec<String>, String> {
    let registry = registry_over(pool, root).await?;
    let mut found = registry.usages(id).await.map_err(|e| e.to_string())?;
    // A list that cannot be read is an error, not "no child agents".
    let list = registry.list(true).await.map_err(|e| e.to_string())?;
    found.extend(
        list.into_iter()
            .filter(|record| record.definition.parent.as_deref() == Some(id))
            .map(|record| format!("agent {}", record.definition.id)),
    );
    Ok(found)
}

/// `ax agent sync` for Claude Code: policy export is the one writer of
/// `.claude/agents` (SPEC-04 R9). A file the orchestrator's old writer
/// recorded, still with the content it wrote, becomes policy's first (R10).
pub async fn sync_claude_agents(
    pool: &sqlx::SqlitePool,
    root: &Path,
    names: &[String],
    force: bool,
    dry_run: bool,
) -> Result<Vec<ax_policy::ExportItem>, String> {
    if !dry_run {
        adopt_orchestrator_files(pool, root).await?;
    }
    ax_policy::export_agents(pool, root, names, force, dry_run).await
}

/// Make every Claude Code file the orchestrator wrote, and nobody changed
/// since, a policy-owned file. Returns the agents adopted.
pub async fn adopt_orchestrator_files(
    pool: &sqlx::SqlitePool,
    root: &Path,
) -> Result<Vec<String>, String> {
    let exists: Option<i64> = sqlx::query_scalar(
        "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'orch_vendor_files'",
    )
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?;
    if exists.is_none() {
        return Ok(Vec::new());
    }
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT agent_id, content_hash FROM orch_vendor_files WHERE vendor = 'claude'",
    )
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    let mut adopted = Vec::new();
    for (agent, hash) in rows {
        let owned = |bytes: &[u8]| {
            std::str::from_utf8(bytes).is_ok_and(|text| ax_orchestrator::content_hash(text) == hash)
        };
        if ax_policy::adopt_export(pool, root, &agent, owned).await? {
            sqlx::query("DELETE FROM orch_vendor_files WHERE vendor = 'claude' AND agent_id = ?1")
                .bind(&agent)
                .execute(pool)
                .await
                .map_err(|e| e.to_string())?;
            adopted.push(agent);
        }
    }
    Ok(adopted)
}

/// The machine config and the project's `ax.json`, read again for every check.
pub fn module_source(root: &Path) -> Arc<dyn ModuleSource> {
    ConfigFiles::new(ax_utils::paths::home_dir().as_deref(), Some(root)).shared()
}

/// A registry over the machine store and the project store of `root`, with
/// the module read from the settings files. `None` when `root` has no ax
/// database (not initialised).
pub async fn open_registry(root: &Path) -> Result<Option<Registry>, String> {
    let database = root.join(".ax").join("ax.db");
    if !database.is_file() {
        return Ok(None);
    }
    let global_path = ax_global_db::global_db_path().map_err(|e| e.to_string())?;
    let global = ax_global_db::open_and_init(&global_path)
        .await
        .map_err(|e| e.to_string())?;
    let project = ax_db::Database::open(&database)
        .await
        .map_err(|e| e.to_string())?;
    refresh_policy_agents(project.pool(), root).await;
    Ok(Some(
        Registry::new(global, Some(project.pool().clone()))
            .with_module(module_source(root))
            .with_definitions(policy_definitions(project.pool(), root)),
    ))
}

/// The orchestration limits that `ax budget` and `ax_budget` show beside
/// the monthly budget (SPEC-11 U3): every scope with its period, and, while
/// the module is on, what each has used and has left (the report of
/// `ax run budget` and MCP `limits`). With the module off the limits are read
/// from the settings files only: no orchestrator database is opened or read
/// (SPEC master N1), and their use is not known. A failed read is said,
/// never shown as no limits.
pub async fn budget_section(root: &Path) -> serde_json::Value {
    use serde_json::json;
    let status = module_source(root).status();
    let configured = &status.machine.limits;
    let listed = |note: &str| {
        let mut lines = vec![format!("Orchestration limits: {note}")];
        for limit in &configured.limits {
            lines.push(format!("  {}", limit_words(limit)));
        }
        for error in &configured.errors {
            lines.push(format!(
                "  {} cannot be read ({}); stored value: {}",
                error.file, error.error, error.raw
            ));
        }
        if configured.limits.is_empty() && configured.errors.is_empty() {
            lines.push("  none set".into());
        }
        lines.join("\n")
    };
    if !status.enabled {
        let note = format!(
            "{}; the limits are listed from the settings, their use is not read",
            status
                .reason
                .clone()
                .unwrap_or_else(|| "agent orchestration is off".into())
        );
        return json!({
            "module": "off",
            "reason": status.reason,
            "limits": configured.limits,
            "errors": configured.errors,
            "usage": null,
            "text": listed(&note),
        });
    }
    let database = root.join(".ax").join("ax.db");
    if !database.is_file() {
        return json!({
            "module": "on",
            "limits": configured.limits,
            "errors": configured.errors,
            "usage": null,
            "text": listed("this project has no ax database yet (`ax init`); their use is not known"),
        });
    }
    let read = async {
        let project = ax_db::Database::open(&database)
            .await
            .map_err(|e| e.to_string())?;
        let pool = project.pool().clone();
        let files = ConfigFiles::new(ax_utils::paths::home_dir().as_deref(), Some(root));
        ax_orchestrator::runs::migrate_period_limits(&pool, &files)
            .await
            .map_err(|e| e.to_string())?;
        let machine = module_source(root).status().machine;
        ax_orchestrator::runs::budget_report(&pool, &machine)
            .await
            .map_err(|e| e.to_string())
    };
    match Box::pin(read).await {
        Ok(report) => {
            let mut value = serde_json::to_value(&report).unwrap_or_default();
            value["module"] = "on".into();
            value["text"] = report.text().into();
            value
        }
        Err(error) => json!({
            "module": "on",
            "limits": configured.limits,
            "errors": configured.errors,
            "usage": null,
            "error": format!("the use of the orchestration limits cannot be read: {error}"),
            "text": listed(&format!("their use cannot be read ({error})")),
        }),
    }
}

/// `agent reviewer, per week: 5 runs, $20.00, $2.00 reserved per run`.
fn limit_words(limit: &ax_orchestrator::runs::OrchestrationLimit) -> String {
    let mut parts = Vec::new();
    if let Some(runs) = limit.max_runs {
        parts.push(format!("{runs} runs"));
    }
    if let Some(cost) = limit.max_cost_usd {
        parts.push(format!("${cost:.2}"));
    }
    if let Some(cost) = limit.per_run_default_usd {
        parts.push(format!("${cost:.2} reserved per run without a cost cap"));
    }
    format!(
        "{}, per {}: {}",
        limit.name(),
        limit.period.as_str(),
        parts.join(", ")
    )
}

/// The options a host uses for one project.
pub fn service_options(root: &Path, host: &str) -> ServiceOptions {
    let mut options = ServiceOptions::new(root.to_path_buf(), host);
    options.context = Some(Arc::new(AxContext {
        root: root.to_path_buf(),
    }));
    options
}

/// The supervisors of one host process.
#[derive(Default)]
pub struct Services {
    running: Vec<Supervisor>,
    /// AX Intelligence jobs (ADR-000, D11 reconciled): one loop per host,
    /// driven from here instead of a second loop in each server.
    #[cfg(feature = "intelligence")]
    intelligence: Option<IntelligenceLoop>,
}

impl Services {
    /// One supervisor per project root that has an ax database. A project
    /// that cannot be opened is reported and skipped; the host still starts.
    pub async fn start(roots: &[PathBuf], host: &str) -> Self {
        let mut running = Vec::new();
        for root in roots {
            match open_registry(root).await {
                Ok(Some(registry)) => {
                    running.push(Supervisor::start(registry, service_options(root, host)));
                }
                Ok(None) => {}
                Err(error) => eprintln!(
                    "ax orchestration [{}]: the service cannot open the project: {error}",
                    root.display()
                ),
            }
        }
        Self {
            running,
            #[cfg(feature = "intelligence")]
            intelligence: Some(IntelligenceLoop::start(
                roots.to_vec(),
                format!("{host}:{}", std::process::id()),
            )),
        }
    }

    /// Handles that read each supervisor's health from memory, for `/health`.
    pub fn health_handles(&self) -> Vec<ax_orchestrator::service::HealthHandle> {
        self.running.iter().map(Supervisor::health_handle).collect()
    }

    /// The health of each supervisor, for status answers.
    pub fn health(&self) -> Vec<ax_orchestrator::service::Health> {
        self.running.iter().map(Supervisor::health).collect()
    }

    /// A handle that asks every supervisor to stop at once; a host fires it
    /// as soon as its shutdown signal arrives.
    pub fn stopper(&self) -> Stopper {
        Stopper {
            supervisors: self.running.iter().map(Supervisor::stopper).collect(),
            #[cfg(feature = "intelligence")]
            intelligence: self.intelligence.as_ref().map(|jobs| jobs.stop.clone()),
        }
    }

    /// Stop every supervisor together: no new claims anywhere, running runs
    /// get their grace period in parallel, leases are released.
    pub async fn stop(self) {
        self.stopper().signal();
        // A tick in a provider call gets the same kind of grace period as a
        // run; after it the loop is cancelled.
        #[cfg(feature = "intelligence")]
        if let Some(jobs) = self.intelligence {
            let abort = jobs.join.abort_handle();
            if tokio::time::timeout(std::time::Duration::from_secs(10), jobs.join)
                .await
                .is_err()
            {
                abort.abort();
            }
        }
        let joins = self.running.into_iter().map(Supervisor::join);
        futures_join_all(joins).await;
    }
}

/// Stops all supervisors of a host.
#[derive(Clone, Default)]
pub struct Stopper {
    supervisors: Vec<ax_orchestrator::service::Stopper>,
    #[cfg(feature = "intelligence")]
    intelligence: Option<Arc<tokio::sync::watch::Sender<bool>>>,
}

impl Stopper {
    pub fn signal(&self) {
        for stopper in &self.supervisors {
            stopper.signal();
        }
        #[cfg(feature = "intelligence")]
        if let Some(stop) = &self.intelligence {
            let _ = stop.send(true);
        }
    }
}

/// The AX Intelligence job loop of one host: once a minute, one runner tick
/// per project. The runner does nothing while intelligence is off.
#[cfg(feature = "intelligence")]
struct IntelligenceLoop {
    stop: Arc<tokio::sync::watch::Sender<bool>>,
    join: tokio::task::JoinHandle<()>,
}

#[cfg(feature = "intelligence")]
impl IntelligenceLoop {
    fn start(roots: Vec<PathBuf>, owner: String) -> Self {
        let (stop, mut stopped) = tokio::sync::watch::channel(false);
        let join = tokio::spawn(async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(60));
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tokio::select! {
                    _ = interval.tick() => {}
                    changed = stopped.changed() => {
                        // Every sender gone without a stop: stop as well,
                        // rather than tick back to back.
                        if changed.is_err() {
                            break;
                        }
                    }
                }
                if *stopped.borrow() {
                    break;
                }
                intelligence_tick(&roots, &owner).await;
            }
        });
        Self {
            stop: Arc::new(stop),
            join,
        }
    }
}

/// Same rule as the orchestration supervisor: a Replica runs no jobs, and
/// neither does a machine whose replication role cannot be read.
#[cfg(feature = "intelligence")]
async fn machine_may_run_jobs() -> bool {
    let Ok(path) = ax_global_db::global_db_path() else {
        return false;
    };
    let Ok(global) = ax_global_db::open_and_init(&path).await else {
        return false;
    };
    match ax_orchestrator::service::replication_role(&global).await {
        Ok(Some(role)) => !role.eq_ignore_ascii_case("replica"),
        Ok(None) => true,
        Err(_) => false,
    }
}

#[cfg(feature = "intelligence")]
async fn intelligence_tick(roots: &[PathBuf], owner: &str) {
    let Some(paths) = ax_intelligence::dispatch::Paths::from_env() else {
        return;
    };
    // While intelligence is off nothing is opened: ax works as it does
    // without the feature. Only configuration files are read.
    let enabled: Vec<&PathBuf> = roots
        .iter()
        .filter(|root| {
            ax_intelligence::config::load(Some(&paths.user_config), root)
                .config
                .enabled
        })
        .collect();
    if enabled.is_empty() || !machine_may_run_jobs().await {
        return;
    }
    for root in enabled {
        let db_path = root.join(".ax").join("ax.db");
        if !db_path.is_file() {
            continue;
        }
        let Ok(db) = ax_db::Database::open(&db_path).await else {
            continue;
        };
        let now = ax_intelligence::storage::now_ms();
        if let Err(error) = ax_intelligence::runner::tick(root, db.pool(), &paths, owner, now).await
        {
            tracing::warn!(
                "AX Intelligence jobs for {}: {}",
                root.display(),
                error.code()
            );
        }
    }
}

/// Wait for every future, together.
async fn futures_join_all<F: std::future::Future<Output = ()> + Send + 'static>(
    futures: impl Iterator<Item = F>,
) {
    let mut set = tokio::task::JoinSet::new();
    for future in futures {
        set.spawn(future);
    }
    while set.join_next().await.is_some() {}
}
