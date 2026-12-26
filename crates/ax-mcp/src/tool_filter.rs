//! MCP `tools/list` allowlist via `AX_MCP_TOOLS`.
//!
//! Default (unset): the turn contract (preflight/capture/policy) plus the whole
//! **graph read surface**, so an agent that trusts `tools/list` can follow the
//! `explore-before-grep` and `agent-workflow` rules without guessing at tool
//! names, the memory tools, and `ax_tool`, which reaches every tool that is not
//! listed. Heavy ops (index, sync-adjacent rebuilds, lsp, ship, diagnostics,
//! policy re-index) and the reports in [`ON_REQUEST_TOOLS`] stay out of the
//! list: set `AX_MCP_TOOLS=all` for the full menu, or a comma-separated list of
//! short names (`ship,lsp`) / full names (`ax_ship`).
//!
//! `AX_MCP_TOOLS=lean` lists the same tools as the default, the eight longest
//! in a short form (`lean_catalog`). It combines with names: `lean,ship`.
//!
//! Unlisted tools remain **callable** — `call_tool` is not filtered. The
//! allowlist only controls discovery. A client that only lets its model call a
//! listed tool reaches them through `ax_tool` (`any_tool`).
//!
//! The setting is the client's. One daemon serves every MCP client of a
//! project, so a client's stdio proxy tells the daemon its own value when it
//! connects ([`client_announcement`]) and gets its own catalog, whichever
//! client started the daemon.

use serde_json::Value;
use std::collections::HashSet;
use std::sync::Mutex;

pub const MCP_TOOLS_ENV: &str = "AX_MCP_TOOLS";

/// Always listed (when applicable) — not gated by the allowlist.
///
/// Two groups, and the split is deliberate:
/// 1. **Turn contract** — preflight, directive capture, policy delivery, guard.
/// 2. **Graph read surface** — every query tool the CRITICAL policy rules tell
///    agents to prefer over `Grep`/`Read`. Hiding these is what pushed agents
///    into filesystem sweeps; see `docs/audits/2026-08-19-preflight-graph-only/`.
///
/// And `ax_tool`, the way to every tool that is not listed (`any_tool`).
///
/// Nothing here writes to the repo. `ax_sync` is the one entry that mutates the
/// index, and it is included because `prefer-mcp-ops` mandates it over
/// `ax sync` in the shell.
pub const CORE_TOOLS: &[&str] = &[
    // Turn contract
    "ax_preflight",
    "ax_policy_capture",
    "ax_rules",
    "ax_skill",
    "ax_guard",
    // Graph read surface
    "ax_explore",
    "ax_search",
    "ax_node",
    "ax_callers",
    "ax_callees",
    "ax_impact",
    "ax_path",
    "ax_cycles",
    "ax_api",
    "ax_context",
    "ax_session",
    "ax_durable",
    "ax_affected",
    "ax_insights",
    "ax_report",
    "ax_status",
    "ax_sync",
    "ax_remember",
    "ax_recall",
    "ax_history",
    "ax_project_memory",
    "ax_artifact",
    "ax_expand",
    "ax_stash",
    // Every tool that is not listed, by name
    "ax_tool",
];

/// Reports that left the default catalog on 2026-12-24
/// (`specs/2026-12-24-lessons-from-deja-vu`, phase 4): 4,051 characters of
/// every turn's `tools/list` for tools an agent's turn rarely calls. They are
/// callable by name, run through `ax_tool`, and are listed again by naming
/// them in `AX_MCP_TOOLS` (`cost,neural_status`) or with `all`. The remote
/// server lists them by grant, as before.
pub const ON_REQUEST_TOOLS: &[&str] = &[
    "ax_cache_status",
    "ax_tool_economics",
    "ax_optimization_advice",
    "ax_cost",
    "ax_neural_status",
    "ax_neural_search",
    "ax_neural_rank",
    "ax_neural_predict",
    "ax_neural_explain",
    "ax_neural_model_list",
    "ax_neural_model_status",
    "ax_neural_benchmark",
];

/// The `AX_MCP_TOOLS` value that asks for the lean catalog.
pub const LEAN: &str = "lean";

