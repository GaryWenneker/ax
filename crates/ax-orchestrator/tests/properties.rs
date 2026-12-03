//! Property tests for layer merging. The oracle below is written apart from
//! `narrow.rs`: it folds the same patches with its own comparison code.

use ax_orchestrator::resolve::{resolve_layers, Layer, LayerKind, LayerRef};
use ax_orchestrator::{
    BudgetPatch, ExecutionPolicyPatch, Filesystem, ListMode, Network, Patch, PermissionsPatch,
    Scope, ToolsPatch,
};
use proptest::prelude::*;
use std::collections::BTreeSet;

fn set(items: &[&str], mask: u8) -> BTreeSet<String> {
    items
        .iter()
        .enumerate()
        .filter(|(index, _)| mask & (1 << index) != 0)
        .map(|(_, item)| item.to_string())
        .collect()
}

fn filesystem() -> impl Strategy<Value = Option<Filesystem>> {
    prop_oneof![
        Just(None),
        Just(Some(Filesystem::None)),
        Just(Some(Filesystem::Read)),
        Just(Some(Filesystem::Write)),
    ]
}

fn network() -> impl Strategy<Value = Option<Network>> {
    prop_oneof![
        Just(None),
        Just(Some(Network::None)),
        Just(Some(Network::Any)),
        (0u8..4).prop_map(|mask| Some(Network::Allowlist(set(&["a.example", "b.example"], mask)))),
    ]
}

fn flag() -> impl Strategy<Value = Option<bool>> {
    prop_oneof![Just(None), Just(Some(false)), Just(Some(true))]
}

fn subset(items: &'static [&'static str]) -> impl Strategy<Value = Option<BTreeSet<String>>> {
    prop_oneof![
        Just(None),
        (0u8..(1 << items.len())).prop_map(move |mask| Some(set(items, mask))),
    ]
}

fn limit() -> impl Strategy<Value = Option<Option<u64>>> {
    prop_oneof![
        Just(None),
        Just(Some(None)),
        Just(Some(Some(1))),
        Just(Some(Some(5))),
        Just(Some(Some(10))),
    ]
}

fn skills() -> impl Strategy<Value = (Option<Vec<String>>, bool)> {
    (
        prop_oneof![
            Just(None),
            proptest::collection::vec(prop_oneof![Just("x"), Just("y"), Just("z")], 0..4)
                .prop_map(|items| Some(items.into_iter().map(String::from).collect())),
        ],
        any::<bool>(),
    )
}

prop_compose! {
    fn patch()(
        fs in filesystem(),
        net in network(),
        commit in flag(),
        push in flag(),
        deploy in flag(),
        approval in flag(),
        branches in subset(&["main", "dev"]),
        limits in proptest::array::uniform7(limit()),
        allow in subset(&["read", "edit"]),
        deny in subset(&["rm", "curl"]),
        (skills, append) in skills(),
        model in prop_oneof![Just(None), Just(Some("m1".to_string())), Just(Some("m2".to_string()))],
    ) -> Patch {
        Patch {
            model,
            skills,
            list_mode: if append {
                [("skills".to_string(), ListMode::Append)].into()
            } else {
                Default::default()
            },
            tools: Some(ToolsPatch { allow, deny }),
            permissions: Some(PermissionsPatch {
                filesystem: fs,
                network: net,
                git_commit: commit,
                git_push: push,
                git_branches: branches,
                deploy,
            }),
            budget: Some(BudgetPatch {
                max_cost_usd: limits[0].map(|inner| inner.map(|n| n as f64)),
                max_input_tokens: limits[1],
                max_output_tokens: limits[2],
                max_duration_secs: limits[3],
                max_turns: limits[4],
            }),
            execution_policy: Some(ExecutionPolicyPatch {
                timeout_secs: limits[5],
                max_retries: limits[6],
                requires_approval: approval,
                keep_worktree: None,
                env: None,
            }),
            ..Patch::default()
        }
    }
}

fn layers(patches: &[Patch]) -> Vec<Layer> {
    patches
        .iter()
        .enumerate()
        .map(|(index, patch)| Layer {
            origin: LayerRef {
                kind: LayerKind::Agent,
                scope: Scope::Project,
                id: format!("a{index}"),
                version: 1,
            },
            patch: patch.clone(),
        })
        .collect()
}

