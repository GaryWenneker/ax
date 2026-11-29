//! What an agent may do and spend, and the rule that a higher layer can only
//! keep or narrow what the layers below it grant.

use crate::model::{Filesystem, Network, Patch};
use serde::Serialize;
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Permissions {
    pub filesystem: Filesystem,
    pub network: Network,
    pub git_commit: bool,
    pub git_push: bool,
    pub git_branches: BTreeSet<String>,
    pub deploy: bool,
}

/// `None` means no limit.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Budget {
    pub max_cost_usd: Option<f64>,
    pub max_input_tokens: Option<u64>,
    pub max_output_tokens: Option<u64>,
    pub max_duration_secs: Option<u64>,
    pub max_turns: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecutionPolicy {
    pub timeout_secs: Option<u64>,
    pub max_retries: Option<u64>,
    pub requires_approval: bool,
}

/// `allow: None` means no allowlist was declared by any layer.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tools {
    pub allow: Option<BTreeSet<String>>,
    pub deny: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Limits {
    pub permissions: Permissions,
    pub budget: Budget,
    pub execution_policy: ExecutionPolicy,
    pub tools: Tools,
}

fn within(asked: &Network, granted: &Network) -> bool {
    match (asked, granted) {
        (Network::None, _) | (_, Network::Any) => true,
        (Network::Allowlist(asked), Network::Allowlist(granted)) => asked.is_subset(granted),
        _ => false,
    }
}

/// A flag that grants something when true: it may be turned on only where
/// the layers below already have it on.
fn grant(below: bool, patch: Option<bool>, root: bool) -> Option<bool> {
    match patch {
        None => Some(below),
        Some(true) if !root && !below => None,
        Some(value) => Some(value),
    }
}

/// A numeric ceiling: absent inherits, `null` removes it, a number sets it.
/// Above the root, a ceiling can be added or lowered, never raised or removed.
fn ceiling<T: PartialOrd + Copy>(
    below: Option<T>,
    patch: Option<Option<T>>,
    root: bool,
) -> Option<Option<T>> {
    match (patch, below) {
        (None, _) => Some(below),
        (Some(value), _) if root => Some(value),
        (Some(None), Some(_)) => None,
        (Some(Some(value)), Some(limit)) if value > limit => None,
        (Some(value), _) => Some(value),
    }
}

/// Apply one layer over the limits below it. `root` is the lowest layer: it
/// grants, so nothing is compared. Any other layer that asks for more than
/// `below` returns the name of the first field that does.
pub fn apply(below: &Limits, patch: &Patch, root: bool) -> Result<Limits, &'static str> {
    let mut next = below.clone();
    if let Some(permissions) = &patch.permissions {
        let granted = &below.permissions;
        if let Some(filesystem) = permissions.filesystem {
            if !root && filesystem > granted.filesystem {
                return Err("permissions.filesystem");
            }
            next.permissions.filesystem = filesystem;
        }
        if let Some(network) = &permissions.network {
            if !root && !within(network, &granted.network) {
                return Err("permissions.network");
            }
            next.permissions.network = network.clone();
        }
        next.permissions.git_commit = grant(granted.git_commit, permissions.git_commit, root)
            .ok_or("permissions.gitCommit")?;
        next.permissions.git_push =
            grant(granted.git_push, permissions.git_push, root).ok_or("permissions.gitPush")?;
        if let Some(branches) = &permissions.git_branches {
            if !root && !branches.is_subset(&granted.git_branches) {
                return Err("permissions.gitBranches");
            }
            next.permissions.git_branches = branches.clone();
        }
        next.permissions.deploy =
            grant(granted.deploy, permissions.deploy, root).ok_or("permissions.deploy")?;
    }
    if let Some(budget) = &patch.budget {
        let granted = &below.budget;
        next.budget.max_cost_usd =
            ceiling(granted.max_cost_usd, budget.max_cost_usd, root).ok_or("budget.maxCostUsd")?;
        next.budget.max_input_tokens =
            ceiling(granted.max_input_tokens, budget.max_input_tokens, root)
                .ok_or("budget.maxInputTokens")?;
        next.budget.max_output_tokens =
            ceiling(granted.max_output_tokens, budget.max_output_tokens, root)
                .ok_or("budget.maxOutputTokens")?;
        next.budget.max_duration_secs =
            ceiling(granted.max_duration_secs, budget.max_duration_secs, root)
                .ok_or("budget.maxDurationSecs")?;
        next.budget.max_turns =
            ceiling(granted.max_turns, budget.max_turns, root).ok_or("budget.maxTurns")?;
    }
    if let Some(policy) = &patch.execution_policy {
        let granted = &below.execution_policy;
        next.execution_policy.timeout_secs =
            ceiling(granted.timeout_secs, policy.timeout_secs, root)
                .ok_or("executionPolicy.timeoutSecs")?;
        next.execution_policy.max_retries = ceiling(granted.max_retries, policy.max_retries, root)
            .ok_or("executionPolicy.maxRetries")?;
        if let Some(requires) = policy.requires_approval {
            if !root && granted.requires_approval && !requires {
                return Err("executionPolicy.requiresApproval");
            }
            next.execution_policy.requires_approval = requires;
        }
    }
    if let Some(tools) = &patch.tools {
        let granted = &below.tools;
        if let Some(allow) = &tools.allow {
            if let (false, Some(ceiling)) = (root, &granted.allow) {
                if !allow.is_subset(ceiling) {
                    return Err("tools.allow");
                }
            }
            next.tools.allow = Some(allow.clone());
        }
        if let Some(deny) = &tools.deny {
            if !root && !deny.is_superset(&granted.deny) {
                return Err("tools.deny");
            }
            next.tools.deny = deny.clone();
        }
    }
    Ok(next)
}
