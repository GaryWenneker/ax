//! The one workflow validator (SPEC-10 U4): every problem at once, each on
//! its node or edge. Save, `workflowValidate`, `ax workflow validate`, a
//! restore and a template install use it, and the admin shows its list.
//!
//! [`problems`] checks the definition alone: ids, references, bounds,
//! inputs, output schemas, guards, mappings, connectivity and cycles.
//! [`check`] reads a body as a caller sent it: it adds its unknown keys
//! (refused on save, OD-38) and, for each agent node, the agent itself: it
//! exists, is enabled and approved (not a template), the runtime of its
//! vendor is ready on this machine, the grants a run needs there are
//! present, and the node's options do not widen the agent's limits (Q10-7).

use super::{
    field_schema, mappings, output_schema, source, valid_name, GuardOp, InputSpec, InputType, Node,
    NodeKind, Source, When, Workflow, MAX_APPROVAL_TIMEOUT_SECS, MAX_INPUTS, MAX_NODE_RETRIES,
    MAX_WAIT_SECS,
};
use crate::error::Result;
use crate::store::Registry;
use crate::validate::valid_id;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

/// An edge of the graph: `to` needs `from`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edge {
    pub from: String,
    pub to: String,
}

/// One problem of a workflow, on its node or edge when it has one. `field`
/// is the key it is about: relative to the node when there is one (`secs`,
/// `when.field`), else from the top (`id`, `inputs.<name>`, `layout.<id>`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Problem {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edge: Option<Edge>,
    pub field: String,
    pub message: String,
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.node {
            Some(node) => write!(f, "node {node}: {}", self.message),
            None => write!(f, "{}", self.message),
        }
    }
}

fn top(field: impl Into<String>, message: impl Into<String>) -> Problem {
    Problem {
        node: None,
        edge: None,
        field: field.into(),
        message: message.into(),
    }
}

fn at(node: &str, field: impl Into<String>, message: impl Into<String>) -> Problem {
    Problem {
        node: Some(node.to_string()),
        edge: None,
        field: field.into(),
        message: message.into(),
    }
}

/// What [`analyse`] found: the problems, the nodes in an order in which each
/// comes after what it needs, and the nodes that cannot be ordered.
pub(super) struct Analysis {
    pub problems: Vec<Problem>,
    pub order: Vec<String>,
    pub stuck: Vec<String>,
}

/// Every problem of the definition alone, in node order. The checks that
/// need the agents are [`check`]'s.
pub fn problems(workflow: &Workflow) -> Vec<Problem> {
    analyse(workflow).problems
}

pub(super) fn analyse(workflow: &Workflow) -> Analysis {
    analyse_with(workflow, &Unread::default())
}

/// The stand-ins for nodes that cannot be read, by their index in the
/// workflow's nodes.
#[derive(Default)]
struct Unread {
    /// Every stand-in.
    at: BTreeSet<usize>,
    /// The stand-ins whose `needs` could not be read: what they need is not known.
    needs: BTreeSet<usize>,
}