/// The oracle's own state: what the layers so far grant.
#[derive(Debug, Clone, Default, PartialEq)]
struct Granted {
    fs: u8,
    net: Net,
    commit: bool,
    push: bool,
    deploy: bool,
    approval: bool,
    branches: BTreeSet<String>,
    limits: [Option<u64>; 7],
    allow: Option<BTreeSet<String>>,
    deny: BTreeSet<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
enum Net {
    #[default]
    Off,
    Hosts(BTreeSet<String>),
    All,
}

fn net(network: &Network) -> Net {
    match network {
        Network::None => Net::Off,
        Network::Allowlist(hosts) => Net::Hosts(hosts.clone()),
        Network::Any => Net::All,
    }
}

fn net_within(asked: &Net, granted: &Net) -> bool {
    match (asked, granted) {
        (Net::Off, _) | (_, Net::All) => true,
        (Net::Hosts(a), Net::Hosts(g)) => a.iter().all(|host| g.contains(host)),
        _ => false,
    }
}

fn patch_limits(patch: &Patch) -> [Option<Option<u64>>; 7] {
    let budget = patch.budget.clone().unwrap_or_default();
    let policy = patch.execution_policy.clone().unwrap_or_default();
    [
        budget.max_cost_usd.map(|inner| inner.map(|n| n as u64)),
        budget.max_input_tokens,
        budget.max_output_tokens,
        budget.max_duration_secs,
        budget.max_turns,
        policy.timeout_secs,
        policy.max_retries,
    ]
}

/// Fold one layer into the oracle state. Returns false when the layer asks
/// for more than `granted`; the root layer may ask for anything.
fn fold(granted: &mut Granted, patch: &Patch, root: bool) -> bool {
    let mut within = true;
    let permissions = patch.permissions.clone().unwrap_or_default();
    if let Some(fs) = permissions.filesystem {
        let level = fs as u8;
        within &= level <= granted.fs;
        granted.fs = level;
    }
    if let Some(network) = &permissions.network {
        let asked = net(network);
        within &= net_within(&asked, &granted.net);
        granted.net = asked;
    }
    for (asked, slot) in [
        (permissions.git_commit, &mut granted.commit),
        (permissions.git_push, &mut granted.push),
        (permissions.deploy, &mut granted.deploy),
    ] {
        if let Some(value) = asked {
            within &= !value || *slot;
            *slot = value;
        }
    }
    if let Some(value) = patch
        .execution_policy
        .as_ref()
        .and_then(|policy| policy.requires_approval)
    {
        within &= value || !granted.approval;
        granted.approval = value;
    }
    if let Some(branches) = &permissions.git_branches {
        within &= branches.is_subset(&granted.branches);
        granted.branches = branches.clone();
    }
    for (index, asked) in patch_limits(patch).into_iter().enumerate() {
        match (asked, granted.limits[index]) {
            (None, _) => {}
            (Some(None), Some(_)) => within = false,
            (Some(Some(value)), Some(ceiling)) if value > ceiling => within = false,
            (Some(value), _) => granted.limits[index] = value,
        }
    }
    let tools = patch.tools.clone().unwrap_or_default();
    if let Some(allow) = tools.allow {
        if let Some(ceiling) = &granted.allow {
            within &= allow.is_subset(ceiling);
        }
        granted.allow = Some(allow);
    }
    if let Some(deny) = tools.deny {
        within &= deny.is_superset(&granted.deny);
        granted.deny = deny;
    }
    root || within
}

fn oracle(patches: &[Patch]) -> Option<Granted> {
    let mut granted = Granted::default();
    for (index, patch) in patches.iter().enumerate() {
        if !fold(&mut granted, patch, index == 0) {
            return None;
        }
    }
    Some(granted)
}

fn expected_skills(patches: &[Patch]) -> Vec<String> {
    let mut merged: Vec<String> = Vec::new();
    for patch in patches {
        let Some(skills) = &patch.skills else {
            continue;
        };
        if patch.list_mode.get("skills") != Some(&ListMode::Append) {
            merged.clear();
        }
        for skill in skills {
            if !merged.contains(skill) {
                merged.push(skill.clone());
            }
        }
    }
    merged
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]

