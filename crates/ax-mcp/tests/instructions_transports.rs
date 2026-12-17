//! The generated agent instructions (`ax_policy::instructions`) against what
//! this crate really serves (AX-SPEC-INTELLIGENCE-001, P03.H):
//!
//! - MCP: every tool the MCP texts name is dispatched by
//!   `ToolHandler::call_tool` in this build, and shows up in `tools/list`
//!   exactly as its discovery tier says (`tool_filter`);
//! - REST: every route the REST texts name is registered by the remote
//!   router with the methods named, the OpenAPI document is served where the
//!   text says, and the status table equals what the intelligence route
//!   answers (`intelligence_rest::status_of` plus the route's own checks).

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use ax_mcp::remote::auth::TokenVerifier;
use ax_mcp::remote::server::{router, RemoteState};
use ax_mcp::tool_filter::{filter_tools_list_with, resolve_tool_allowlist_from, tool_allowed};
use ax_mcp::tools::{server_instructions, ToolHandler};
use ax_policy::instructions::{self, reference, workflow, Audiences, Transport};
use ax_remote_client::capability::{self as registry, RemoteTier};
use axum::body::{to_bytes, Body};
use axum::http::{Request, StatusCode};
use axum::Router;
use serde_json::{json, Value};
use tower::ServiceExt;

/// Whether a registry feature is built into this test binary.
fn built(feature: &str) -> bool {
    match feature {
        "intelligence" => cfg!(feature = "intelligence"),
        "replication" => cfg!(feature = "replication"),
        "orchestration" => cfg!(feature = "orchestration"),
        other => panic!("the registry names an unknown feature {other}"),
    }
}

/// Every `ax_…` word of `text`, tags such as `<ax_chat>` left out.
fn tool_words(text: &str) -> BTreeSet<String> {
    let text = text.replace("<ax_", "<tag_");
    text.split(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'))
        .filter(|w| w.starts_with("ax_") && w.len() > 3)
        .map(str::to_string)
        .collect()
}

fn backticked(text: &str) -> impl Iterator<Item = &str> {
    text.split('`').skip(1).step_by(2)
}

// ---------------------------------------------------------------------------
// MCP
// ---------------------------------------------------------------------------

/// Every text an MCP-mode agent receives that names tools.
fn mcp_texts() -> Vec<(String, String)> {
    let t = Transport::Mcp;
    let mut out = vec![
        ("reference".to_string(), reference::reference(t, &built)),
        ("workflows".to_string(), instructions::render_all(t)),
        ("turn order".to_string(), instructions::turn_order(t)),
        ("memory".to_string(), instructions::memory_procedure(t)),
        ("directive".to_string(), instructions::directive_capture(t)),
        (
            "sections".to_string(),
            instructions::managed_sections(t, Audiences::WITH_INTERNAL),
        ),
        ("fallback".to_string(), instructions::fallback_order()),
        (
            "fallback (this build)".to_string(),
            instructions::fallback_order_for(&built),
        ),
        ("bootstrap".to_string(), instructions::compact_bootstrap()),
        (
            "bootstrap (this build)".to_string(),
            instructions::compact_bootstrap_for(&built),
        ),
        (
            "tool reference".to_string(),
            instructions::tool_reference(t, &built),
        ),
        ("server instructions".to_string(), server_instructions(true)),
    ];
    for (name, text) in workflow::FRAGMENTS {
        out.push((format!("fragment {name}"), text.to_string()));
    }
    out
}

/// The tool names of the literal arms of `ToolHandler::call_tool`. An arm
/// behind `#[cfg(feature = "…")]` counts only when that feature is built.
fn dispatch_arms() -> BTreeSet<String> {
    let source = include_str!("../src/tools.rs");
    let start = source
        .find("pub async fn call_tool(")
        .expect("call_tool in tools.rs");
    let rest = &source[start..];
    let end = rest
        .find("_ => Err(format!(\"unknown tool: {}\", name))")
        .expect("the unknown-tool arm of call_tool");
    let mut arms = BTreeSet::new();
    let mut gate: Option<&str> = None;
    for line in rest[..end].lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(feature) = line
            .strip_prefix("#[cfg(feature = \"")
            .and_then(|l| l.strip_suffix("\")]"))
        {
            gate = Some(feature);
            continue;
        }
        if line.starts_with("\"ax_") && line.contains("=>") && gate.is_none_or(built) {
            arms.insert(line[1..].split('"').next().unwrap().to_string());
        }
        gate = None;
    }
    assert!(arms.len() >= 60, "dispatch parse looks wrong: {arms:?}");
    arms
}