/// [`analyse`], where the nodes in `unread` stand in for nodes that cannot
/// be read: what their settings decide (the output a guard or a mapping
/// reads, and what they need when their needs cannot be read) is not checked
/// against them (10-R21 S1-S4, 10-R22 S1-S3).
fn analyse_with(workflow: &Workflow, unread: &Unread) -> Analysis {
    let mut found = Vec::new();
    if !valid_id(&workflow.id) {
        found.push(top(
            "id",
            format!("workflow id {:?} is not valid", workflow.id),
        ));
    }
    if workflow.nodes.is_empty() || workflow.nodes.len() > 200 {
        found.push(top("nodes", "a workflow has 1 to 200 nodes"));
    }
    check_inputs(&workflow.inputs, &mut found);
    let mut by_id: BTreeMap<&str, &Node> = BTreeMap::new();
    let mut index_of: BTreeMap<&str, usize> = BTreeMap::new();
    for (index, node) in workflow.nodes.iter().enumerate() {
        index_of.insert(node.id.as_str(), index);
        if by_id.insert(node.id.as_str(), node).is_some() {
            found.push(at(
                &node.id,
                "id",
                format!("two nodes share the id {}", node.id),
            ));
        }
    }
    // An id is opaque when the node it names (the last with that id, as in
    // `by_id`) is a stand-in.
    let opaque: BTreeSet<&str> = index_of
        .iter()
        .filter(|(_, index)| unread.at.contains(index))
        .map(|(id, _)| *id)
        .collect();
    let needed: BTreeSet<&str> = workflow
        .nodes
        .iter()
        .flat_map(|node| node.needs.iter().map(String::as_str))
        .collect();
    for (index, node) in workflow.nodes.iter().enumerate() {
        let id = node.id.as_str();
        if !valid_id(id) {
            found.push(at(id, "id", format!("node id {id:?} is not valid")));
        }
        for need in &node.needs {
            if !by_id.contains_key(need.as_str()) {
                found.push(Problem {
                    edge: Some(Edge {
                        from: need.clone(),
                        to: id.to_string(),
                    }),
                    ..at(id, "needs", format!("needs {need}, which does not exist"))
                });
            }
        }
        // Connectivity: in a graph of more than one node, a node that needs
        // none and that none needs is reached by nothing. While a node's needs
        // cannot be read, it may need any node, so this waits.
        if workflow.nodes.len() > 1
            && unread.needs.is_empty()
            && node.needs.is_empty()
            && !needed.contains(id)
        {
            found.push(at(
                id,
                "needs",
                "is not connected: no node needs it and it needs none",
            ));
        }
        check_kind(node, &mut found);
        if let Some(when) = &node.when {
            match by_id.get(when.node.as_str()) {
                None => found.push(at(
                    id,
                    "when.node",
                    format!("its guard tests {}, which does not exist", when.node),
                )),
                Some(_) if !unread.needs.contains(&index) && !node.needs.contains(&when.node) => {
                    found.push(at(
                        id,
                        "when",
                        format!("it tests {}, so it must also need it", when.node),
                    ))
                }

                Some(tested) => check_guard(
                    node,
                    when,
                    tested,
                    opaque.contains(when.node.as_str()),
                    &mut found,
                ),
            }
        }
    }
    // Kahn's algorithm over the needs that exist: whatever cannot be ordered
    // is on a cycle or needs a node that is.
    let mut waiting: BTreeMap<&str, BTreeSet<&str>> = by_id
        .iter()
        .map(|(id, node)| {
            (
                *id,
                node.needs
                    .iter()
                    .map(String::as_str)
                    .filter(|need| by_id.contains_key(need))
                    .collect(),
            )
        })
        .collect();
    let mut order = Vec::new();
    loop {
        let ready: Vec<&str> = waiting
            .iter()
            .filter(|(_, needs)| needs.is_empty())
            .map(|(id, _)| *id)
            .collect();
        if ready.is_empty() {
            break;
        }
        for id in ready {
            waiting.remove(id);
            waiting.values_mut().for_each(|needs| {
                needs.remove(id);
            });
            order.push(id.to_string());
        }
    }
    let stuck: Vec<String> = waiting.keys().map(|id| id.to_string()).collect();
    for id in &stuck {
        found.push(at(
            id,
            "needs",
            format!(
                "is on a cycle, or needs a node on one: {}",
                stuck.join(", ")
            ),
        ));
    }
    // The ancestors of each ordered node: what it needs and what those need.
    // A node whose needs cannot be read, and every node below it, may have
    // more ancestors than these (10-R23 S2).
    let mut ancestors: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    let mut ancestry_unknown: BTreeSet<&str> = unread
        .needs
        .iter()
        .map(|index| workflow.nodes[*index].id.as_str())
        .collect();
    for id in &order {
        let node = by_id[id.as_str()];
        let mut mine = BTreeSet::new();
        for need in node.needs.iter().filter(|n| by_id.contains_key(n.as_str())) {
            mine.insert(need.as_str());
            mine.extend(ancestors[need.as_str()].iter().copied());
            if ancestry_unknown.contains(need.as_str()) {
                ancestry_unknown.insert(node.id.as_str());
            }
        }
        ancestors.insert(node.id.as_str(), mine);
    }
    for node in &workflow.nodes {
        let (NodeKind::Agent { prompt, .. }, Some(mine)) =
            (&node.kind, ancestors.get(node.id.as_str()))
        else {
            continue;
        };
        for mapping in mappings(prompt) {
            if let Some(problem) = check_mapping(
                workflow,
                node,
                &mapping.token,
                mine,
                ancestry_unknown.contains(node.id.as_str()),
                &by_id,
                &opaque,
            ) {
                found.push(problem);
            }
        }
    }
    for (id, position) in &workflow.layout {
        if !by_id.contains_key(id.as_str()) {
            found.push(top(
                format!("layout.{id}"),
                format!("layout places node {id}, which does not exist"),
            ));
        }
        if !position.x.is_finite() || !position.y.is_finite() {
            found.push(top(
                format!("layout.{id}"),
                format!("the position of {id} is two finite numbers x and y"),
            ));
        }
    }
    // Order the problems by node, in the order of the definition.
    let place: BTreeMap<&str, usize> = workflow
        .nodes
        .iter()
        .enumerate()
        .rev()
        .map(|(index, node)| (node.id.as_str(), index))
        .collect();
    found.sort_by_key(|problem| {
        problem
            .node
            .as_deref()
            .and_then(|node| place.get(node).copied())
            .map_or(0, |index| index + 1)
    });
    Analysis {
        problems: found,
        order,
        stuck,
    }
}

