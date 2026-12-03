//! Workflows: nodes in an acyclic graph. Control flow reads the recorded state
//! of earlier nodes, never what an agent wrote. All progress is in the
//! database, so a workflow continues after a restart.

use crate::error::{Error, Result};
use crate::model::{canonical_json, Expect};
use crate::runs::{self, now_ms, NewRun, RunState};
use crate::schema::ensure_schema;
use crate::store::Registry;
use crate::validate::valid_id;
use serde::{Deserialize, Serialize};
use sqlx::{Row, SqlitePool};
use std::collections::{BTreeMap, BTreeSet};

/// What a node does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum NodeKind {
    /// Run an agent. `{{input}}` in the prompt is the workflow's input.
    Agent {
        agent: String,
        #[serde(default)]
        prompt: String,
    },
    /// Wait for a person.
    Approval,
    /// Wait this many seconds.
    Wait { secs: u64 },
}

/// The recorded outcome of another node that this node requires.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct When {
    pub node: String,
    /// `completed` or `failed`.
    pub is: String,
}

/// One node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Node {
    pub id: String,
    #[serde(flatten)]
    pub kind: NodeKind,
    /// Nodes that must finish first. Nodes with the same needs run in parallel.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub needs: Vec<String>,
    /// Run only when that node ended this way; otherwise this node is skipped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<When>,
}

/// A workflow definition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Workflow {
    pub id: String,
    #[serde(default)]
    pub name: String,
    pub nodes: Vec<Node>,
}

/// Check ids, references and that the graph has no cycle. Returns the nodes
/// in an order in which each comes after what it needs.
pub fn validate(workflow: &Workflow) -> Result<Vec<String>> {
    let invalid = |text: String| Err(Error::Invalid(text));
    if !valid_id(&workflow.id) {
        return invalid(format!("workflow id {:?} is not valid", workflow.id));
    }
    if workflow.nodes.is_empty() || workflow.nodes.len() > 200 {
        return invalid("a workflow has 1 to 200 nodes".into());
    }
    let ids: BTreeSet<&str> = workflow.nodes.iter().map(|node| node.id.as_str()).collect();
    if ids.len() != workflow.nodes.len() {
        return invalid("two nodes share an id".into());
    }
    for node in &workflow.nodes {
        if !valid_id(&node.id) {
            return invalid(format!("node id {:?} is not valid", node.id));
        }
        for need in node
            .needs
            .iter()
            .chain(node.when.iter().map(|when| &when.node))
        {
            if !ids.contains(need.as_str()) {
                return invalid(format!(
                    "node {} names {need}, which does not exist",
                    node.id
                ));
            }
        }
        if let Some(when) = &node.when {
            if !node.needs.contains(&when.node) {
                return invalid(format!(
                    "node {} tests {}, so it must also need it",
                    node.id, when.node
                ));
            }
            if !matches!(when.is.as_str(), "completed" | "failed") {
                return invalid(format!("node {}: `is` is completed or failed", node.id));
            }
        }
    }
    // Kahn's algorithm: whatever cannot be ordered is on a cycle.
    let mut waiting: BTreeMap<&str, BTreeSet<&str>> = workflow
        .nodes
        .iter()
        .map(|node| {
            (
                node.id.as_str(),
                node.needs.iter().map(String::as_str).collect(),
            )
        })
        .collect();
    let mut order = Vec::new();
    while !waiting.is_empty() {
        let ready: Vec<&str> = waiting
            .iter()
            .filter(|(_, needs)| needs.is_empty())
            .map(|(id, _)| *id)
            .collect();
        if ready.is_empty() {
            let stuck: Vec<String> = waiting.keys().map(|id| id.to_string()).collect();
            return Err(Error::Cycle(stuck));
        }
        for id in ready {
            waiting.remove(id);
            waiting.values_mut().for_each(|needs| {
                needs.remove(id);
            });
            order.push(id.to_string());
        }
    }
    Ok(order)
}

fn project(registry: &Registry) -> Result<&SqlitePool> {
    registry
        .project()
        .ok_or_else(|| Error::Invalid("no project store is open".into()))
}

/// Store a workflow. Each change is a new revision. Every agent it names must exist.
pub async fn save(registry: &Registry, workflow: Workflow, actor: &str) -> Result<i64> {
    save_as(registry, workflow, actor, Expect::Any).await
}