fn dispatched(arms: &BTreeSet<String>, id: &str) -> bool {
    arms.contains(id) || id.starts_with("ax_neural_")
}

/// The MCP reference names the error data key the server really sends
/// (ax-policy cannot depend on ax-mcp, so it keeps its own copy).
#[test]
fn the_documented_error_data_key_is_the_one_the_server_sends() {
    assert_eq!(
        reference::mcp::ERROR_DATA_KEY,
        ax_mcp::tools::ERROR_DATA_KEY
    );
    assert!(reference::mcp::errors_text().contains(ax_mcp::tools::ERROR_DATA_KEY));
}

#[test]
fn every_tool_an_mcp_text_names_as_callable_is_dispatched() {
    let arms = dispatch_arms();
    assert!(
        include_str!("../src/tools.rs").contains("name if name.starts_with(\"ax_neural_\") =>"),
        "the ax_neural_ prefix arm moved; update this test"
    );
    for (name, text) in mcp_texts() {
        for id in tool_words(&text) {
            let cap =
                registry::get(&id).unwrap_or_else(|| panic!("{name}: {id} is not in the registry"));
            if reference::invocation(&id, Transport::Mcp).is_none() {
                assert!(
                    matches!(cap.remote, RemoteTier::RemoteOnly(_)) || !cap.cli.tool,
                    "{name}: {id} has no MCP invocation but is not remote-only"
                );
                assert!(
                    !arms.contains(&id),
                    "{name}: remote-only {id} is dispatched locally"
                );
                continue;
            }
            let built_here = cap.feature.is_none_or(built);
            assert_eq!(
                dispatched(&arms, &id),
                built_here,
                "{name}: {id} (feature built: {built_here}) would answer `unknown tool`"
            );
        }
    }
}

#[test]
fn the_mcp_reference_names_every_dispatched_tool_as_reachable() {
    let text = reference::reference(Transport::Mcp, &built);
    let marker = "### Not available here";
    let body = &text[..text.find(marker).expect("exceptions section")];
    let named = tool_words(body);
    for arm in dispatch_arms() {
        assert!(
            named.contains(&arm),
            "{arm} is dispatched but not in the reference"
        );
    }
}

/// The ids of the list bullet that starts with `prefix`.
fn list(text: &str, prefix: &str) -> Vec<String> {
    let line = text
        .lines()
        .find(|l| l.starts_with(prefix))
        .unwrap_or_else(|| panic!("no line starting with {prefix:?}"));
    let (_, items) = line.rsplit_once(": ").expect("a list line");
    if items == "none" {
        return Vec::new();
    }
    items.split(", ").map(str::to_string).collect()
}

fn listed_names(reply: &Value) -> BTreeSet<String> {
    reply["tools"]
        .as_array()
        .expect("tools array")
        .iter()
        .filter_map(|t| t["name"].as_str().map(str::to_string))
        .collect()
}