fn check_inputs(inputs: &BTreeMap<String, InputSpec>, found: &mut Vec<Problem>) {
    if inputs.len() > MAX_INPUTS {
        found.push(top(
            "inputs",
            format!("a workflow declares at most {MAX_INPUTS} inputs"),
        ));
    }
    for (name, spec) in inputs {
        let field = format!("inputs.{name}");
        if !valid_name(name) {
            found.push(top(
                &field,
                format!("input {name:?} is not valid: a letter, then letters, digits, _ or -"),
            ));
        }
        match spec.kind {
            InputType::Enum if spec.values.is_empty() => {
                found.push(top(
                    &field,
                    format!("input {name}: an enum lists its values"),
                ));
            }
            InputType::Enum => {
                let unique: BTreeSet<&String> = spec.values.iter().collect();
                if unique.len() != spec.values.len()
                    || spec.values.iter().any(|v| v.is_empty() || v.len() > 256)
                {
                    found.push(top(
                        &field,
                        format!("input {name}: enum values are distinct and 1 to 256 characters"),
                    ));
                }
            }
            _ if !spec.values.is_empty() => {
                found.push(top(
                    &field,
                    format!("input {name}: only an enum lists values"),
                ));
            }
            _ => {}
        }
        if let Some(default) = &spec.default {
            if !spec.admits(default) {
                found.push(top(
                    &field,
                    format!("input {name}: its default is not {}", spec.expected()),
                ));
            }
        }
    }
}

