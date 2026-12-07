//! The note a remote ax host adds to its MCP server instructions
//! (`remote_instructions` in `ax-mcp/src/remote/server.rs`), generated from
//! the remote tiers of the capability registry (P12 plan decision 9).
//!
//! It replaces a hand-written sentence that said index and sync were
//! unavailable remotely, while the registry serves `ax_sync` and `ax_index`
//! to a caller with the admin grant. Every remotely served tool is named
//! once, under the grant its tier needs; a tool whose actions need
//! different grants (`ActionSpec::remote`) gets its actions listed; every
//! other tool is named as not served remotely. Cargo features are named,
//! not resolved, so the note reads the same in every build: a host serves a
//! feature-gated tool only when it was built with that feature.

use ax_capability::{ActionSpec, Capability, RemoteTier, CAPABILITIES};

use super::sections;

/// One group of the note: what a call needs, and the tools in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TierGroup {
    pub needs: &'static str,
    pub tools: Vec<&'static str>,
}

/// The remote tiers in the order the note names them, with what a call
/// needs (`RemoteTier` docs; the gates of `ax-mcp/src/remote/server.rs`).
/// `NotRemote` is not a group: [`remote_note`] names those tools last.
type Tier = (fn(RemoteTier) -> bool, &'static str);

fn context(t: RemoteTier) -> bool {
    t == RemoteTier::Context
}

fn context_gated(t: RemoteTier) -> bool {
    t == RemoteTier::ContextGated
}

fn write(t: RemoteTier) -> bool {
    t == RemoteTier::Write
}

fn admin(t: RemoteTier) -> bool {
    t == RemoteTier::Admin
}

fn admin_mutating(t: RemoteTier) -> bool {
    t == RemoteTier::AdminMutating
}

fn remote_only(t: RemoteTier) -> bool {
    matches!(t, RemoteTier::RemoteOnly(_))
}

const TIERS: [Tier; 6] = [
    (
        context,
        "any project grant (`ax:context`; an action that writes also needs the write grant)",
    ),
    (
        context_gated,
        "any project grant to read, the write grant to change",
    ),
    (
        write,
        "the write grant (`ax:write` and a write grant on the project)",
    ),
    (
        admin,
        "the admin grant (`ax:admin` and an admin grant on the project)",
    ),
    (
        admin_mutating,
        "the admin grant; a call that changes the project runs alone on it",
    ),
    (remote_only, "the tool's own check on this host"),
];

fn tiers() -> [Tier; 6] {
    TIERS
}

/// The grant every action of a tool in `tier` needs unless its
/// [`ActionSpec`] says otherwise.
fn tier_grant(tier: RemoteTier) -> Option<ax_capability::RemoteGrant> {
    use ax_capability::RemoteGrant;
    match tier {
        RemoteTier::Context | RemoteTier::ContextGated => Some(RemoteGrant::Read),
        RemoteTier::Write => Some(RemoteGrant::Write),
        RemoteTier::Admin | RemoteTier::AdminMutating => Some(RemoteGrant::Admin),
        RemoteTier::RemoteOnly(_) | RemoteTier::NotRemote => None,
    }
}

/// The remotely served tools by tier group, in registry order. Empty groups
/// are left out.
pub fn tier_groups() -> Vec<TierGroup> {
    tiers()
        .iter()
        .map(|(in_tier, needs)| TierGroup {
            needs: *needs,
            tools: CAPABILITIES
                .iter()
                .filter(|c| in_tier(c.remote))
                .map(|c| c.id)
                .collect(),
        })
        .filter(|g| !g.tools.is_empty())
        .collect()
}

/// The tools no remote host serves, in registry order.
pub fn not_remote() -> Vec<&'static str> {
    CAPABILITIES
        .iter()
        .filter(|c| !c.served_remotely())
        .map(|c| c.id)
        .collect()
}

/// Remotely served tools whose actions need different grants than the
/// tier's default (deferred actions left out).
fn per_action(cap: &Capability) -> Option<String> {
    if !cap.served_remotely() || cap.actions.is_empty() {
        return None;
    }
    let actions: Vec<&ActionSpec> = cap
        .actions
        .iter()
        .filter(|a| ax_capability::deferred(cap.id, a.name).is_none())
        .collect();
    let default = tier_grant(cap.remote);
    if actions.iter().all(|a| Some(a.remote) == default) {
        return None;
    }
    Some(format!(
        "`{}`: {}",
        cap.id,
        sections::action_grants(&actions)
    ))
}

