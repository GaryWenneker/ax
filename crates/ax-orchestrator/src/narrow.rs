//! What an agent may do and spend, and the rule that a higher layer can only
//! keep or narrow what the layers below it grant.

use crate::model::{Filesystem, Network, Patch};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// What an agent may touch. The default grants nothing.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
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
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Budget {
    pub max_cost_usd: Option<f64>,
    pub max_input_tokens: Option<u64>,
    pub max_output_tokens: Option<u64>,
    pub max_duration_secs: Option<u64>,
    pub max_turns: Option<u64>,
}

/// Limits on one run. `None` means no limit.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecutionPolicy {
    pub timeout_secs: Option<u64>,
    pub max_retries: Option<u64>,
    pub requires_approval: bool,
    /// Keep the run's Git worktree when the run ends (SPEC-05 X9). Not a
    /// permission: any layer may set it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keep_worktree: bool,
    /// Parent environment variables asked for. Not a permission: each one
    /// still needs its grant on the agent that runs.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub env: BTreeSet<String>,
}

/// `allow: None` means no allowlist was declared by any layer.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tools {
    pub allow: Option<BTreeSet<String>>,
    pub deny: BTreeSet<String>,
}

/// Everything a higher layer may only keep or narrow.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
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
        if let Some(keep) = policy.keep_worktree {
            next.execution_policy.keep_worktree = keep;
        }
        if let Some(env) = &policy.env {
            next.execution_policy.env = env.clone();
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{BudgetPatch, ExecutionPolicyPatch, PermissionsPatch, ToolsPatch};

    fn granted() -> Limits {
        Limits {
            permissions: Permissions {
                filesystem: Filesystem::Read,
                network: Network::None,
                git_commit: false,
                git_push: false,
                git_branches: ["main".to_string()].into(),
                deploy: false,
            },
            budget: Budget {
                max_cost_usd: Some(5.0),
                max_turns: Some(10),
                ..Budget::default()
            },
            execution_policy: ExecutionPolicy {
                timeout_secs: Some(60),
                max_retries: Some(1),
                requires_approval: true,
                keep_worktree: false,
                env: BTreeSet::new(),
            },
            tools: Tools {
                allow: Some(["read".to_string()].into()),
                deny: ["rm".to_string()].into(),
            },
        }
    }

    fn asks_for_more() -> Patch {
        Patch {
            permissions: Some(PermissionsPatch {
                filesystem: Some(Filesystem::Write),
                network: Some(Network::Any),
                git_commit: Some(true),
                git_push: Some(true),
                git_branches: Some(["main".to_string(), "dev".to_string()].into()),
                deploy: Some(true),
            }),
            budget: Some(BudgetPatch {
                max_cost_usd: Some(Some(50.0)),
                max_turns: Some(None),
                ..BudgetPatch::default()
            }),
            execution_policy: Some(ExecutionPolicyPatch {
                timeout_secs: Some(Some(600)),
                max_retries: Some(None),
                requires_approval: Some(false),
                keep_worktree: None,
                env: None,
            }),
            tools: Some(ToolsPatch {
                allow: Some(["read".to_string(), "bash".to_string()].into()),
                deny: Some(Default::default()),
            }),
            ..Patch::default()
        }
    }

    #[test]
    fn a_root_layer_grants_whatever_it_asks_even_over_existing_limits() {
        let next = apply(&granted(), &asks_for_more(), true).unwrap();
        assert_eq!(next.permissions.filesystem, Filesystem::Write);
        assert_eq!(next.permissions.network, Network::Any);
        assert!(
            next.permissions.git_commit && next.permissions.git_push && next.permissions.deploy
        );
        assert_eq!(next.permissions.git_branches.len(), 2);
        assert_eq!(next.budget.max_cost_usd, Some(50.0));
        assert_eq!(next.budget.max_turns, None);
        assert_eq!(next.execution_policy.timeout_secs, Some(600));
        assert_eq!(next.execution_policy.max_retries, None);
        assert!(!next.execution_policy.requires_approval);
        assert_eq!(next.tools.allow.as_ref().map(|allow| allow.len()), Some(2));
        assert!(next.tools.deny.is_empty());
    }

    #[test]
    fn the_same_layer_above_the_root_is_refused_field_by_field() {
        let full = asks_for_more();
        let only = |edit: fn(&mut Patch, &Patch)| {
            let mut patch = Patch::default();
            edit(&mut patch, &full);
            apply(&granted(), &patch, false).unwrap_err()
        };
        let permission = |edit: fn(&mut PermissionsPatch, PermissionsPatch)| {
            let mut permissions = PermissionsPatch::default();
            edit(&mut permissions, asks_for_more().permissions.unwrap());
            let patch = Patch {
                permissions: Some(permissions),
                ..Patch::default()
            };
            apply(&granted(), &patch, false).unwrap_err()
        };
        assert_eq!(
            permission(|p, full| p.filesystem = full.filesystem),
            "permissions.filesystem"
        );
        assert_eq!(
            permission(|p, full| p.network = full.network),
            "permissions.network"
        );
        assert_eq!(
            permission(|p, full| p.git_commit = full.git_commit),
            "permissions.gitCommit"
        );
        assert_eq!(
            permission(|p, full| p.git_push = full.git_push),
            "permissions.gitPush"
        );
        assert_eq!(
            permission(|p, full| p.git_branches = full.git_branches),
            "permissions.gitBranches"
        );
        assert_eq!(
            permission(|p, full| p.deploy = full.deploy),
            "permissions.deploy"
        );
        assert_eq!(
            only(|patch, full| patch.budget = full.budget.clone()),
            "budget.maxCostUsd"
        );
        assert_eq!(
            only(|patch, full| patch.execution_policy = full.execution_policy.clone()),
            "executionPolicy.timeoutSecs"
        );
        assert_eq!(
            only(|patch, full| patch.tools = full.tools.clone()),
            "tools.allow"
        );
        let budget = |budget: BudgetPatch| {
            let patch = Patch {
                budget: Some(budget),
                ..Patch::default()
            };
            apply(&granted(), &patch, false)
        };
        assert_eq!(
            budget(BudgetPatch {
                max_turns: Some(None),
                ..Default::default()
            })
            .unwrap_err(),
            "budget.maxTurns"
        );
        // A limit where the layers below have none is a narrowing.
        let next = budget(BudgetPatch {
            max_input_tokens: Some(Some(100)),
            max_output_tokens: Some(Some(200)),
            max_duration_secs: Some(Some(300)),
            max_cost_usd: Some(Some(5.0)),
            max_turns: Some(Some(10)),
        })
        .unwrap();
        assert_eq!(next.budget.max_input_tokens, Some(100));
        assert_eq!(next.budget.max_output_tokens, Some(200));
        assert_eq!(next.budget.max_duration_secs, Some(300));
        assert_eq!(
            next.budget.max_cost_usd,
            Some(5.0),
            "equal is not a widening"
        );
        let policy = |policy: ExecutionPolicyPatch| {
            let patch = Patch {
                execution_policy: Some(policy),
                ..Patch::default()
            };
            apply(&granted(), &patch, false)
        };
        assert_eq!(
            policy(ExecutionPolicyPatch {
                max_retries: Some(Some(2)),
                ..Default::default()
            })
            .unwrap_err(),
            "executionPolicy.maxRetries"
        );
        assert_eq!(
            policy(ExecutionPolicyPatch {
                requires_approval: Some(false),
                ..Default::default()
            })
            .unwrap_err(),
            "executionPolicy.requiresApproval"
        );
        let tools = Patch {
            tools: Some(ToolsPatch {
                allow: None,
                deny: Some(Default::default()),
            }),
            ..Patch::default()
        };
        assert_eq!(apply(&granted(), &tools, false).unwrap_err(), "tools.deny");
        assert_eq!(
            apply(&granted(), &Patch::default(), false).unwrap(),
            granted()
        );
    }
}