/// [`save`] that first checks what is stored: `New` refuses a taken id with
/// `exists`, `Version` refuses another stored version with `conflict`. The
/// write checks the stored version again, so of two saves only one is stored.
pub async fn save_as(
    registry: &Registry,
    workflow: Workflow,
    actor: &str,
    expect: Expect,
) -> Result<i64> {
    let pool = project(registry)?;
    ensure_schema(pool).await?;
    validate(&workflow)?;
    for node in &workflow.nodes {
        if let NodeKind::Agent { agent, .. } = &node.kind {
            registry.get(agent).await?;
        }
    }
    let body = canonical_json(&workflow)?;
    let current: Option<(i64, String)> =
        sqlx::query_as("SELECT version, body FROM orch_workflows WHERE id = ?1")
            .bind(&workflow.id)
            .fetch_optional(pool)
            .await?;
    expect.check(
        "workflow",
        &workflow.id,
        current.as_ref().map(|(version, _)| *version),
    )?;
    let stored_before = current.as_ref().map_or(0, |(version, _)| *version);
    let version = match current {
        Some((version, stored)) if stored == body => return Ok(version),
        Some((version, _)) => version + 1,
        None => 1,
    };
    let now = now_ms();
    let mut tx = pool.begin().await?;
    // Another save may have come first: the write checks the stored version
    // again and then changes no row.
    let written = sqlx::query(
        "INSERT INTO orch_workflows (id, body, version, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?4)
         ON CONFLICT (id) DO UPDATE SET body = ?2, version = ?3, updated_at = ?4
         WHERE orch_workflows.version = ?5",
    )
    .bind(&workflow.id)
    .bind(&body)
    .bind(version)
    .bind(now)
    .bind(stored_before)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if written == 0 {
        tx.rollback().await?;
        let stored = get(pool, &workflow.id)
            .await
            .ok()
            .map(|(_, version)| version);
        expect.check("workflow", &workflow.id, stored)?;
        return Err(Error::Changed {
            kind: "workflow".into(),
            id: workflow.id.clone(),
            current: stored.unwrap_or(0),
            based_on: stored_before,
        });
    }
    sqlx::query(
        "INSERT INTO orch_workflow_revisions (workflow_id, version, body, actor, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
    )
    .bind(&workflow.id)
    .bind(version)
    .bind(&body)
    .bind(actor)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    runs::audit(
        pool,
        actor,
        "workflow.save",
        &workflow.id,
        &format!("version {version}"),
    )
    .await?;
    Ok(version)
}

/// Read a stored workflow and its version.
pub async fn get(pool: &SqlitePool, id: &str) -> Result<(Workflow, i64)> {
    ensure_schema(pool).await?;
    let row: Option<(String, i64)> =
        sqlx::query_as("SELECT body, version FROM orch_workflows WHERE id = ?1")
            .bind(id)
            .fetch_optional(pool)
            .await?;
    let (body, version) = row.ok_or_else(|| Error::NotFound(format!("workflow {id}")))?;
    let workflow = serde_json::from_str(&body).map_err(|e| Error::Invalid(e.to_string()))?;
    Ok((workflow, version))
}

/// Remove a stored workflow and its revisions. Refused while one of its runs
/// is active; finished runs stay readable, as each holds its own copy of the
/// definition.
pub async fn delete(pool: &SqlitePool, id: &str, actor: &str) -> Result<()> {
    ensure_schema(pool).await?;
    let mut tx = pool.begin().await?;
    let stored: Option<i64> =
        sqlx::query_scalar("SELECT version FROM orch_workflows WHERE id = ?1")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
    if stored.is_none() {
        return Err(Error::MissingReference {
            kind: "workflow".into(),
            id: id.into(),
        });
    }
    let active: Option<String> = sqlx::query_scalar(
        "SELECT id FROM orch_workflow_runs WHERE workflow_id = ?1 AND state = 'running'
         ORDER BY created_at LIMIT 1",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(run) = active {
        return Err(Error::Active {
            kind: "workflow".into(),
            id: id.into(),
            run,
        });
    }
    for statement in [
        "DELETE FROM orch_workflows WHERE id = ?1",
        "DELETE FROM orch_workflow_revisions WHERE workflow_id = ?1",
    ] {
        sqlx::query(statement).bind(id).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    runs::audit(pool, actor, "workflow.delete", id, "").await
}

/// The workflow nodes that wait for a person, in workflow runs that go on.
pub async fn waiting_approvals(pool: &SqlitePool) -> Result<i64> {
    ensure_schema(pool).await?;
    Ok(sqlx::query_scalar(
        "SELECT COUNT(*) FROM orch_workflow_nodes AS node
         JOIN orch_workflow_runs AS run ON run.id = node.workflow_run_id
         WHERE node.state = 'waiting_for_approval' AND run.state = 'running'",
    )
    .fetch_one(pool)
    .await?)
}

/// Every stored workflow, by id.
pub async fn list(pool: &SqlitePool) -> Result<Vec<(Workflow, i64)>> {
    ensure_schema(pool).await?;
    let rows: Vec<(String, i64)> =
        sqlx::query_as("SELECT body, version FROM orch_workflows ORDER BY id")
            .fetch_all(pool)
            .await?;
    rows.into_iter()
        .map(|(body, version)| {
            let workflow =
                serde_json::from_str(&body).map_err(|e| Error::Invalid(e.to_string()))?;
            Ok((workflow, version))
        })
        .collect()
}

/// The state of one node in one workflow run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeStatus {
    pub node: String,
    /// `pending`, `running`, `waiting_for_approval`, `completed`, `failed`, `skipped` or `cancelled`.
    pub state: String,
    pub run_id: Option<String>,
    pub message: String,
}

