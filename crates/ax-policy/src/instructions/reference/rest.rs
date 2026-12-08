//! REST reference (spec P03.E, ADR-003, P12 decision 9): REST exists only
//! on a configured remote ax host. Without one, REST is `unavailable`.
//!
//! The routes that serve tools are the generic tool route
//! ([`GENERIC_TOOL_ROUTE`], every remotely served tool through the remote
//! MCP pipeline, P12 decision 4), the discovery route of `ax_capabilities`
//! ([`ax_capability::CAPABILITIES_ROUTE`]), the OpenAPI document
//! ([`OPENAPI_ROUTE`]), the MCP-over-HTTP route and the other `rest`
//! mappings of the registry (with their OpenAPI document). The intelligence
//! route keeps the statuses it served before the taxonomy for its own codes
//! (a compatibility table, P02-C01 F05); any other taxonomy code, and every
//! failure of the generic route, gets `ErrorCode::http_status` (P04-R02,
//! P12 decision 4). The MCP route's statuses are its own.
//!
//! Sources mirrored here:
//! - routes: `router` and `intelligence_routes` in `ax-mcp/src/remote/server.rs`,
//!   the generic route in `ax-mcp/src/remote/tools_rest.rs` (P12-R02), and
//!   `ax_capability::{GENERIC_TOOL_ROUTE, CAPABILITIES_ROUTE, OPENAPI_ROUTE,
//!   rest_route}`;
//! - bearer auth, scopes and grants: `ax-mcp/src/remote/auth.rs`
//!   (`bearer_token`, `Principal::permits/can_write/can_admin`) and `authorize`
//!   in `remote/server.rs` (client tokens never carry `ax:admin`);
//! - chat id names: `CHAT_ID_KEYS` in `remote/server.rs`;
//! - `Idempotency-Key` → `operationId`, statuses of the generic route: P12
//!   plan decisions 4 and 8;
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
//!
//! No example carries a credential (threat T14): the bearer is the
//! placeholder `<token>`, read from an environment variable or the OS
//! keyring.

use ax_capability::deferred::DEFERRED_ERROR;
use ax_capability::{
    rest_route, Capability, ErrorCode, RemoteTier, CAPABILITIES, CAPABILITIES_ROUTE, COMMON_ERRORS,
    GENERIC_TOOL_ROUTE, OPENAPI_ROUTE,
};

use super::super::{sections, Transport};
use super::{exceptions_section, feature_on, ids, list_line, no_features, FEATURE_OFF};

/// MCP over HTTP: every remotely served tool is reachable here.
pub const MCP_ROUTE: &str = "/projects/{project}/mcp";

/// The intelligence route (`intelligence_routes`), the one registry REST
/// route with its own compatibility status table.
const INTELLIGENCE_ROUTE: &str = "/v1/projects/{project}/intelligence/{action}";

/// The HTTP header whose value becomes the `operationId` argument (P12
/// decision 8).
pub const IDEMPOTENCY_HEADER: &str = "Idempotency-Key";

/// The longest `Idempotency-Key` the host accepts: the operation ledger's
/// limit on an operation id (`ax_mcp::remote::tools_rest` checks it).
pub const MAX_IDEMPOTENCY_KEY: usize = 128;

/// The tools whose arguments have an `operationId` (their MCP schemas).
/// The REST text names those a remote host serves.
pub const OPERATION_ID_TOOLS: [&str; 4] = [
    "ax_remember",
    "ax_spec_plan",
    "ax_spec_revise",
    "ax_spec_amend",
];

/// The argument names a remote call may name its chat with
/// (`CHAT_ID_KEYS` in `ax-mcp/src/remote/server.rs`); the first is the
/// canonical one, the others are accepted and replaced by it.
pub const CHAT_ID_ARGUMENTS: [&str; 5] = [
    "session",
    "sessionId",
    "conversation",
    "conversationId",
    "chatId",
];

/// The codes of the generic route's status table: [`COMMON_ERRORS`] and the
/// per-tool codes the registry names (`Capability::errors`).
pub const GENERIC_ROUTE_CODES: [ErrorCode; 2] = [ErrorCode::Disabled, ErrorCode::Conflict];

/// The OpenAPI document served beside a registry REST route
/// (`intelligence_routes`). The registry has no field for it yet.
const OPENAPI: &[(&str, &str)] = &[(INTELLIGENCE_ROUTE, "/v1/openapi/intelligence.json")];