/// Every `ax_*` tool named by the shipped policy rules and IDE bootstrap text
/// (`crates/ax-policy/templates/rules/`, `templates/skills/`, `src/ide_seed.rs`).
///
/// The coherence test below asserts each of these is classified — either
/// advertised in [`CORE_TOOLS`] or knowingly gated in [`GATED_BY_DESIGN`].
/// Naming a new tool in a rule without deciding its catalog status is the exact
/// drift that made `ax_search` invisible while policy demanded it.
pub const POLICY_REFERENCED_TOOLS: &[&str] = &[
    "ax_preflight",
    "ax_policy_capture",
    "ax_rules",
    "ax_skill",
    "ax_guard",
    "ax_explore",
    "ax_search",
    "ax_node",
    "ax_callers",
    "ax_callees",
    "ax_impact",
    "ax_affected",
    "ax_insights",
    "ax_report",
    "ax_context",
    "ax_session",
    "ax_durable",
    "ax_status",
    "ax_sync",
    "ax_remember",
    "ax_recall",
    "ax_project_memory",
    "ax_artifact",
    "ax_intel",
    "ax_index",
    "ax_lsp",
    "ax_ship",
    "ax_diagnostics",
    "ax_policy_index",
];

/// Policy-referenced tools intentionally kept out of the default catalog.
///
/// These mutate the index, spawn language servers, or run the quality gate, so
/// they are opt-in via `AX_MCP_TOOLS`. They stay callable by name.
///
/// `prefer-mcp-ops` (CRITICAL) tells agents to use `ax_index`, `ax_lsp`,
/// `ax_ship`, and `ax_policy_index` instead of the shell, and an agent reading
/// only `tools/list` does not see them. So the rule, and every other seeded
/// text that names a tool outside the default list, says that such a tool runs
/// through `ax_tool`: `tool_catalog`'s test
/// `seeded_text_that_names_an_unlisted_tool_names_ax_tool` holds them to it.
/// Documented in `site/src/content/docs/reference/mcp-server.md`.
pub const GATED_BY_DESIGN: &[&str] = &[
    "ax_index",
    "ax_lsp",
    "ax_ship",
    "ax_diagnostics",
    "ax_policy_index",
    // Recovery of the offline spool: an operator tool, not a turn tool.
    "ax_offline",
    // Project intelligence review (proposals, topics, dedupe): AX Admin and `ax intel`;
    // the turn itself writes through ax_remember, ax_project_memory and ax_artifact.
    "ax_intel",
];

/// Serialize env reads/writes so parallel tests don't race on `AX_MCP_TOOLS`.
fn env_lock() -> &'static Mutex<()> {
    static LOCK: Mutex<()> = Mutex::new(());
    &LOCK
}

/// Always listed (when applicable) — not gated by the allowlist.
pub fn is_core_tool(name: &str) -> bool {
    CORE_TOOLS.contains(&name)
}

/// Parse `AX_MCP_TOOLS`. `None` = the default (core only). `Some` with `"*"` =
/// everything; with [`LEAN`] = the lean catalog (see [`is_lean`]).
pub fn resolve_tool_allowlist() -> Option<HashSet<String>> {
    resolve_tool_allowlist_from(tools_setting_from_env().as_deref())
}

/// `AX_MCP_TOOLS` as this process has it.
pub fn tools_setting_from_env() -> Option<String> {
    let _guard = env_lock().lock().unwrap_or_else(|e| e.into_inner());
    std::env::var(MCP_TOOLS_ENV).ok()
}

/// The method of the line a stdio proxy sends the project daemon when it
/// connects: the `AX_MCP_TOOLS` of its client. A notification, so a daemon
/// that does not know it answers nothing.
pub const CLIENT_METHOD: &str = "ax/client";

/// The line itself, without the newline.
pub fn client_announcement(tools: Option<&str>) -> String {
    serde_json::json!({
        "jsonrpc": "2.0",
        "method": CLIENT_METHOD,
        "params": { "tools": tools }
    })
    .to_string()
}

/// What an announcement says the client's `AX_MCP_TOOLS` is: `Some(None)` when
/// the client did not set it, `None` when the message is no announcement.
pub fn announced_tools(method: &str, params: Option<&Value>) -> Option<Option<String>> {
    (method == CLIENT_METHOD).then(|| {
        params
            .and_then(|p| p.get("tools"))
            .and_then(Value::as_str)
            .map(str::to_owned)
    })
}

/// The catalog of a remote caller: never the lean one. Its short forms point
/// at `ax_tool`, which a remote server does not offer.
pub fn without_lean(allowlist: Option<HashSet<String>>) -> Option<HashSet<String>> {
    let mut set = allowlist?;
    set.remove(LEAN);
    (!set.is_empty()).then_some(set)
}