#[tokio::test]
async fn discovery_tiers_in_the_reference_match_tools_list_and_the_filter() {
    // No AX_MCP_TOOLS: the lean default the reference describes first.
    common::isolate_process();
    let without_policy = listed_names(&ToolHandler::list_tools(false).await);
    let with_policy = listed_names(&ToolHandler::list_tools(true).await);
    let text = reference::mcp::discovery_text_for(&built);

    let suffix = " are listed only when the project has policy.";
    let policy_line = text
        .lines()
        .find(|l| l.ends_with(suffix))
        .expect("the policy-gated line");
    let policy_gated: Vec<&str> = policy_line
        .trim_start_matches("- ")
        .trim_end_matches(suffix)
        .split(", ")
        .collect();
    for id in &policy_gated {
        assert!(!without_policy.contains(*id), "{id} listed without policy");
        assert!(with_policy.contains(*id), "{id} not listed with policy");
    }

    let default = resolve_tool_allowlist_from(None);
    assert_eq!(default, resolve_tool_allowlist_from(Some("  ")));
    let arms = dispatch_arms();
    let core = list(&text, "- Core (listed by default): ");
    assert!(!core.is_empty());
    for id in &core {
        assert!(tool_allowed(id, &default), "{id}");
        assert!(
            with_policy.contains(id),
            "core {id} missing from tools/list"
        );
        if !policy_gated.contains(&id.as_str()) {
            assert!(without_policy.contains(id), "core {id} needs no policy");
        }
        assert!(dispatched(&arms, id), "{id}");
    }

    let mut opt_in = list(
        &text,
        "- Gated by design (listed only through `AX_MCP_TOOLS`): ",
    );
    opt_in.extend(list(
        &text,
        "- Unlisted by default but callable (or opt in through `AX_MCP_TOOLS`): ",
    ));
    assert!(!opt_in.is_empty());
    let every = resolve_tool_allowlist_from(Some("all"));
    assert_eq!(every, resolve_tool_allowlist_from(Some("*")));
    for id in &opt_in {
        assert!(!tool_allowed(id, &default), "{id} is listed by default");
        assert!(
            !with_policy.contains(id),
            "{id} is in the default tools/list"
        );
        assert!(tool_allowed(id, &every), "{id} with all");
        let short = id.trim_start_matches("ax_");
        assert!(
            tool_allowed(id, &resolve_tool_allowlist_from(Some(short))),
            "{id} by short name"
        );
        assert!(
            tool_allowed(
                id,
                &resolve_tool_allowlist_from(Some(id.to_ascii_uppercase().as_str()))
            ),
            "{id} by full name, any case"
        );
        // "still callable by name"
        assert!(dispatched(&arms, id), "{id} is not callable");
    }
    // The example the reference gives for the list grammar.
    let example = resolve_tool_allowlist_from(Some("ship,lsp"));
    for id in ["ax_ship", "ax_lsp"] {
        assert!(registry::get(id).is_some(), "{id}");
        assert!(tool_allowed(id, &example), "{id}");
    }

    // Opting in lists every tool of the catalog the reference names.
    let names: Vec<&str> = opt_in.iter().map(String::as_str).collect();
    let mut definitions = ToolHandler::tool_definitions(&names);
    let defined = definitions.len();
    assert_eq!(
        defined,
        names.len(),
        "an opt-in tool has no definition to list"
    );
    filter_tools_list_with(&mut definitions, every);
    assert_eq!(definitions.len(), defined);
}

// ---------------------------------------------------------------------------
// REST
// ---------------------------------------------------------------------------

fn app() -> Router {
    common::isolate_process();
    let config = Arc::new(common::remote_config(vec![], vec![]));
    let keys: jsonwebtoken::jwk::JwkSet =
        serde_json::from_value(json!({ "keys": [] })).expect("empty key set");
    let verifier = TokenVerifier::with_keys(config.clone(), keys, reqwest::Client::new());
    router(RemoteState::new(config, verifier))
}

async fn status(app: &Router, method: &str, path: &str) -> (StatusCode, Vec<u8>) {
    let request = Request::builder()
        .method(method)
        .uri(path)
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), 4 * 1024 * 1024)
        .await
        .unwrap()
        .to_vec();
    (status, body)
}

/// A tool the generic tool route serves in every build: remotely served,
/// no feature, no dedicated route, read-only (so `GET` reaches the token
/// check too).
const SERVED_TOOL: &str = "ax_status";

