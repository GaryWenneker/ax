//! REST reference (spec P03.E, ADR-003): REST exists only on a configured
//! remote ax host. Without one, REST is `unavailable`.
//!
//! The routes that serve tools are the MCP-over-HTTP route and the `rest`
//! mappings of the registry (with their OpenAPI document). The intelligence
//! route keeps the statuses it served before the taxonomy for its own codes
//! (a compatibility table, P02-C01 F05); any other taxonomy code gets
//! `ErrorCode::http_status` (P04-R02). The MCP route's statuses are its own.
//!
//! Sources mirrored here:
//! - routes: `router` and `intelligence_routes` in `ax-mcp/src/remote/server.rs`;
//! - bearer auth, scopes and grants: `ax-mcp/src/remote/auth.rs`
//!   (`bearer_token`, `Principal::permits/can_write/can_admin`) and `authorize`
//!   in `remote/server.rs` (client tokens never carry `ax:admin`);
//! - MCP route checks and status codes: `post_request` (500 `Ax tool failed`,
//!   503 with `Retry-After: 5` while the project is re-indexed, 504 with
//!   `"running": true` for a mutating admin call), `complete_result` (500
//!   `Ax request failed`), `initialize` (500 `Cannot initialize MCP`),
//!   `check_transport`, `check_modern_headers`, `delete` in
//!   `remote/server.rs`;
//! - intelligence route status codes and error body:
//!   `ax-mcp/src/remote/intelligence_rest.rs` (`COMPATIBILITY_STATUS`,
//!   `status_of`, `error_body`, `openapi`, `query_args`) and
//!   `intelligence_rest` in `remote/server.rs`;
//! - pagination: `nextCursor` in `ax-intelligence/src/dispatch.rs`;
//! - base URL: `public_url` in `remote/config.rs` and the `remote` block the
//!   host adds to `ax_status`.

use ax_capability::{Capability, ErrorCode, RemoteTier, CAPABILITIES};

use super::{exceptions_section, feature_on, ids, list_line, no_features, FEATURE_OFF};

/// MCP over HTTP: every remotely served tool is reachable here.
pub const MCP_ROUTE: &str = "/projects/{project}/mcp";

/// The OpenAPI document served beside a registry REST route
/// (`intelligence_routes`). The registry has no field for it yet.
const OPENAPI: &[(&str, &str)] = &[(
    "/v1/projects/{project}/intelligence/{action}",
    "/v1/openapi/intelligence.json",
)];

/// How the methods of a registry REST route behave (`intelligence_rest`).
const ROUTE_NOTES: &[(&str, &str)] = &[(
    "/v1/projects/{project}/intelligence/{action}",
    "`GET` runs read actions only, with the arguments in the query string (`limit` and `cursor` as numbers); a write action over `GET` is refused with 405. `POST` runs any action, with the arguments as a JSON object body and `Content-Type: application/json`. The reply is the same JSON as the tool over MCP.",
)];

/// The intelligence route's HTTP status per error `code`, as served today
/// (`intelligence_rest::COMPATIBILITY_STATUS` through `status_of`, and the
/// checks in `intelligence_rest` of `remote/server.rs`). Kept as a
/// compatibility table (P02-C01 F05); a taxonomy code outside it gets its
/// taxonomy status.
const INTELLIGENCE_STATUS: &[(u16, &str)] = &[
    (400, "`config_invalid`, `config_escalation`, `unsupported_schema_version`"),
    (403, "`permission_denied` (no `ax:admin` or admin grant)"),
    (404, "`not_found` (not an action)"),
    (405, "`method_not_allowed` (a write action over `GET`)"),
    (409, "`budget_exceeded`, `price_unknown`, `currency_rate_missing`, `budget_coordination_unavailable`"),
    (413, "`too_large`"),
    (415, "`unsupported_media_type`"),
    (422, "`offline_mode`, `disabled`, `provider_not_allowed`, `blocked_secret`"),
    (429, "`rate_limited`"),
    (500, "`storage`, `credential_store_unavailable`"),
    (502, "any other code, for example `provider_unavailable`"),
    (504, "`timeout` (outcome unknown)"),
];

const NOT_REMOTE: &str = "not served remotely (local MCP or CLI only)";

/// The OpenAPI path for a registry REST route, when the host serves one.
pub(crate) fn openapi_path(route: &str) -> Option<&'static str> {
    OPENAPI
        .iter()
        .find(|(path, _)| *path == route)
        .map(|(_, doc)| *doc)
}

fn route_note(route: &str) -> Option<&'static str> {
    ROUTE_NOTES
        .iter()
        .find(|(path, _)| *path == route)
        .map(|(_, note)| *note)
}

/// Whether a remote host serves the tool at all, whatever the features.
fn served(cap: &Capability) -> bool {
    cap.rest.is_some() || cap.remote != RemoteTier::NotRemote
}

