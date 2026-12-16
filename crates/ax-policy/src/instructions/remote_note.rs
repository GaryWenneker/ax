//! The note a remote ax host adds to its MCP server instructions
//! (`remote_instructions` in `ax-mcp/src/remote/server.rs`), generated from
//! the remote tiers of the capability registry (P12 plan decision 9).
//!
//! It replaces a hand-written sentence that said index and sync were
//! unavailable remotely, while the registry serves `ax_sync` and `ax_index`
//! to a caller with the admin grant. The note counts the remotely served
//! tools per grant their tier needs, names the few tools whose actions need
//! different grants (`ActionSpec::remote`) or a build feature, counts the
//! tools no remote host serves, and points to `ax_capabilities` (and its
//! REST route) for the full list per tool and action. It does not name
//! every tool: server instructions travel with every session, so their size
//! must not grow with the registry (P12-R07 F12, SV-F07;
//! [`REMOTE_NOTE_MAX_BYTES`]). `tools/list` shows what the caller's own
//! grants list.
//!
//! This is the one generator of the note (P12-R06 F1). [`remote_note_for`]
//! takes the host build's feature predicate: a feature-gated tool whose
//! feature the host was not built with is named as not built, not as
//! served. [`remote_note`] names the features instead of resolving them, so
//! it reads the same in every build.

use ax_capability::{ActionSpec, Capability, RemoteTier, CAPABILITIES};

/// The most bytes the note may take in any build. The note travels in the
/// server instructions of every remote session (P12-R07 F12, SV-F07).
pub const REMOTE_NOTE_MAX_BYTES: usize = 2048;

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

/// Whether a host whose build has `feature_enabled` serves `cap` remotely.
fn built(cap: &Capability, feature_enabled: &dyn Fn(&str) -> bool) -> bool {
    cap.served_remotely() && cap.feature.is_none_or(feature_enabled)
}

/// The remotely served tools by tier group, in registry order. Empty groups
/// are left out. Every feature counts as built.
pub fn tier_groups() -> Vec<TierGroup> {
    tier_groups_for(&|_| true)
}

/// [`tier_groups`] for a host whose build has `feature_enabled`.
pub fn tier_groups_for(feature_enabled: &dyn Fn(&str) -> bool) -> Vec<TierGroup> {
    tiers()
        .iter()
        .map(|(in_tier, needs)| TierGroup {
            needs,
            tools: CAPABILITIES
                .iter()
                .filter(|c| in_tier(c.remote) && built(c, feature_enabled))
                .map(|c| c.id)
                .collect(),
        })
        .filter(|g| !g.tools.is_empty())
        .collect()
}

