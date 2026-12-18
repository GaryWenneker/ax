//! Hierarchical policy layers: company → workspace → project → private.
//!
//! Precedence (later wins on same rule/skill id via upsert):
//! 1. `~/.ax/global_policy/` (company)
//! 2. Workspace root `.ax/policy/` then `.agents/` (when `ax.json` has `members`)
//! 3. Project / member `.ax/policy/` (legacy) then `.agents/`
//! 4. `~/.ax/private_policy/` (private user)
//! 5. Project `.ax/policy-inactive/` (items disabled in this project, local only;
//!    a company or private-user rule disabled here gets a copy in this layer)
//! 6. `<project>/.ax/policy-private/` (private project)

use std::path::{Path, PathBuf};

use crate::types::PolicyScope;

/// One merge layer: directory root + scope stamp for DB rows.
#[derive(Debug, Clone)]
pub struct PolicyLayer {
    pub dir: PathBuf,
    pub scope: PolicyScope,
    /// When set, this layer comes from `policy.roots` (external/sibling mount).
    pub root_id: Option<String>,
    /// When true, import keeps each file's frontmatter `scope` (inactive overlay).
    pub preserve_item_scope: bool,
}

impl PolicyLayer {
    fn builtin(dir: PathBuf, scope: PolicyScope) -> Self {
        Self {
            dir,
            scope,
            root_id: None,
            preserve_item_scope: false,
        }
    }
}

/// Ordered policy directory roots to merge (lowest → highest precedence).
/// Only includes directories that already exist (private dirs are created on first save).
pub fn policy_layer_dirs(project_root: &Path) -> Vec<PathBuf> {
    policy_layers(project_root)
        .into_iter()
        .map(|l| l.dir)
        .collect()
}

/// Ordered layers with scope metadata (lowest → highest precedence).
///
/// Built-in scope dirs are merged first; configured [`crate::config::PolicyRoot`]
/// mounts are inserted immediately after the matching built-in scope layer.
pub fn policy_layers(project_root: &Path) -> Vec<PolicyLayer> {
    // Read the config, the workspace root and the agents folders once; the
    // roots are grouped by scope in memory below.
    let roots = crate::config::load_policy_roots(project_root);
    let workspace = find_workspace_root(project_root);
    let home = crate::paths::home_dir();
    let local_agents = crate::agents_share::agents_dir(project_root);
    let local_legacy = crate::agents_share::legacy_policy_dir(project_root);
    let mut layers = Vec::new();

    if let Some(home) = &home {
        let global = home.join(".ax").join("global_policy");
        if global.is_dir() {
            layers.push(PolicyLayer::builtin(global, PolicyScope::Company));
        }
    }
    push_root_layers(&mut layers, &roots, PolicyScope::Company);

    if let Some(ws) = &workspace {
        let ws_legacy = crate::agents_share::legacy_policy_dir(ws);
        let ws_agents = crate::agents_share::agents_dir(ws);
        if ws_legacy.is_dir() && ws_legacy != local_legacy {
            layers.push(PolicyLayer::builtin(ws_legacy, PolicyScope::Workspace));
        }
        if ws_agents.is_dir() && ws_agents != local_agents {
            layers.push(PolicyLayer::builtin(ws_agents, PolicyScope::Workspace));
        }
    }
    push_root_layers(&mut layers, &roots, PolicyScope::Workspace);

    if local_legacy.is_dir() {
        layers.push(PolicyLayer::builtin(local_legacy, PolicyScope::Project));
    }
    if local_agents.is_dir() {
        layers.push(PolicyLayer::builtin(local_agents, PolicyScope::Project));
    }
    push_root_layers(&mut layers, &roots, PolicyScope::Project);

    if let Some(home) = &home {
        let private_user = home.join(".ax").join("private_policy");
        if private_user.is_dir() {
            layers.push(PolicyLayer::builtin(private_user, PolicyScope::PrivateUser));
        }
    }
    push_root_layers(&mut layers, &roots, PolicyScope::PrivateUser);

    // After every layer shared with other projects (company, workspace, project,
    // private user), so a rule disabled in this project stays off here and only here.
    let inactive = crate::agents_share::inactive_dir(project_root);
    if inactive.is_dir() {
        let mut layer = PolicyLayer::builtin(inactive, PolicyScope::Project);
        layer.preserve_item_scope = true;
        layers.push(layer);
    }

    let private_project = project_root.join(".ax").join("policy-private");
    if private_project.is_dir() {
        layers.push(PolicyLayer::builtin(
            private_project,
            PolicyScope::PrivateProject,
        ));
    }
    push_root_layers(&mut layers, &roots, PolicyScope::PrivateProject);

    layers
}

fn push_root_layers(
    layers: &mut Vec<PolicyLayer>,
    roots: &[crate::config::PolicyRoot],
    scope: PolicyScope,
) {
    for root in roots {
        if !root.exists {
            continue;
        }
        let root_scope = PolicyScope::parse(&root.scope).unwrap_or(PolicyScope::Project);
        if root_scope != scope {
            continue;
        }
        layers.push(PolicyLayer {
            dir: root.path.clone(),
            scope: root_scope,
            root_id: Some(root.id.clone()),
            preserve_item_scope: false,
        });
    }
}