/// Why REST cannot reach the tool with these features (on a configured host).
pub fn unavailable_reason(
    cap: &Capability,
    feature_enabled: &dyn Fn(&str) -> bool,
) -> Option<&'static str> {
    if !served(cap) {
        Some(NOT_REMOTE)
    } else if !feature_on(cap, feature_enabled) {
        Some(FEATURE_OFF)
    } else {
        None
    }
}

fn reachable<'a>(
    feature_enabled: &'a dyn Fn(&str) -> bool,
) -> impl Iterator<Item = &'static Capability> + 'a {
    CAPABILITIES
        .iter()
        .filter(move |c| unavailable_reason(c, feature_enabled).is_none())
}

/// The HTTP request for one tool on a configured host: its registry REST
/// route when it has one, else `tools/call` on the MCP route. `None` when no
/// remote host serves it.
pub fn invocation(cap: &Capability) -> Option<String> {
    if let Some(rest) = cap.rest {
        return Some(format!("{} {}", rest.methods.join("|"), rest.path));
    }
    served(cap).then(|| {
        format!(
            "POST {MCP_ROUTE} with tools/call {{\"name\": \"{}\", \"arguments\": <object>}}",
            cap.id
        )
    })
}

/// Tools REST cannot reach with these features, even on a configured host.
pub fn exceptions(feature_enabled: &dyn Fn(&str) -> bool) -> Vec<&'static str> {
    CAPABILITIES
        .iter()
        .filter(|c| unavailable_reason(c, feature_enabled).is_some())
        .map(|c| c.id)
        .collect()
}

/// The grant a remote call needs, by remote tier (`RemoteTier` docs).
fn grant(tier: RemoteTier) -> Option<&'static str> {
    match tier {
        RemoteTier::Context => Some("`ax:context` (an action that writes also needs `ax:write`)"),
        RemoteTier::Write => Some("`ax:write`"),
        RemoteTier::ContextGated => Some("`ax:context` to read, `ax:write` to change"),
        RemoteTier::Admin | RemoteTier::AdminMutating => {
            Some("`ax:admin` and an admin grant on the project")
        }
        RemoteTier::RemoteOnly(_) => Some("the tool's own check on the host"),
        RemoteTier::NotRemote => None,
    }
}

pub fn discovery_text() -> String {
    discovery_text_for(&no_features)
}

pub fn discovery_text_for(feature_enabled: &dyn Fn(&str) -> bool) -> String {
    let mut out = String::from("### Discovery (REST)\n");
    out.push_str(
        "- REST exists only on a configured remote ax host, started with `ax mcp remote serve --config <file>` (it listens on 127.0.0.1 unless `--bind` says otherwise). Without a configured host, REST is `unavailable`: use MCP or the CLI.\n",
    );
    out.push_str(
        "- Base URL `<base-url>`: the host's configured public URL. `ax mcp remote status` lists the remote connections stored on this machine; over MCP, the host's `ax_status` reply reports `remote.public_url` and `remote.project_url`.\n",
    );
    out.push_str("- Routes that serve ax tools (`{project}` is the project id on the host):\n");
    out.push_str(&format!(
        "  - `POST {MCP_ROUTE}`: MCP JSON-RPC over HTTP, every remotely served tool. `DELETE` on the same path ends a legacy-protocol session.\n"
    ));
    for cap in reachable(feature_enabled) {
        let Some(rest) = cap.rest else {
            continue;
        };
        out.push_str(&format!(
            "  - `{} {}`: {}.\n",
            rest.methods.join("|"),
            rest.path,
            cap.id
        ));
        if let Some(doc) = openapi_path(rest.path) {
            out.push_str(&format!(
                "  - `GET {doc}`: the OpenAPI 3.1 document of the route above; no token needed.\n"
            ));
        }
    }
    for cap in reachable(feature_enabled) {
        if let Some(reason) = cap.rest_exception {
            out.push_str(&format!("  - `{}` has {reason}.\n", cap.id));
        }
    }
    out.push_str(
        "- Other routes on the host (health, sign-in, host control) do not serve tools.\n",
    );
    out
}

pub fn invocation_text() -> String {
    invocation_text_for(&no_features)
}