/// The bounds and required settings of a node.
fn check_kind(node: &Node, found: &mut Vec<Problem>) {
    let id = node.id.as_str();
    match &node.kind {
        NodeKind::Wait { secs } => {
            if !(1..=MAX_WAIT_SECS).contains(secs) {
                found.push(at(
                    id,
                    "secs",
                    format!("secs is 1 to {MAX_WAIT_SECS} (seven days)"),
                ));
            }
        }
        NodeKind::Approval { timeout_secs } => {
            if timeout_secs.is_some_and(|secs| !(1..=MAX_APPROVAL_TIMEOUT_SECS).contains(&secs)) {
                found.push(at(
                    id,
                    "timeoutSecs",
                    format!("timeoutSecs is 1 to {MAX_APPROVAL_TIMEOUT_SECS} (thirty days)"),
                ));
            }
        }
        NodeKind::Agent {
            agent,
            prompt,
            vendor,
            model,
            timeout_secs,
            retries,
            max_cost_usd,
            output,
            ..
        } => {
            if agent.trim().is_empty() {
                found.push(at(id, "agent", "agent names the agent to run"));
            }
            if prompt.trim().is_empty() {
                found.push(at(
                    id,
                    "prompt",
                    "prompt says what the agent does; it is not empty",
                ));
            }
            if vendor.as_ref().is_some_and(|v| v.trim().is_empty()) {
                found.push(at(id, "vendor", "vendor is not empty"));
            }
            if model.as_ref().is_some_and(|m| m.trim().is_empty()) {
                found.push(at(id, "model", "model is not empty"));
            }
            if *timeout_secs == Some(0) {
                found.push(at(id, "timeoutSecs", "timeoutSecs is 1 or more"));
            }
            if retries.is_some_and(|n| n > MAX_NODE_RETRIES) {
                found.push(at(
                    id,
                    "retries",
                    format!("retries is 0 to {MAX_NODE_RETRIES}"),
                ));
            }
            if max_cost_usd.is_some_and(|cost| !cost.is_finite() || cost <= 0.0) {
                found.push(at(id, "maxCostUsd", "maxCostUsd is more than 0"));
            }
            if let Some(spec) = output {
                if let Err(why) = super::check_schema(&spec.schema) {
                    found.push(at(id, "output.schema", format!("output schema {why}")));
                }
            }
        }
    }
}

fn check_guard(node: &Node, when: &When, tested: &Node, opaque: bool, found: &mut Vec<Problem>) {
    let id = node.id.as_str();
    let mut problem = |field: &str, text: String| found.push(at(id, field, text));
    if when.is.is_some() && when.outcome.is_some() {
        return problem("when", "a guard sets is or outcome, not both".into());
    }
    if let Some(outcome) = when.outcome() {
        if !matches!(outcome, "completed" | "failed") {
            return problem(
                "when.outcome",
                "a guard's outcome is completed or failed".into(),
            );
        }
    }
    let Some(field) = &when.field else {
        if when.outcome().is_none() {
            return problem("when", "a guard names an outcome or a field".into());
        }
        if when.op.is_some() || when.value.is_some() {
            return problem(
                "when",
                "a guard compares a field: op and value need field".into(),
            );
        }
        return;
    };
    if when.outcome() == Some("failed") {
        return problem(
            "when.field",
            "a guard on a field reads a completed node, not a failed one".into(),
        );
    }
    // Whether the field is a number, from the tested node's output; not known
    // while that node cannot be read, so only its op and value are checked.
    let numeric = if opaque {
        None
    } else {
        let Some(schema) = output_schema(tested) else {
            return problem(
                "when.field",
                format!("its guard reads {}, which declares no output", tested.id),
            );
        };
        let Some(declared) = field_schema(schema, field) else {
            return problem(
                "when.field",
                format!(
                    "its guard reads field {field}, which the output of {} does not declare",
                    tested.id
                ),
            );
        };
        Some(matches!(
            declared.get("type").and_then(Value::as_str),
            Some("number" | "integer")
        ))
    };
    let op = when.op();
    match (op, &when.value) {
        (GuardOp::Exists, _) => {}
        (GuardOp::Eq | GuardOp::Ne, None) => {
            problem(
                "when.value",
                format!("guard op {} needs a value", op.as_str()),
            );
        }
        (GuardOp::Eq | GuardOp::Ne, Some(_)) => {}
        (GuardOp::In, Some(Value::Array(_))) => {}
        (GuardOp::In, _) => {
            problem("when.value", "guard op in needs a list as its value".into());
        }
        (GuardOp::Lt | GuardOp::Le | GuardOp::Gt | GuardOp::Ge, Some(Value::Number(_)))
            if numeric != Some(false) => {}
        (GuardOp::Lt | GuardOp::Le | GuardOp::Gt | GuardOp::Ge, _) => {
            problem(
                "when.op",
                format!(
                    "guard op {} compares numbers: field {field} and the value are numbers",
                    op.as_str()
                ),
            );
        }
    }
}

