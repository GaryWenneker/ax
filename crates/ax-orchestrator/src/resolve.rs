//! Merge the layers of an agent, lowest first, into the agent that runs.

use crate::error::{Error, Result};
use crate::model::{
    AgentDefinition, AgentKind, Fallback, ListMode, MemorySelector, Metadata, Patch, Scope,
};
use crate::narrow::{self, Budget, ExecutionPolicy, Limits, Permissions, Tools};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// The longest allowed chain: the agent and its ancestors together.
pub const MAX_CHAIN: usize = 8;

/// What a layer is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LayerKind {
    Agent,
    ProjectOverride,
    VendorOverride,
}

/// Where a layer came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LayerRef {
    pub kind: LayerKind,
    pub scope: Scope,
    pub id: String,
    pub version: i64,
}

/// One layer: its origin and what it sets.
#[derive(Debug, Clone, PartialEq)]
pub struct Layer {
    pub origin: LayerRef,
    pub patch: Patch,
}

/// The merged fields of a stack of layers.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Merged {
    pub instructions: String,
    pub vendor: Option<String>,
    pub model: Option<String>,
    pub fallbacks: Vec<Fallback>,
    pub tools: Tools,
    pub skills: Vec<String>,
    pub rules: Vec<String>,
    pub specs: Vec<String>,
    pub plans: Vec<String>,
    pub memory: MemorySelector,
    pub permissions: Permissions,
    pub budget: Budget,
    pub execution_policy: ExecutionPolicy,
    pub layers: Vec<LayerRef>,
}

/// A layer asked for more than the layers below it grant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Widening {
    pub field: &'static str,
    pub layer: usize,
}

/// An agent with its layers merged, as it would run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedAgent {
    pub id: String,
    pub name: String,
    pub description: String,
    pub kind: AgentKind,
    pub metadata: Metadata,
    /// The grants of the agent itself, not of its parents (SPEC-05 X15).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub grants: BTreeMap<String, crate::model::Grant>,
    /// The context settings of the agent itself.
    #[serde(default, skip_serializing_if = "crate::resolve::no_context")]
    pub context: crate::model::ContextSettings,
    /// The vendors any agent of the chain has an override for. Only the
    /// override of the vendor resolved for is merged (SPEC-06 V6).
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub override_vendors: BTreeSet<String>,
    /// The list fields any agent of the chain sets a list mode for; the
    /// merged lists already follow it.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub list_modes: BTreeSet<String>,
    #[serde(flatten)]
    pub merged: Merged,
}

pub(crate) fn no_context(settings: &crate::model::ContextSettings) -> bool {
    *settings == crate::model::ContextSettings::default()
}

fn merge_list<T: Clone + PartialEq>(base: &mut Vec<T>, items: &[T], mode: ListMode) {
    if mode == ListMode::Replace {
        base.clear();
    }
    for item in items {
        if !base.contains(item) {
            base.push(item.clone());
        }
    }
}

/// Merge layers, lowest first. The first layer grants; every later one may
/// only keep or narrow permissions, budget, execution limits and tools.
pub fn resolve_layers(layers: &[Layer]) -> std::result::Result<Merged, Widening> {
    let mut merged = Merged::default();
    let mut limits = Limits::default();
    for (index, layer) in layers.iter().enumerate() {
        let patch = &layer.patch;
        limits = narrow::apply(&limits, patch, index == 0).map_err(|field| Widening {
            field,
            layer: index,
        })?;
        if let Some(instructions) = &patch.instructions {
            merged.instructions = instructions.clone();
        }
        if patch.vendor.is_some() {
            merged.vendor = patch.vendor.clone();
        }
        if patch.model.is_some() {
            merged.model = patch.model.clone();
        }
        if let Some(memory) = &patch.memory {
            merged.memory = memory.clone();
        }
        let mode = |field: &str| patch.list_mode.get(field).copied().unwrap_or_default();
        if let Some(items) = &patch.fallbacks {
            merge_list(&mut merged.fallbacks, items, mode("fallbacks"));
        }
        if let Some(items) = &patch.skills {
            merge_list(&mut merged.skills, items, mode("skills"));
        }
        if let Some(items) = &patch.rules {
            merge_list(&mut merged.rules, items, mode("rules"));
        }
        if let Some(items) = &patch.specs {
            merge_list(&mut merged.specs, items, mode("specs"));
        }
        if let Some(items) = &patch.plans {
            merge_list(&mut merged.plans, items, mode("plans"));
        }
        merged.layers.push(layer.origin.clone());
    }
    merged.permissions = limits.permissions;
    merged.budget = limits.budget;
    merged.execution_policy = limits.execution_policy;
    merged.tools = limits.tools;
    Ok(merged)
}

/// The agent and its ancestors, root first. Refuses a missing parent, a cycle
/// and a chain longer than [`MAX_CHAIN`].
pub fn chain<'a>(
    agents: &'a BTreeMap<String, AgentDefinition>,
    id: &str,
) -> Result<Vec<&'a AgentDefinition>> {
    let mut found: Vec<&AgentDefinition> = Vec::new();
    let mut next = agents
        .get(id)
        .ok_or_else(|| Error::not_found("agent", id.to_string()))?;
    loop {
        found.push(next);
        let Some(parent) = &next.parent else { break };
        if found.iter().any(|seen| &seen.id == parent) {
            let mut path: Vec<String> = found.iter().map(|seen| seen.id.clone()).collect();
            path.push(parent.clone());
            return Err(Error::Cycle(path));
        }
        if found.len() == MAX_CHAIN {
            return Err(Error::ChainTooLong(id.to_string()));
        }
        next = agents.get(parent).ok_or_else(|| Error::MissingReference {
            kind: "parent".into(),
            id: parent.clone(),
        })?;
    }
    found.reverse();
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(id: &str, parent: Option<&str>) -> (String, AgentDefinition) {
        let definition = AgentDefinition {
            id: id.into(),
            name: id.into(),
            parent: parent.map(String::from),
            ..AgentDefinition::default()
        };
        (id.to_string(), definition)
    }

    #[test]
    fn a_chain_is_listed_root_first() {
        let agents: BTreeMap<_, _> = [
            agent("root", None),
            agent("mid", Some("root")),
            agent("leaf", Some("mid")),
        ]
        .into();
        let ids = |id: &str| -> Vec<String> {
            chain(&agents, id)
                .unwrap()
                .iter()
                .map(|found| found.id.clone())
                .collect()
        };
        assert_eq!(ids("leaf"), ["root", "mid", "leaf"]);
        assert_eq!(ids("root"), ["root"]);
        assert_eq!(
            chain(&agents, "ghost").unwrap_err(),
            Error::not_found("agent", "ghost")
        );
    }

    #[test]
    fn an_empty_stack_resolves_to_the_most_restrictive_agent() {
        let merged = resolve_layers(&[]).unwrap();
        assert_eq!(merged, Merged::default());
        assert_eq!(
            merged.permissions.filesystem,
            crate::model::Filesystem::None
        );
        assert_eq!(merged.permissions.network, crate::model::Network::None);
        assert!(!merged.permissions.deploy && !merged.permissions.git_push);
    }
}