pub fn resolve_tool_allowlist_from(raw: Option<&str>) -> Option<HashSet<String>> {
    let raw = raw.filter(|s| !s.trim().is_empty())?;
    let lower = raw.to_ascii_lowercase();
    if lower.trim() == "all" || lower.trim() == "*" {
        return Some(HashSet::from(["*".to_string()]));
    }
    let mut set = HashSet::new();
    for part in raw.split(',') {
        let t = part.trim();
        if t.is_empty() {
            continue;
        }
        set.insert(canonicalize_tool_token(t));
    }
    Some(set)
}

fn canonicalize_tool_token(token: &str) -> String {
    token.trim().trim_start_matches("ax_").to_ascii_lowercase()
}

/// Whether the allowlist asks for the lean catalog: `lean` is one of its
/// values. `all` on its own lists every tool in full.
pub fn is_lean(allowlist: &Option<HashSet<String>>) -> bool {
    allowlist.as_ref().is_some_and(|set| set.contains(LEAN))
}

pub fn tool_allowed(name: &str, allowlist: &Option<HashSet<String>>) -> bool {
    if is_core_tool(name) {
        return true;
    }
    match allowlist {
        None => false,
        Some(set) if set.contains("*") => true,
        Some(set) => {
            let short = canonicalize_tool_token(name);
            set.contains(&short) || set.contains(&name.to_ascii_lowercase())
        }
    }
}

/// Filter a tools array Value in place for `tools/list`.
pub fn filter_tools_list(tools: &mut Vec<serde_json::Value>) {
    filter_tools_list_with(tools, resolve_tool_allowlist());
}