fn check_mapping(
    workflow: &Workflow,
    node: &Node,
    token: &str,
    ancestors: &BTreeSet<&str>,
    ancestry_unknown: bool,
    by_id: &BTreeMap<&str, &Node>,
    opaque: &BTreeSet<&str>,
) -> Option<Problem> {
    let id = node.id.as_str();
    let problem = |text: String| Some(at(id, "prompt", text));
    match source(token) {
        Some(Source::Input) => None,
        Some(Source::Named(name)) if workflow.inputs.contains_key(name) => None,
        Some(Source::Named(name)) => problem(format!(
            "mapping {token} reads input {name}, which the workflow does not declare"
        )),
        Some(Source::Output(from, field)) => {
            // While its ancestry is not known, a node that exists may be one.
            if !ancestors.contains(from) && !(ancestry_unknown && by_id.contains_key(from)) {
                return problem(format!(
                    "mapping {token} reads {from}, which is not an ancestor of {id}"
                ));
            }
            if opaque.contains(from) {
                // The node it reads cannot be read yet: its output is not known.
                return None;
            }
            let Some(schema) = output_schema(by_id[from]) else {
                return problem(format!(
                    "mapping {token} reads {from}, which declares no output"
                ));
            };
            if field_schema(schema, field).is_none() {
                return problem(format!(
                    "mapping {token} reads field {field}, which the output of {from} does not declare"
                ));
            }
            None
        }
        None => problem(format!(
            "mapping {token} is not inputs.<name> or nodes.<id>.output.<field>"
        )),
    }
}

/// The keys of each place in a workflow body.
const TOP_KEYS: &[&str] = &["id", "name", "inputs", "nodes", "layout"];
const INPUT_KEYS: &[&str] = &["type", "required", "default", "values"];
const NODE_KEYS: &[&str] = &["id", "kind", "needs", "when"];
const AGENT_KEYS: &[&str] = &[
    "agent",
    "prompt",
    "vendor",
    "model",
    "timeoutSecs",
    "retries",
    "maxCostUsd",
    "output",
];
const WHEN_KEYS: &[&str] = &["node", "is", "outcome", "field", "op", "value"];
const OUTPUT_KEYS: &[&str] = &["schema"];
const POSITION_KEYS: &[&str] = &["x", "y"];

/// Remove the keys of `map` that are not `known`, each a problem with its
/// path (`prefix` is the path of `map`, `field` its path from the node).
fn strip(
    map: &mut Map<String, Value>,
    known: &[&str],
    node: Option<&str>,
    prefix: &str,
    field: &str,
    found: &mut Vec<Problem>,
) {
    let unknown: Vec<String> = map
        .keys()
        .filter(|key| !known.contains(&key.as_str()))
        .cloned()
        .collect();
    for key in unknown {
        map.remove(&key);
        let join = |base: &str| {
            if base.is_empty() {
                key.clone()
            } else {
                format!("{base}.{key}")
            }
        };
        found.push(Problem {
            node: node.map(str::to_string),
            edge: None,
            field: join(field),
            message: format!("unknown key: {}", join(prefix)),
        });
    }
}