fn ticked(ids: &[&str]) -> String {
    ids.iter()
        .map(|id| format!("`{id}`"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The note: what this host serves to whom, what it does not serve, how to
/// discover it, and how the chat continues. One paragraph; R02 appends it
/// to `remote_instructions` after the project line.
pub fn remote_note() -> String {
    let mut parts: Vec<String> = Vec::new();
    let groups: Vec<String> = tier_groups()
        .iter()
        .map(|g| format!("needs {}: {}", g.needs, ticked(&g.tools)))
        .collect();
    parts.push(format!(
        "Served by this host, by the grant a call needs (from the capability registry): {}.",
        groups.join("; ")
    ));
    let actions: Vec<String> = CAPABILITIES.iter().filter_map(per_action).collect();
    if !actions.is_empty() {
        parts.push(format!(
            "Per action, the grant each needs: {}.",
            actions.join("; ")
        ));
    }
    let gated: Vec<String> = CAPABILITIES
        .iter()
        .filter(|c| c.served_remotely())
        .filter_map(|c| c.feature.map(|f| format!("`{}` (`{f}`)", c.id)))
        .collect();
    if !gated.is_empty() {
        parts.push(format!(
            "Served only by a host built with the feature named: {}.",
            gated.join(", ")
        ));
    }
    parts.push(format!(
        "Not served remotely (use the local ax MCP server or the CLI on the project's machine): {}.",
        ticked(&not_remote())
    ));
    if let Some(cap) = ax_capability::get(super::reference::cli::CAPABILITIES_TOOL) {
        let route = cap
            .rest
            .map(|r| format!(" or `{} {}`", r.methods.join("|"), r.path))
            .unwrap_or_default();
        parts.push(format!(
            "`{}`{route} reports what your own grants allow here and the resolved transport order; it only reports, so switch transports yourself.",
            cap.id
        ));
    }
    parts.push(
        "Use the session returned by preflight; a new preflight without it starts a new chat."
            .to_string(),
    );
    parts.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// The backticked `ax_…` ids of `text`.
    fn ids(text: &str) -> Vec<&str> {
        text.split('`')
            .skip(1)
            .step_by(2)
            .filter(|s| s.starts_with("ax_") && ax_capability::get(s).is_some())
            .collect()
    }

    /// The text between `start` and the next `.` that ends a sentence.
    fn sentence<'a>(text: &'a str, start: &str) -> &'a str {
        let at = text
            .find(start)
            .unwrap_or_else(|| panic!("{start}: {text}"));
        let rest = &text[at..];
        &rest[..rest.find(". ").unwrap_or(rest.len())]
    }

    /// The note matches the registry tiers: every remotely served tool once
    /// in the group of its tier, every other tool once as not served.
    #[test]
    fn the_note_matches_the_registry_tiers() {
        let groups = tier_groups();
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        for group in &groups {
            let (in_tier, _) = tiers()
                .into_iter()
                .find(|(_, needs)| *needs == group.needs)
                .expect("a tier");
            for id in &group.tools {
                let cap = ax_capability::get(id).expect("registered");
                assert!(in_tier(cap.remote), "{id}");
                assert!(cap.served_remotely(), "{id}");
                assert!(seen.insert(*id), "{id} in two groups");
            }
        }
        for id in not_remote() {
            let cap = ax_capability::get(id).expect("registered");
            assert_eq!(cap.remote, RemoteTier::NotRemote, "{id}");
            assert!(seen.insert(id), "{id} both served and not served");
        }
        let all: BTreeSet<&str> = CAPABILITIES.iter().map(|c| c.id).collect();
        assert_eq!(seen, all);

        let note = remote_note();
        let served = sentence(&note, "Served by this host");
        for group in &groups {
            assert!(
                served.contains(&format!("needs {}: {}", group.needs, ticked(&group.tools))),
                "{}",
                group.needs
            );
        }
        let served_ids: BTreeSet<&str> = ids(served).into_iter().collect();
        let expected: BTreeSet<&str> = CAPABILITIES
            .iter()
            .filter(|c| c.served_remotely())
            .map(|c| c.id)
            .collect();
        assert_eq!(served_ids, expected);
        let local: BTreeSet<&str> = ids(sentence(&note, "Not served remotely"))
            .into_iter()
            .collect();
        let expected_local: BTreeSet<&str> = not_remote().into_iter().collect();
        assert_eq!(local, expected_local);
    }

    /// The sentence it replaces called index and sync unavailable remotely;
    /// the registry serves them to the admin grant.
    #[test]
    fn index_and_sync_are_named_where_the_registry_serves_them() {
        let note = remote_note();
        assert!(!note.contains("unavailable remotely"), "{note}");
        let admin = sentence(&note, "Served by this host");
        for id in ["ax_sync", "ax_index"] {
            assert!(
                ax_capability::get(id).is_some_and(|c| c.remote.is_admin()),
                "{id}"
            );
            assert!(admin.contains(&format!("`{id}`")), "{id}");
        }
    }

    /// Learned memory reads with any project grant although the tool is in
    /// the admin tier (`ActionSpec::remote`).
    #[test]
    fn per_action_grants_are_named() {
        let note = remote_note();
        let per_action = sentence(&note, "Per action");
        assert!(per_action.contains("`ax_learned_memory`: any project grant for `status`"));
        assert!(per_action.contains("`ax_offline`: the write grant for `status`"));
        // A tool whose actions all need the tier's grant is not repeated.
        assert!(!per_action.contains("`ax_specs`"), "{per_action}");
        assert!(!per_action.contains("`ax_session`"), "{per_action}");
    }

    #[test]
    fn the_note_names_discovery_and_the_session_rule() {
        let note = remote_note();
        for needle in [
            "`ax_capabilities`",
            "`GET /v1/projects/{project}/capabilities`",
            "resolved transport order",
            "switch transports yourself",
            "Use the session returned by preflight",
            "`ax_intelligence` (`intelligence`)",
        ] {
            assert!(note.contains(needle), "{needle}: {note}");
        }
        assert!(!note.contains('\n'), "one paragraph");
        assert_eq!(note, remote_note());
    }

    #[test]
    fn the_note_holds_no_secret_or_host() {
        let note = remote_note();
        assert!(!note.contains("http://") && !note.contains("https://"));
        assert!(!note.contains("Bearer"));
        let longest = note
            .split(|c: char| !c.is_ascii_alphanumeric())
            .map(str::len)
            .max()
            .unwrap_or(0);
        assert!(longest < 32, "a token-like run of {longest}");
    }
}
