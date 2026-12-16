//! The generic REST surface of the remote host (AX-SPEC-INTELLIGENCE-001
//! P12.D and the REST part of P12.F; ADR-003; plan `P12-plan.md` decisions
//! 4, 5 and 8).
//!
//!   POST /v1/projects/{project}/tools/{tool}   body: the tool's arguments
//!   GET  /v1/projects/{project}/tools/{tool}   read-only calls; arguments from the query
//!   HEAD /v1/projects/{project}/tools/{tool}   as GET (read-only calls only), no body
//!   GET  /v1/projects/{project}/capabilities   `ax_capabilities`
//!   GET  /v1/openapi.json                       this surface, OpenAPI 3.1, no token
//!
//! A REST call is an adapter, not a second implementation. It builds one
//! stateless `tools/call` JSON-RPC request and runs it through the remote
//! MCP pipeline (`server::post_request`) with the caller's own headers and
//! bearer. Authentication, client scope, tier, admin grant, project lock,
//! rate limit, timeout and the offline submitter are therefore exactly the
//! checks an MCP call of the same tool meets (threat T7). Only the shape of
//! the reply changes:
//!
//! - success: 200 with the tool's whole `structuredContent` (the adapter's
//!   client always gets the full result, `crate::server::REST_CLIENT`) plus
//!   the reply text as `text` (as `contentText` when the tool's own `text`
//!   field differs), or `{"text": ...}` when the reply has none (P12-R07
//!   F01). A large reply can still be a context-cache stub
//!   (`contextCacheId`); `ax_expand` returns the rest;
//! - a tool error (`isError`): `{"error": {"code", "message"}}` with the
//!   HTTP status of its ADR-002 code (`ErrorCode::http_status`); a reply
//!   without a known code is 500 `internal`;
//! - a refusal of the transport (401, 403, 429, 503, 504, ...): the same
//!   status, the same body shape, its challenge and retry headers and any
//!   extra fields (`running`, `reindexing`) kept.
//!
//! The route is in every build, the slim one included. A tool that no
//! remote host serves (registry tier `NotRemote`), that this build does not
//! contain, or that is not an ax tool answers 404 `unsupported` with the
//! reason. Chat ids use the MCP argument names and aliases (`session`,
//! `sessionId`, `conversation`, `conversationId`, `chatId`), and an
//! `Idempotency-Key` header becomes the `operationId` argument of a tool
//! whose schema has one. A key is bound to the first request it succeeded
//! with: the same key with another request is 409 `conflict`
//! ([`IdempotencyKeys`]); `action=status` with the key only reads the
//! state of that operation.
//!
//! The host enforces the transports setting of the project: when it
//! forbids REST, every route of this surface (and the dedicated REST routes)
//! answers 403 `prohibited` (owner decision OD-31, P12-R07 F13), as
//! discovery reports.

use super::server::{post_request, RemoteState};
use ax_remote_client::capability::{
    self, ActionWrites, Capability, ErrorCode, RemoteTier, OPENAPI_ROUTE,
};
use axum::{
    body::Bytes,
    extract::{Path, State},
    http::{header, HeaderMap, HeaderValue, Method, StatusCode, Uri},
    response::{IntoResponse, Response},
    Json,
};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::sync::OnceLock;

/// The request header whose value becomes the `operationId` argument.
pub const IDEMPOTENCY_KEY_HEADER: &str = "idempotency-key";

/// The longest `Idempotency-Key` accepted: the operation ledger's limit on
/// an operation id (P12-R07 F06).
pub const MAX_IDEMPOTENCY_KEY: usize = 128;

/// The characters an `Idempotency-Key` may hold, as a JSON Schema pattern:
/// those of an operation id (`[A-Za-z0-9._-]`).
pub const IDEMPOTENCY_KEY_PATTERN: &str = "^[A-Za-z0-9._-]{1,128}$";

/// The client name the adapter's `tools/call` carries in `params._meta`.
/// The engine answers it with the full result (`structured_mode`).
pub const REST_CLIENT_NAME: &str = crate::server::REST_CLIENT;

/// The refusal of a REST call to a project whose transports setting forbids
/// REST (owner decision OD-31): 403 `prohibited`.
pub const REST_FORBIDDEN: &str =
    "REST is forbidden for this project by its transports setting (ax.json or ~/.ax/config.json)";

/// The tool behind [`capability::CAPABILITIES_ROUTE`] (P12 decision 5).
pub const DISCOVERY_TOOL: &str = "ax_capabilities";

/// The argument names of an operation id, as `ax_mcp::tools` reads them.
const OPERATION_ID_KEYS: [&str; 2] = ["operationId", "operation_id"];

/// The `action` that reads the state of the operation an id names
/// (`ax_remember` `action=status`: did the write take effect?). It asks
/// about the request a key is bound to, so it neither meets nor makes that
/// binding.
const OPERATION_STATUS_ACTION: &str = "status";

/// The start of the tool replies `post_request` gives for a chat or cache
/// id this caller was not issued: a wrong argument (`invalid`).
const UNKNOWN_HANDLE_PREFIXES: [&str; 2] = ["Unknown chat id", "Unknown cache id"];

/// 403 refusals of `post_request` that are policy, whoever asks
/// (`prohibited`), not a missing grant (`unauthorised`).
const PROHIBITED_REFUSALS: [&str; 5] = [
    "Remote policy writes must remain project-local",
    "Remote seeding changes must remain project-local",
    "Only action=index, history and restore are available remotely",
    REST_FORBIDDEN,
    // OD-36: a machine-wide setting, whatever grant the caller holds.
    crate::settings_tool::REMOTE_MACHINE_WIDE_REFUSAL,
];

/// A refusal this adapter answers itself, before the MCP pipeline runs.
#[derive(Debug, Clone, PartialEq)]
pub struct RestError {
    pub status: StatusCode,
    pub code: ErrorCode,
    pub message: String,
}

impl RestError {
    fn new(status: StatusCode, code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
        }
    }

    fn invalid(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, ErrorCode::Invalid, message)
    }

    fn not_found(message: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, ErrorCode::Unsupported, message)
    }

    fn internal() -> Self {
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            ErrorCode::Internal,
            "Ax request failed",
        )
    }
}

impl IntoResponse for RestError {
    fn into_response(self) -> Response {
        let mut response =
            (self.status, Json(error_body(self.code, &self.message))).into_response();
        if self.status == StatusCode::METHOD_NOT_ALLOWED {
            response
                .headers_mut()
                .insert(header::ALLOW, HeaderValue::from_static("POST"));
        }
        no_store(response)
    }
}

/// The one error body of this surface.
pub fn error_body(code: ErrorCode, message: &str) -> Value {
    json!({ "error": { "code": code.as_str(), "message": message } })
}

fn no_store(mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

/// Whether a Cargo feature the registry names is built into this crate.
pub fn feature_built(feature: &str) -> bool {
    (feature == "intelligence" && cfg!(feature = "intelligence"))
        || (feature == "replication" && cfg!(feature = "replication"))
        || (feature == "orchestration" && cfg!(feature = "orchestration"))
}

/// The tools a remote host of this build serves, in registry order.
pub fn served_capabilities() -> impl Iterator<Item = &'static Capability> {
    capability::CAPABILITIES
        .iter()
        .filter(|cap| cap.served_remotely() && cap.feature.is_none_or(feature_built))
}

/// Why `cap` has no REST route: no remote host serves it.
pub fn not_remote_reason(cap: &Capability) -> String {
    let local = match cap.cli.native {
        Some(native) => format!("`ax {native}` or `ax tool {}`", cap.id),
        None => format!("`ax tool {}`", cap.id),
    };
    format!(
        "`{}` is not served by a remote host (registry tier NotRemote); call it on the machine that holds the project with {local} or the local MCP server",
        cap.id
    )
}

/// The registry entry of a tool this build serves remotely, or the 404
/// `unsupported` refusal with the reason.
pub fn resolve_tool(tool: &str) -> Result<&'static Capability, RestError> {
    let Some(cap) = capability::get(tool) else {
        return Err(RestError::not_found(format!(
            "Not an ax tool; GET {OPENAPI_ROUTE} lists the tools this host serves"
        )));
    };
    if !cap.served_remotely() {
        return Err(RestError::not_found(not_remote_reason(cap)));
    }
    if let Some(feature) = cap.feature.filter(|feature| !feature_built(feature)) {
        return Err(RestError::not_found(format!(
            "`{}` is not built into this host (Cargo feature `{feature}`)",
            cap.id
        )));
    }
    Ok(cap)
}

/// [`resolve_tool`] for the generic route: a tool with a dedicated route
/// ([`Capability::rest`]) is served there only, so every tool has one REST
/// route, the one `rest_route` and the OpenAPI document name.
pub fn generic_capability(tool: &str) -> Result<&'static Capability, RestError> {
    let cap = resolve_tool(tool)?;
    if let Some(mapping) = cap.rest {
        return Err(RestError::not_found(format!(
            "`{}` is served at `{} {}`, not by the generic tool route",
            cap.id,
            mapping.methods.join("|"),
            mapping.path
        )));
    }
    Ok(cap)
}