/// The keys of a workflow body that ax does not know, each with its path,
/// and the body without them. A save refuses them (OD-38); a stored
/// workflow that has them loads without them and says so.
pub fn unknown_keys(body: &Value) -> (Vec<Problem>, Value) {
    let mut found = Vec::new();
    let mut clean = body.clone();
    let Some(map) = clean.as_object_mut() else {
        return (found, clean);
    };
    strip(map, TOP_KEYS, None, "", "", &mut found);
    if let Some(Value::Object(inputs)) = map.get_mut("inputs") {
        for (name, spec) in inputs.iter_mut() {
            if let Value::Object(spec) = spec {
                let path = format!("inputs.{name}");
                strip(spec, INPUT_KEYS, None, &path, &path, &mut found);
            }
        }
    }
    if let Some(Value::Array(nodes)) = map.get_mut("nodes") {
        for (index, node) in nodes.iter_mut().enumerate() {
            let Value::Object(node) = node else { continue };
            let id = node.get("id").and_then(Value::as_str).map(str::to_string);
            let mut known: Vec<&str> = NODE_KEYS.to_vec();
            match node.get("kind").and_then(Value::as_str) {
                Some("agent") => known.extend_from_slice(AGENT_KEYS),
                Some("approval") => known.push("timeoutSecs"),
                Some("wait") => known.push("secs"),
                // An unknown kind is the parse's problem.
                _ => continue,
            }
            let path = format!("nodes[{index}]");
            strip(node, &known, id.as_deref(), &path, "", &mut found);
            if let Some(Value::Object(when)) = node.get_mut("when") {
                let path = format!("{path}.when");
                strip(when, WHEN_KEYS, id.as_deref(), &path, "when", &mut found);
            }
            if let Some(Value::Object(output)) = node.get_mut("output") {
                let path = format!("nodes[{index}].output");
                strip(
                    output,
                    OUTPUT_KEYS,
                    id.as_deref(),
                    &path,
                    "output",
                    &mut found,
                );
            }
        }
    }
    if let Some(Value::Object(layout)) = map.get_mut("layout") {
        for (id, position) in layout.iter_mut() {
            if let Value::Object(position) = position {
                let path = format!("layout.{id}");
                strip(position, POSITION_KEYS, None, &path, &path, &mut found);
            }
        }
    }
    (found, clean)
}

/// Read a body leniently: its unknown keys are left out and returned.
pub(super) fn parse_lenient(body: &Value) -> std::result::Result<(Workflow, Vec<Problem>), String> {
    let (unknown, clean) = unknown_keys(body);
    serde_json::from_value(clean)
        .map(|workflow| (workflow, unknown))
        .map_err(|error| error.to_string())
}

/// Every problem of a body as a caller sent it: its unknown keys, the
/// problems of the definition, and the checks of each agent node against
/// its agent. The answer is the list; only a store that cannot be read is
/// an error.
pub async fn check(registry: &Registry, body: &Value) -> Result<Vec<Problem>> {
    if !body.is_object() {
        return Ok(vec![top("", "a workflow is a JSON object")]);
    }
    // A kind is a name: the reader would take a number as the index of a kind (10-R24 S2).
    let kinds_named = body
        .get("nodes")
        .and_then(Value::as_array)
        .is_none_or(|nodes| nodes.iter().all(kind_is_name));
    let parsed = if kinds_named {
        parse_lenient(body)
    } else {
        Err("a node's kind is not a name".to_string())
    };
    let (mut found, workflow, unread) = match parsed {
        Ok((workflow, unknown)) => (unknown, workflow, Vec::new()),
        Err(error) => {
            let (mut unknown, clean) = unknown_keys(body);
            // A node that cannot be read is a problem on it, and the rest is
            // still checked (10-R20 S1).
            let (clean, unread) = unread_nodes(clean);
            match serde_json::from_value::<Workflow>(clean) {
                Ok(workflow) if !unread.is_empty() => (unknown, workflow, unread),
                _ => {
                    unknown.push(top("", format!("the workflow cannot be read: {error}")));
                    return Ok(unknown);
                }
            }
        }
    };
    // What the unread nodes' settings decide waits until they read; the
    // rest of them (id, needs, guard) and every other node are checked.
    let stand_ins = Unread {
        at: unread.iter().map(|u| u.index).collect(),
        needs: unread
            .iter()
            .filter(|u| u.needs_unknown)
            .map(|u| u.index)
            .collect(),
    };
    found.extend(analyse_with(&workflow, &stand_ins).problems);
    for (index, node) in workflow.nodes.iter().enumerate() {
        if stand_ins.at.contains(&index) {
            continue;
        }
        found.extend(agent_problems(registry, node).await?);
    }
    found.extend(unread.into_iter().flat_map(|u| u.problems));
    Ok(found)
}

/// Whether a node's kind, when it has one, is a name.
fn kind_is_name(node: &Value) -> bool {
    node.get("kind").is_none_or(Value::is_string)
}

