//! P12-R06: the parity matrix of AX-SPEC-INTELLIGENCE-001 section 3 against
//! what this build really serves, discovery coverage, provider routing and
//! the `tools/list` ceiling.
//!
//! - Every binding of `PARITY_OPERATIONS` resolves: an MCP mapping to a
//!   `call_tool` dispatch arm (and its action to the tool schema), a CLI
//!   mapping to `ax <words>` (the clap tree itself is checked by
//!   `ax-cli/tests/parity_cli.rs`), a REST mapping to a route the remote
//!   router serves, or a stated exception.
//! - `ax_capabilities` lists every registry entry, every parity operation
//!   and every deferred action; a deferred action answers `unsupported`.
//! - Provider routing off: `ax_recall` and preflight are today's answer
//!   byte for byte, without a `providers` key. On: a failing or hanging
//!   provider falls back to today's path; learned memory is never started.
//! - The default `tools/list` stays under its agreed ceiling.
//! - `docs/PARITY.md` is the generated `parity_markdown()`.

mod common;

use ax_core::Ax;
use ax_mcp::capabilities::{self, Facts, Filter, Surface};
use ax_mcp::remote::{
    auth::TokenVerifier,
    server::{router, RemoteState},
    tools_rest,
};
use ax_mcp::tools::{error_code_for, ErrorCode, ToolHandler};
use ax_memory::provider::{
    route, Availability, BoxFuture, MemoryProvider, MemoryProvidersConfig, ProviderError,
    ProviderInfo, ProviderKind, ProviderQuery, ProviderResult, ProviderSwitches, ResolvedProject,
    Router as MemoryRouter, PROVIDER_VERSION,
};
use ax_remote_client::capability::{
    self as registry, ParityBinding, ParityTransport, DEFERRED_OPERATIONS, PARITY_OPERATIONS,
};
use ax_utils::errors::AxError;
use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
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

/// The process home, usage and global databases in a temporary directory.
fn isolate() -> &'static std::path::Path {
    static ONCE: std::sync::Once = std::sync::Once::new();
    let base = common::isolate_process();
    ONCE.call_once(|| {
        std::env::set_var("AX_GLOBAL_DB", base.join("global.db"));
    });
    base
}

/// A remote host serving one project, `alpha`.
async fn remote_app() -> (tempfile::TempDir, axum::Router) {
    isolate();
    let dir = tempfile::tempdir().unwrap();
    let alpha = common::indexed_project(dir.path(), "alpha").await;
    let mut config = common::remote_config(
        vec![alpha],
        vec![common::api_key(
            "ctx",
            "parity-context-key",
            "alpha",
            false,
            false,
        )],
    );
    config.validate().unwrap();
    let config = Arc::new(config);
    let verifier = TokenVerifier::with_keys(
        config.clone(),
        common::signing().jwks.clone(),
        reqwest::Client::new(),
    );
    (dir, router(RemoteState::new(config, verifier)))
}

/// The status of a call of `cap`'s REST route without a token: a served
/// route asks for the token, an unserved one answers 404 or 405.
async fn rest_status(app: &axum::Router, cap: &registry::Capability, route: &str) -> StatusCode {
    let action = cap.actions.first().map(|a| a.name).unwrap_or("status");
    let path = route
        .replace("{project}", "alpha")
        .replace("{action}", action);
    let method = cap
        .rest
        .and_then(|rest| rest.methods.first().copied())
        .unwrap_or("POST");
    let mut request = Request::builder().method(method).uri(path);
    let body = if method == "POST" {
        request = request.header("content-type", "application/json");
        "{}"
    } else {
        ""
    };
    app.clone()
        .oneshot(request.body(Body::from(body)).unwrap())
        .await
        .unwrap()
        .status()
}

/// The `enum` of the `action` argument in `tool`'s schema, if it has one.
fn schema_actions(tool: &str) -> Option<Vec<String>> {
    let definition = ToolHandler::tool_definitions(&[tool]).into_iter().next()?;
    let values = definition["inputSchema"]["properties"]["action"]["enum"].as_array()?;
    Some(
        values
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
    )
}