/// Whether a call with these arguments only reads, so `GET` may run it: the
/// tool never writes, or its `action` is a read in the registry's action
/// table. An operation that is not built (deferred, or unsupported such as
/// `doctor`) reads nothing either: it answers 501 `unsupported`.
pub fn read_only_call(cap: &Capability, args: &Value) -> bool {
    if matches!(cap.action_writes, ActionWrites::Never) {
        return true;
    }
    let Some(action) = args.get("action").and_then(Value::as_str) else {
        return false;
    };
    match cap.action(action) {
        Some(spec) => !spec.writes_state(),
        None => capability::refused_operation(cap.id, action).is_some(),
    }
}

/// Whether some call of `cap` may be sent with `GET`.
fn get_possible(cap: &Capability) -> bool {
    matches!(cap.action_writes, ActionWrites::Never)
        || cap.actions.iter().any(|spec| !spec.writes_state())
}

/// The read actions of a tool with an action table.
fn read_actions(cap: &Capability) -> Vec<&'static str> {
    cap.actions
        .iter()
        .filter(|spec| !spec.writes_state())
        .map(|spec| spec.name)
        .collect()
}

/// Whether repeating this call has the same effect: its action's
/// [`capability::ActionSpec::idempotent`], else the tool's.
fn call_idempotent(cap: &Capability, args: &Value) -> bool {
    match args
        .get("action")
        .and_then(Value::as_str)
        .and_then(|action| cap.action(action))
    {
        Some(spec) => spec.idempotent,
        None => cap.idempotent,
    }
}

/// Applies an `Idempotency-Key` to the arguments (P12 decision 8). A tool
/// whose schema has `operationId` gets the key as that argument; the key and
/// an `operationId` (or `operation_id`) argument that differ are 400
/// `invalid`. A tool without one accepts the key only for a call that is
/// idempotent anyway; for any other call the key would promise a safe retry
/// that nothing enforces, so it is refused.
pub fn apply_idempotency_key(
    cap: &Capability,
    takes_operation_id: bool,
    args: &mut Value,
    key: Option<&str>,
) -> Result<(), RestError> {
    let Some(key) = key else {
        return Ok(());
    };
    let key = key.trim();
    if !valid_idempotency_key(key) {
        return Err(RestError::invalid(format!(
            "Idempotency-Key must hold 1 to {MAX_IDEMPOTENCY_KEY} letters, digits, '.', '_' or '-', as an operation id does"
        )));
    }
    if !takes_operation_id {
        if call_idempotent(cap, args) {
            return Ok(());
        }
        return Err(RestError::invalid(format!(
            "`{}` takes no operationId, so an Idempotency-Key cannot make a retry of this call safe; send the call without it",
            cap.id
        )));
    }
    let Some(fields) = args.as_object_mut() else {
        return Err(RestError::invalid("Tool arguments must be an object"));
    };
    let mut named = false;
    for name in OPERATION_ID_KEYS {
        if let Some(value) = fields.get(name) {
            if value.as_str().map(str::trim) != Some(key) {
                return Err(RestError::invalid(format!(
                    "The Idempotency-Key header and the `{name}` argument differ; send one of them, or the same value in both"
                )));
            }
            named = true;
        }
    }
    if !named {
        fields.insert("operationId".into(), Value::String(key.to_owned()));
    }
    Ok(())
}

/// Whether `key` is a valid operation id: 1 to [`MAX_IDEMPOTENCY_KEY`]
/// characters from `[A-Za-z0-9._-]` (the ledger's rule).
pub fn valid_idempotency_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= MAX_IDEMPOTENCY_KEY
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// How many bound idempotency keys a host keeps; the oldest goes first.
const IDEMPOTENCY_KEYS_KEPT: usize = 4096;

/// The idempotency keys this host saw succeed, each with the request it
/// was bound to (P12-R07 F06). The operation ledger makes a retried write a
/// no-op, but it records no request body: without this, the same key with
/// another body would answer the first write's result and drop the new
/// body silently. Kept in memory, per caller credential and project, for
/// the last [`IDEMPOTENCY_KEYS_KEPT`] keys: after a restart a reused key
/// replays as before.
#[derive(Default)]
pub struct IdempotencyKeys {
    bound: std::sync::Mutex<(HashMap<String, String>, VecDeque<String>)>,
}

impl IdempotencyKeys {
    /// Whether `scope` was bound to a request other than `fingerprint`.
    pub fn conflicts(&self, scope: &str, fingerprint: &str) -> bool {
        let guard = self.bound.lock().unwrap_or_else(|e| e.into_inner());
        guard.0.get(scope).is_some_and(|bound| bound != fingerprint)
    }

    /// Binds `scope` to `fingerprint` once a call with it succeeded. A scope
    /// that is bound already keeps its request.
    pub fn bind(&self, scope: &str, fingerprint: &str) {
        let mut guard = self.bound.lock().unwrap_or_else(|e| e.into_inner());
        let (bound, order) = &mut *guard;
        if bound.contains_key(scope) {
            return;
        }
        if order.len() >= IDEMPOTENCY_KEYS_KEPT {
            if let Some(oldest) = order.pop_front() {
                bound.remove(&oldest);
            }
        }
        bound.insert(scope.to_owned(), fingerprint.to_owned());
        order.push_back(scope.to_owned());
    }
}

/// The refusal of a key reused for another request.
const IDEMPOTENCY_CONFLICT: &str =
    "This Idempotency-Key was used for a different request; send a new key for a new request";

/// The scope of an idempotency key: the project, the caller's credential
/// (hashed) and the key.
fn idempotency_scope(project: &str, headers: &HeaderMap, key: &str) -> String {
    let credential = headers
        .get(header::AUTHORIZATION)
        .map(|value| hex::encode(Sha256::digest(value.as_bytes())))
        .unwrap_or_default();
    format!("{project}\n{credential}\n{key}")
}

/// Appends `value` as JSON with the keys of every object sorted, so equal
/// arguments give equal text whatever their order.
fn canonical_json(value: &Value, out: &mut String) {
    match value {
        Value::Object(fields) => {
            let mut entries: Vec<(&String, &Value)> = fields.iter().collect();
            entries.sort_by(|a, b| a.0.cmp(b.0));
            out.push('{');
            for (i, (name, field)) in entries.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&Value::String(name.clone()).to_string());
                out.push(':');
                canonical_json(field, out);
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                canonical_json(item, out);
            }
            out.push(']');
        }
        other => out.push_str(&other.to_string()),
    }
}

/// The request a key is bound to: the tool and its arguments without the
/// operation id, hashed.
fn request_fingerprint(tool: &str, args: &Value) -> String {
    let mut args = args.clone();
    if let Some(fields) = args.as_object_mut() {
        for name in OPERATION_ID_KEYS {
            fields.remove(name);
        }
    }
    let mut text = format!("{tool}\n");
    canonical_json(&args, &mut text);
    hex::encode(Sha256::digest(text.as_bytes()))
}

/// The `Idempotency-Key` header, if any.
fn idempotency_header(headers: &HeaderMap) -> Result<Option<&str>, RestError> {
    match headers.get(IDEMPOTENCY_KEY_HEADER) {
        None => Ok(None),
        Some(value) => value
            .to_str()
            .map(Some)
            .map_err(|_| RestError::invalid("Idempotency-Key must be visible ASCII")),
    }
}

/// The JSON type a schema property declares (the first one that is not
/// `null` when it names several).
fn property_type(property: &Value) -> Option<&str> {
    match property.get("type") {
        Some(Value::String(kind)) => Some(kind.as_str()),
        Some(Value::Array(kinds)) => kinds
            .iter()
            .filter_map(Value::as_str)
            .find(|kind| *kind != "null"),
        _ => None,
    }
}

/// `text` as a value of the schema type `kind`; the text itself when it is
/// not one (the tool then rejects it as it would over MCP).
fn typed(kind: Option<&str>, text: &str) -> Value {
    let parsed = match kind {
        Some("integer") => text.parse::<i64>().ok().map(Value::from),
        Some("number") => text.parse::<i64>().ok().map(Value::from).or_else(|| {
            text.parse::<f64>()
                .ok()
                .and_then(serde_json::Number::from_f64)
                .map(Value::Number)
        }),
        Some("boolean") => match text {
            "true" => Some(Value::Bool(true)),
            "false" => Some(Value::Bool(false)),
            _ => None,
        },
        Some("object") => serde_json::from_str::<Value>(text)
            .ok()
            .filter(Value::is_object),
        _ => None,
    };
    parsed.unwrap_or_else(|| Value::String(text.to_owned()))
}

/// A query value of a tool without a schema: the paging numbers of the
/// intelligence route (`intelligence_rest::query_args`) as numbers,
/// anything else as text.
fn untyped(key: &str, text: &str) -> Value {
    match key {
        "limit" | "cursor" | "fromMs" | "toMs" => text
            .parse::<i64>()
            .map(Value::from)
            .unwrap_or_else(|_| Value::String(text.to_owned())),
        _ => Value::String(text.to_owned()),
    }
}