/// A node of a body that cannot be read on its own: its index, the problems
/// on it, and whether its `needs` could not be read as names.
struct UnreadNode {
    index: usize,
    problems: Vec<Problem>,
    needs_unknown: bool,
}

/// The nodes of a body that cannot be read on their own, and the body with
/// each of them in place as an approval node with what of it can be read (its
/// id, the names it needs, its guard), so it and the other nodes can be
/// checked. Each part of such a node that cannot be read is a problem on its
/// own field: `needs`, `when`, and the rest of the node (named by its field
/// when the reader says which) (10-R23 S1, S3, S4).
fn unread_nodes(mut body: Value) -> (Value, Vec<UnreadNode>) {
    let mut found = Vec::new();
    let Some(Value::Array(nodes)) = body.get_mut("nodes") else {
        return (body, found);
    };
    for (index, node) in nodes.iter_mut().enumerate() {
        let whole = match serde_json::from_value::<Node>(node.clone()) {
            Err(error) => error.to_string(),
            Ok(_) if !kind_is_name(node) => "its kind is not a name".to_string(),
            Ok(_) => continue,
        };
        let Some(id) = node.get("id").and_then(Value::as_str).map(str::to_string) else {
            continue;
        };
        let mut problems = Vec::new();
        // Its needs: a list of names. Null and a bare name say what it needs
        // (none, that one); a list's names are what it needs (an entry that
        // is not a name names no node); anything else says nothing of it.
        let (needs, needs_unknown): (Vec<Value>, bool) = match node.get("needs") {
            None => (Vec::new(), false),
            Some(Value::Null) => (Vec::new(), false),
            Some(Value::String(name)) => (vec![Value::String(name.clone())], false),
            Some(Value::Array(names)) => (
                names.iter().filter(|n| n.is_string()).cloned().collect(),
                false,
            ),
            Some(_) => (Vec::new(), true),
        };
        if let Some(raw) = node.get("needs") {
            if let Err(error) = serde_json::from_value::<Vec<String>>(raw.clone()) {
                problems.push(at(
                    &id,
                    "needs",
                    format!("needs is a list of node ids: {error}"),
                ));
            }
        }
        // Its guard.
        let when = node.get("when").filter(|when| !when.is_null());
        let mut guard = None;
        if let Some(when) = when {
            match serde_json::from_value::<When>(when.clone()) {
                Ok(_) => guard = Some(when.clone()),
                Err(error) => problems.push(at(
                    &id,
                    "when",
                    format!("its guard cannot be read: {error}"),
                )),
            }
        }
        // The rest of it. A kind that is not a name is said as such (10-R24 S1); what the
        // rest of the node needs depends on its kind, so it waits for one.
        if !kind_is_name(node) {
            problems.push(at(
                &id,
                "kind",
                "kind is agent, approval or wait, written as a name",
            ));
        }
        let mut rest = node.clone();
        if let Some(map) = rest.as_object_mut() {
            map.remove("needs");
            map.remove("when");
        }
        if !kind_is_name(node) {
            // Said above.
        } else if let Err(error) = serde_json::from_value::<Node>(rest) {
            let error = error.to_string();
            let kind = node.get("kind").and_then(Value::as_str).unwrap_or_default();
            let (field, message) = if let Some(rest) = error.strip_prefix("missing field `") {
                let field = rest.split('`').next().unwrap_or_default().to_string();
                if field == "kind" {
                    (field, format!("this node cannot be read: {error}"))
                } else {
                    let message =
                        format!("{field} is required: this node cannot be read without it");
                    (field, message)
                }
            } else if error.contains("unknown variant") && error.contains(&format!("`{kind}`")) {
                (
                    "kind".to_string(),
                    format!("this node cannot be read: {error}"),
                )
            } else {
                (String::new(), format!("this node cannot be read: {error}"))
            };
            problems.push(at(&id, field, message));
        }
        if problems.is_empty() {
            problems.push(at(&id, "", format!("this node cannot be read: {whole}")));
        }
        let mut stand_in = Map::new();
        stand_in.insert("id".into(), Value::String(id));
        stand_in.insert("kind".into(), Value::String("approval".into()));
        if !needs.is_empty() {
            stand_in.insert("needs".into(), Value::Array(needs));
        }
        if let Some(guard) = guard {
            stand_in.insert("when".into(), guard);
        }
        *node = Value::Object(stand_in);
        found.push(UnreadNode {
            index,
            problems,
            needs_unknown,
        });
    }
    (body, found)
}