#[tokio::test]
async fn every_parity_binding_resolves_to_a_served_mapping_or_a_stated_exception() {
    let arms = dispatch_arms();
    let (_dir, app) = remote_app().await;
    assert_eq!(PARITY_OPERATIONS.len(), 15, "section 3 lists 15 operations");
    for op in PARITY_OPERATIONS {
        for transport in ParityTransport::ALL {
            let at = format!("{} on {}", op.id, transport.as_str());
            match op.binding(transport) {
                ParityBinding::Exception { reason } => {
                    assert!(
                        !reason.trim().is_empty(),
                        "{at}: an exception needs a reason"
                    );
                }
                ParityBinding::Command(words) => {
                    assert_eq!(
                        transport,
                        ParityTransport::Cli,
                        "{at}: only the CLI has native commands"
                    );
                    assert!(!words.is_empty(), "{at}");
                    for word in words {
                        assert!(!word.trim().is_empty() && !word.starts_with("ax "), "{at}");
                    }
                }
                ParityBinding::Mapped(mappings) => {
                    assert!(!mappings.is_empty(), "{at}");
                    for mapping in mappings {
                        let cap = registry::get(mapping.capability).unwrap_or_else(|| {
                            panic!("{at}: {} is no capability", mapping.capability)
                        });
                        if let Some(feature) = cap.feature {
                            assert!(built(feature), "{at}: {} needs {feature}", cap.id);
                        }
                        if let Some(action) = mapping.action {
                            assert!(
                                cap.action(action).is_some(),
                                "{at}: {} has no action {action}",
                                cap.id
                            );
                        }
                        let text = capabilities::parity_mapping_text(mapping, transport)
                            .unwrap_or_else(|| panic!("{at}: {} has no mapping", cap.id));
                        match transport {
                            ParityTransport::Mcp => {
                                assert!(
                                    arms.contains(cap.id),
                                    "{at}: {} is not dispatched",
                                    cap.id
                                );
                                if let Some(action) = mapping.action {
                                    let listed = schema_actions(cap.id).unwrap_or_else(|| {
                                        panic!("{at}: {} declares no action enum", cap.id)
                                    });
                                    assert!(
                                        listed.iter().any(|a| a == action),
                                        "{at}: {action} is not in {listed:?}"
                                    );
                                }
                            }
                            ParityTransport::Cli => {
                                assert!(text.starts_with("ax "), "{at}: {text}");
                                if cap.cli.native.is_none() && mapping.action.is_none() {
                                    assert!(cap.cli.tool, "{at}: {} has no CLI path", cap.id);
                                }
                            }
                            ParityTransport::Rest => {
                                assert!(cap.served_remotely(), "{at}: {} is not remote", cap.id);
                                assert!(
                                    tools_rest::served_capabilities().any(|c| c.id == cap.id),
                                    "{at}: {} is not served",
                                    cap.id
                                );
                                let route = cap.rest_route().expect("a served tool has a route");
                                assert!(text.contains(&route), "{at}: {text} vs {route}");
                                // P12-SV-F01: an action is a body argument,
                                // never text that looks like part of a URL.
                                match mapping.action {
                                    Some(action) => assert_eq!(
                                        text,
                                        format!("POST {route} with {{\"action\":\"{action}\"}}"),
                                        "{at}"
                                    ),
                                    None => assert_eq!(text, route, "{at}"),
                                }
                                let status = rest_status(&app, cap, &route).await;
                                assert!(
                                    status != StatusCode::NOT_FOUND
                                        && status != StatusCode::METHOD_NOT_ALLOWED,
                                    "{at}: {route} answered {status}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn discovery_lists_every_registry_entry_parity_operation_and_deferred_action() {
    let answer = capabilities::build(&Facts::defaults(Surface::Mcp), &Filter::default()).unwrap();
    let ids = |key: &str| -> Vec<String> {
        answer[key]
            .as_array()
            .unwrap_or_else(|| panic!("{key} is a list"))
            .iter()
            .map(|row| row["id"].as_str().unwrap().to_string())
            .collect()
    };
    let registered: Vec<String> = registry::CAPABILITIES
        .iter()
        .map(|c| c.id.to_string())
        .collect();
    assert_eq!(ids("capabilities"), registered);
    let operations: Vec<String> = PARITY_OPERATIONS.iter().map(|o| o.id.to_string()).collect();
    assert_eq!(ids("parity"), operations);

    let deferred = answer["deferred"].as_array().unwrap();
    assert_eq!(deferred.len(), DEFERRED_OPERATIONS.len());
    for (row, d) in deferred.iter().zip(DEFERRED_OPERATIONS) {
        assert_eq!(row["capability"], json!(d.capability), "{row}");
        assert_eq!(row["action"], json!(d.action), "{row}");
        assert_eq!(row["state"], json!("deferred"), "{row}");
        assert_eq!(row["error"], json!("unsupported"), "{row}");
        assert_eq!(row["message"], json!(d.message()), "{row}");
        assert_eq!(row["proposedCli"], json!(d.proposed_cli), "{row}");
        // Each one can be asked for by name.
        let one = capabilities::build(
            &Facts::defaults(Surface::Mcp),
            &Filter {
                capability: None,
                operation: Some(d.action.to_string()),
            },
        )
        .unwrap();
        assert_eq!(one["deferred"].as_array().map(Vec::len), Some(1), "{one}");
        assert_eq!(one["deferred"][0]["action"], json!(d.action));
    }
    // The deferred list is the one `ax instructions --parity --json` prints.
    assert_eq!(deferred, &capabilities::deferred_operations());

    // P12-SV-F02: `doctor` is listed as unsupported, not deferred.
    let unsupported = answer["unsupported"].as_array().unwrap();
    assert_eq!(unsupported.len(), registry::UNSUPPORTED_OPERATIONS.len());
    for (row, u) in unsupported.iter().zip(registry::UNSUPPORTED_OPERATIONS) {
        assert_eq!(row["action"], json!(u.action), "{row}");
        assert_eq!(row["state"], json!("unsupported"), "{row}");
        assert_eq!(row["error"], json!("unsupported"), "{row}");
        assert_eq!(row["message"], json!(u.message()), "{row}");
        assert!(row.get("step").is_none(), "{row}");
        assert!(!deferred.iter().any(|d| d["action"] == json!(u.action)));
        let one = capabilities::build(
            &Facts::defaults(Surface::Mcp),
            &Filter {
                capability: None,
                operation: Some(u.action.to_string()),
            },
        )
        .unwrap();
        assert_eq!(
            one["unsupported"].as_array().map(Vec::len),
            Some(1),
            "{one}"
        );
        assert_eq!(one["deferred"].as_array().map(Vec::len), Some(0), "{one}");
    }
    assert_eq!(unsupported, &capabilities::unsupported_operations());
}

#[tokio::test]
async fn a_deferred_action_answers_unsupported_with_its_message() {
    isolate();
    let dir = tempfile::tempdir().unwrap();
    let mut ax = Ax::init(dir.path()).await.unwrap();
    for d in DEFERRED_OPERATIONS {
        let error = ToolHandler::call_tool(&mut ax, d.capability, json!({ "action": d.action }))
            .await
            .expect_err(d.action);
        assert_eq!(
            error_code_for(d.capability, &error),
            Some(ErrorCode::Unsupported),
            "{}: {error}",
            d.action
        );
        assert!(error.contains(&d.message()), "{}: {error}", d.action);
    }
    // P12-SV-F02: an unsupported operation answers the same code.
    for u in registry::UNSUPPORTED_OPERATIONS {
        let error = ToolHandler::call_tool(&mut ax, u.capability, json!({ "action": u.action }))
            .await
            .expect_err(u.action);
        assert_eq!(
            error_code_for(u.capability, &error),
            Some(ErrorCode::Unsupported),
            "{}: {error}",
            u.action
        );
        assert!(error.contains(&u.message()), "{}: {error}", u.action);
    }
}

const PROMPT: &str = "how do we retry a lock?";

/// A project with three memories, two about retrying a lock.
async fn memory_project() -> (tempfile::TempDir, Ax) {
    isolate();
    let dir = tempfile::tempdir().unwrap();
    let ax = Ax::init(dir.path()).await.unwrap();
    for (title, body) in [
        (
            "Retry locked database writes",
            "Wrap every write in retry_locked so a busy lock does not fail the turn.",
        ),
        (
            "Lock order for the vault",
            "Take the vault lock before the index lock to avoid a retry storm.",
        ),
        ("Theme colours", "The theme uses tokens for every colour."),
    ] {
        ax_memory::remember(
            ax.db_pool(),
            ax_memory::RememberInput {
                title: title.into(),
                body: body.into(),
                kind: Some("decision".into()),
                source: Some("test".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    }
    (dir, ax)
}

/// The `ax_recall` answer as it was built before P12.E, for a free-text
/// request without filters.
async fn todays_recall(ax: &Ax, params: &Value) -> Value {
    let depth =
        ax_memory::Depth::parse(params.get("depth").and_then(Value::as_str).unwrap_or("hot"))
            .unwrap();
    let request = ax_memory::SearchRequest {
        query: params["query"].as_str().unwrap().to_string(),
        cue: None,
        id: None,
        depth,
        files: Vec::new(),
        limit: params
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(5)
            .min(25) as usize,
    };
    let matches = ax_memory::search(ax.db_pool(), &request).await.unwrap();
    let text = if matches.is_empty() {
        format!("No memories match '{}'.", request.query)
    } else {
        ax_mcp::smart_output::memory_results(&matches)
    };
    json!({ "matches": matches, "cues": Vec::<String>::new(), "inject": text })
}

/// A recall reply without its order: its keys, its match ids and the lines
/// of its text, each sorted.
fn unordered(value: &Value) -> (Vec<String>, Vec<String>, Vec<String>) {
    let mut keys: Vec<String> = value.as_object().unwrap().keys().cloned().collect();
    keys.sort();
    let mut ids: Vec<String> = value["matches"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["id"].to_string())
        .collect();
    ids.sort();
    let mut lines: Vec<String> = value["inject"]
        .as_str()
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect();
    lines.sort();
    (keys, ids, lines)
}

/// Routing off (no `memoryProviders` in the machine or project config): the
/// golden is today's retrieval, compared without its order (see `unordered`).
#[tokio::test]
async fn routing_off_leaves_recall_and_preflight_byte_identical() {
    let (_dir, mut ax) = memory_project().await;
    for params in [
        json!({ "query": "retry lock" }),
        json!({ "query": "retry lock", "limit": 1 }),
        json!({ "query": "nothing matches zebra" }),
        json!({ "query": "colours", "depth": "archive" }),
    ] {
        let out = ToolHandler::call_tool(&mut ax, "ax_recall", params.clone())
            .await
            .unwrap();
        assert!(out.get("providers").is_none(), "{out}");
        let today = todays_recall(&ax, &params).await;
        // Main's history-use weighting (`ax_usage::history_use`) re-ranks by
        // how often a memory was consulted, and every recall records one, so
        // two recalls need not share an order. Routing off must still add
        // nothing: the same keys, the same memories and the same lines.
        assert_eq!(unordered(&out), unordered(&today), "{params}");
    }

    let out = ToolHandler::call_tool(&mut ax, "ax_preflight", json!({ "prompt": PROMPT }))
        .await
        .unwrap();
    assert!(out.get("providers").is_none(), "{out}");
    let today = ax_memory::recall_for_prompt_near(ax.db_pool(), PROMPT, &[], 3)
        .await
        .unwrap();
    // Before P12.E preflight put the matches into its `json!` reply as it
    // still does: the wire form is that `Value`, whose keys serde_json
    // writes sorted (no `preserve_order`), not the struct's field order.
    assert_eq!(
        serde_json::to_string(&out["memories"]).unwrap(),
        serde_json::to_string(&json!(today)).unwrap()
    );
    assert_eq!(out["matchedMemories"], json!(today.len()));
}

/// What a fake provider does when asked.
#[derive(Clone, Copy)]
enum Behaviour {
    Fail,
    Hang,
}

/// A provider that fails or never answers, and records whether it started.
struct Fake {
    id: &'static str,
    kind: ProviderKind,
    behaviour: Behaviour,
    started: Arc<AtomicBool>,
}

impl Fake {
    fn new(id: &'static str, kind: ProviderKind, behaviour: Behaviour) -> Self {
        Self {
            id,
            kind,
            behaviour,
            started: Arc::new(AtomicBool::new(false)),
        }
    }

    fn started(&self) -> bool {
        self.started.load(Ordering::SeqCst)
    }
}

impl MemoryProvider for Fake {
    fn info(&self) -> ProviderInfo {
        ProviderInfo {
            id: self.id.to_string(),
            kind: self.kind,
            version: PROVIDER_VERSION.to_string(),
            model_version: None,
            external: false,
        }
    }

    fn availability(&self) -> Availability {
        Availability::Available
    }

    fn retrieve<'a>(
        &'a self,
        _pool: &'a sqlx::SqlitePool,
        _query: &'a ProviderQuery,
    ) -> BoxFuture<'a, Result<ProviderResult, ProviderError>> {
        self.started.store(true, Ordering::SeqCst);
        match self.behaviour {
            Behaviour::Fail => Box::pin(async {
                Err::<ProviderResult, ProviderError>(ProviderError::Internal {
                    message: "fake provider failure".into(),
                })
            }),
            Behaviour::Hang => {
                Box::pin(std::future::pending::<Result<ProviderResult, ProviderError>>())
            }
        }
    }
}

/// A router with its own executor, learned switched on as far as the
/// configuration goes (routing must still never start it).
fn memory_router(root: &std::path::Path) -> MemoryRouter {
    let config = MemoryProvidersConfig {
        enabled: true,
        timeout_ms: 100,
        providers: ProviderSwitches {
            learned: true,
            ..ProviderSwitches::default()
        },
        order: vec![
            ProviderKind::Hybrid,
            ProviderKind::Lexical,
            ProviderKind::Learned,
        ],
        ..MemoryProvidersConfig::default()
    };
    let resolved = ResolvedProject {
        replication_id: None,
        canonical_root: root.to_string_lossy().into_owned(),
    };
    MemoryRouter::from_config(config, resolved).expect("routing is on")
}

#[tokio::test]
async fn routing_on_falls_back_when_providers_fail_or_hang_and_never_starts_learned() {
    let (dir, ax) = memory_project().await;
    for (hybrid, lexical) in [
        (Behaviour::Fail, Behaviour::Fail),
        (Behaviour::Hang, Behaviour::Fail),
        (Behaviour::Fail, Behaviour::Hang),
        (Behaviour::Hang, Behaviour::Hang),
    ] {
        let router = memory_router(dir.path());
        let hybrid = Fake::new("fake-hybrid", ProviderKind::Hybrid, hybrid);
        let lexical = Fake::new("fake-lexical", ProviderKind::Lexical, lexical);
        let learned = Fake::new("fake-learned", ProviderKind::Learned, Behaviour::Fail);
        let providers: [&dyn MemoryProvider; 3] = [&learned, &hybrid, &lexical];
        let query = ProviderQuery::new("retry lock", 5);
        let routed = tokio::time::timeout(
            std::time::Duration::from_secs(20),
            route(
                Some(&router),
                &providers,
                ax.db_pool(),
                &query,
                || async { Ok::<&str, AxError>("today") },
                |_result| async { Ok::<&str, AxError>("providers") },
            ),
        )
        .await
        .expect("a hanging provider is cut off by the deadline")
        .unwrap();
        assert_eq!(routed.value, "today", "the old path answers");
        let meta = routed.providers.expect("routing ran");
        assert!(meta.fallback, "{meta:?}");
        assert!(meta.answered.is_empty(), "{meta:?}");
        assert!(meta.fallback_code.is_some(), "{meta:?}");
        assert!(meta.degraded, "{meta:?}");
        assert!(hybrid.started(), "hybrid is tried first");
        assert!(!learned.started(), "learned memory is never started");
        assert!(
            meta.attempts
                .iter()
                .all(|a| a.kind != ProviderKind::Learned),
            "learned is not even an attempt: {meta:?}"
        );
    }

    // Routing off: the old path alone, no metadata, no provider started.
    let hybrid = Fake::new("fake-hybrid", ProviderKind::Hybrid, Behaviour::Fail);
    let providers: [&dyn MemoryProvider; 1] = [&hybrid];
    let routed = route(
        None,
        &providers,
        ax.db_pool(),
        &ProviderQuery::new("retry lock", 5),
        || async { Ok::<&str, AxError>("today") },
        |_result| async { Ok::<&str, AxError>("providers") },
    )
    .await
    .unwrap();
    assert_eq!(routed.value, "today");
    assert!(routed.providers.is_none());
    assert!(!hybrid.started());
}

#[tokio::test]
async fn the_tools_list_ceiling_is_unchanged() {
    // `isolate_process` clears `AX_MCP_TOOLS`: the default catalog.
    isolate();
    let listed = ToolHandler::list_tools(true).await;
    let chars = serde_json::to_string(&listed).unwrap().len();
    assert!(chars <= 25_000, "default tools/list is {chars} chars");
    let names: Vec<&str> = listed["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert!(
        !names.contains(&"ax_capabilities"),
        "discovery is callable, not listed: {names:?}"
    );
    assert!(
        include_str!("catalog_payload_size.rs").contains("const MAX_CHARS: usize = 25_000;"),
        "the agreed ceiling moved"
    );
}

/// `docs/PARITY.md` is generated: `parity_markdown()` byte for byte. Set
/// `AX_UPDATE_GOLDEN=1` to rewrite it after a registry change.
#[test]
fn the_parity_document_is_the_generated_matrix() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/PARITY.md");
    let generated = capabilities::parity_markdown();
    if std::env::var_os("AX_UPDATE_GOLDEN").is_some_and(|v| v == "1") {
        std::fs::write(&path, &generated).unwrap();
    }
    let stored = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        .replace("\r\n", "\n");
    assert_eq!(
        stored, generated,
        "docs/PARITY.md drifted from the registry: rerun with AX_UPDATE_GOLDEN=1"
    );
}