pub fn invocation_text_for(feature_enabled: &dyn Fn(&str) -> bool) -> String {
    let mut out = String::from("### Authentication and invocation (REST)\n");
    out.push_str(
        "- Send `Authorization: Bearer <token>`. The token is an ax API key (`ax mcp remote key --grant read|write|admin`), an access token from the host's sign-in, or a client token (prefix `axc_`). Read it from an environment variable or the OS keyring; never write its value into files, prompts or instructions.\n",
    );
    out.push_str(
        "- Scopes: `ax:context` reads, `ax:write` also changes memory and policy, `ax:admin` also runs the admin tools. Each needs a grant on the project. A client token never holds `ax:admin`, and a call outside its own scopes is refused (403 `Insufficient client scope`).\n",
    );
    out.push_str(&format!(
        "- `POST <base-url>{MCP_ROUTE}` with `Content-Type: application/json` and `Accept: application/json, text/event-stream`, body `{{\"jsonrpc\": \"2.0\", \"id\": 1, \"method\": \"tools/call\", \"params\": {{\"name\": \"<tool id>\", \"arguments\": <object>}}}}`. Methods: `tools/list`, `tools/call`; the legacy protocol starts with `initialize` and then sends the `Mcp-Session-Id` header it returns; the stateless protocol sends an `MCP-Protocol-Version` header that matches the request body.\n"
    ));
    for cap in reachable(feature_enabled) {
        if let Some(rest) = cap.rest {
            if let Some(note) = route_note(rest.path) {
                out.push_str(&format!("- `{}` ({}): {note}\n", rest.path, cap.id));
            }
        }
    }
    let tiers: [fn(RemoteTier) -> bool; 5] = [
        |t| t == RemoteTier::Context,
        |t| t == RemoteTier::Write,
        |t| t == RemoteTier::ContextGated,
        |t| t.is_admin(),
        |t| matches!(t, RemoteTier::RemoteOnly(_)),
    ];
    for in_tier in tiers {
        let caps: Vec<&Capability> = reachable(feature_enabled)
            .filter(|c| in_tier(c.remote))
            .collect();
        let Some(first) = caps.first() else {
            continue;
        };
        let Some(needs) = grant(first.remote) else {
            continue;
        };
        list_line(
            &mut out,
            &format!("Needs {needs}"),
            &ids(caps.iter().copied()),
        );
    }
    out
}

pub fn errors_text() -> String {
    errors_text_for(&no_features)
}

pub fn errors_text_for(feature_enabled: &dyn Fn(&str) -> bool) -> String {
    let mut out = String::from("### Status codes, pagination and retry (REST)\n");
    out.push_str(&format!(
        "- `{MCP_ROUTE}`: 200 with the JSON-RPC reply (a failed tool is `isError: true` inside it; an unknown method is JSON-RPC error -32601); 202 for `notifications/initialized`; 400 malformed request; 401 no or invalid token (with a `WWW-Authenticate: Bearer` challenge naming the scope); 403 no project grant, origin not allowed, insufficient client scope, or `Tool is unavailable remotely`; 404 unknown project or session; 405 `DELETE` with the stateless protocol; 406 `Accept` lacks a required type; 415 wrong `Content-Type`; 429 busy or rate limited; 500 a fault on the host (`Ax tool failed`, `Ax request failed`, `Cannot initialize MCP`); 503 the project is being re-indexed (body `{{\"error\": \"<message>\", \"reindexing\": true}}`, header `Retry-After: 5`); 504 `Ax tool timed out` (outcome unknown), or, for an admin call that changes the project (an index run, for example), the body `{{\"error\": \"The operation is still running on the server\", \"running\": true}}`: the operation goes on after the request ended. An HTTP-level error body is `{{\"error\": \"<message>\"}}`.\n"
    ));
    let rest_routes: Vec<&Capability> = reachable(feature_enabled)
        .filter(|c| c.rest.is_some())
        .collect();
    for cap in &rest_routes {
        let Some(rest) = cap.rest else {
            continue;
        };
        if route_note(rest.path).is_none() {
            continue;
        }
        let table: Vec<String> = INTELLIGENCE_STATUS
            .iter()
            .map(|(status, codes)| format!("{status} {codes}"))
            .collect();
        out.push_str(&format!(
            "- `{}`: 200 with the result. An error body is `{{\"error\": {{\"code\": \"<code>\", \"message\": \"<text>\"}}}}`, with the status by code: {}. A refused token or unknown project answers 401, 403 or 404 with the plain `{{\"error\": \"<message>\"}}` body first.\n",
            rest.path,
            table.join("; ")
        ));
    }
    if rest_routes
        .iter()
        .any(|c| c.rest.is_some_and(|r| route_note(r.path).is_some()))
    {
        let taxonomy: Vec<String> = ErrorCode::ALL
            .iter()
            .map(|c| format!("`{}` {}", c.as_str(), c.http_status()))
            .collect();
        out.push_str(&format!(
            "- The statuses above for the intelligence route's own codes are kept for compatibility. A code of the stable error taxonomy that this table does not list gets the taxonomy status: {}. The `{MCP_ROUTE}` statuses are the route's own; a failed tool there is `isError: true` in a 200 reply.\n",
            taxonomy.join(", ")
        ));
    } else {
        out.push_str(&format!(
            "- The `{MCP_ROUTE}` statuses are the route's own; a failed tool there is `isError: true` in a 200 reply.\n"
        ));
    }
    out.push_str(&format!("- Pagination: none on `{MCP_ROUTE}`."));
    if rest_routes
        .iter()
        .any(|c| c.rest.is_some_and(|r| route_note(r.path).is_some()))
    {
        out.push_str(
            " The intelligence read route pages usage, audit and job lists with the `limit` and `cursor` query parameters; follow `nextCursor` until it is null.",
        );
    }
    out.push('\n');
    out.push_str(
        "- Retry only an idempotent call: on the MCP route a tool listed below, on a REST route a read action over `GET`. Retry only on 429, 503, 504 without `\"running\": true`, or 502 with a provider code such as `provider_unavailable`, with exponential backoff and jitter and a small attempt limit. After a 503, wait at least the seconds its `Retry-After` header names.\n",
    );
    out.push_str(
        "- Never retry a write automatically: after a 504 its outcome is unknown, so read the state first. A 504 with `\"running\": true` is never retried: the operation is still running; read its state later.\n",
    );
    let idempotent = ids(reachable(feature_enabled).filter(|c| c.idempotent));
    list_line(&mut out, "Idempotent (safe to retry)", &idempotent);
    out
}