/// The checks of an agent node against its agent.
async fn agent_problems(registry: &Registry, node: &Node) -> Result<Vec<Problem>> {
    let NodeKind::Agent { agent, vendor, .. } = &node.kind else {
        return Ok(Vec::new());
    };
    let id = node.id.as_str();
    if agent.trim().is_empty() {
        return Ok(Vec::new());
    }
    let mut found = Vec::new();
    let record = match registry.get(agent).await {
        Ok(record) => record,
        Err(crate::Error::Storage(why)) => return Err(crate::Error::Storage(why)),
        Err(_) => {
            found.push(at(id, "agent", format!("agent {agent} does not exist")));
            return Ok(found);
        }
    };
    if record.archived {
        found.push(at(id, "agent", format!("agent {agent} is archived")));
    }
    if record.definition.kind == crate::model::AgentKind::Template {
        found.push(at(
            id,
            "agent",
            format!("agent {agent} is a template, which cannot run"),
        ));
    }
    if !record.enabled {
        found.push(at(
            id,
            "agent",
            format!("agent {agent} is disabled; enable it so the node can run"),
        ));
    }
    let narrowing = super::narrowing_problems(registry, node).await?;
    let vendor_widens = narrowing.iter().any(|p| p.field == "vendor");
    found.extend(narrowing);
    if vendor_widens {
        return Ok(found);
    }
    let own = match registry.resolve(agent, vendor.as_deref()).await {
        Ok(own) => own,
        Err(crate::Error::Storage(why)) => return Err(crate::Error::Storage(why)),
        Err(error) => {
            found.push(at(
                id,
                "agent",
                format!("agent {agent} cannot be read: {error}"),
            ));
            return Ok(found);
        }
    };
    let runs_with = vendor
        .clone()
        .or_else(|| own.merged.vendor.clone())
        .or_else(|| registry.module().machine.default_runtime);
    let Some(runtime) = runs_with else {
        found.push(at(
            id,
            "vendor",
            "no runtime: the agent names no vendor and the machine sets no default",
        ));
        return Ok(found);
    };
    if !registry.has_runtime(&runtime) {
        found.push(at(
            id,
            "vendor",
            format!("no runtime for vendor '{runtime}' on this machine"),
        ));
        return Ok(found);
    }
    // The grants a run needs on this runtime, as the executor decides them:
    // a restriction the runtime does not enforce refuses the run unless an
    // operator granted it on the agent (SPEC-05 X15, X16).
    let mut resolved = registry.resolve(agent, Some(&runtime)).await?;
    let granted = |key: &str| resolved.grants.contains_key(key);
    let (git, deploy) = (granted("git"), granted("deploy"));
    if !git {
        resolved.merged.permissions.git_push = false;
    }
    if !deploy {
        resolved.merged.permissions.deploy = false;
    }
    let enforced = crate::vendor::adapter(&runtime)
        .map(|adapter| adapter.enforced())
        .unwrap_or_default();
    let missing: Vec<&str> = crate::exec::unenforced_controls(&resolved, enforced)
        .into_iter()
        .filter(|(key, _)| !resolved.grants.contains_key(*key))
        .map(|(_, label)| label)
        .collect();
    if !missing.is_empty() {
        found.push(at(
            id,
            "agent",
            format!(
                "agent {agent} has no grant for {}: the runtime of vendor '{runtime}' does not \
                 enforce it, so a run is refused; an operator grants it on the agent",
                missing.join(", ")
            ),
        ));
    }
    Ok(found)
}