/// The remotely served tools that a host whose build lacks their feature
/// does not serve, with the feature, in registry order.
pub fn not_built(feature_enabled: &dyn Fn(&str) -> bool) -> Vec<(&'static str, &'static str)> {
    CAPABILITIES
        .iter()
        .filter(|c| c.served_remotely())
        .filter_map(|c| c.feature.filter(|f| !feature_enabled(f)).map(|f| (c.id, f)))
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

/// Whether a remotely served tool has actions that need different grants
/// than its tier's default (deferred actions left out), or actions the
/// registry keeps for the admin grant remotely (OD-40,
/// `Capability::remote_admin_actions`).
fn per_action(cap: &Capability, feature_enabled: &dyn Fn(&str) -> bool) -> bool {
    if !built(cap, feature_enabled) {
        return false;
    }
    if !cap.remote_admin_actions.is_empty() {
        return true;
    }
    if cap.actions.is_empty() {
        return false;
    }
    let actions: Vec<&ActionSpec> = cap
        .actions
        .iter()
        .filter(|a| ax_capability::deferred(cap.id, a.name).is_none())
        .collect();
    let default = tier_grant(cap.remote);
    !actions.iter().all(|a| Some(a.remote) == default)
}

/// `1 tool` or `n tools`.
fn tools(n: usize) -> String {
    if n == 1 {
        "1 tool".to_string()
    } else {
        format!("{n} tools")
    }
}

fn ticked(ids: &[&str]) -> String {
    ids.iter()
        .map(|id| format!("`{id}`"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The note with every feature named rather than resolved: it reads the
/// same in every build (`ax instructions`, the docs).
pub fn remote_note() -> String {
    remote_note_for(&|_| true)
}

/// The note a host whose build has `feature_enabled` serves: how many
/// tools it serves to whom, what it does not serve, where the full list
/// is, and how the chat continues. One paragraph of at most
/// [`REMOTE_NOTE_MAX_BYTES`]; `remote_instructions` in
/// `ax-mcp/src/remote/server.rs` appends it after the project line.
pub fn remote_note_for(feature_enabled: &dyn Fn(&str) -> bool) -> String {
    let mut parts: Vec<String> = Vec::new();
    let groups: Vec<String> = tier_groups_for(feature_enabled)
        .iter()
        .map(|g| format!("{}: {}", g.needs, tools(g.tools.len())))
        .collect();
    parts.push(format!(
        "Served by this host, counted by the grant a call needs (from the capability registry): {}.",
        groups.join("; ")
    ));
    let actions: Vec<&str> = CAPABILITIES
        .iter()
        .filter(|c| per_action(c, feature_enabled))
        .map(|c| c.id)
        .collect();
    if !actions.is_empty() {
        parts.push(format!(
            "Actions that need another grant than their tool's: {}.",
            ticked(&actions)
        ));
    }
    let gated: Vec<String> = CAPABILITIES
        .iter()
        .filter(|c| built(c, feature_enabled))
        .filter_map(|c| c.feature.map(|f| format!("`{}` (`{f}`)", c.id)))
        .collect();
    if !gated.is_empty() {
        parts.push(format!(
            "Served only by a host built with the feature named: {}.",
            gated.join(", ")
        ));
    }
    let unbuilt: Vec<String> = not_built(feature_enabled)
        .iter()
        .map(|(id, f)| format!("`{id}` (`{f}`)"))
        .collect();
    if !unbuilt.is_empty() {
        parts.push(format!(
            "Not built into this host (it was built without the feature named): {}.",
            unbuilt.join(", ")
        ));
    }
    parts.push(format!(
        "{} are not served remotely (use the local ax MCP server or the CLI on the project's machine).",
        tools(not_remote().len())
    ));
    if let Some(cap) = ax_capability::get(super::reference::cli::CAPABILITIES_TOOL) {
        let route = cap
            .rest
            .map(|r| format!(" or `{} {}`", r.methods.join("|"), r.path))
            .unwrap_or_default();
        parts.push(format!(
            "`{}`{route} lists every tool and action with the grant it needs, reports what your own grants allow here and the resolved transport order; it only reports, so switch transports yourself. `tools/list` shows the tools your grants list.",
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

    /// The tier groups match the registry tiers: every remotely served tool
    /// once in the group of its tier, every other tool once as not served;
    /// the note counts them per group and names none of them.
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
                served.contains(&format!("{}: {}", group.needs, tools(group.tools.len()))),
                "{}: {served}",
                group.needs
            );
        }
        assert!(ids(served).is_empty(), "{served}");
        let local = sentence(&note, &format!("{} are not", tools(not_remote().len())));
        assert!(local.contains("are not served remotely"), "{local}");
        assert!(ids(local).is_empty(), "{local}");
    }

    /// P12-R07 F12, SV-F07: the note counts instead of naming every tool,
    /// stays under its ceiling in every build, and points to the full list.
    #[test]
    fn the_note_is_bounded_and_points_to_the_full_list() {
        let none = |_: &str| false;
        for note in [remote_note(), remote_note_for(&none)] {
            assert!(
                note.len() <= REMOTE_NOTE_MAX_BYTES,
                "{} bytes: {note}",
                note.len()
            );
            assert!(
                note.contains("lists every tool and action with the grant it needs"),
                "{note}"
            );
            // Only the tools the note must single out are named.
            let named: BTreeSet<&str> = ids(&note)
                .into_iter()
                .filter(|id| *id != super::super::reference::cli::CAPABILITIES_TOOL)
                .collect();
            let singled_out: BTreeSet<&str> = CAPABILITIES
                .iter()
                .filter(|c| c.feature.is_some() || per_action(c, &|_| true))
                .map(|c| c.id)
                .collect();
            assert!(named.is_subset(&singled_out), "{named:?}");
            assert!(named.len() < CAPABILITIES.len() / 4, "{named:?}");
        }
    }

    /// The sentence it replaces called index and sync unavailable remotely;
    /// the registry serves them to the admin grant, which the note counts.
    #[test]
    fn index_and_sync_are_counted_where_the_registry_serves_them() {
        let note = remote_note();
        assert!(!note.contains("unavailable remotely"), "{note}");
        let admin_groups: Vec<TierGroup> = tier_groups()
            .into_iter()
            .filter(|g| g.needs.starts_with("the admin grant"))
            .collect();
        for id in ["ax_sync", "ax_index"] {
            assert!(
                ax_capability::get(id).is_some_and(|c| c.remote.is_admin()),
                "{id}"
            );
            assert!(admin_groups.iter().any(|g| g.tools.contains(&id)), "{id}");
        }
    }

    /// Learned memory reads with any project grant although the tool is in
    /// the admin tier (`ActionSpec::remote`): the note names it, and
    /// discovery lists the grant per action.
    #[test]
    fn per_action_grants_are_named() {
        let note = remote_note();
        let per_action = sentence(&note, "Actions that need another grant");
        assert!(per_action.contains("`ax_learned_memory`"), "{per_action}");
        assert!(per_action.contains("`ax_offline`"), "{per_action}");
        // OD-40: `ax_answer` `backend` and `test` need the admin grant.
        assert!(per_action.contains("`ax_answer`"), "{per_action}");
        // A tool whose actions all need the tier's grant is not named.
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

    /// A host built without a feature names its tools as not built, not
    /// as served (P12-R06 F1: the build-aware note of the remote host).
    #[test]
    fn an_unbuilt_feature_is_named_as_not_built() {
        let none = |_: &str| false;
        let note = remote_note_for(&none);
        let served = sentence(&note, "Served by this host");
        assert!(!served.contains("`ax_intelligence`"), "{served}");
        let unbuilt = sentence(&note, "Not built into this host");
        assert!(
            unbuilt.contains("`ax_intelligence` (`intelligence`)"),
            "{unbuilt}"
        );
        assert!(!note.contains("Served only by a host built"), "{note}");
        // The note counts the served tools instead of naming them (P12-R07
        // F12): the groups it counts hold exactly the tools without a feature.
        assert!(ids(served).is_empty(), "{served}");
        let groups = tier_groups_for(&none);
        let grouped: BTreeSet<&str> = groups
            .iter()
            .flat_map(|g| g.tools.iter().copied())
            .collect();
        let expected: BTreeSet<&str> = CAPABILITIES
            .iter()
            .filter(|c| c.served_remotely() && c.feature.is_none())
            .map(|c| c.id)
            .collect();
        assert_eq!(grouped, expected);
        for group in &groups {
            assert!(
                served.contains(&format!("{}: {}", group.needs, tools(group.tools.len()))),
                "{}: {served}",
                group.needs
            );
        }
        // Every feature built: the same text as the build-independent note.
        assert_eq!(remote_note_for(&|_| true), remote_note());
        assert!(!remote_note().contains("Not built into this host"));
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