pub fn exceptions_text(feature_enabled: &dyn Fn(&str) -> bool) -> String {
    exceptions_section("REST, on a configured host", &|cap| {
        unavailable_reason(cap, feature_enabled)
    })
}

/// The REST section: discovery, auth and invocation, status codes, exceptions.
pub fn reference(feature_enabled: &dyn Fn(&str) -> bool) -> String {
    let mut out = String::from("## ax over REST\n\n");
    out.push_str(&discovery_text_for(feature_enabled));
    out.push('\n');
    out.push_str(&invocation_text_for(feature_enabled));
    out.push('\n');
    out.push_str(&errors_text_for(feature_enabled));
    out.push('\n');
    out.push_str(&exceptions_text(feature_enabled));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn openapi_and_notes_belong_to_registry_routes() {
        let routes: Vec<&str> = CAPABILITIES
            .iter()
            .filter_map(|c| c.rest.map(|r| r.path))
            .collect();
        for (path, _) in OPENAPI.iter().chain(ROUTE_NOTES) {
            assert!(routes.contains(path), "{path} is not a registry REST route");
        }
    }

    #[test]
    fn local_only_tools_are_exceptions_and_rest_routes_are_invoked_directly() {
        for cap in CAPABILITIES {
            if cap.remote == RemoteTier::NotRemote && cap.rest.is_none() {
                assert_eq!(unavailable_reason(cap, &|_| true), Some(NOT_REMOTE));
                assert_eq!(invocation(cap), None);
            }
            if let Some(rest) = cap.rest {
                let line = invocation(cap).expect("a REST route is reachable");
                assert!(line.ends_with(rest.path), "{}", cap.id);
            }
        }
    }

    /// P06-R06-F04: a stated REST exception is discoverable in the REST
    /// reference, and the tool stays reachable through the MCP route.
    #[test]
    fn stated_rest_exceptions_are_rendered_with_their_reason() {
        let text = discovery_text_for(&|_| true);
        for cap in CAPABILITIES {
            let Some(reason) = cap.rest_exception else {
                continue;
            };
            assert!(
                text.contains(&format!("`{}` has {reason}.", cap.id)),
                "{}",
                cap.id
            );
            assert!(invocation(cap).is_some_and(|line| line.starts_with("POST ")));
        }
        assert!(text.contains("`ax_learned_memory` has no dedicated REST route yet"));
    }

    #[test]
    fn rest_is_unavailable_without_a_host() {
        assert!(discovery_text().contains("REST is `unavailable`"));
    }

    /// P04-R04: the text used to say the taxonomy status mapping was not
    /// applied. Since P04-R02 the intelligence route keeps its compatibility
    /// table and gives any other taxonomy code its taxonomy status; the text
    /// says so, with the statuses generated from `ErrorCode`.
    #[test]
    fn the_taxonomy_statuses_are_stated_where_they_apply() {
        let on = errors_text_for(&|_| true);
        assert!(!on.contains("not applied"), "{on}");
        assert!(on.contains("kept for compatibility"), "{on}");
        for code in ErrorCode::ALL {
            assert!(
                on.contains(&format!("`{}` {}", code.as_str(), code.http_status())),
                "{}",
                code.as_str()
            );
        }
        let off = errors_text();
        assert!(!off.contains("not applied"), "{off}");
        assert!(off.contains("a failed tool there is `isError: true` in a 200 reply"));
    }

    #[test]
    fn every_grant_tier_with_a_reachable_tool_is_rendered() {
        let text = invocation_text_for(&|_| true);
        for cap in reachable(&|_| true) {
            assert!(text.contains(cap.id), "{}", cap.id);
        }
    }
}