/// A request path for a route template.
fn concrete(route: &str) -> String {
    route
        .replace("{project}", "alpha")
        .replace("{action}", "status")
        .replace("{tool}", SERVED_TOOL)
}

#[test]
fn the_tool_a_route_template_is_filled_with_is_served_generically() {
    let cap = registry::get(SERVED_TOOL).expect("registered");
    assert!(cap.served_remotely() && cap.feature.is_none() && cap.rest.is_none());
    assert_eq!(
        cap.rest_route().as_deref(),
        Some(
            concrete(registry::GENERIC_TOOL_ROUTE)
                .replace("/alpha/", "/{project}/")
                .as_str()
        )
    );
    assert!(ax_mcp::remote::tools_rest::generic_capability(SERVED_TOOL).is_ok());
}

const METHODS: &[&str] = &["GET", "POST", "PUT", "PATCH", "DELETE"];

/// What the fallback and bootstrap texts say after a route that a host may
/// not serve (`sections::discovery_hint`, generated for every registry REST
/// route whatever the build's features).
const HEDGE: &str = " where the host serves it";

/// `text` without the code spans it marks as conditional with [`HEDGE`].
fn unconditional(text: &str) -> String {
    let mut out = text.to_string();
    let marker = format!("`{HEDGE}");
    while let Some(at) = out.find(&marker) {
        let open = out[..at].rfind('`').expect("an opening backtick");
        out.replace_range(open..at + marker.len(), "");
    }
    out
}

/// Every route the REST texts name without a condition, with the methods
/// named for it.
fn named_routes() -> BTreeMap<String, BTreeSet<String>> {
    let rest = reference::reference(Transport::Rest, &built);
    assert!(
        !rest.contains(HEDGE),
        "the reference names only served routes"
    );
    let texts = [
        rest.clone(),
        unconditional(&instructions::managed_sections(
            Transport::Rest,
            Audiences::WITH_INTERNAL,
        )),
        unconditional(&instructions::fallback_order()),
        unconditional(&instructions::compact_bootstrap()),
    ];
    let mut routes: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for text in &texts {
        for span in backticked(text) {
            let Some((methods, path)) = span.split_once(' ') else {
                continue;
            };
            if !methods.split('|').all(|m| METHODS.contains(&m)) {
                continue;
            }
            let path = path.strip_prefix("<base-url>").unwrap_or(path);
            let path = path.split_whitespace().next().unwrap_or("");
            if !path.starts_with('/') {
                continue;
            }
            let entry = routes.entry(path.to_string()).or_default();
            entry.extend(methods.split('|').map(str::to_string));
        }
    }
    // Bare paths in the REST reference (bullets that discuss a route).
    for word in rest.split(|c: char| c.is_whitespace() || c == '`' || c == '(') {
        if word.starts_with('/') {
            let word = word.trim_end_matches([',', '.', ':', ';', ')']);
            routes.entry(word.to_string()).or_default();
        }
    }
    // "`DELETE` on the same path ends a legacy-protocol session."
    if rest.contains("`DELETE` on the same path") {
        routes
            .entry(reference::rest::MCP_ROUTE.to_string())
            .or_default()
            .insert("DELETE".to_string());
    }
    routes
}