    /// Test 24, both directions: a stack is accepted exactly when no layer
    /// above the root widens, and what it resolves to is what the layers grant.
    #[test]
    fn the_resolved_agent_never_exceeds_any_layer(
        patches in proptest::collection::vec(patch(), 1..=5)
    ) {
        let resolved = resolve_layers(&layers(&patches));
        match oracle(&patches) {
            None => prop_assert!(resolved.is_err(), "accepted a widening stack"),
            Some(granted) => {
                let merged = resolved.expect("refused a stack that only narrows");
                let permissions = &merged.permissions;
                prop_assert_eq!(permissions.filesystem as u8, granted.fs);
                prop_assert_eq!(net(&permissions.network), granted.net);
                prop_assert_eq!(permissions.git_commit, granted.commit);
                prop_assert_eq!(permissions.git_push, granted.push);
                prop_assert_eq!(permissions.deploy, granted.deploy);
                prop_assert_eq!(&permissions.git_branches, &granted.branches);
                prop_assert_eq!(merged.execution_policy.requires_approval, granted.approval);
                prop_assert_eq!(
                    [
                        merged.budget.max_cost_usd.map(|n| n as u64),
                        merged.budget.max_input_tokens,
                        merged.budget.max_output_tokens,
                        merged.budget.max_duration_secs,
                        merged.budget.max_turns,
                        merged.execution_policy.timeout_secs,
                        merged.execution_policy.max_retries,
                    ],
                    granted.limits
                );
                prop_assert_eq!(&merged.tools.allow, &granted.allow);
                prop_assert_eq!(&merged.tools.deny, &granted.deny);
                prop_assert_eq!(merged.layers.len(), patches.len());
            }
        }
    }

    /// Every prefix of an accepted stack is accepted, and each later layer
    /// leaves every limit at or below the prefix's.
    #[test]
    fn an_accepted_stack_only_narrows_from_layer_to_layer(
        patches in proptest::collection::vec(patch(), 2..=5)
    ) {
        let all = layers(&patches);
        prop_assert!(resolve_layers(&all[..1]).is_ok(), "a root layer grants; it is never refused");
        if let Ok(full) = resolve_layers(&all) {
            for cut in 1..all.len() {
                let prefix = resolve_layers(&all[..cut]).expect("a prefix of an accepted stack");
                prop_assert!(full.permissions.filesystem <= prefix.permissions.filesystem);
                prop_assert!(net_within(
                    &net(&full.permissions.network),
                    &net(&prefix.permissions.network)
                ));
                prop_assert!(!full.permissions.git_push || prefix.permissions.git_push);
                prop_assert!(!full.permissions.deploy || prefix.permissions.deploy);
                prop_assert!(!prefix.execution_policy.requires_approval
                    || full.execution_policy.requires_approval);
                if let Some(ceiling) = prefix.budget.max_cost_usd {
                    prop_assert!(full.budget.max_cost_usd.is_some_and(|n| n <= ceiling));
                }
                if let Some(ceiling) = prefix.execution_policy.timeout_secs {
                    prop_assert!(full.execution_policy.timeout_secs.is_some_and(|n| n <= ceiling));
                }
            }
        }
    }

    /// Test 17: the same layers give the same bytes, also after a round trip
    /// through JSON, which rebuilds every map.
    #[test]
    fn resolve_is_deterministic(patches in proptest::collection::vec(patch(), 1..=5)) {
        let first = resolve_layers(&layers(&patches));
        let second = resolve_layers(&layers(&patches));
        prop_assert_eq!(&first, &second);
        prop_assert!(patches.len() > 1 || first.is_ok(), "a root layer grants; it is never refused");
        let round_trip: Vec<Patch> = patches
            .iter()
            .map(|patch| serde_json::from_str(&serde_json::to_string(patch).unwrap()).unwrap())
            .collect();
        prop_assert_eq!(&round_trip, &patches);
        let third = resolve_layers(&layers(&round_trip));
        if let (Ok(a), Ok(b)) = (&first, &third) {
            prop_assert_eq!(
                ax_orchestrator::canonical_json(a).unwrap(),
                ax_orchestrator::canonical_json(b).unwrap()
            );
            prop_assert_eq!(&a.skills, &expected_skills(&patches));
            let model = patches.iter().rev().find_map(|patch| patch.model.clone());
            prop_assert_eq!(&a.model, &model);
        } else {
            prop_assert_eq!(first.is_err(), third.is_err());
        }
    }
}