/// One workflow run with its nodes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowRun {
    pub id: String,
    pub workflow_id: String,
    pub workflow_version: i64,
    /// `running`, `completed`, `failed` or `cancelled`.
    pub state: String,
    pub created_at: i64,
    pub ended_at: Option<i64>,
    pub nodes: Vec<NodeStatus>,
}

/// Read one workflow run.
pub async fn status(pool: &SqlitePool, id: &str) -> Result<WorkflowRun> {
    ensure_schema(pool).await?;
    let row = sqlx::query("SELECT * FROM orch_workflow_runs WHERE id = ?1")
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| Error::NotFound(format!("workflow run {id}")))?;
    let nodes = sqlx::query(
        "SELECT node_id, state, run_id, message FROM orch_workflow_nodes
         WHERE workflow_run_id = ?1 ORDER BY node_id",
    )
    .bind(id)
    .fetch_all(pool)
    .await?;
    Ok(WorkflowRun {
        id: row.try_get("id")?,
        workflow_id: row.try_get("workflow_id")?,
        workflow_version: row.try_get("workflow_version")?,
        state: row.try_get("state")?,
        created_at: row.try_get("created_at")?,
        ended_at: row.try_get("ended_at")?,
        nodes: nodes
            .iter()
            .map(|node| {
                Ok(NodeStatus {
                    node: node.try_get("node_id")?,
                    state: node.try_get("state")?,
                    run_id: node.try_get("run_id")?,
                    message: node.try_get("message")?,
                })
            })
            .collect::<Result<_>>()?,
    })
}

/// Workflow runs, newest first.
pub async fn history(
    pool: &SqlitePool,
    workflow: Option<&str>,
    limit: i64,
) -> Result<Vec<WorkflowRun>> {
    ensure_schema(pool).await?;
    let ids: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM orch_workflow_runs WHERE (?1 IS NULL OR workflow_id = ?1)
         ORDER BY created_at DESC LIMIT ?2",
    )
    .bind(workflow)
    .bind(limit)
    .fetch_all(pool)
    .await?;
    let mut found = Vec::new();
    for id in ids {
        found.push(status(pool, &id).await?);
    }
    Ok(found)
}