#[tokio::test]
async fn every_route_the_rest_texts_name_is_served_with_its_methods() {
    let app = app();
    let routes = named_routes();
    assert!(
        routes.contains_key(reference::rest::MCP_ROUTE),
        "{routes:?}"
    );

    // The control: an unregistered path is a plain 404.
    let (code, _) = status(&app, "PUT", "/v1/projects/alpha/no-such-route").await;
    assert_eq!(code, StatusCode::NOT_FOUND);

    for (route, methods) in &routes {
        let path = concrete(route);
        // A registered path answers a method it does not serve with 405;
        // none of these routes serves PUT.
        let (code, _) = status(&app, "PUT", &path).await;
        assert_eq!(
            code,
            StatusCode::METHOD_NOT_ALLOWED,
            "{route} is named but not registered"
        );
        for method in methods {
            let (code, _) = status(&app, method, &path).await;
            assert_ne!(
                code,
                StatusCode::METHOD_NOT_ALLOWED,
                "{method} {route} is named but not served"
            );
            assert_ne!(code, StatusCode::NOT_FOUND, "{method} {route}");
        }
    }

    // The generic tool route, the discovery route and the OpenAPI document
    // of P12 are named in every build.
    for route in [
        registry::GENERIC_TOOL_ROUTE,
        registry::CAPABILITIES_ROUTE,
        registry::OPENAPI_ROUTE,
    ] {
        assert!(
            routes.contains_key(route),
            "{route} is not named: {routes:?}"
        );
    }

    // Each registry REST route is named exactly when its feature is built,
    // and served exactly then.
    for cap in registry::CAPABILITIES {
        let Some(mapping) = cap.rest else {
            continue;
        };
        let on = cap.feature.is_none_or(built);
        assert_eq!(routes.contains_key(mapping.path), on, "{}", cap.id);
        let (code, _) = status(&app, "PUT", &concrete(mapping.path)).await;
        let expected = if on {
            StatusCode::METHOD_NOT_ALLOWED
        } else {
            StatusCode::NOT_FOUND
        };
        assert_eq!(code, expected, "{}", mapping.path);
        if on {
            let named: BTreeSet<String> = mapping.methods.iter().map(|m| m.to_string()).collect();
            assert_eq!(routes[mapping.path], named, "{}", cap.id);
        }
    }
}

#[cfg(not(feature = "intelligence"))]
#[tokio::test]
async fn without_the_feature_no_intelligence_route_is_named_or_served() {
    let app = app();
    let routes = named_routes();
    for route in routes.keys() {
        assert!(!route.contains("intelligence"), "{route}");
    }
    for path in [
        "/v1/projects/alpha/intelligence/status",
        "/v1/openapi/intelligence.json",
    ] {
        let (code, _) = status(&app, "GET", path).await;
        assert_eq!(code, StatusCode::NOT_FOUND, "{path}");
    }
}

#[cfg(feature = "intelligence")]
mod intelligence {
    use super::*;
    use ax_mcp::remote::intelligence_rest::{openapi, status_of, COMPATIBILITY_STATUS};

    #[tokio::test]
    async fn the_openapi_path_the_text_names_is_served_and_describes_the_route() {
        let app = app();
        let text = reference::rest::discovery_text_for(&built);
        // The registry document (P12) and the intelligence route's own.
        let docs: BTreeSet<&str> = backticked(&text)
            .map(|s| s.strip_prefix("GET ").unwrap_or(s))
            .filter(|p| p.starts_with('/') && p.ends_with(".json"))
            .collect();
        let intelligence_doc = "/v1/openapi/intelligence.json";
        assert_eq!(
            docs,
            BTreeSet::from([registry::OPENAPI_ROUTE, intelligence_doc]),
            "{text}"
        );
        for doc in &docs {
            let (code, _) = status(&app, "GET", doc).await;
            assert_eq!(code, StatusCode::OK, "{doc}: no token is needed");
        }
        let (code, body) = status(&app, "GET", intelligence_doc).await;
        assert_eq!(code, StatusCode::OK, "no token is needed for the document");
        let served: Value = serde_json::from_slice(&body).expect("JSON");
        assert_eq!(served, openapi());
        let paths = served["paths"].as_object().expect("paths");
        assert!(paths.contains_key(intelligence_doc));
        // The intelligence document describes its own route; the document
        // generated from the registry (P12) describes every REST mapping.
        let (code, body) = status(&app, "GET", registry::OPENAPI_ROUTE).await;
        assert_eq!(code, StatusCode::OK, "no token is needed for the document");
        let generated: Value = serde_json::from_slice(&body).expect("JSON");
        assert_eq!(&generated, ax_mcp::remote::tools_rest::openapi());
        let generated = generated["paths"].as_object().expect("paths");
        assert!(generated.contains_key(intelligence_doc));
        for cap in registry::CAPABILITIES {
            let Some(mapping) = cap.rest else {
                continue;
            };
            let registered: BTreeSet<String> =
                mapping.methods.iter().map(|m| m.to_string()).collect();
            if cap.id == "ax_intelligence" {
                let methods: BTreeSet<String> = paths[mapping.path]
                    .as_object()
                    .expect("the intelligence route is in its document")
                    .keys()
                    .map(|m| m.to_ascii_uppercase())
                    .collect();
                assert_eq!(methods, registered, "{}", mapping.path);
            }
            let methods: BTreeSet<String> = generated[mapping.path]
                .as_object()
                .unwrap_or_else(|| panic!("{} is not in the OpenAPI document", mapping.path))
                .keys()
                .map(|m| m.to_ascii_uppercase())
                .collect();
            assert_eq!(methods, registered, "{}", mapping.path);
        }
    }