pub fn filter_tools_list_with(
    tools: &mut Vec<serde_json::Value>,
    allowlist: Option<HashSet<String>>,
) {
    tools.retain(|t| {
        t.get("name")
            .and_then(|v| v.as_str())
            .map(|n| tool_allowed(n, &allowlist))
            .unwrap_or(false)
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_advertises_turn_contract_and_graph_reads() {
        let allow = resolve_tool_allowlist_from(None);
        for name in CORE_TOOLS {
            assert!(
                tool_allowed(name, &allow),
                "{name} is core and must be advertised by default"
            );
        }
        // The graph read surface the policy rules mandate — the audit's C6 gap.
        for name in [
            "ax_search",
            "ax_node",
            "ax_callers",
            "ax_impact",
            "ax_status",
            "ax_sync",
        ] {
            assert!(tool_allowed(name, &allow), "{name} must be discoverable");
        }
    }

    #[test]
    fn default_still_gates_heavy_ops() {
        let allow = resolve_tool_allowlist_from(None);
        for name in GATED_BY_DESIGN {
            assert!(
                !tool_allowed(name, &allow),
                "{name} is opt-in; the allowlist must still gate it"
            );
        }
        // ax_files is superseded by graph queries and is not policy-referenced.
        assert!(!tool_allowed("ax_files", &allow));
    }

    #[test]
    fn every_policy_referenced_tool_is_classified() {
        for name in POLICY_REFERENCED_TOOLS {
            let core = CORE_TOOLS.contains(name);
            let gated = GATED_BY_DESIGN.contains(name);
            assert!(
                core || gated,
                "{name} is named by shipped policy but is neither advertised nor \
                 knowingly gated — classify it in CORE_TOOLS or GATED_BY_DESIGN"
            );
            assert!(
                !(core && gated),
                "{name} cannot be both advertised and gated"
            );
        }
    }

    #[test]
    fn core_and_gated_sets_are_disjoint_and_unique() {
        for name in CORE_TOOLS {
            assert!(
                !GATED_BY_DESIGN.contains(name),
                "{name} appears in both CORE_TOOLS and GATED_BY_DESIGN"
            );
        }
        let unique: HashSet<&&str> = CORE_TOOLS.iter().collect();
        assert_eq!(
            unique.len(),
            CORE_TOOLS.len(),
            "duplicate entry in CORE_TOOLS"
        );
        let unique_gated: HashSet<&&str> = GATED_BY_DESIGN.iter().collect();
        assert_eq!(
            unique_gated.len(),
            GATED_BY_DESIGN.len(),
            "duplicate entry in GATED_BY_DESIGN"
        );
    }

    #[test]
    fn all_exposes_everything() {
        let allow = resolve_tool_allowlist_from(Some("all"));
        assert!(tool_allowed("ax_search", &allow));
        assert!(tool_allowed("ax_ship", &allow));
        for name in ON_REQUEST_TOOLS {
            assert!(tool_allowed(name, &allow), "{name}");
        }
        assert!(!is_lean(&allow), "all lists every tool in full");
    }

    #[test]
    fn the_reports_left_the_default_and_come_back_by_name() {
        let default = resolve_tool_allowlist_from(None);
        for name in ON_REQUEST_TOOLS {
            assert!(
                !tool_allowed(name, &default),
                "{name} is listed on request, not by default"
            );
            assert!(
                !CORE_TOOLS.contains(name) && !GATED_BY_DESIGN.contains(name),
                "{name} is in one list only"
            );
        }
        let unique: HashSet<&&str> = ON_REQUEST_TOOLS.iter().collect();
        assert_eq!(unique.len(), ON_REQUEST_TOOLS.len());
        // What reaches them from a client that only calls a listed tool.
        assert!(tool_allowed("ax_tool", &default));
        let named = resolve_tool_allowlist_from(Some("cost,ax_neural_status"));
        assert!(tool_allowed("ax_cost", &named));
        assert!(tool_allowed("ax_neural_status", &named));
        assert!(!tool_allowed("ax_cache_status", &named));
    }

    #[test]
    fn a_proxy_tells_the_daemon_what_its_client_set() {
        for tools in [Some("lean"), Some("lean,ship"), Some("all"), None] {
            let line = client_announcement(tools);
            assert!(!line.contains('\n'), "one line: {line}");
            let message: Value = serde_json::from_str(&line).unwrap();
            assert_eq!(message["jsonrpc"], "2.0");
            assert!(message.get("id").is_none(), "a notification: {line}");
            let method = message["method"].as_str().unwrap();
            assert_eq!(
                announced_tools(method, message.get("params")),
                Some(tools.map(str::to_owned))
            );
        }
        // Any other message is no announcement, whatever its params say.
        let params = serde_json::json!({"tools": "all"});
        assert_eq!(announced_tools("tools/list", Some(&params)), None);
        // An announcement without a value means the client set nothing.
        assert_eq!(announced_tools(CLIENT_METHOD, None), Some(None));
        let other = serde_json::json!({"tools": 3});
        assert_eq!(announced_tools(CLIENT_METHOD, Some(&other)), Some(None));
    }

    #[test]
    fn a_remote_caller_never_gets_the_lean_catalog() {
        let lean = resolve_tool_allowlist_from(Some("lean"));
        assert!(is_lean(&lean));
        assert_eq!(without_lean(lean), None, "lean alone is the default");
        let with_ship = without_lean(resolve_tool_allowlist_from(Some("lean,ship")));
        assert!(!is_lean(&with_ship));
        assert!(tool_allowed("ax_ship", &with_ship));
        assert!(!tool_allowed("ax_lsp", &with_ship));
        let all = without_lean(resolve_tool_allowlist_from(Some("all")));
        assert!(tool_allowed("ax_ship", &all), "all stays all");
        assert_eq!(without_lean(None), None);
    }

    #[test]
    fn lean_lists_what_the_default_lists() {
        let default = resolve_tool_allowlist_from(None);
        assert!(!is_lean(&default));
        for raw in ["lean", " Lean ", "LEAN"] {
            let lean = resolve_tool_allowlist_from(Some(raw));
            assert!(is_lean(&lean), "{raw:?}");
            for name in CORE_TOOLS {
                assert!(tool_allowed(name, &lean), "{name}");
            }
            for name in GATED_BY_DESIGN.iter().chain(ON_REQUEST_TOOLS) {
                assert!(!tool_allowed(name, &lean), "{name} is not in the lean list");
            }
        }
        // With names it is still lean, and lists those tools too.
        let with_ship = resolve_tool_allowlist_from(Some("lean,ship"));
        assert!(is_lean(&with_ship));
        assert!(tool_allowed("ax_ship", &with_ship));
        assert!(!tool_allowed("ax_lsp", &with_ship));
        // A list of names alone is the default catalog plus those names.
        assert!(!is_lean(&resolve_tool_allowlist_from(Some("ship,lsp"))));
    }

    #[test]
    fn comma_list_accepts_short_and_full_names() {
        let allow = resolve_tool_allowlist_from(Some("lsp,ax_ship"));
        assert!(tool_allowed("ax_lsp", &allow), "short name should opt in");
        assert!(tool_allowed("ax_ship", &allow), "full name should opt in");
        assert!(
            !tool_allowed("ax_diagnostics", &allow),
            "unlisted stays gated"
        );
        assert!(!tool_allowed("ax_index", &allow), "unlisted stays gated");
        // Core is unaffected by the allowlist.
        assert!(tool_allowed("ax_explore", &allow));
    }
}