/// Tool arguments from a `GET` query string, typed by the tool's input
/// schema (`properties`): integers, numbers and booleans as such, an object
/// as JSON, an array as JSON (`k=[1,2]`) or one item per repeated key
/// (`k=a&k=b`), anything else as text. Without a schema it reads the query
/// as `intelligence_rest::query_args` does, which is compiled only with the
/// `intelligence` feature while this route is in every build.
pub fn query_args(query: Option<&str>, properties: Option<&Map<String, Value>>) -> Value {
    let mut args = Map::new();
    for pair in query
        .unwrap_or("")
        .split('&')
        .filter(|pair| !pair.is_empty())
    {
        let (key, raw) = pair.split_once('=').unwrap_or((pair, ""));
        let key = percent_decode(key);
        let text = percent_decode(raw);
        let Some(properties) = properties else {
            let value = untyped(&key, &text);
            args.insert(key, value);
            continue;
        };
        let property = properties.get(&key);
        let kind = property.and_then(property_type);
        if kind == Some("array") {
            let items = property
                .and_then(|property| property.get("items"))
                .and_then(property_type);
            let values = match serde_json::from_str::<Value>(&text) {
                Ok(Value::Array(values)) => values,
                _ => vec![typed(items, &text)],
            };
            let slot = args.entry(key).or_insert_with(|| Value::Array(Vec::new()));
            match slot {
                Value::Array(existing) => existing.extend(values),
                other => *other = Value::Array(values),
            }
        } else {
            let value = typed(kind, &text);
            args.insert(key, value);
        }
    }
    Value::Object(args)
}

fn percent_decode(text: &str) -> String {
    let bytes = text.replace('+', " ").into_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(byte) = u8::from_str_radix(&String::from_utf8_lossy(&bytes[i + 1..i + 3]), 16)
            {
                out.push(byte);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Tool arguments from a `POST` body: a JSON object, or nothing for `{}`.
fn body_args(headers: &HeaderMap, body: &[u8]) -> Result<Value, RestError> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok(json!({}));
    }
    if headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .map(str::trim)
        != Some("application/json")
    {
        return Err(RestError::new(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            ErrorCode::Invalid,
            "Content-Type must be application/json",
        ));
    }
    match serde_json::from_slice::<Value>(body) {
        Ok(value @ Value::Object(_)) => Ok(value),
        _ => Err(RestError::invalid(
            "The body must be a JSON object of tool arguments",
        )),
    }
}

/// The definition of every tool a remote host can describe: the full local
/// catalog plus the remote-only tools' own definitions, by name.
fn definitions() -> &'static HashMap<String, Value> {
    static DEFINITIONS: OnceLock<HashMap<String, Value>> = OnceLock::new();
    DEFINITIONS.get_or_init(|| {
        let mut definitions = HashMap::new();
        #[allow(unused_mut)]
        let mut remote_only = vec![
            crate::access_tool::definition(),
            super::api_keys::definition(),
            super::knowledge_export::definition(),
            super::plugins::definition(),
            super::sign_ins::definition(),
            super::vault_folders::definition(),
            super::server::server_definition(),
            super::login::definition(),
            super::policy_review::definition(),
            super::policy_pack::definition(),
            super::policy_share::definition(),
        ];
        #[cfg(feature = "replication")]
        remote_only.push(super::replication::definition());
        #[cfg(feature = "orchestration")]
        remote_only.push(super::orchestration::definition());
        // `ax_admin` (P13) is an admin-tier tool, not remote-only, but has
        // no local schema either: the remote server answers it itself.
        remote_only.push(crate::admin_tool::definition());
        for tool in crate::tool_schemas::catalog()
            .into_iter()
            .chain(remote_only)
        {
            let Some(name) = tool["name"].as_str().map(str::to_owned) else {
                continue;
            };
            definitions.entry(name).or_insert(tool);
        }
        definitions
    })
}

/// The input schema of a tool, if a definition describes it.
pub(super) fn input_schema(id: &str) -> Option<&'static Value> {
    definitions()
        .get(id)
        .and_then(|definition| definition.get("inputSchema"))
}

/// Whether a schema has an operation id argument.
fn declares_operation_id(properties: Option<&Map<String, Value>>) -> bool {
    properties.is_some_and(|props| OPERATION_ID_KEYS.iter().any(|key| props.contains_key(*key)))
}

/// The newest stateless-era MCP version this server speaks.
fn modern_version() -> Option<&'static str> {
    crate::protocol::supported_ids()
        .into_iter()
        .find(|id| crate::protocol::is_modern(id))
}

/// The stateless `tools/call` request of one REST call.
fn tools_call(tool: &str, args: Value, version: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {
            "name": tool,
            "arguments": args,
            "_meta": {
                crate::protocol::META_PROTOCOL_VERSION: version,
                crate::protocol::META_CLIENT_INFO: {
                    "name": REST_CLIENT_NAME,
                    "version": env!("CARGO_PKG_VERSION")
                }
            }
        }
    })
}

/// The caller's headers (its bearer, origin and event source among them)
/// with the transport headers of a stateless `tools/call` of `tool`.
fn adapter_headers(caller: &HeaderMap, tool: &str, version: &str) -> Result<HeaderMap, RestError> {
    let mut headers = caller.clone();
    for name in ["content-length", "transfer-encoding", "mcp-session-id"] {
        headers.remove(name);
    }
    let value = |text: &str| HeaderValue::from_str(text).map_err(|_| RestError::internal());
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    headers.insert(
        header::ACCEPT,
        HeaderValue::from_static("application/json, text/event-stream"),
    );
    headers.insert("mcp-protocol-version", value(version)?);
    headers.insert("mcp-method", HeaderValue::from_static("tools/call"));
    headers.insert("mcp-name", value(tool)?);
    Ok(headers)
}

/// The `tools/call` a REST call becomes.
#[derive(Debug)]
struct Prepared {
    headers: HeaderMap,
    body: Bytes,
    /// The `Idempotency-Key` that became the `operationId`, with the
    /// fingerprint of its request ([`request_fingerprint`]).
    idempotency: Option<(String, String)>,
}

/// Whether `method` reads only: `GET`, and `HEAD`, which is `GET` without a
/// body (P12-R07 F02: a `HEAD` never runs a write).
fn reads_only(method: &Method) -> bool {
    matches!(*method, Method::GET | Method::HEAD)
}

/// The headers and body of the `tools/call` a REST call becomes.
fn prepare(
    cap: &Capability,
    method: &Method,
    query: Option<&str>,
    headers: &HeaderMap,
    body: &[u8],
) -> Result<Prepared, RestError> {
    let properties = input_schema(cap.id)
        .and_then(|schema| schema.get("properties"))
        .and_then(Value::as_object);
    let get = reads_only(method);
    let mut args = if get {
        query_args(query, properties)
    } else {
        body_args(headers, body)?
    };
    if get && !read_only_call(cap, &args) {
        return Err(RestError::new(
            StatusCode::METHOD_NOT_ALLOWED,
            ErrorCode::Invalid,
            "This call may change state; use POST",
        ));
    }
    let takes_operation_id = declares_operation_id(properties);
    let key = idempotency_header(headers)?;
    apply_idempotency_key(cap, takes_operation_id, &mut args, key)?;
    // Only a key that became the operation id is bound to its request; a
    // key a call of an idempotent tool ignores binds nothing, and a read of
    // the key's operation state is not a request under that key.
    let status_read = args.get("action").and_then(Value::as_str) == Some(OPERATION_STATUS_ACTION);
    let idempotency = key
        .filter(|_| takes_operation_id && !status_read)
        .map(|key| (key.trim().to_owned(), request_fingerprint(cap.id, &args)));
    let version = modern_version().ok_or_else(RestError::internal)?;
    let request = serde_json::to_vec(&tools_call(cap.id, args, version))
        .map_err(|_| RestError::internal())?;
    Ok(Prepared {
        headers: adapter_headers(headers, cap.id, version)?,
        body: Bytes::from(request),
        idempotency,
    })
}

/// Runs one REST call of `cap` through the remote MCP pipeline.
async fn call(
    state: RemoteState,
    project: String,
    cap: &'static Capability,
    method: &Method,
    query: Option<&str>,
    headers: HeaderMap,
    body: &[u8],
) -> Response {
    let prepared = match prepare(cap, method, query, &headers, body) {
        Ok(prepared) => prepared,
        Err(refusal) => return refusal.into_response(),
    };
    let binding = prepared
        .idempotency
        .map(|(key, fingerprint)| (idempotency_scope(&project, &headers, &key), fingerprint));
    if let Some((scope, fingerprint)) = &binding {
        if state.idempotency_keys().conflicts(scope, fingerprint) {
            return RestError::new(
                StatusCode::CONFLICT,
                ErrorCode::Conflict,
                IDEMPOTENCY_CONFLICT,
            )
            .into_response();
        }
    }
    let keys = state.clone();
    let reply = post_request(State(state), Path(project), prepared.headers, prepared.body).await;
    let response = map_response(cap.id, reply).await;
    if let Some((scope, fingerprint)) = &binding {
        if response.status() == StatusCode::OK {
            keys.idempotency_keys().bind(scope, fingerprint);
        }
    }
    response
}