/// Resolve the on-disk policy directory for a scope (may not exist yet).
pub fn policy_dir_for_scope(project_root: &Path, scope: PolicyScope) -> PathBuf {
    match scope {
        PolicyScope::Company => crate::paths::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".ax")
            .join("global_policy"),
        PolicyScope::Workspace => crate::agents_share::agents_dir(
            &find_workspace_root(project_root).unwrap_or_else(|| project_root.to_path_buf()),
        ),
        PolicyScope::Project => crate::agents_share::agents_dir(project_root),
        PolicyScope::PrivateUser => crate::paths::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".ax")
            .join("private_policy"),
        PolicyScope::PrivateProject => project_root.join(".ax").join("policy-private"),
    }
}

/// Ensure the policy directory for a scope exists (rules/ + skills/).
pub fn ensure_scope_dirs(project_root: &Path, scope: PolicyScope) -> std::io::Result<PathBuf> {
    let dir = policy_dir_for_scope(project_root, scope);
    std::fs::create_dir_all(dir.join("rules"))?;
    std::fs::create_dir_all(dir.join("skills"))?;
    if scope == PolicyScope::PrivateProject {
        ensure_private_gitignore(project_root)?;
    }
    Ok(dir)
}

/// Ensure `.ax/.gitignore` ignores `policy-private/` and `policy-inactive/`.
pub fn ensure_private_gitignore(project_root: &Path) -> std::io::Result<()> {
    crate::agents_share::ensure_ax_share_gitignore(project_root)
}

/// Walk upward for `ax.json` / `.ax.json` containing a non-empty `members` array.
pub fn find_workspace_root(start: &Path) -> Option<PathBuf> {
    let mut cur = start.to_path_buf();
    loop {
        if workspace_has_members(&cur) {
            return Some(cur);
        }
        if !cur.pop() {
            break;
        }
    }
    None
}

fn workspace_has_members(root: &Path) -> bool {
    std::fs::read_to_string(crate::config::config_path(root))
        .ok()
        .and_then(|content| serde_json::from_str::<serde_json::Value>(&content).ok())
        .and_then(|v| {
            v.get("members")
                .and_then(|m| m.as_array())
                .map(|m| !m.is_empty())
        })
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_workspace_with_members() {
        let dir = tempfile::tempdir().unwrap();
        let member = dir.path().join("svc");
        std::fs::create_dir_all(member.join(".ax/policy")).unwrap();
        std::fs::write(
            dir.path().join("ax.json"),
            r#"{"members":[{"path":"svc"}]}"#,
        )
        .unwrap();
        assert_eq!(find_workspace_root(&member).as_deref(), Some(dir.path()));
        let layers = policy_layers(&member);
        assert!(
            layers.iter().any(|l| l.scope == PolicyScope::Project),
            "expected project policy in layers: {layers:?}"
        );
    }

    #[test]
    fn private_project_layer_and_gitignore() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let private = ensure_scope_dirs(root, PolicyScope::PrivateProject).unwrap();
        assert!(private.join("rules").is_dir());
        let layers = policy_layers(root);
        assert!(layers
            .iter()
            .any(|l| l.scope == PolicyScope::PrivateProject));
        let gi = std::fs::read_to_string(root.join(".ax/.gitignore")).unwrap();
        assert!(gi.contains("policy-private/"));
    }

    #[test]
    fn policy_layers_loads_the_config_once() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("proj");
        let shared = dir.path().join("shared");
        std::fs::create_dir_all(&shared).unwrap();
        std::fs::create_dir_all(root.join(".agents/rules")).unwrap();
        std::fs::write(
            root.join("ax.json"),
            r#"{"policy":{"roots":[{"id":"team","path":"../shared","scope":"workspace"}]}}"#,
        )
        .unwrap();
        crate::config::test_counters::CONFIG_LOADS.with(|c| c.set(0));
        let layers = policy_layers(&root);
        let loads = crate::config::test_counters::CONFIG_LOADS.with(|c| c.get());
        assert_eq!(loads, 1, "policy_layers must load the config once");
        assert!(layers
            .iter()
            .any(|l| l.root_id.as_deref() == Some("team") && l.scope == PolicyScope::Workspace));
    }

    #[test]
    fn scope_parse_aliases() {
        assert_eq!(PolicyScope::parse("global"), Some(PolicyScope::Company));
        assert_eq!(
            PolicyScope::parse("private"),
            Some(PolicyScope::PrivateProject)
        );
        assert_eq!(
            PolicyScope::parse("private_user"),
            Some(PolicyScope::PrivateUser)
        );
    }

    #[test]
    fn layer_precedence_order() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join(".ax/policy/rules")).unwrap();
        ensure_scope_dirs(root, PolicyScope::PrivateProject).unwrap();
        let layers = policy_layers(root);
        let scopes: Vec<_> = layers.iter().map(|l| l.scope).collect();
        assert!(scopes.contains(&PolicyScope::Project));
        assert!(scopes.contains(&PolicyScope::PrivateProject));
        let project_i = scopes
            .iter()
            .position(|s| *s == PolicyScope::Project)
            .unwrap();
        let private_i = scopes
            .iter()
            .position(|s| *s == PolicyScope::PrivateProject)
            .unwrap();
        assert!(
            private_i > project_i,
            "private_project must win over project"
        );
    }
}