    /// `StatusCode::NAME` as a number, for the names the route uses.
    fn status_named(name: &str) -> u16 {
        match name {
            "BAD_REQUEST" => 400,
            "FORBIDDEN" => 403,
            "NOT_FOUND" => 404,
            "METHOD_NOT_ALLOWED" => 405,
            "UNSUPPORTED_MEDIA_TYPE" => 415,
            "TOO_MANY_REQUESTS" => 429,
            "GATEWAY_TIMEOUT" => 504,
            other => panic!("add StatusCode::{other} to this table"),
        }
    }

    /// The codes the intelligence route answers by itself, before or around
    /// `status_of`: `fail(StatusCode::X, "code", …)` in `intelligence_rest`
    /// of `remote/server.rs`.
    fn route_codes() -> BTreeMap<String, u16> {
        let source = include_str!("../src/remote/server.rs");
        let start = source
            .find("async fn intelligence_rest(")
            .expect("intelligence_rest in server.rs");
        let rest = &source[start..];
        let end = rest.find("\nfn control(").expect("the function after it");
        let mut codes = BTreeMap::new();
        let mut pending: Option<u16> = None;
        for line in rest[..end].lines().map(str::trim) {
            if let Some(name) = line
                .strip_prefix("StatusCode::")
                .and_then(|l| l.strip_suffix(','))
            {
                pending = Some(status_named(name));
                continue;
            }
            if let Some(status) = pending.take() {
                if let Some(code) = line.strip_prefix('"').and_then(|l| l.split('"').next()) {
                    if let Some(old) = codes.insert(code.to_string(), status) {
                        assert_eq!(old, status, "{code} answers two statuses");
                    }
                }
            }
        }
        assert!(codes.len() >= 5, "route parse looks wrong: {codes:?}");
        codes
    }

    /// The codes `status_of` answers with their own status, not the
    /// default one. P04-R02 moved them out of the function body into
    /// `COMPATIBILITY_STATUS`, which left the old parse of `status_of` with
    /// nothing to find (P04-R04 restores the check): read the table itself,
    /// pin that `status_of` serves every entry as listed, and keep the
    /// entries that differ from the default status (the ones the
    /// instructions must name; the others are "any other code").
    fn status_of_codes() -> BTreeSet<String> {
        let default = status_of("a_code_nobody_uses").as_u16();
        let mut listed = BTreeSet::new();
        let mut codes = BTreeSet::new();
        for (code, status) in COMPATIBILITY_STATUS {
            assert_eq!(status_of(code).as_u16(), *status, "`{code}`");
            assert!(listed.insert(*code), "`{code}` listed twice");
            if *status != default {
                codes.insert(code.to_string());
            }
        }
        assert!(
            codes.len() >= 10,
            "the compatibility table looks wrong: {codes:?}"
        );
        codes
    }