/// `GET|HEAD|POST /v1/projects/{project}/tools/{tool}`. Axum routes `HEAD`
/// to the `GET` handler; [`prepare`] reads it as `GET`.
pub async fn tool_route(
    State(state): State<RemoteState>,
    Path((project, tool)): Path<(String, String)>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let cap = match generic_capability(&tool) {
        Ok(cap) => cap,
        Err(refusal) => return refusal.into_response(),
    };
    call(state, project, cap, &method, uri.query(), headers, &body).await
}

/// `GET /v1/projects/{project}/capabilities`: `ax_capabilities` through the
/// same adapter. Over remote its answer carries the caller's own grants
/// (`caller`, added by `post_request`).
pub async fn capabilities_route(
    State(state): State<RemoteState>,
    Path(project): Path<String>,
    uri: Uri,
    headers: HeaderMap,
) -> Response {
    let cap = match resolve_tool(DISCOVERY_TOOL) {
        Ok(cap) => cap,
        Err(refusal) => return refusal.into_response(),
    };
    call(state, project, cap, &Method::GET, uri.query(), headers, &[]).await
}

/// `GET /v1/openapi.json`. Needs no token, like the intelligence document.
pub async fn openapi_route() -> Response {
    no_store(Json(openapi()).into_response())
}

/// A pipeline reply in the shape of this surface.
#[derive(Debug, Clone, PartialEq)]
pub struct Mapped {
    pub status: StatusCode,
    pub body: Value,
    /// The `WWW-Authenticate` challenge of a tool reply that needs the
    /// write grant (`_meta["mcp/www_authenticate"]`).
    pub challenge: Option<String>,
}

fn status_of(code: ErrorCode) -> StatusCode {
    StatusCode::from_u16(code.http_status()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR)
}

fn failure(code: ErrorCode, message: &str) -> Mapped {
    Mapped {
        status: status_of(code),
        body: error_body(code, message),
        challenge: None,
    }
}

/// The ADR-002 code of a refusal the transport answered with `status`.
pub fn transport_code(status: StatusCode, message: &str) -> ErrorCode {
    match status.as_u16() {
        401 => ErrorCode::Unauthenticated,
        403 if PROHIBITED_REFUSALS
            .iter()
            .any(|refusal| message.starts_with(refusal)) =>
        {
            ErrorCode::Prohibited
        }
        403 => ErrorCode::Unauthorised,
        400 | 404 | 405 | 406 | 413 | 415 | 422 => ErrorCode::Invalid,
        409 => ErrorCode::Conflict,
        429 | 503 => ErrorCode::Unavailable,
        504 => ErrorCode::TimeoutUncertain,
        _ => ErrorCode::Internal,
    }
}

/// The ADR-002 code of a JSON-RPC error without code data.
fn rpc_code(code: Option<i64>) -> ErrorCode {
    match code {
        Some(-32700 | -32600 | -32602) => ErrorCode::Invalid,
        Some(-32601) => ErrorCode::Unsupported,
        Some(code)
            if code == i64::from(crate::protocol::HEADER_MISMATCH)
                || code == i64::from(crate::protocol::UNSUPPORTED_PROTOCOL_VERSION) =>
        {
            ErrorCode::Invalid
        }
        _ => ErrorCode::Internal,
    }
}

/// The message of a transport refusal: `{"error": "..."}` or a JSON-RPC
/// error object.
fn transport_message(body: &Value) -> Option<String> {
    match body.get("error")? {
        Value::String(message) => Some(message.clone()),
        error => error
            .get("message")
            .and_then(Value::as_str)
            .map(str::to_owned),
    }
}

/// The text of a tool reply: its error text, else its content texts.
fn reply_text(result: &Value) -> Option<String> {
    if let Some(error) = result
        .pointer("/structuredContent/error")
        .and_then(Value::as_str)
    {
        return Some(error.to_owned());
    }
    content_text(result)
}

/// The content texts of a tool reply, joined by newlines.
fn content_text(result: &Value) -> Option<String> {
    let parts: Vec<&str> = result
        .get("content")?
        .as_array()?
        .iter()
        .filter_map(|part| part.get("text").and_then(Value::as_str))
        .collect();
    (!parts.is_empty()).then(|| parts.join("\n"))
}

/// The REST body of a successful tool reply: its `structuredContent` with
/// the reply text as `text`, or as `contentText` when the tool's own `text`
/// field holds something else (P12-R07 F01: the text carries the rule,
/// skill, memory and source bodies an MCP client reads). `{"text": ...}`
/// when the reply has no structured content.
pub fn success_body(result: &Value) -> Value {
    let text = content_text(result);
    match result.get("structuredContent") {
        Some(Value::Object(content)) => {
            let mut content = content.clone();
            if let Some(text) = text {
                match content.get("text") {
                    None => {
                        content.insert("text".into(), Value::String(text));
                    }
                    Some(Value::String(own)) if *own == text => {}
                    Some(_) => {
                        content.insert("contentText".into(), Value::String(text));
                    }
                }
            }
            Value::Object(content)
        }
        Some(content) if !content.is_null() => content.clone(),
        _ => json!({ "text": text.unwrap_or_default() }),
    }
}

/// Maps the reply of `post_request` for a `tools/call` of `tool`: its HTTP
/// status and its JSON body (`None` when it is not JSON).
pub fn map_reply(tool: &str, status: StatusCode, body: Option<Value>) -> Mapped {
    if status != StatusCode::OK {
        let message = body
            .as_ref()
            .and_then(transport_message)
            .unwrap_or_else(|| {
                status
                    .canonical_reason()
                    .unwrap_or("Request refused")
                    .to_owned()
            });
        let code = transport_code(status, &message);
        let mut out = error_body(code, &message);
        if let Some(Value::Object(fields)) = &body {
            for (key, value) in fields {
                if !matches!(key.as_str(), "error" | "jsonrpc" | "id") {
                    out[key.as_str()] = value.clone();
                }
            }
        }
        return Mapped {
            status,
            body: out,
            challenge: None,
        };
    }
    let Some(body) = body else {
        return failure(ErrorCode::Internal, "Ax request failed");
    };
    if let Some(error) = body.get("error") {
        let message = error
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("Ax request failed");
        let code = error
            .pointer("/data/code")
            .and_then(Value::as_str)
            .and_then(ErrorCode::parse)
            .unwrap_or_else(|| rpc_code(error.get("code").and_then(Value::as_i64)));
        return failure(code, message);
    }
    let Some(result) = body.get("result") else {
        return failure(ErrorCode::Internal, "Ax request failed");
    };
    if result.get("isError").and_then(Value::as_bool) == Some(true) {
        let message = reply_text(result).unwrap_or_else(|| "The tool failed".to_owned());
        let challenge = result
            .pointer("/_meta/mcp~1www_authenticate/0")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let code = if challenge.is_some() {
            ErrorCode::Unauthorised
        } else if UNKNOWN_HANDLE_PREFIXES
            .iter()
            .any(|prefix| message.starts_with(prefix))
        {
            ErrorCode::Invalid
        } else {
            crate::tools::reply_error_code(tool, result).unwrap_or(ErrorCode::Internal)
        };
        let mut mapped = failure(code, &message);
        mapped.challenge = challenge;
        return mapped;
    }
    Mapped {
        status: StatusCode::OK,
        body: success_body(result),
        challenge: None,
    }
}

/// [`map_reply`] on the response of `post_request`, keeping its challenge
/// and retry headers.
async fn map_response(tool: &str, response: Response) -> Response {
    let (parts, body) = response.into_parts();
    let Ok(bytes) = axum::body::to_bytes(body, usize::MAX).await else {
        return RestError::internal().into_response();
    };
    let value = serde_json::from_slice::<Value>(&bytes).ok();
    let mapped = map_reply(tool, parts.status, value);
    let mut out = (mapped.status, Json(mapped.body)).into_response();
    for name in [header::WWW_AUTHENTICATE, header::RETRY_AFTER] {
        if let Some(value) = parts.headers.get(&name) {
            out.headers_mut().insert(name, value.clone());
        }
    }
    if let Some(challenge) = mapped
        .challenge
        .and_then(|challenge| HeaderValue::from_str(&challenge).ok())
    {
        out.headers_mut()
            .entry(header::WWW_AUTHENTICATE)
            .or_insert(challenge);
    }
    no_store(out)
}

// ---------------------------------------------------------------------------
// OpenAPI
// ---------------------------------------------------------------------------

/// The OpenAPI 3.1 document of this surface for the compiled feature set:
/// one path per remotely served tool at its `rest_route`, generated from
/// the capability registry and the tools' input schemas.
pub fn openapi() -> &'static Value {
    static DOCUMENT: OnceLock<Value> = OnceLock::new();
    DOCUMENT.get_or_init(build_openapi)
}