/// Start a run of a stored workflow. The definition is copied into the run,
/// so a later edit does not change a run that is going.
pub async fn start(
    registry: &Registry,
    workflow_id: &str,
    input: &str,
    actor: &str,
) -> Result<WorkflowRun> {
    registry.require(crate::settings::Access::Execute)?;
    let pool = project(registry)?;
    if runs::kill_switch(pool).await? {
        return Err(Error::Disabled("the kill switch is on".into()));
    }
    let (workflow, version) = get(pool, workflow_id).await?;
    let id = uuid::Uuid::new_v4().simple().to_string();
    let mut tx = pool.begin().await?;
    sqlx::query(
        "INSERT INTO orch_workflow_runs (id, workflow_id, workflow_version, body, state, input, created_at)
         VALUES (?1, ?2, ?3, ?4, 'running', ?5, ?6)",
    )
    .bind(&id)
    .bind(workflow_id)
    .bind(version)
    .bind(canonical_json(&workflow)?)
    .bind(crate::redact(input))
    .bind(now_ms())
    .execute(&mut *tx)
    .await?;
    for node in &workflow.nodes {
        sqlx::query("INSERT INTO orch_workflow_nodes (workflow_run_id, node_id, state) VALUES (?1, ?2, 'pending')")
            .bind(&id)
            .bind(&node.id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    runs::audit(pool, actor, "workflow.start", workflow_id, &id).await?;
    advance(registry, &id).await
}

async fn set_node(
    pool: &SqlitePool,
    run: &str,
    node: &str,
    state: &str,
    message: &str,
) -> Result<()> {
    sqlx::query(
        "UPDATE orch_workflow_nodes SET state = ?1, message = ?2 WHERE workflow_run_id = ?3 AND node_id = ?4",
    )
    .bind(state)
    .bind(crate::redact(message))
    .bind(run)
    .bind(node)
    .execute(pool)
    .await?;
    Ok(())
}

fn finished(state: &str) -> bool {
    matches!(state, "completed" | "failed" | "skipped" | "cancelled")
}

/// Move a workflow run as far as it can go now: read the outcome of agent
/// runs, start nodes whose needs are met, and close the run when every node
/// is finished. Call it again after runs finish; it is safe to repeat.
pub async fn advance(registry: &Registry, id: &str) -> Result<WorkflowRun> {
    let pool = project(registry)?;
    let (body, input, state): (String, String, String) =
        sqlx::query_as("SELECT body, input, state FROM orch_workflow_runs WHERE id = ?1")
            .bind(id)
            .fetch_optional(pool)
            .await?
            .ok_or_else(|| Error::NotFound(format!("workflow run {id}")))?;
    if state != "running" {
        return status(pool, id).await;
    }
    let workflow: Workflow =
        serde_json::from_str(&body).map_err(|e| Error::Invalid(e.to_string()))?;
    loop {
        let current = status(pool, id).await?;
        let states: BTreeMap<&str, &NodeStatus> = current
            .nodes
            .iter()
            .map(|node| (node.node.as_str(), node))
            .collect();
        let mut changed = false;
        for node in &workflow.nodes {
            let mine = states[node.id.as_str()];
            match mine.state.as_str() {
                "running" => {
                    if let Some(run_id) = &mine.run_id {
                        let run = runs::get_run(pool, run_id).await?;
                        let outcome = match run.state {
                            RunState::Completed => Some("completed"),
                            RunState::Cancelled => Some("cancelled"),
                            state if state.is_finished() => Some("failed"),
                            _ => None,
                        };
                        if let Some(outcome) = outcome {
                            set_node(
                                pool,
                                id,
                                &node.id,
                                outcome,
                                &format!("run is {}", run.state.as_str()),
                            )
                            .await?;
                            changed = true;
                        }
                    } else {
                        let ready: Option<i64> = sqlx::query_scalar(
                            "SELECT ready_at FROM orch_workflow_nodes WHERE workflow_run_id = ?1 AND node_id = ?2",
                        )
                        .bind(id)
                        .bind(&node.id)
                        .fetch_one(pool)
                        .await?;
                        if ready.is_some_and(|at| at <= now_ms()) {
                            set_node(pool, id, &node.id, "completed", "waited").await?;
                            changed = true;
                        }
                    }
                }
                "pending" => {
                    let needs: Vec<&NodeStatus> = node
                        .needs
                        .iter()
                        .map(|need| states[need.as_str()])
                        .collect();
                    if !needs.iter().all(|need| finished(&need.state)) {
                        continue;
                    }
                    changed = true;
                    let tested = node.when.as_ref().map(|when| when.node.as_str());
                    // A need that did not complete stops this node, unless the
                    // node tests that very need.
                    let broken = needs.iter().find(|need| {
                        need.state != "completed" && Some(need.node.as_str()) != tested
                    });
                    let unmet = node
                        .when
                        .as_ref()
                        .filter(|when| states[when.node.as_str()].state != when.is);
                    if let Some(need) = broken {
                        set_node(
                            pool,
                            id,
                            &node.id,
                            "skipped",
                            &format!("{} is {}", need.node, need.state),
                        )
                        .await?;
                    } else if let Some(when) = unmet {
                        set_node(
                            pool,
                            id,
                            &node.id,
                            "skipped",
                            &format!("{} is not {}", when.node, when.is),
                        )
                        .await?;
                    } else {
                        match &node.kind {
                            NodeKind::Approval => {
                                set_node(pool, id, &node.id, "waiting_for_approval", "").await?;
                            }
                            NodeKind::Wait { secs } => {
                                sqlx::query(
                                    "UPDATE orch_workflow_nodes SET state = 'running', ready_at = ?1
                                     WHERE workflow_run_id = ?2 AND node_id = ?3",
                                )
                                .bind(now_ms() + (*secs as i64) * 1000)
                                .bind(id)
                                .bind(&node.id)
                                .execute(pool)
                                .await?;
                            }
                            NodeKind::Agent { agent, prompt } => {
                                let started = runs::create_run(
                                    registry,
                                    NewRun {
                                        agent_id: agent.clone(),
                                        prompt: prompt.replace("{{input}}", &input),
                                        trigger_kind: "workflow".into(),
                                        trigger_ref: Some(format!(
                                            "{}/{}",
                                            current.workflow_id, node.id
                                        )),
                                        workflow_run_id: Some(id.to_string()),
                                        node_id: Some(node.id.clone()),
                                        idempotency_key: Some(format!("workflow:{id}:{}", node.id)),
                                        correlation_id: Some(id.to_string()),
                                        ..NewRun::default()
                                    },
                                )
                                .await;
                                match started {
                                    Ok(run) => {
                                        sqlx::query(
                                            "UPDATE orch_workflow_nodes SET state = 'running', run_id = ?1
                                             WHERE workflow_run_id = ?2 AND node_id = ?3",
                                        )
                                        .bind(&run.id)
                                        .bind(id)
                                        .bind(&node.id)
                                        .execute(pool)
                                        .await?;
                                    }
                                    // Switched off meanwhile: the node waits, the workflow does not fail.
                                    Err(Error::Disabled(_)) => return status(pool, id).await,
                                    Err(error) => {
                                        set_node(pool, id, &node.id, "failed", &error.to_string())
                                            .await?;
                                    }
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        if !changed {
            break;
        }
    }
    let current = status(pool, id).await?;
    if current.nodes.iter().all(|node| finished(&node.state)) {
        let outcome = if current.nodes.iter().any(|node| node.state == "failed") {
            "failed"
        } else {
            "completed"
        };
        sqlx::query("UPDATE orch_workflow_runs SET state = ?1, ended_at = ?2 WHERE id = ?3 AND state = 'running'")
            .bind(outcome)
            .bind(now_ms())
            .bind(id)
            .execute(pool)
            .await?;
    }
    status(pool, id).await
}

/// Advance every workflow run that is going. The scheduler calls this each tick.
pub async fn advance_all(registry: &Registry) -> Result<Vec<WorkflowRun>> {
    registry.require(crate::settings::Access::Execute)?;
    let pool = project(registry)?;
    ensure_schema(pool).await?;
    let ids: Vec<String> =
        sqlx::query_scalar("SELECT id FROM orch_workflow_runs WHERE state = 'running'")
            .fetch_all(pool)
            .await?;
    let mut advanced = Vec::new();
    for id in ids {
        advanced.push(advance(registry, &id).await?);
    }
    Ok(advanced)
}

/// A person approves an approval node. Only a node that is waiting can be approved.
pub async fn approve_node(
    registry: &Registry,
    id: &str,
    node: &str,
    actor: &str,
) -> Result<WorkflowRun> {
    registry.require(crate::settings::Access::Execute)?;
    let pool = project(registry)?;
    let updated = sqlx::query(
        "UPDATE orch_workflow_nodes SET state = 'completed', message = ?1
         WHERE workflow_run_id = ?2 AND node_id = ?3 AND state = 'waiting_for_approval'",
    )
    .bind(format!("approved by {actor}"))
    .bind(id)
    .bind(node)
    .execute(pool)
    .await?
    .rows_affected();
    if updated == 0 {
        return Err(Error::Invalid(format!(
            "node {node} is not waiting for approval"
        )));
    }
    runs::audit(pool, actor, "workflow.approve", id, node).await?;
    advance(registry, id).await
}

/// Cancel a workflow run: its unfinished nodes are cancelled and their agent runs are asked to stop.
pub async fn cancel(registry: &Registry, id: &str, actor: &str) -> Result<WorkflowRun> {
    let pool = project(registry)?;
    let current = status(pool, id).await?;
    for node in current.nodes.iter().filter(|node| !finished(&node.state)) {
        if let Some(run_id) = &node.run_id {
            // A run that just finished cannot be cancelled; the node is cancelled either way.
            let _ = runs::cancel(pool, run_id, actor).await;
        }
        set_node(
            pool,
            id,
            &node.node,
            "cancelled",
            &format!("cancelled by {actor}"),
        )
        .await?;
    }
    sqlx::query("UPDATE orch_workflow_runs SET state = 'cancelled', ended_at = ?1 WHERE id = ?2 AND state = 'running'")
        .bind(now_ms())
        .bind(id)
        .execute(pool)
        .await?;
    runs::audit(pool, actor, "workflow.cancel", id, "").await?;
    status(pool, id).await
}