/// How the methods of a registry REST route behave (`intelligence_rest`, and
/// the discovery route of P12 decision 5).
const ROUTE_NOTES: &[(&str, &str)] = &[
    (
        INTELLIGENCE_ROUTE,
        "`GET` runs read actions only, with the arguments in the query string (`limit` and `cursor` as numbers); a write action over `GET` is refused with 405. `POST` runs any action, with the arguments as a JSON object body and `Content-Type: application/json`. The reply is the same JSON as the tool over MCP.",
    ),
    (
        CAPABILITIES_ROUTE,
        "`GET`, no body: what `ax_capabilities` reports, per capability and action: its tier, scope, idempotency and error codes, its mapping or exception on each transport, its state here (available, disabled, unsupported, deferred, unavailable or prohibited) and the resolved transport order, plus a `caller` block with the grants of your own token. Discovery only reports: when a transport is unavailable or forbidden, switch to the next one yourself.",
    ),
];

/// The intelligence route's HTTP status per error `code`, as served today
/// (`intelligence_rest::COMPATIBILITY_STATUS` through `status_of`, and the
/// checks in `intelligence_rest` of `remote/server.rs`). Kept as a
/// compatibility table (P02-C01 F05); a taxonomy code outside it gets its
/// taxonomy status.
const INTELLIGENCE_STATUS: &[(u16, &str)] = &[
    (400, "`config_invalid`, `config_escalation`, `unsupported_schema_version`"),
    (403, "`prohibited` (the project's transports setting forbids REST), `permission_denied` (no `ax:admin` or admin grant)"),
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

/// Whether a registry REST route keeps its own compatibility status table.
fn has_compatibility_table(route: &str) -> bool {
    route == INTELLIGENCE_ROUTE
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
/// route when it has one, else `POST` on the generic tool route
/// (`ax_capability::rest_route`). `None` when no remote host serves it.
pub fn invocation(cap: &Capability) -> Option<String> {
    if let Some(rest) = cap.rest {
        return Some(format!("{} {}", rest.methods.join("|"), rest.path));
    }
    rest_route(cap).map(|route| format!("POST {route}"))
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

/// The status table of the generic route: every code of
/// [`COMMON_ERRORS`] and [`GENERIC_ROUTE_CODES`] with
/// `ErrorCode::http_status`.
pub fn generic_status_table() -> String {
    COMMON_ERRORS
        .iter()
        .chain(&GENERIC_ROUTE_CODES)
        .map(|c| format!("`{}` {}", c.as_str(), c.http_status()))
        .collect::<Vec<_>>()
        .join(", ")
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
        "  - `POST|GET {GENERIC_TOOL_ROUTE}`: every remotely served tool, `{{tool}}` being its id. It runs the call through the same pipeline as the MCP route, so the same token, grants, client scopes, project lock, rate limits and timeouts apply.\n"
    ));
    out.push_str(&format!(
        "  - `{OPENAPI_ROUTE}` (`GET`): the OpenAPI document of the REST routes, generated from the capability registry, with the arguments of each tool.\n"
    ));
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
    if let Some(cap) = ax_capability::get(sections::LEARNED_MEMORY_TOOL)
        .filter(|c| unavailable_reason(c, feature_enabled).is_none())
    {
        let deferred = sections::deferred_text(cap.id, Transport::Rest);
        if !deferred.is_empty() {
            out.push_str(&format!(
                "- Operations of {} that are not built (the generic route answers {} `{}`): {deferred}.\n",
                cap.id,
                DEFERRED_ERROR.http_status(),
                DEFERRED_ERROR.as_str()
            ));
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
        "- `POST <base-url>{GENERIC_TOOL_ROUTE}` with `Content-Type: application/json` and the tool's arguments as a JSON object body, under the argument names of its MCP `inputSchema`. `GET` on the same path runs a tool or action that only reads, with the arguments as query parameters (`GET {OPENAPI_ROUTE}` names them); a call that writes needs `POST`; `HEAD` is `GET` without a body and never runs a write (405). The reply is 200 with the tool's whole `structuredContent` plus the reply text as `text` (`contentText` when the tool's own `text` field differs; the text holds the rule, skill, memory and source bodies), or `{{\"text\": \"<text>\"}}` when it has none. A large reply may be a context-cache stub with a `contextCacheId`: `ax_expand` with that id returns the rest. A project whose transports setting (`ax.json` or `~/.ax/config.json`) forbids REST refuses every REST route with 403 `{}`, as discovery reports.\n",
        ErrorCode::Prohibited.as_str()
    ));
    let chat = CHAT_ID_ARGUMENTS
        .iter()
        .skip(1)
        .map(|a| format!("`{a}`"))
        .collect::<Vec<_>>()
        .join(", ");
    out.push_str(&format!(
        "- Session and chat: pass the session id preflight returns in the `{}` argument, as over MCP, on every call of the chat; the host also accepts {chat} (one per call) and reads it as `{}`. A tool whose own arguments declare one of those names (`{alias}` of `ax_tool_economics`, for example) gets it as that argument, not as a chat alias: name the chat with `{}` there. A REST call without a chat id starts a new chat; it never continues the chat of another call. Keep the agent, session and turn ids you have when you switch to REST from MCP or the CLI.\n",
        CHAT_ID_ARGUMENTS[0],
        CHAT_ID_ARGUMENTS[0],
        CHAT_ID_ARGUMENTS[0],
        alias = CHAT_ID_ARGUMENTS[1]
    ));
    let with_operation_id: Vec<String> = OPERATION_ID_TOOLS
        .iter()
        .filter_map(|id| ax_capability::get(id))
        .filter(|c| unavailable_reason(c, feature_enabled).is_none())
        .map(|c| c.id.to_string())
        .collect();
    if !with_operation_id.is_empty() {
        out.push_str(&format!(
            "- `{IDEMPOTENCY_HEADER}: <key>` on the generic route: 1 to {MAX_IDEMPOTENCY_KEY} letters, digits, `.`, `_` or `-` (the rule of an operation id; any other key is 400 `{invalid}`). For a tool whose arguments have an `operationId` ({}), the host passes the key as `operationId`, so a retry with the same key and the same request takes effect once; the same key with a different request is refused with 409 `{}` (a call with `\"action\": \"status\"` and the key only reads whether the write took effect, so it is not a different request), and an `operationId` in the body that differs from the key with 400 `{invalid}`. Another tool accepts the key only for a call that is idempotent anyway and refuses it with 400 `{invalid}` on any other call: the header gives no replay protection there, so never retry a write automatically.\n",
            with_operation_id.join(", "),
            ErrorCode::Conflict.as_str(),
            invalid = ErrorCode::Invalid.as_str()
        ));
    }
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
        "- `{GENERIC_TOOL_ROUTE}`: 200 with the result. A failed call answers `{{\"error\": {{\"code\": \"<code>\", \"message\": \"<text>\"}}}}`, with the HTTP status of its code from the stable error taxonomy: {}. A tool the host does not serve answers 404 with `{}`, a deferred or unsupported action {} `{}`, for every caller and before any grant check. A refusal before the tool runs (token, grant, client scope, origin, project, rate, re-index) answers as on `{MCP_ROUTE}` below. After 504 `{}`, read the state before any retry.\n",
        generic_status_table(),
        ErrorCode::Unsupported.as_str(),
        DEFERRED_ERROR.http_status(),
        DEFERRED_ERROR.as_str(),
        ErrorCode::TimeoutUncertain.as_str()
    ));
    out.push_str(&format!(
        "- `{MCP_ROUTE}`: 200 with the JSON-RPC reply (a failed tool is `isError: true` inside it; an unknown method is JSON-RPC error -32601); 202 for `notifications/initialized`; 400 malformed request; 401 no or invalid token (with a `WWW-Authenticate: Bearer` challenge naming the scope); 403 no project grant, origin not allowed, insufficient client scope, or `Tool is unavailable remotely`; 404 unknown project or session; 405 `DELETE` with the stateless protocol; 406 `Accept` lacks a required type; 415 wrong `Content-Type`; 429 busy or rate limited; 500 a fault on the host (`Ax tool failed`, `Ax request failed`, `Cannot initialize MCP`); 503 the project is being re-indexed (body `{{\"error\": \"<message>\", \"reindexing\": true}}`, header `Retry-After: 5`); 504 `Ax tool timed out` (outcome unknown), or, for an admin call that changes the project (an index run, for example), the body `{{\"error\": \"The operation is still running on the server\", \"running\": true}}`: the operation goes on after the request ended. An HTTP-level error body is `{{\"error\": \"<message>\"}}`.\n"
    ));
    let compatibility: Vec<&Capability> = reachable(feature_enabled)
        .filter(|c| c.rest.is_some_and(|r| has_compatibility_table(r.path)))
        .collect();
    for cap in &compatibility {
        let Some(rest) = cap.rest else {
            continue;
        };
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
    if !compatibility.is_empty() {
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
    out.push_str(&format!(
        "- Pagination: none on `{MCP_ROUTE}` or `{GENERIC_TOOL_ROUTE}`; a tool that pages names its own cursor argument."
    ));
    if !compatibility.is_empty() {
        out.push_str(
            " The intelligence read route pages usage, audit and job lists with the `limit` and `cursor` query parameters; follow `nextCursor` until it is null.",
        );
    }
    out.push('\n');
    out.push_str(&format!(
        "- Retry only an idempotent call: on `{MCP_ROUTE}` or `{GENERIC_TOOL_ROUTE}` a tool listed below or a read over `GET`; on another REST route a read action over `GET`. Retry only on 429, on 503 whose `error.code` is `{unavailable}` (or an HTTP-level 503 with `\"reindexing\": true`), on 504 without `\"running\": true`, or on 502 with a provider code such as `provider_unavailable`, with exponential backoff and jitter and a small attempt limit. After a 503, wait at least the seconds its `Retry-After` header names. Never retry a 503 `{disabled}`: the capability is switched off by configuration and stays off until someone changes it.\n",
        unavailable = ErrorCode::Unavailable.as_str(),
        disabled = ErrorCode::Disabled.as_str()
    ));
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
        assert!(routes.contains(&INTELLIGENCE_ROUTE));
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

    /// P12 decision 4: a remotely served tool without a dedicated route is
    /// invoked on the generic route, the route `ax_capability::rest_route`
    /// derives.
    #[test]
    fn served_tools_without_a_dedicated_route_use_the_generic_route() {
        for cap in CAPABILITIES.iter().filter(|c| c.rest.is_none()) {
            match rest_route(cap) {
                Some(route) => {
                    assert_eq!(route, GENERIC_TOOL_ROUTE.replace("{tool}", cap.id));
                    assert_eq!(invocation(cap), Some(format!("POST {route}")));
                }
                None => assert_eq!(invocation(cap), None, "{}", cap.id),
            }
        }
    }

    /// P06-R06-F04: a stated REST exception is discoverable in the REST
    /// reference, and the tool stays reachable over REST. P12 (answer one of
    /// OD-30) retired the learned-memory exception: `ax_learned_memory` is
    /// reached through the generic route, and no text says otherwise.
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
        let full = reference(&|_| true);
        assert!(!full.contains("no dedicated REST route"), "{full}");
        let learned = ax_capability::get("ax_learned_memory").expect("registered");
        assert_eq!(learned.rest_exception, None);
        assert_eq!(
            invocation(learned).as_deref(),
            Some("POST /v1/projects/{project}/tools/ax_learned_memory")
        );
    }

    /// P12 decision 9: the REST reference names the generic route, the
    /// capabilities route and the OpenAPI document, in every build.
    #[test]
    fn the_reference_names_the_three_p12_routes() {
        for features in [no_features as fn(&str) -> bool, |_: &str| true] {
            let discovery = discovery_text_for(&features);
            assert!(
                discovery.contains(&format!("`POST|GET {GENERIC_TOOL_ROUTE}`")),
                "{discovery}"
            );
            assert!(
                discovery.contains(&format!("`GET {CAPABILITIES_ROUTE}`")),
                "{discovery}"
            );
            assert!(
                discovery.contains(&format!("`{OPENAPI_ROUTE}` (`GET`)")),
                "{discovery}"
            );
            let full = reference(&features);
            for route in [GENERIC_TOOL_ROUTE, CAPABILITIES_ROUTE, OPENAPI_ROUTE] {
                assert!(full.contains(route), "{route}");
            }
            assert!(full.contains("resolved transport order"), "{full}");
            assert!(full.contains("switch to the next one yourself"), "{full}");
        }
    }

    /// P12-R07 F06 and F07: the key rule, the 409 for a reused key, the 400
    /// on a call without an operation id; a 503 `disabled` is never retried.
    #[test]
    fn the_key_rule_and_the_retry_rule_are_stated() {
        let text = invocation_text();
        assert!(text.contains("1 to 128 letters, digits"), "{text}");
        assert!(text.contains("409 `conflict`"), "{text}");
        assert!(
            text.contains("refuses it with 400 `invalid` on any other call"),
            "{text}"
        );
        assert!(text.contains("`HEAD` is `GET` without a body"), "{text}");
        assert!(text.contains("403 `prohibited`"), "{text}");
        assert!(text.contains("`contextCacheId`"), "{text}");
        let errors = errors_text();
        assert!(
            errors.contains("on 503 whose `error.code` is `unavailable`"),
            "{errors}"
        );
        assert!(errors.contains("Never retry a 503 `disabled`"), "{errors}");
        assert!(!errors.contains("Retry only on 429, 503,"), "{errors}");
        // `disabled` and `unavailable` share 503, so the code decides.
        assert_eq!(
            ErrorCode::Disabled.http_status(),
            ErrorCode::Unavailable.http_status()
        );
    }

    /// P12 decision 8: `Idempotency-Key` becomes `operationId`, and the chat
    /// argument names are the MCP ones.
    #[test]
    fn idempotency_and_chat_ids_are_stated() {
        let text = invocation_text();
        assert!(
            text.contains(&format!("`{IDEMPOTENCY_HEADER}: <key>`")),
            "{text}"
        );
        assert!(text.contains("`operationId`"), "{text}");
        assert!(text.contains("ax_remember"), "{text}");
        // The spec tools have an `operationId` but no remote host serves them.
        for id in &OPERATION_ID_TOOLS[1..] {
            let cap = ax_capability::get(id).expect("registered");
            assert_eq!(cap.remote, RemoteTier::NotRemote, "{id}");
            assert!(!text.contains(id), "{id}");
        }
        for name in CHAT_ID_ARGUMENTS {
            assert!(text.contains(&format!("`{name}`")), "{name}");
        }
    }

    /// The generic route's status table is `ErrorCode::http_status` for the
    /// common codes and the per-tool codes the registry names.
    #[test]
    fn the_generic_status_table_follows_the_taxonomy() {
        let per_tool: std::collections::BTreeSet<&str> = CAPABILITIES
            .iter()
            .flat_map(|c| c.errors.iter().map(|e| e.as_str()))
            .collect();
        for code in &GENERIC_ROUTE_CODES {
            assert!(per_tool.contains(code.as_str()), "{}", code.as_str());
        }
        let text = errors_text();
        for code in COMMON_ERRORS.iter().chain(&GENERIC_ROUTE_CODES) {
            assert!(
                text.contains(&format!("`{}` {}", code.as_str(), code.http_status())),
                "{}",
                code.as_str()
            );
        }
        assert!(text.contains(&format!(
            "a deferred or unsupported action {} `{}`",
            DEFERRED_ERROR.http_status(),
            DEFERRED_ERROR.as_str()
        )));
    }

    #[test]
    fn the_deferred_operations_are_named_with_their_step() {
        let text = discovery_text();
        for op in ax_capability::DEFERRED_OPERATIONS {
            assert!(text.contains(&format!("`{}`", op.action)), "{}", op.action);
            assert!(text.contains(op.step), "{}", op.step);
        }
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
        assert!(!off.contains("kept for compatibility"), "{off}");
        assert!(off.contains("a failed tool there is `isError: true` in a 200 reply"));
    }

    #[test]
    fn every_grant_tier_with_a_reachable_tool_is_rendered() {
        let text = invocation_text_for(&|_| true);
        for cap in reachable(&|_| true) {
            assert!(text.contains(cap.id), "{}", cap.id);
        }
    }

    /// Threat T14: no example carries a credential.
    #[test]
    fn no_example_carries_a_credential() {
        for features in [no_features as fn(&str) -> bool, |_: &str| true] {
            let text = reference(&features);
            for (at, _) in text.match_indices("Bearer ") {
                assert!(text[at + "Bearer ".len()..].starts_with("<token>"));
            }
            for (at, _) in text.match_indices(&format!("{IDEMPOTENCY_HEADER}: ")) {
                assert!(text[at + IDEMPOTENCY_HEADER.len() + 2..].starts_with("<key>"));
            }
            assert!(!text.contains("http://") && !text.contains("https://"));
            assert!(!text.contains("axc_0") && !text.contains("eyJ"), "{text}");
        }
    }
}