fn tier_name(tier: RemoteTier) -> &'static str {
    match tier {
        RemoteTier::Context => "context",
        RemoteTier::Write => "write",
        RemoteTier::ContextGated => "context_gated",
        RemoteTier::Admin => "admin",
        RemoteTier::AdminMutating => "admin_mutating",
        RemoteTier::RemoteOnly(_) => "remote_only",
        RemoteTier::NotRemote => "not_remote",
    }
}

/// The REST argument schema of a tool: its input schema without the
/// arguments the remote host sets itself, with the chat id it accepts.
fn rest_schema(cap: &Capability) -> Value {
    let mut schema = input_schema(cap.id)
        .cloned()
        .unwrap_or_else(|| json!({ "type": "object" }));
    if let Some(fields) = schema.as_object_mut() {
        let properties = fields.entry("properties").or_insert_with(|| json!({}));
        if let Some(properties) = properties.as_object_mut() {
            for key in ["projectPath", "project_path", "window_id", "__axSession"] {
                properties.remove(key);
            }
            // Remote-only tools answer before the chat handling.
            if !matches!(cap.remote, RemoteTier::RemoteOnly(_)) {
                properties.insert(
                    "session".into(),
                    json!({
                        "type": "string",
                        "description": "Server-issued chat ID returned by preflight; omit on a new chat. Also accepted as sessionId, conversation, conversationId or chatId (one of them)"
                    }),
                );
            }
        }
    }
    schema
}

fn responses() -> Value {
    let error = json!({
        "description": "Refused or failed; `error.code` is the ADR-002 error code",
        "content": { "application/json": { "schema": { "$ref": "#/components/schemas/Error" } } }
    });
    let mut out = Map::new();
    out.insert(
        "200".into(),
        json!({
            "description": "The tool's full structuredContent plus the reply text as `text` (`contentText` when the tool's own `text` differs), or {\"text\": ...} when the reply has none. A large reply may be a context-cache stub (`contextCacheId`; ax_expand returns the rest)",
            "content": { "application/json": { "schema": { "type": "object" } } }
        }),
    );
    for status in [
        "400", "401", "403", "404", "405", "409", "413", "415", "429", "500", "501", "503", "504",
    ] {
        out.insert(status.into(), error.clone());
    }
    Value::Object(out)
}