    /// `text` without the parts in parentheses.
    fn unparenthesised(text: &str) -> String {
        let mut depth = 0usize;
        text.chars()
            .filter(|c| match c {
                '(' => {
                    depth += 1;
                    false
                }
                ')' => {
                    depth = depth.saturating_sub(1);
                    false
                }
                _ => depth == 0,
            })
            .collect()
    }

    #[test]
    fn the_status_table_is_what_the_route_answers() {
        let text = reference::rest::errors_text_for(&built);
        let line = text
            .lines()
            .find(|l| l.contains("with the status by code: "))
            .expect("the intelligence status line");
        let table = line
            .split_once("with the status by code: ")
            .unwrap()
            .1
            .split_once(". A refused token")
            .expect("the end of the table")
            .0;
        let route = route_codes();
        let explicit = status_of_codes();
        let mut named: BTreeSet<String> = BTreeSet::new();
        let mut otherwise: Option<u16> = None;
        for entry in table.split("; ") {
            let (number, rest) = entry.split_once(' ').expect("status and codes");
            let documented: u16 = number.parse().expect("a status number");
            if rest.starts_with("any other code") {
                otherwise = Some(documented);
            }
            for code in backticked(&unparenthesised(rest)) {
                let served = match route.get(code) {
                    Some(status) => *status,
                    None => status_of(code).as_u16(),
                };
                assert_eq!(served, documented, "`{code}`");
                named.insert(code.to_string());
            }
        }
        assert_eq!(
            otherwise.expect("the default entry"),
            status_of("a_code_nobody_uses").as_u16()
        );
        for code in route.keys().chain(&explicit) {
            assert!(
                named.contains(code),
                "`{code}` is answered but not documented"
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Refusals and failures as the remote host answers them today (P03-R05)
// ---------------------------------------------------------------------------

/// Every HTTP refusal and failure message the texts quote is a literal the
/// remote host really answers, and the texts name each of them.
#[test]
fn the_quoted_refusals_and_failures_are_what_the_host_answers() {
    use instructions::sections::{HTTP_DENIALS, WRITE_GRANT_DENIAL};
    let source = include_str!("../src/remote/server.rs");
    let fallback = instructions::fallback_order_for(&built);
    for (status, message) in HTTP_DENIALS {
        assert!(
            source.contains(&format!("\"{message}\"")),
            "{status} {message} is not answered by remote/server.rs"
        );
        assert!(
            fallback.contains(&format!("{status} `{message}`")),
            "the fallback order does not name {status} {message}"
        );
    }
    assert!(source.contains(&format!("\"{WRITE_GRANT_DENIAL}\"")));
    assert!(fallback.contains(WRITE_GRANT_DENIAL));

    let rest = reference::rest::errors_text_for(&built);
    for message in [
        "Ax tool failed",
        "Ax request failed",
        "Cannot initialize MCP",
        "Ax tool timed out",
        "The operation is still running on the server",
    ] {
        assert!(
            source.contains(&format!("\"{message}\"")),
            "{message} is not answered by remote/server.rs"
        );
        assert!(rest.contains(message), "the REST errors miss {message}");
    }
    assert!(source.contains("\"running\":true"));
    assert!(source.contains("\"reindexing\":true"));
    assert!(source.contains("HeaderValue::from_static(\"5\")"));
    assert!(rest.contains("`Retry-After: 5`"));
}

/// The intelligence denial codes the texts list are refusals of the route
/// (403 or 422), never a retryable status.
#[cfg(feature = "intelligence")]
#[test]
fn the_listed_intelligence_denials_are_refusals_of_the_route() {
    use ax_mcp::remote::intelligence_rest::status_of;
    let fallback = instructions::fallback_order_for(&built);
    for code in reference::INTELLIGENCE_DENIAL_CODES {
        let status = status_of(code).as_u16();
        assert!(matches!(status, 403 | 422), "{code}: {status}");
        assert!(fallback.contains(&format!("`{code}`")), "{code}");
    }
}