fn operation(cap: &Capability, method: &str, schema: &Value, description: &str) -> Value {
    let get = method == "GET";
    let mut parameters = vec![json!({ "$ref": "#/components/parameters/project" })];
    let properties = schema.get("properties").and_then(Value::as_object);
    if get {
        let required: Vec<&str> = schema
            .get("required")
            .and_then(Value::as_array)
            .map(|names| names.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let reads_only_some = !matches!(cap.action_writes, ActionWrites::Never);
        for (name, property) in properties.into_iter().flatten() {
            let mut property = property.clone();
            if name == "action" && reads_only_some && !cap.actions.is_empty() {
                if let Some(fields) = property.as_object_mut() {
                    fields.insert("enum".into(), json!(read_actions(cap)));
                }
            }
            parameters.push(json!({
                "name": name,
                "in": "query",
                "required": required.contains(&name.as_str()),
                "schema": property
            }));
        }
    } else if declares_operation_id(properties) {
        parameters.push(json!({ "$ref": "#/components/parameters/idempotencyKey" }));
    }
    let summary = if get {
        format!("Call {} (read-only calls)", cap.id)
    } else {
        format!("Call {}", cap.id)
    };
    let errors: Vec<&str> = cap.all_errors().iter().map(|code| code.as_str()).collect();
    let mut op = json!({
        "operationId": format!("{}_{}", cap.id, method.to_ascii_lowercase()),
        "summary": summary,
        "description": description,
        "tags": [tier_name(cap.remote)],
        "parameters": parameters,
        "responses": responses(),
        "x-ax-capability": cap.id,
        "x-ax-tier": tier_name(cap.remote),
        "x-ax-idempotent": cap.idempotent,
        "x-ax-errors": errors
    });
    // OD-40: actions that need the admin grant although the tier does not.
    if !cap.remote_admin_actions.is_empty() {
        op["x-ax-admin-actions"] = json!(cap.remote_admin_actions);
    }
    if !get {
        op["requestBody"] = json!({
            "required": false,
            "content": { "application/json": { "schema": schema } }
        });
    }
    op
}

/// The path item of a tool served through this adapter.
fn path_item(cap: &Capability) -> Value {
    let methods: Vec<&str> = match cap.rest {
        Some(mapping) => mapping.methods.to_vec(),
        None if get_possible(cap) => vec!["GET", "POST"],
        None => vec!["POST"],
    };
    let schema = rest_schema(cap);
    let description = definitions()
        .get(cap.id)
        .and_then(|definition| definition.get("description"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let mut item = Map::new();
    for method in methods {
        item.insert(
            method.to_ascii_lowercase(),
            operation(cap, method, &schema, description),
        );
    }
    Value::Object(item)
}

/// The path item of a tool whose dedicated route has its own document.
fn dedicated_path_item(cap: &Capability) -> Option<Value> {
    #[cfg(feature = "intelligence")]
    if cap.id == "ax_intelligence" {
        let route = cap.rest_route()?;
        return super::intelligence_rest::openapi()["paths"]
            .get(&route)
            .cloned();
    }
    let _ = cap;
    None
}

fn build_openapi() -> Value {
    let mut paths = Map::new();
    for cap in served_capabilities() {
        let Some(route) = cap.rest_route() else {
            continue;
        };
        let item = dedicated_path_item(cap).unwrap_or_else(|| path_item(cap));
        paths.insert(route, item);
    }
    paths.insert(
        OPENAPI_ROUTE.to_owned(),
        json!({
            "get": {
                "operationId": "openapi",
                "summary": "This document",
                "security": [],
                "responses": { "200": { "description": "OpenAPI 3.1" } }
            }
        }),
    );
    #[cfg(feature = "intelligence")]
    if let Some(item) = super::intelligence_rest::openapi()["paths"]
        .get("/v1/openapi/intelligence.json")
        .cloned()
    {
        paths.insert("/v1/openapi/intelligence.json".to_owned(), item);
    }
    json!({
        "openapi": "3.1.0",
        "info": {
            "title": "ax REST",
            "version": "1",
            "description": "A thin REST layer over the remote MCP pipeline (ADR-003). Every operation runs its tool through a stateless tools/call with the caller's own bearer, so tiers, client scopes, grants, the project lock, the rate limit and the timeout are those of MCP. Generated from the capability registry for this build's features. Chat ids use the MCP argument names; an Idempotency-Key header becomes the operationId argument of a tool that has one. A tool no remote host serves answers 404 with error code unsupported. HEAD is GET without a body. A project whose transports setting forbids REST answers 403 prohibited."
        },
        "servers": [{ "url": "/" }],
        "security": [{ "bearer": [] }],
        "components": {
            "securitySchemes": {
                "bearer": {
                    "type": "http",
                    "scheme": "bearer",
                    "description": "An ax API key, an access token of the configured identity provider, or a client token; the grants of the remote MCP route decide every call"
                }
            },
            "schemas": {
                "Error": {
                    "type": "object",
                    "required": ["error"],
                    "properties": {
                        "error": {
                            "type": "object",
                            "required": ["code", "message"],
                            "properties": {
                                "code": { "type": "string" },
                                "message": { "type": "string" }
                            }
                        }
                    }
                }
            },
            "parameters": {
                "project": { "name": "project", "in": "path", "required": true, "schema": { "type": "string" } },
                "idempotencyKey": {
                    "name": "Idempotency-Key",
                    "in": "header",
                    "required": false,
                    "schema": { "type": "string", "minLength": 1, "maxLength": MAX_IDEMPOTENCY_KEY, "pattern": IDEMPOTENCY_KEY_PATTERN },
                    "description": "Becomes the operationId argument; a retry with the same key and request writes nothing new. The same key with a different request is refused with 409 conflict; a different operationId in the body with 400 invalid. A tool without an operationId refuses a key with 400 invalid unless the call is idempotent anyway"
                }
            }
        },
        "paths": paths
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ax_remote_client::capability::CAPABILITIES_ROUTE;

    fn cap(id: &str) -> &'static Capability {
        capability::get(id).expect("registered")
    }

    fn code(mapped: &Mapped) -> &str {
        mapped.body["error"]["code"].as_str().unwrap_or("")
    }

    // --- status mapping ----------------------------------------------------

    #[test]
    fn a_successful_reply_is_its_structured_content() {
        let reply = json!({"jsonrpc":"2.0","id":1,"result":{
            "content":[{"type":"text","text":"ok"}],
            "structuredContent":{"answer":42},
            "isError":false
        }});
        let mapped = map_reply("ax_status", StatusCode::OK, Some(reply));
        assert_eq!(mapped.status, StatusCode::OK);
        // P12-R07 F01: the structured content plus the reply text.
        assert_eq!(mapped.body, json!({"answer":42,"text":"ok"}));
    }

    #[test]
    fn a_tool_text_field_of_its_own_keeps_the_reply_text_beside_it() {
        let same = json!({"result":{
            "content":[{"type":"text","text":"ok"}],
            "structuredContent":{"text":"ok","n":1}
        }});
        let mapped = map_reply("ax_capabilities", StatusCode::OK, Some(same));
        assert_eq!(mapped.body, json!({"text":"ok","n":1}));
        let other = json!({"result":{
            "content":[{"type":"text","text":"<ax_policy>rule body</ax_policy>"}],
            "structuredContent":{"text":"summary"}
        }});
        let mapped = map_reply("ax_preflight", StatusCode::OK, Some(other));
        assert_eq!(
            mapped.body,
            json!({"text":"summary","contentText":"<ax_policy>rule body</ax_policy>"})
        );
    }

    #[test]
    fn a_reply_without_structured_content_is_its_text() {
        let reply = json!({"jsonrpc":"2.0","id":1,"result":{
            "content":[{"type":"text","text":"one"},{"type":"text","text":"two"}]
        }});
        let mapped = map_reply("ax_status", StatusCode::OK, Some(reply));
        assert_eq!(mapped.status, StatusCode::OK);
        assert_eq!(mapped.body, json!({"text":"one\ntwo"}));
    }

    #[test]
    fn a_tool_error_takes_the_status_of_its_error_data_code() {
        let reply = json!({"jsonrpc":"2.0","id":1,"result":{
            "content":[{"type":"text","text":"x"}],
            "structuredContent":{"error":"operation op1 was already used by another write","errorData":{"code":"conflict"}},
            "isError":true
        }});
        let mapped = map_reply("ax_remember", StatusCode::OK, Some(reply));
        assert_eq!(mapped.status, StatusCode::CONFLICT);
        assert_eq!(code(&mapped), "conflict");
        assert_eq!(
            mapped.body["error"]["message"],
            "operation op1 was already used by another write"
        );
        for (data, status) in [
            ("unsupported", 501),
            ("disabled", 503),
            ("prohibited", 403),
            ("invalid", 400),
            ("timeout_uncertain", 504),
        ] {
            let reply = json!({"result":{"structuredContent":{"error":"e","errorData":{"code":data}},"isError":true}});
            let mapped = map_reply("ax_learned_memory", StatusCode::OK, Some(reply));
            assert_eq!(mapped.status.as_u16(), status, "{data}");
            assert_eq!(code(&mapped), data);
        }
    }

    #[test]
    fn a_tool_error_without_a_code_is_internal() {
        let reply =
            json!({"result":{"content":[{"type":"text","text":"something broke"}],"isError":true}});
        let mapped = map_reply("ax_status", StatusCode::OK, Some(reply));
        assert_eq!(mapped.status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(code(&mapped), "internal");
        assert_eq!(mapped.body["error"]["message"], "something broke");
    }

    #[test]
    fn the_write_grant_denial_is_unauthorised_with_its_challenge() {
        let reply = json!({"result":{
            "content":[{"type":"text","text":"This tool needs ax:write and an explicit project write grant."}],
            "isError":true,
            "_meta":{"mcp/www_authenticate":["Bearer scope=\"ax:context ax:write\""]}
        }});
        let mapped = map_reply("ax_remember", StatusCode::OK, Some(reply));
        assert_eq!(mapped.status, StatusCode::FORBIDDEN);
        assert_eq!(code(&mapped), "unauthorised");
        assert_eq!(
            mapped.challenge.as_deref(),
            Some("Bearer scope=\"ax:context ax:write\"")
        );
    }

    #[test]
    fn an_unknown_chat_or_cache_id_is_invalid() {
        for text in [
            "Unknown chat id for this account and project. Call ax_preflight and omit `session` to start a new chat.",
            "Unknown cache id for this account and project. Run the query again to get a new one.",
        ] {
            let reply = json!({"result":{"content":[{"type":"text","text":text}],"isError":true}});
            let mapped = map_reply("ax_expand", StatusCode::OK, Some(reply));
            assert_eq!(mapped.status, StatusCode::BAD_REQUEST, "{text}");
            assert_eq!(code(&mapped), "invalid");
        }
    }

    #[test]
    fn json_rpc_errors_map_to_invalid_unsupported_or_internal() {
        for (rpc, status, expected) in [
            (-32602, 400, "invalid"),
            (-32600, 400, "invalid"),
            (-32700, 400, "invalid"),
            (-32601, 501, "unsupported"),
            (-32603, 500, "internal"),
        ] {
            let reply = json!({"jsonrpc":"2.0","id":1,"error":{"code":rpc,"message":"m"}});
            let mapped = map_reply("ax_status", StatusCode::OK, Some(reply));
            assert_eq!(mapped.status.as_u16(), status, "{rpc}");
            assert_eq!(code(&mapped), expected, "{rpc}");
        }
        let reply = json!({"error":{"code":-32603,"message":"m","data":{"code":"conflict"}}});
        let mapped = map_reply("ax_status", StatusCode::OK, Some(reply));
        assert_eq!(mapped.status, StatusCode::CONFLICT);
    }

    #[test]
    fn transport_refusals_keep_their_status_and_extra_fields() {
        let cases = [
            (
                401,
                json!({"error":"Authentication required"}),
                "unauthenticated",
            ),
            (
                403,
                json!({"error":"Tool is unavailable remotely"}),
                "unauthorised",
            ),
            (
                403,
                json!({"error":"Insufficient client scope"}),
                "unauthorised",
            ),
            (
                403,
                json!({"error":"Remote policy writes must remain project-local"}),
                "prohibited",
            ),
            (
                403,
                json!({"error": crate::settings_tool::remote_machine_wide_refusal(
                    &json!({"action": "set", "values": {"memoryProviders.enabled": true}})
                )}),
                "prohibited",
            ),
            (404, json!({"error":"Unknown project"}), "invalid"),
            (
                415,
                json!({"error":"Content-Type must be application/json"}),
                "invalid",
            ),
            (429, json!({"error":"Server is busy"}), "unavailable"),
            (
                503,
                json!({"error":"This project is being re-indexed; try again when it is done","reindexing":true}),
                "unavailable",
            ),
            (
                504,
                json!({"error":"The operation is still running on the server","running":true}),
                "timeout_uncertain",
            ),
            (
                504,
                json!({"error":"Ax tool timed out"}),
                "timeout_uncertain",
            ),
            (500, json!({"error":"Ax tool failed"}), "internal"),
        ];
        for (status, body, expected) in cases {
            let status = StatusCode::from_u16(status).unwrap();
            let message = body["error"].as_str().unwrap().to_owned();
            let mapped = map_reply("ax_sync", status, Some(body.clone()));
            assert_eq!(mapped.status, status, "{message}");
            assert_eq!(code(&mapped), expected, "{message}");
            assert_eq!(mapped.body["error"]["message"], message.as_str());
            for key in ["running", "reindexing"] {
                assert_eq!(mapped.body.get(key), body.get(key), "{key}");
            }
        }
        // A JSON-RPC refusal with a status (the stateless header checks).
        let body = json!({"jsonrpc":"2.0","id":1,"error":{"code":-32020,"message":"Mcp-Name header does not match the request body"}});
        let mapped = map_reply("ax_status", StatusCode::BAD_REQUEST, Some(body));
        assert_eq!(mapped.status, StatusCode::BAD_REQUEST);
        assert_eq!(code(&mapped), "invalid");
        assert!(mapped.body.get("jsonrpc").is_none());
        // A body that is not JSON.
        let mapped = map_reply("ax_status", StatusCode::TOO_MANY_REQUESTS, None);
        assert_eq!(code(&mapped), "unavailable");
        assert_eq!(mapped.body["error"]["message"], "Too Many Requests");
    }

    // --- Idempotency-Key ---------------------------------------------------

    #[test]
    fn an_idempotency_key_becomes_the_operation_id() {
        let remember = cap("ax_remember");
        let mut args = json!({"title":"t"});
        apply_idempotency_key(remember, true, &mut args, Some(" op-1 ")).unwrap();
        assert_eq!(args["operationId"], "op-1");
        // The same value in both is accepted, under either argument name.
        for name in OPERATION_ID_KEYS {
            let mut args = json!({ name: "op-1" });
            apply_idempotency_key(remember, true, &mut args, Some("op-1")).unwrap();
            assert_eq!(args[name], "op-1");
            assert_eq!(args.as_object().unwrap().len(), 1, "{name}");
        }
        // Without the header nothing changes.
        let mut args = json!({"title":"t"});
        apply_idempotency_key(remember, true, &mut args, None).unwrap();
        assert_eq!(args, json!({"title":"t"}));
    }

    #[test]
    fn a_key_and_a_different_operation_id_are_refused() {
        let remember = cap("ax_remember");
        for name in OPERATION_ID_KEYS {
            let mut args = json!({ name: "op-2" });
            let refusal =
                apply_idempotency_key(remember, true, &mut args, Some("op-1")).expect_err("differ");
            assert_eq!(refusal.status, StatusCode::BAD_REQUEST);
            assert_eq!(refusal.code, ErrorCode::Invalid);
        }
        let mut args = json!({"operationId": 7});
        assert!(apply_idempotency_key(remember, true, &mut args, Some("7")).is_err());
        let long = "k".repeat(MAX_IDEMPOTENCY_KEY + 1);
        // P12-R07 F06: the ledger's rule, `[A-Za-z0-9._-]`, at most 128.
        for key in ["", "   ", long.as_str(), "op 1", "op/1", "op:1", "op\u{e9}"] {
            let mut args = json!({});
            assert!(
                apply_idempotency_key(remember, true, &mut args, Some(key)).is_err(),
                "{key}"
            );
        }
        let longest = "k".repeat(MAX_IDEMPOTENCY_KEY);
        for key in ["a.b_c-D9", longest.as_str()] {
            let mut args = json!({});
            apply_idempotency_key(remember, true, &mut args, Some(key)).unwrap();
            assert_eq!(args["operationId"], key);
        }
    }

    #[test]
    fn a_bound_key_conflicts_only_with_another_request() {
        let keys = IdempotencyKeys::default();
        let first = request_fingerprint("ax_remember", &json!({"body":"a","kind":"note"}));
        // Key order and the operation id do not change the request.
        let same = request_fingerprint(
            "ax_remember",
            &json!({"kind":"note","operationId":"k1","body":"a"}),
        );
        assert_eq!(first, same);
        let other = request_fingerprint("ax_remember", &json!({"body":"b","kind":"note"}));
        assert_ne!(first, other);
        assert_ne!(
            first,
            request_fingerprint("ax_spec_plan", &json!({"body":"a","kind":"note"}))
        );
        assert!(!keys.conflicts("p/c/k1", &first));
        keys.bind("p/c/k1", &first);
        assert!(!keys.conflicts("p/c/k1", &same));
        assert!(keys.conflicts("p/c/k1", &other));
        // Another caller or project has its own keys.
        assert!(!keys.conflicts("p/d/k1", &other));
        // A bound key keeps its first request.
        keys.bind("p/c/k1", &other);
        assert!(keys.conflicts("p/c/k1", &other));
        let mut a = HeaderMap::new();
        a.insert(header::AUTHORIZATION, HeaderValue::from_static("Bearer a"));
        let mut b = HeaderMap::new();
        b.insert(header::AUTHORIZATION, HeaderValue::from_static("Bearer b"));
        assert_ne!(
            idempotency_scope("p", &a, "k1"),
            idempotency_scope("p", &b, "k1")
        );
        assert_ne!(
            idempotency_scope("p", &a, "k1"),
            idempotency_scope("q", &a, "k1")
        );
        assert!(!idempotency_scope("p", &a, "k1").contains("Bearer"));
        // The generated REST reference states the same limit.
        assert_eq!(
            MAX_IDEMPOTENCY_KEY,
            ax_policy::instructions::reference::rest::MAX_IDEMPOTENCY_KEY
        );
    }

    #[test]
    fn a_key_for_a_tool_without_operation_id_is_kept_out_or_refused() {
        // Idempotent anyway: the key is accepted and passes nothing on.
        let mut args = json!({"name":"main"});
        apply_idempotency_key(cap("ax_node"), false, &mut args, Some("k")).unwrap();
        assert_eq!(args, json!({"name":"main"}));
        let mut args = json!({"action":"get"});
        apply_idempotency_key(cap("ax_session"), false, &mut args, Some("k")).unwrap();
        assert_eq!(args, json!({"action":"get"}));
        // Not idempotent: refused rather than promising a safe retry.
        let mut args = json!({"action":"add"});
        let refusal =
            apply_idempotency_key(cap("ax_session"), false, &mut args, Some("k")).unwrap_err();
        assert_eq!(refusal.code, ErrorCode::Invalid);
        let mut args = json!({"action":"train"});
        assert!(
            apply_idempotency_key(cap("ax_learned_memory"), false, &mut args, Some("k")).is_err()
        );
    }

    #[test]
    fn the_remember_schema_declares_an_operation_id() {
        let properties = input_schema("ax_remember")
            .and_then(|schema| schema.get("properties"))
            .and_then(Value::as_object);
        assert!(declares_operation_id(properties));
        let properties = input_schema("ax_status")
            .and_then(|schema| schema.get("properties"))
            .and_then(Value::as_object);
        assert!(!declares_operation_id(properties));
    }

    // --- GET arguments -----------------------------------------------------

    #[test]
    fn get_arguments_are_typed_by_the_schema() {
        let schema = json!({
            "limit": {"type":"number"},
            "items": {"type":"integer"},
            "ratio": {"type":"number"},
            "dryRun": {"type":"boolean"},
            "fresh": {"type":["boolean","null"]},
            "tags": {"type":"array","items":{"type":"string"}},
            "ids": {"type":"array","items":{"type":"integer"}},
            "filter": {"type":"object"},
            "query": {"type":"string"}
        });
        let properties = schema.as_object();
        let args = query_args(
            Some("limit=5&items=3&ratio=0.5&dryRun=true&fresh=false&tags=a&tags=b%20c&ids=%5B1%2C2%5D&ids=3&filter=%7B%22k%22%3A1%7D&query=a+b%26c&other=x"),
            properties,
        );
        assert_eq!(
            args,
            json!({
                "limit": 5,
                "items": 3,
                "ratio": 0.5,
                "dryRun": true,
                "fresh": false,
                "tags": ["a", "b c"],
                "ids": [1, 2, 3],
                "filter": {"k": 1},
                "query": "a b&c",
                "other": "x"
            })
        );
    }

    #[test]
    fn a_value_that_is_not_of_its_type_stays_text() {
        let schema = json!({"limit":{"type":"integer"},"dryRun":{"type":"boolean"},"filter":{"type":"object"}});
        let args = query_args(
            Some("limit=many&dryRun=yes&filter=%5B1%5D"),
            schema.as_object(),
        );
        assert_eq!(args, json!({"limit":"many","dryRun":"yes","filter":"[1]"}));
    }

    #[test]
    fn without_a_schema_the_query_reads_as_the_intelligence_route_reads_it() {
        let args = query_args(Some("limit=10&cursor=x&action=status&flag"), None);
        assert_eq!(
            args,
            json!({"limit":10,"cursor":"x","action":"status","flag":""})
        );
        assert_eq!(query_args(None, None), json!({}));
        assert_eq!(query_args(Some(""), None), json!({}));
    }

    #[test]
    fn the_learned_memory_schema_types_its_get_arguments() {
        let properties = input_schema("ax_learned_memory")
            .and_then(|schema| schema.get("properties"))
            .and_then(Value::as_object);
        let args = query_args(
            Some("action=dataset_show&version=ds_1&items=20"),
            properties,
        );
        assert_eq!(
            args,
            json!({"action":"dataset_show","version":"ds_1","items":20})
        );
    }

    #[test]
    fn get_runs_only_read_only_calls() {
        assert!(read_only_call(cap("ax_status"), &json!({})));
        assert!(read_only_call(cap("ax_node"), &json!({"name":"x"})));
        let learned = cap("ax_learned_memory");
        assert!(read_only_call(learned, &json!({"action":"status"})));
        assert!(read_only_call(learned, &json!({"action":"train_status"})));
        assert!(!read_only_call(learned, &json!({"action":"train"})));
        assert!(!read_only_call(learned, &json!({"action":"consolidate"})));
        // Without an action the remote host treats the call as admin.
        assert!(!read_only_call(learned, &json!({})));
        // A deferred action answers `unsupported` and reads nothing.
        assert!(read_only_call(learned, &json!({"action":"models_list"})));
        // So does an unsupported one (P5 N01).
        assert!(read_only_call(learned, &json!({"action":"doctor"})));
        assert!(!read_only_call(
            learned,
            &json!({"action":"no_such_action"})
        ));
        let session = cap("ax_session");
        assert!(read_only_call(session, &json!({"action":"get"})));
        assert!(!read_only_call(session, &json!({"action":"add"})));
        assert!(!read_only_call(cap("ax_preflight"), &json!({})));
        assert!(!read_only_call(cap("ax_remember"), &json!({})));
        assert!(!read_only_call(
            cap("ax_memory_manage"),
            &json!({"action":"list"})
        ));
    }

    #[test]
    fn a_get_of_a_writing_call_is_refused_before_the_pipeline() {
        let headers = HeaderMap::new();
        let refusal = prepare(
            cap("ax_learned_memory"),
            &Method::GET,
            Some("action=train"),
            &headers,
            &[],
        )
        .unwrap_err();
        assert_eq!(refusal.status, StatusCode::METHOD_NOT_ALLOWED);
        let response = refusal.into_response();
        assert_eq!(response.headers()[header::ALLOW], "POST");
    }

    /// P12-R07 F02: `HEAD` is `GET`: a write is refused, never run, and a
    /// read takes its arguments from the query.
    #[test]
    fn a_head_is_a_get() {
        let headers = HeaderMap::new();
        for query in ["action=train", "action=consolidate", ""] {
            let refusal = prepare(
                cap("ax_learned_memory"),
                &Method::HEAD,
                Some(query),
                &headers,
                br#"{"action":"status"}"#,
            )
            .err()
            .unwrap_or_else(|| panic!("{query}: a HEAD write was prepared"));
            assert_eq!(refusal.status, StatusCode::METHOD_NOT_ALLOWED, "{query}");
        }
        let prepared = prepare(
            cap("ax_learned_memory"),
            &Method::HEAD,
            Some("action=status"),
            &headers,
            &[],
        )
        .unwrap_or_else(|refusal| panic!("{}", refusal.message));
        let request: Value = serde_json::from_slice(&prepared.body).unwrap();
        assert_eq!(request["params"]["arguments"], json!({"action":"status"}));
        assert!(reads_only(&Method::GET) && reads_only(&Method::HEAD));
        assert!(!reads_only(&Method::POST) && !reads_only(&Method::PUT));
    }

    #[test]
    fn a_post_body_must_be_a_json_object() {
        let mut headers = HeaderMap::new();
        assert_eq!(body_args(&headers, b"").unwrap(), json!({}));
        assert_eq!(body_args(&headers, b"  \n").unwrap(), json!({}));
        let refusal = body_args(&headers, b"{}").unwrap_err();
        assert_eq!(refusal.status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
        headers.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json; charset=utf-8"),
        );
        assert_eq!(body_args(&headers, b"{\"a\":1}").unwrap(), json!({"a":1}));
        let bodies: [&[u8]; 3] = [b"[1]", b"\"x\"", b"{"];
        for body in bodies {
            let refusal = body_args(&headers, body).unwrap_err();
            assert_eq!(refusal.status, StatusCode::BAD_REQUEST);
            assert_eq!(refusal.code, ErrorCode::Invalid);
        }
    }

    #[test]
    fn the_adapter_request_is_a_stateless_tools_call_with_the_callers_bearer() {
        let mut caller = HeaderMap::new();
        caller.insert(
            header::AUTHORIZATION,
            HeaderValue::from_static("Bearer ax_key"),
        );
        caller.insert("mcp-session-id", HeaderValue::from_static("old"));
        caller.insert("idempotency-key", HeaderValue::from_static("op-9"));
        caller.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json"),
        );
        let Prepared {
            headers,
            body,
            idempotency,
        } = prepare(
            cap("ax_remember"),
            &Method::POST,
            None,
            &caller,
            br#"{"title":"t","body":"b","session":"s1"}"#,
        )
        .unwrap();
        let (key, fingerprint) = idempotency.expect("the key became the operation id");
        assert_eq!(key, "op-9");
        assert_eq!(
            fingerprint,
            request_fingerprint(
                "ax_remember",
                &json!({"title":"t","body":"b","session":"s1"})
            )
        );
        assert_eq!(headers[header::AUTHORIZATION], "Bearer ax_key");
        assert!(headers.get("mcp-session-id").is_none());
        assert_eq!(headers["mcp-method"], "tools/call");
        assert_eq!(headers["mcp-name"], "ax_remember");
        let request: Value = serde_json::from_slice(&body).unwrap();
        let version = request["params"]["_meta"][crate::protocol::META_PROTOCOL_VERSION]
            .as_str()
            .unwrap();
        assert!(crate::protocol::is_modern(version));
        assert_eq!(headers["mcp-protocol-version"], version);
        assert_eq!(request["method"], "tools/call");
        assert_eq!(request["params"]["name"], "ax_remember");
        assert_eq!(
            request["params"]["arguments"],
            json!({"title":"t","body":"b","session":"s1","operationId":"op-9"})
        );
    }

    // --- tools no remote host serves ----------------------------------------

    #[test]
    fn a_tool_no_remote_host_serves_is_404_unsupported_with_its_reason() {
        let refusal = generic_capability("ax_lsp").unwrap_err();
        assert_eq!(refusal.status, StatusCode::NOT_FOUND);
        assert_eq!(refusal.code, ErrorCode::Unsupported);
        assert!(refusal.message.contains("NotRemote"), "{}", refusal.message);
        assert!(refusal.message.contains("`ax lsp`"), "{}", refusal.message);
        for tool in ["ax_unknown", "", "AX_STATUS", "ax_status "] {
            let refusal = generic_capability(tool).unwrap_err();
            assert_eq!(refusal.status, StatusCode::NOT_FOUND, "{tool:?}");
            assert_eq!(refusal.code, ErrorCode::Unsupported, "{tool:?}");
        }
        for cap in capability::CAPABILITIES
            .iter()
            .filter(|cap| !cap.served_remotely())
        {
            let refusal = generic_capability(cap.id).unwrap_err();
            assert_eq!(refusal.message, not_remote_reason(cap));
        }
        let response = generic_capability("ax_ship").unwrap_err().into_response();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    }

    #[test]
    fn served_tools_resolve_and_dedicated_routes_stay_their_own() {
        assert_eq!(generic_capability("ax_status").unwrap().id, "ax_status");
        assert_eq!(
            generic_capability("ax_learned_memory").unwrap().id,
            "ax_learned_memory"
        );
        let refusal = generic_capability(DISCOVERY_TOOL).unwrap_err();
        assert!(
            refusal.message.contains(CAPABILITIES_ROUTE),
            "{}",
            refusal.message
        );
        assert_eq!(resolve_tool(DISCOVERY_TOOL).unwrap().id, DISCOVERY_TOOL);
        let intelligence = resolve_tool("ax_intelligence");
        assert_eq!(intelligence.is_ok(), cfg!(feature = "intelligence"));
        let replication = resolve_tool("ax_replication");
        assert_eq!(replication.is_ok(), cfg!(feature = "replication"));
        let orchestration = resolve_tool("ax_orchestration");
        assert_eq!(orchestration.is_ok(), cfg!(feature = "orchestration"));
    }

    // --- OpenAPI -----------------------------------------------------------

    #[test]
    fn the_openapi_document_has_one_path_per_served_tool() {
        let document = openapi();
        let paths = document["paths"].as_object().expect("paths");
        let mut expected = 0;
        for cap in capability::CAPABILITIES {
            let route = cap.rest_route();
            let built = cap.feature.is_none_or(feature_built);
            match route {
                Some(route) if built => {
                    expected += 1;
                    let item = paths
                        .get(&route)
                        .unwrap_or_else(|| panic!("{} is missing", cap.id));
                    assert!(item.get("post").is_some() || item.get("get").is_some());
                    if let Some(mapping) = cap.rest {
                        let mut methods: Vec<String> = item
                            .as_object()
                            .unwrap()
                            .keys()
                            .map(|m| m.to_ascii_uppercase())
                            .collect();
                        let mut named: Vec<String> =
                            mapping.methods.iter().map(|m| m.to_string()).collect();
                        methods.sort();
                        named.sort();
                        assert_eq!(methods, named, "{}", cap.id);
                    }
                }
                Some(route) => assert!(!paths.contains_key(&route), "{}", cap.id),
                None => assert!(!cap.served_remotely(), "{}", cap.id),
            }
        }
        let extra = if cfg!(feature = "intelligence") { 2 } else { 1 };
        assert_eq!(paths.len(), expected + extra);
        assert!(paths.contains_key(OPENAPI_ROUTE));
        assert!(paths.contains_key(CAPABILITIES_ROUTE));
    }

    #[test]
    fn openapi_operations_follow_the_registry() {
        let paths = openapi()["paths"].as_object().unwrap();
        let generic = |id: &str| capability::GENERIC_TOOL_ROUTE.replace("{tool}", id);
        // A read-only tool has GET and POST; a writing one POST only.
        assert!(paths[&generic("ax_status")].get("get").is_some());
        assert!(paths[&generic("ax_remember")].get("get").is_none());
        // The learned-memory GET lists the registry's reads only: those
        // with any project grant, then `affected` (P14 decision 4: a read
        // the admin grant decides, so it stays out of
        // `LEARNED_MEMORY_READ_ACTIONS`).
        let get = &paths[&generic("ax_learned_memory")]["get"];
        let action = get["parameters"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["name"] == "action")
            .expect("action parameter");
        let actions: Vec<&str> = action["schema"]["enum"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        let mut expected = crate::tools::LEARNED_MEMORY_READ_ACTIONS.to_vec();
        expected.push("affected");
        assert_eq!(actions, expected);
        assert!(!actions.contains(&"sweep"), "{actions:?}");
        // ax_remember takes the Idempotency-Key header.
        let post = &paths[&generic("ax_remember")]["post"];
        assert!(post["parameters"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["$ref"] == "#/components/parameters/idempotencyKey"));
        let properties =
            &post["requestBody"]["content"]["application/json"]["schema"]["properties"];
        assert!(properties.get("session").is_some());
        assert!(properties.get("projectPath").is_none());
        assert_eq!(post["x-ax-tier"], "write");
        // The capabilities route is GET only.
        assert!(paths[CAPABILITIES_ROUTE].get("post").is_none());
        assert!(paths[CAPABILITIES_ROUTE].get("get").is_some());
        // Unique operation ids.
        let mut ids = std::collections::HashSet::new();
        for item in paths.values() {
            for op in item.as_object().unwrap().values() {
                if let Some(id) = op.get("operationId").and_then(Value::as_str) {
                    assert!(ids.insert(id.to_owned()), "{id} twice");
                }
            }
        }
    }
}
