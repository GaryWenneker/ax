//! Transport parity (P15.E): one read set over local MCP, remote MCP,
//! REST and the CLI, in process. Owned by round R06, which builds the
//! remote router with `tower::ServiceExt` as `ax-mcp`'s `rest_tools.rs`
//! does and normalises answers before comparing them. REST forbidden is
//! measured as 403 `prohibited` (OD-31). R01 fixes the transport names.
//!
//! How a read runs on each transport:
//! - [`Transport::LocalMcp`]: `ax_mcp::ToolHandler::call_tool` on an
//!   [`Ax`] opened on the project root (the raw tool result);
//! - [`Transport::RemoteMcp`]: a legacy MCP session on the in-process
//!   remote router (`/projects/{project}/mcp`), one per call, with the
//!   project's own API key; the answer is `result.structuredContent`;
//! - [`Transport::Rest`]: the registry's REST route of the tool
//!   (`ax_capability::rest_route`) on the same router and key; the answer
//!   is the REST body;
//! - [`Transport::Cli`]: a spawned `ax tool <name> --args <json> --path
//!   <root> --json` of the `--ax-bin` binary; the answer is the reply's
//!   `structuredContent`.
//!
//! Remote MCP and the CLI project a tool's result down to a lean
//! `structuredContent` by default, which keeps counts and drops ids
//! (`ax_mcp::server::lean_structured`). [`isolate_process`] therefore sets
//! `AX_MCP_FULL=1`, so every transport carries the whole result, and the
//! CLI child gets the same variable.
//!
//! Normalisation keeps what a read is about and drops the rest (timings,
//! sessions, text, scores): the ordered memory ids of a recall, the ordered
//! rule ids of a policy match, and the ordered rule and memory ids of a
//! preflight. Two answers agree when both succeeded with the same ids in
//! the same order, or when both were refused.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use anyhow::{anyhow, bail, Context};
use ax_core::Ax;
use ax_mcp::remote::{
    auth::TokenVerifier,
    config::{ApiKey, OAuthConfig, Project, RemoteConfig, DEFAULT_CLOCK_SKEW_SECONDS},
    keys::sha256_hex,
    server::{router, RemoteState},
};
use ax_mcp::ToolHandler;
use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tower::ServiceExt;

/// A transport the parity read set runs over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Transport {
    LocalMcp,
    RemoteMcp,
    Rest,
    Cli,
}

impl Transport {
    pub const ALL: [Transport; 4] = [
        Transport::LocalMcp,
        Transport::RemoteMcp,
        Transport::Rest,
        Transport::Cli,
    ];

    /// The snake_case name, as serialised.
    pub fn as_str(self) -> &'static str {
        match self {
            Transport::LocalMcp => "local_mcp",
            Transport::RemoteMcp => "remote_mcp",
            Transport::Rest => "rest",
            Transport::Cli => "cli",
        }
    }
}

/// One read whose normalised answers differ between transports.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransportMismatch {
    pub read: String,
    pub transports: Vec<Transport>,
    pub detail: String,
}

// ---------------------------------------------------------------------------
// Read set and normalisation
// ---------------------------------------------------------------------------

/// What a read asks, which decides how its answer is normalised.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReadKind {
    /// `ax_recall`: the ordered memory ids of `matches`.
    Recall,
    /// `ax_rules` with a prompt (the policy match preflight injects): the
    /// ordered rule ids of `rules`.
    Rules,
    /// `ax_preflight`: the ordered rule ids, then the ordered memory ids.
    Preflight,
}

impl ReadKind {
    /// The MCP tool the read calls.
    pub fn tool(self) -> &'static str {
        match self {
            ReadKind::Recall => "ax_recall",
            ReadKind::Rules => "ax_rules",
            ReadKind::Preflight => "ax_preflight",
        }
    }
}

/// One read of the parity set.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParityRead {
    /// Unique within a set; names the read in a [`TransportMismatch`].
    pub name: String,
    /// The project id (as configured on the remote host).
    pub project: String,
    pub kind: ReadKind,
    /// The tool arguments, as an MCP client sends them.
    pub args: Value,
}

/// A read's answer reduced to what parity compares.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NormalisedAnswer {
    /// The call succeeded (no transport refusal, no tool error).
    pub ok: bool,
    /// The ids the read is about, in answer order (empty on a refusal).
    pub ids: Vec<String>,
    /// Why the call did not succeed. Not compared.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl NormalisedAnswer {
    pub fn refused(error: impl Into<String>) -> Self {
        Self {
            ok: false,
            ids: Vec::new(),
            error: Some(error.into()),
        }
    }

    /// Whether two answers agree: both succeeded with the same ids in the
    /// same order, or both were refused (the refusal text is not compared).
    pub fn agrees_with(&self, other: &NormalisedAnswer) -> bool {
        self.ok == other.ok && (!self.ok || self.ids == other.ids)
    }

    fn describe(&self) -> String {
        if self.ok {
            format!("ok [{}]", self.ids.join(", "))
        } else {
            format!("refused ({})", self.error.as_deref().unwrap_or("no reason"))
        }
    }
}

/// The id of one array entry: `id`, else `memory.id` (an unflattened
/// match), else `name`.
fn entry_id(entry: &Value) -> Option<String> {
    entry
        .get("id")
        .and_then(Value::as_str)
        .or_else(|| entry.pointer("/memory/id").and_then(Value::as_str))
        .or_else(|| entry.get("name").and_then(Value::as_str))
        .map(str::to_owned)
}

fn ids_of(structured: &Value, key: &str, prefix: &str) -> Vec<String> {
    structured
        .get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(entry_id)
        .map(|id| format!("{prefix}{id}"))
        .collect()
}

/// Reduce a successful read's structured answer (the raw tool result, the
/// MCP `structuredContent` or the REST body) to its ordered ids. Timings,
/// scores, sessions, text and every other field are dropped.
pub fn normalise(kind: ReadKind, structured: &Value) -> NormalisedAnswer {
    let ids = match kind {
        ReadKind::Recall => ids_of(structured, "matches", ""),
        ReadKind::Rules => ids_of(structured, "rules", ""),
        ReadKind::Preflight => {
            let mut ids = ids_of(structured, "rules", "rule:");
            ids.extend(ids_of(structured, "memories", "memory:"));
            ids
        }
    };
    NormalisedAnswer {
        ok: true,
        ids,
        error: None,
    }
}

/// The structured part of an MCP `tools/call` reply (`result` of the
/// JSON-RPC answer for remote MCP, the reply itself for the CLI), or why
/// there is none.
pub fn structured_of_mcp_reply(reply: &Value) -> Result<&Value, String> {
    if reply.get("isError").and_then(Value::as_bool) == Some(true) {
        return Err(format!("tool error: {}", reply_text(reply)));
    }
    reply
        .get("structuredContent")
        .filter(|value| !value.is_null())
        .ok_or_else(|| "the reply has no structuredContent".to_string())
}

fn reply_text(reply: &Value) -> String {
    reply["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|part| part["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

/// The answer of a call over `transport`, from its raw reply:
/// - local MCP: the tool's result, or its error;
/// - remote MCP: the HTTP status and the JSON-RPC body;
/// - REST: the HTTP status and the body;
/// - CLI: the printed reply (`ax tool --json`).
pub fn normalise_reply(
    transport: Transport,
    kind: ReadKind,
    status: Option<u16>,
    reply: &Value,
) -> NormalisedAnswer {
    if let Some(status) = status.filter(|status| *status != 200) {
        let code = reply
            .pointer("/error/code")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .or_else(|| {
                reply
                    .get("error")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            })
            .unwrap_or_default();
        return NormalisedAnswer::refused(format!("HTTP {status} {code}"));
    }
    match transport {
        Transport::LocalMcp | Transport::Rest => normalise(kind, reply),
        Transport::RemoteMcp => {
            if let Some(error) = reply.get("error").filter(|e| !e.is_null()) {
                return NormalisedAnswer::refused(format!("JSON-RPC error {error}"));
            }
            match structured_of_mcp_reply(&reply["result"]) {
                Ok(structured) => normalise(kind, structured),
                Err(error) => NormalisedAnswer::refused(error),
            }
        }
        Transport::Cli => match structured_of_mcp_reply(reply) {
            Ok(structured) => normalise(kind, structured),
            Err(error) => NormalisedAnswer::refused(error),
        },
    }
}

/// The mismatch of one read, if its answers do not all agree with the first
/// one (the baseline, normally local MCP). `transports` lists the baseline
/// first, then every transport that disagrees with it.
pub fn compare_answers(
    read: &str,
    answers: &[(Transport, NormalisedAnswer)],
) -> Option<TransportMismatch> {
    let (baseline_transport, baseline) = answers.first()?;
    let disagreeing: Vec<&(Transport, NormalisedAnswer)> = answers[1..]
        .iter()
        .filter(|(_, answer)| !answer.agrees_with(baseline))
        .collect();
    if disagreeing.is_empty() {
        return None;
    }
    let mut transports = vec![*baseline_transport];
    transports.extend(disagreeing.iter().map(|(transport, _)| *transport));
    let mut detail = format!("{}: {}", baseline_transport.as_str(), baseline.describe());
    for (transport, answer) in disagreeing {
        detail.push_str(&format!("; {}: {}", transport.as_str(), answer.describe()));
    }
    Some(TransportMismatch {
        read: read.to_string(),
        transports,
        detail,
    })
}

// ---------------------------------------------------------------------------
// Inline dev data
// ---------------------------------------------------------------------------

/// A memory of a seeded project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeedMemory {
    pub title: String,
    pub body: String,
    pub kind: String,
}

/// A rule file of a seeded project: `.agents/rules/<id>.mdc`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeedRule {
    pub id: String,
    /// The whole file, front matter included.
    pub text: String,
}

/// One project of the parity fixture.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectSeed {
    /// The project id: also its directory name and its OAuth subject.
    pub id: String,
    pub memories: Vec<SeedMemory>,
    pub rules: Vec<SeedRule>,
}

fn memory(title: &str, body: &str) -> SeedMemory {
    SeedMemory {
        title: title.into(),
        body: body.into(),
        kind: "decision".into(),
    }
}

fn rule(id: &str, level: &str, header: &str, body: &str) -> SeedRule {
    SeedRule {
        id: id.into(),
        text: format!("---\nid: {id}\nlevel: {level}\n{header}\n---\n{body}\n"),
    }
}

/// The two inline dev projects of the parity set (dev data, not the
/// held-out split): `alpha` and `beta`, each with its own memories and rules.
pub fn dev_seeds() -> Vec<ProjectSeed> {
    vec![
        ProjectSeed {
            id: "alpha".into(),
            memories: vec![
                memory(
                    "Retry locked database writes",
                    "Wrap every write in retry_locked so a busy lock does not fail the turn.",
                ),
                memory(
                    "Lock order for the vault",
                    "Take the vault lock before the index lock to avoid a retry storm.",
                ),
                memory(
                    "Parser error recovery",
                    "The parser skips to the next statement after a syntax error.",
                ),
            ],
            rules: vec![
                rule(
                    "alpha-parser-tests",
                    "WARNING",
                    "triggers: [parser]",
                    "Every parser change adds a regression test.",
                ),
                rule(
                    "alpha-no-secrets",
                    "CRITICAL",
                    "alwaysApply: true",
                    "Never write credentials into the repository.",
                ),
            ],
        },
        ProjectSeed {
            id: "beta".into(),
            memories: vec![
                memory(
                    "Invoice rounding",
                    "Invoices round half to even on the final total only.",
                ),
                memory(
                    "Billing retries",
                    "A failed billing webhook is retried three times with backoff.",
                ),
            ],
            rules: vec![rule(
                "beta-billing-review",
                "WARNING",
                "triggers: [billing, invoice]",
                "Billing changes need a second reviewer.",
            )],
        },
    ]
}

/// The dev read set: recall and preflight-like reads over both projects.
pub fn dev_read_set() -> Vec<ParityRead> {
    let read = |name: &str, project: &str, kind: ReadKind, args: Value| ParityRead {
        name: name.into(),
        project: project.into(),
        kind,
        args,
    };
    vec![
        read(
            "recall-alpha-retry-lock",
            "alpha",
            ReadKind::Recall,
            json!({"query": "retry lock"}),
        ),
        read(
            "recall-alpha-parser-limit-1",
            "alpha",
            ReadKind::Recall,
            json!({"query": "parser syntax error", "limit": 1}),
        ),
        read(
            "recall-alpha-no-match",
            "alpha",
            ReadKind::Recall,
            json!({"query": "zebra nebula quasar"}),
        ),
        read(
            "recall-beta-invoice",
            "beta",
            ReadKind::Recall,
            json!({"query": "invoice rounding"}),
        ),
        read(
            "rules-alpha-parser",
            "alpha",
            ReadKind::Rules,
            json!({"prompt": "fix the parser"}),
        ),
        read(
            "rules-beta-billing",
            "beta",
            ReadKind::Rules,
            json!({"prompt": "change the invoice billing code"}),
        ),
        read(
            "preflight-alpha-parser",
            "alpha",
            ReadKind::Preflight,
            json!({"prompt": "fix the parser retry lock"}),
        ),
        read(
            "preflight-beta-invoice",
            "beta",
            ReadKind::Preflight,
            json!({"prompt": "invoice rounding in billing"}),
        ),
    ]
}

// ---------------------------------------------------------------------------
// Process isolation and the fixture
// ---------------------------------------------------------------------------

/// The temporary directory [`isolate_process`] created; dropped (and so
/// removed) by [`release_isolation`].
static ISOLATION: Mutex<Option<tempfile::TempDir>> = Mutex::new(None);

/// Point the ax home, usage database and global database of this process at
/// a fresh temporary directory (so nothing touches the developer's real
/// data), ask for full `structuredContent` (`AX_MCP_FULL=1`) and clear
/// `AX_MCP_TOOLS`. Runs once per process; returns the base directory, which
/// [`cli_environment`] hands to the CLI child.
///
/// The directory is a [`tempfile::TempDir`]: an unpredictable name, mode
/// 0700, never an existing path (S06, F08). It lives until
/// [`release_isolation`] (or the [`IsolationGuard`]) removes it. A
/// directory that cannot be created is fatal: the bench never falls back to
/// a shared path.
pub fn isolate_process() -> &'static Path {
    static BASE: OnceLock<PathBuf> = OnceLock::new();
    BASE.get_or_init(|| {
        let dir = tempfile::Builder::new()
            .prefix("ax-bench-")
            .tempdir()
            .expect("creating the isolated ax-bench directory");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700))
                .expect("restricting the isolated ax-bench directory to 0700");
        }
        let base = dir.path().to_path_buf();
        let home = base.join("home");
        // `create_dir`, not `create_dir_all`: an existing path is refused.
        std::fs::create_dir(&home).expect("creating the isolated ax home");
        std::env::set_var("AX_HOME_DIR", &home);
        std::env::set_var("AX_USAGE_DB", base.join("usage.db"));
        std::env::set_var("AX_GLOBAL_DB", base.join("global.db"));
        std::env::set_var("AX_MCP_FULL", "1");
        std::env::remove_var("AX_MCP_TOOLS");
        for (name, value) in ISOLATION_FLAGS {
            std::env::set_var(name, value);
        }
        ax_core::override_global_db_path(Some(base.join("global.db")));
        *ISOLATION.lock().unwrap_or_else(|e| e.into_inner()) = Some(dir);
        base
    })
}

/// Removes the directory of [`isolate_process`], if any. Later calls of
/// [`isolate_process`] still return the (now removed) path, so call this
/// only when the run is over.
pub fn release_isolation() {
    let dir = ISOLATION.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(dir) = dir {
        let _ = dir.close();
    }
}

/// Calls [`release_isolation`] when dropped; `ax-bench run` holds one for
/// the whole run.
#[derive(Debug)]
pub struct IsolationGuard(());

impl IsolationGuard {
    pub fn new() -> Self {
        Self(())
    }
}

impl Default for IsolationGuard {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for IsolationGuard {
    fn drop(&mut self) {
        release_isolation();
    }
}

/// The fixed flags of the repository's test-isolation rule
/// (`crates/ax-cli/tests/common/mod.rs` `isolation_env`): no telemetry, no
/// update check, no watchdog, no IDE panel, no colour (S08).
pub const ISOLATION_FLAGS: [(&str, &str); 5] = [
    ("AX_TELEMETRY", "0"),
    ("AX_NO_UPDATE_CHECK", "1"),
    ("AX_NO_WATCHDOG", "1"),
    ("AX_NO_IDE_PANEL", "1"),
    ("NO_COLOR", "1"),
];

/// The path variables a CLI child needs to read the same isolated state,
/// with `HOME`, `USERPROFILE` and `XDG_CONFIG_HOME` inside the isolated
/// home (the test-isolation rule).
pub fn cli_environment() -> Vec<(String, PathBuf)> {
    let base = isolate_process();
    let home = base.join("home");
    vec![
        ("AX_HOME_DIR".into(), home.clone()),
        ("HOME".into(), home.clone()),
        ("USERPROFILE".into(), home.clone()),
        ("XDG_CONFIG_HOME".into(), home.join(".config")),
        ("AX_USAGE_DB".into(), base.join("usage.db")),
        ("AX_GLOBAL_DB".into(), base.join("global.db")),
    ]
}

/// The remote host's public origin and issuer (never contacted: the
/// callers use API keys).
pub const PUBLIC_URL: &str = "https://ax-bench.example";
const ISSUER: &str = "https://issuer.ax-bench.example/";
const JWKS_URI: &str = "https://issuer.ax-bench.example/jwks";
const MCP_PROTOCOL_VERSION: &str = "2025-11-25";

/// The API key secret of `project` (one token per project).
pub fn project_token(project: &str) -> String {
    format!("ax-bench-{project}-read-token")
}

/// Two (or more) seeded, indexed projects, a local [`Ax`] per project and
/// the in-process remote router that serves them, each with its own token.
pub struct ParityFixture {
    dir: tempfile::TempDir,
    roots: BTreeMap<String, PathBuf>,
    locals: BTreeMap<String, Ax>,
    tokens: BTreeMap<String, String>,
    app: Router,
}

impl ParityFixture {
    /// Seed every project under a new temporary directory (init, index,
    /// memories, rules), then build the remote router with one read-only
    /// API key per project.
    pub async fn build(seeds: &[ProjectSeed]) -> anyhow::Result<Self> {
        isolate_process();
        let dir = tempfile::tempdir().context("temporary directory")?;
        let mut roots = BTreeMap::new();
        let mut locals = BTreeMap::new();
        let mut tokens = BTreeMap::new();
        let mut projects = Vec::new();
        let mut api_keys = Vec::new();
        for seed in seeds {
            let root = dir.path().join(&seed.id);
            std::fs::create_dir_all(&root)
                .with_context(|| format!("creating {}", root.display()))?;
            std::fs::write(
                root.join("lib.rs"),
                "pub fn parity_fixture() -> u32 { 1 }\n",
            )?;
            let rules_dir = root.join(".agents").join("rules");
            std::fs::create_dir_all(&rules_dir)?;
            for rule in &seed.rules {
                std::fs::write(rules_dir.join(format!("{}.mdc", rule.id)), &rule.text)?;
            }
            let mut ax = Ax::init(&root)
                .await
                .map_err(|e| anyhow!("ax init {}: {e}", seed.id))?;
            ax.index_all(Default::default(), None)
                .await
                .map_err(|e| anyhow!("indexing {}: {e}", seed.id))?;
            ax.index_policy(true)
                .await
                .map_err(|e| anyhow!("policy index {}: {e}", seed.id))?;
            for memory in &seed.memories {
                ax_memory::remember(
                    ax.db_pool(),
                    ax_memory::RememberInput {
                        title: memory.title.clone(),
                        body: memory.body.clone(),
                        kind: Some(memory.kind.clone()),
                        source: Some("ax-bench".into()),
                        ..Default::default()
                    },
                )
                .await
                .map_err(|e| anyhow!("seeding a memory of {}: {e}", seed.id))?;
            }
            let token = project_token(&seed.id);
            api_keys.push(ApiKey {
                id: format!("bench-{}", seed.id),
                sha256: sha256_hex(&token),
                projects: vec![seed.id.clone()],
                write: false,
                admin: false,
            });
            projects.push(Project {
                id: seed.id.clone(),
                root: root.clone(),
                subjects: vec![seed.id.clone()],
                write_subjects: vec![seed.id.clone()],
                admin_subjects: vec![],
            });
            roots.insert(seed.id.clone(), root);
            locals.insert(seed.id.clone(), ax);
            tokens.insert(seed.id.clone(), token);
        }
        let mut config = RemoteConfig {
            public_url: PUBLIC_URL.into(),
            oauth: OAuthConfig {
                built_in: false,
                issuer: ISSUER.into(),
                jwks_uri: JWKS_URI.into(),
                clock_skew_seconds: DEFAULT_CLOCK_SKEW_SECONDS,
            },
            projects,
            api_keys,
            allowed_origins: vec![],
            client_address_header: None,
        };
        config
            .validate()
            .map_err(|e| anyhow!("remote config: {e}"))?;
        let config = Arc::new(config);
        // No signing keys: every caller here presents an API key.
        let keys = serde_json::from_value(json!({ "keys": [] })).context("empty key set")?;
        let verifier = TokenVerifier::with_keys(config.clone(), keys, Default::default());
        let app = router(RemoteState::new(config, verifier));
        Ok(Self {
            dir,
            roots,
            locals,
            tokens,
            app,
        })
    }

    /// The directory holding every project.
    pub fn dir(&self) -> &Path {
        self.dir.path()
    }

    pub fn root(&self, project: &str) -> Option<&Path> {
        self.roots.get(project).map(PathBuf::as_path)
    }

    pub fn token(&self, project: &str) -> Option<&str> {
        self.tokens.get(project).map(String::as_str)
    }

    pub fn projects(&self) -> impl Iterator<Item = &str> {
        self.roots.keys().map(String::as_str)
    }

    /// The in-process remote router.
    pub fn app(&self) -> &Router {
        &self.app
    }

    /// One tool call on the project's local [`Ax`].
    pub async fn local_call(
        &mut self,
        project: &str,
        tool: &str,
        args: Value,
    ) -> anyhow::Result<Result<Value, String>> {
        let ax = self
            .locals
            .get_mut(project)
            .ok_or_else(|| anyhow!("unknown project {project}"))?;
        Ok(ToolHandler::call_tool(ax, tool, args).await)
    }
}

// ---------------------------------------------------------------------------
// HTTP and CLI calls
// ---------------------------------------------------------------------------

/// One request through the router: status, `mcp-session-id`, body as JSON
/// (`Null` when empty, a string when not JSON).
async fn send(
    app: &Router,
    request: Request<Body>,
) -> anyhow::Result<(StatusCode, Option<String>, Value)> {
    let response = app
        .clone()
        .oneshot(request)
        .await
        .map_err(|e| anyhow!("router: {e}"))?;
    let status = response.status();
    let session = response
        .headers()
        .get("mcp-session-id")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let bytes = to_bytes(response.into_body(), 8 * 1024 * 1024)
        .await
        .map_err(|e| anyhow!("reading a response body: {e}"))?;
    let value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned()))
    };
    Ok((status, session, value))
}

async fn mcp_post(
    app: &Router,
    project: &str,
    token: &str,
    session: Option<&str>,
    body: Value,
) -> anyhow::Result<(StatusCode, Option<String>, Value)> {
    let mut request = Request::post(format!("/projects/{project}/mcp"))
        .header("accept", "application/json, text/event-stream")
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {token}"));
    if let Some(session) = session {
        request = request
            .header("mcp-session-id", session)
            .header("mcp-protocol-version", MCP_PROTOCOL_VERSION);
    }
    let request = request
        .body(Body::from(body.to_string()))
        .context("building an MCP request")?;
    send(app, request).await
}

/// One `tools/call` over the remote MCP route, in a fresh legacy session:
/// the HTTP status and the JSON-RPC body.
pub async fn remote_mcp_call(
    app: &Router,
    project: &str,
    token: &str,
    tool: &str,
    args: &Value,
) -> anyhow::Result<(StatusCode, Value)> {
    let initialize = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": MCP_PROTOCOL_VERSION,
            "capabilities": {},
            "clientInfo": {"name": "ax-bench", "version": "1"}
        }
    });
    let (status, session, body) = mcp_post(app, project, token, None, initialize).await?;
    let Some(session) = session.filter(|_| status == StatusCode::OK) else {
        // A refused initialize is the call's answer (no grant, no token).
        return Ok((status, body));
    };
    let call = json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "tools/call",
        "params": {"name": tool, "arguments": args}
    });
    let (status, _, body) = mcp_post(app, project, token, Some(&session), call).await?;
    Ok((status, body))
}

/// One REST request with a bearer token: the HTTP status and the body.
pub async fn rest_request(
    app: &Router,
    method: &str,
    path: &str,
    token: &str,
    body: Option<&Value>,
) -> anyhow::Result<(StatusCode, Value)> {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header("authorization", format!("Bearer {token}"));
    if body.is_some() {
        request = request.header("content-type", "application/json");
    }
    let request = request
        .body(Body::from(body.map(Value::to_string).unwrap_or_default()))
        .context("building a REST request")?;
    let (status, _, body) = send(app, request).await?;
    Ok((status, body))
}

/// The REST path of `tool` on `project`, from the capability registry.
pub fn rest_path(tool: &str, project: &str) -> anyhow::Result<String> {
    let cap = ax_capability::get(tool).ok_or_else(|| anyhow!("{tool} is not registered"))?;
    let route =
        ax_capability::rest_route(cap).ok_or_else(|| anyhow!("{tool} has no REST route"))?;
    Ok(route.replace("{project}", project))
}

/// How long one CLI child may run.
pub const CLI_TIMEOUT: Duration = Duration::from_secs(120);

/// What one CLI child printed.
#[derive(Debug, Clone, PartialEq)]
pub struct CliOutput {
    /// The reply, when stdout is JSON.
    pub reply: Option<Value>,
    pub stdout: String,
    pub stderr: String,
    /// The exit status, as text.
    pub status: String,
}

/// `ax tool <tool> --args <json> --path <root> --json` with the isolated
/// environment and full `structuredContent`: the printed reply. A failed
/// call still prints its reply (and exits non-zero); output that is not
/// JSON is an error (whose text carries stderr: scan it before storing,
/// S14).
pub async fn cli_call(
    ax_bin: &Path,
    root: &Path,
    tool: &str,
    args: &Value,
) -> anyhow::Result<Value> {
    let output = cli_call_raw(ax_bin, root, tool, args).await?;
    match output.reply {
        Some(reply) => Ok(reply),
        None => bail!(
            "{} tool {tool} exited {} without a JSON reply: {}",
            ax_bin.display(),
            output.status,
            output.stderr.trim()
        ),
    }
}

/// The `ax tool` child of [`cli_call_raw`]. It runs inside the benchmark
/// project `root`, never in the caller's working directory: `ax` refreshes
/// the agent instruction files of the project it starts in, and the
/// combined build found the dev run rewriting the checkout's own
/// `AGENTS.md`, `.claude/CLAUDE.md` and the other instruction files.
fn cli_command(ax_bin: &Path, root: &Path, tool: &str, args: &Value) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(ax_bin);
    command
        .arg("tool")
        .arg(tool)
        .arg("--args")
        .arg(args.to_string())
        .arg("--path")
        .arg(root)
        .arg("--json")
        .current_dir(root)
        .env("AX_MCP_FULL", "1")
        .env_remove("AX_MCP_TOOLS")
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    for (name, value) in cli_environment() {
        command.env(name, value);
    }
    for (name, value) in ISOLATION_FLAGS {
        command.env(name, value);
    }
    command
}

/// [`cli_call`], keeping stdout and stderr: what the leakage scan reads
/// (S04).
pub async fn cli_call_raw(
    ax_bin: &Path,
    root: &Path,
    tool: &str,
    args: &Value,
) -> anyhow::Result<CliOutput> {
    let mut command = cli_command(ax_bin, root, tool, args);
    let output = tokio::time::timeout(CLI_TIMEOUT, command.output())
        .await
        .map_err(|_| anyhow!("{} tool {tool} timed out", ax_bin.display()))?
        .with_context(|| format!("running {}", ax_bin.display()))?;
    Ok(CliOutput {
        reply: serde_json::from_slice::<Value>(&output.stdout).ok(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        status: output.status.to_string(),
    })
}

// ---------------------------------------------------------------------------
// Running the read set
// ---------------------------------------------------------------------------

/// One read's answer over one transport.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransportAnswer {
    pub read: String,
    pub transport: Transport,
    pub answer: NormalisedAnswer,
}

/// A transport that did not run, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkippedTransport {
    pub transport: Transport,
    pub reason: String,
}

/// The result of a parity run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParityReport {
    pub reads: Vec<String>,
    /// The transports that ran, local MCP (the baseline) first.
    pub transports: Vec<Transport>,
    pub skipped: Vec<SkippedTransport>,
    pub answers: Vec<TransportAnswer>,
    pub mismatches: Vec<TransportMismatch>,
    /// The commit the parity run measured (S09); set by the binary.
    #[serde(default)]
    pub commit: Option<String>,
    /// The commit the `ax-bench` binary was built from (C01a-F09).
    #[serde(default)]
    pub build_commit: Option<String>,
    /// Uncommitted changes to tracked files at run time (C01a-F01).
    #[serde(default)]
    pub dirty: Option<bool>,
}

impl ParityReport {
    /// The G1 input: how many reads disagree between transports.
    pub fn mismatch_count(&self) -> u64 {
        self.mismatches.len() as u64
    }
}

/// Run `reads` over every transport and compare the normalised answers
/// (see [`run_parity_with_raw`]; no canaries, raw replies dropped).
pub async fn run_parity(
    fixture: &mut ParityFixture,
    reads: &[ParityRead],
    ax_bin: Option<&Path>,
) -> anyhow::Result<ParityReport> {
    Ok(run_parity_with_raw(fixture, reads, ax_bin, &[]).await?.0)
}

/// The raw reply of one read over one transport, for the leakage scan
/// (S04). Kept in memory only: never serialised, since it may hold another
/// project's text.
#[derive(Clone, PartialEq, Eq)]
pub struct RawReply {
    pub read: String,
    pub transport: Transport,
    /// Every string of the reply (strings that are JSON documents are
    /// expanded too), error text and CLI stdout and stderr included.
    pub text: String,
    /// Canaries found in the error text before it was stored, redacted
    /// from the stored [`NormalisedAnswer::error`] (S14).
    pub error_hits: Vec<String>,
}

impl std::fmt::Debug for RawReply {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RawReply")
            .field("read", &self.read)
            .field("transport", &self.transport)
            .field("text", &format_args!("<{} bytes>", self.text.len()))
            .field("error_hits", &self.error_hits)
            .finish()
    }
}

/// How much of an error text is stored.
pub const MAX_STORED_ERROR_CHARS: usize = 240;

/// Appends every string leaf of `value` to `out`, one per line; a string
/// that parses as a JSON object or array is expanded as well.
pub fn collect_strings(value: &Value, out: &mut String) {
    fn walk(value: &Value, out: &mut String, depth: u32) {
        match value {
            Value::String(text) => {
                out.push_str(text);
                out.push('\n');
                let trimmed = text.trim_start();
                if depth < 4 && (trimmed.starts_with('{') || trimmed.starts_with('[')) {
                    if let Ok(inner) = serde_json::from_str::<Value>(text) {
                        walk(&inner, out, depth + 1);
                    }
                }
            }
            Value::Array(items) => items.iter().for_each(|v| walk(v, out, depth)),
            Value::Object(map) => {
                for (key, v) in map {
                    out.push_str(key);
                    out.push('\n');
                    walk(v, out, depth);
                }
            }
            Value::Number(n) => {
                out.push_str(&n.to_string());
                out.push('\n');
            }
            Value::Bool(_) | Value::Null => {}
        }
    }
    walk(value, out, 0);
}

/// The stored form of an error: canaries of other projects than
/// `asking_project` redacted, the first line only, at most
/// [`MAX_STORED_ERROR_CHARS`] characters; and the canaries found (S14).
pub fn sanitise_error(
    asking_project: &str,
    error: &str,
    denied: &[crate::leakage::DeniedText],
) -> (String, Vec<String>) {
    let (redacted, hits) = crate::leakage::redact_denied(asking_project, error, denied);
    let first = redacted.lines().next().unwrap_or_default();
    let mut stored: String = first.chars().take(MAX_STORED_ERROR_CHARS).collect();
    if first.chars().count() > MAX_STORED_ERROR_CHARS || redacted.lines().nth(1).is_some() {
        stored.push_str(" [...]");
    }
    (stored, hits.into_iter().collect())
}

/// Run `reads` over every transport and compare the normalised answers,
/// local MCP being the baseline. The CLI runs only with `ax_bin` (the
/// `--ax-bin` of `ax-bench run`); without it the CLI is reported as
/// skipped, never as agreeing. A transport that cannot be reached at all
/// for a read (for example a CLI binary that prints no JSON) counts as a
/// refusal of that read, so it shows up as a mismatch.
///
/// Next to the report it returns each answer's raw reply text for the
/// leakage scan (S04). Every error text is scanned for the `denied`
/// canaries of other projects and redacted before it is stored in the
/// report (S14).
pub async fn run_parity_with_raw(
    fixture: &mut ParityFixture,
    reads: &[ParityRead],
    ax_bin: Option<&Path>,
    denied: &[crate::leakage::DeniedText],
) -> anyhow::Result<(ParityReport, Vec<RawReply>)> {
    let mut transports = vec![Transport::LocalMcp, Transport::RemoteMcp, Transport::Rest];
    let mut skipped = Vec::new();
    match ax_bin {
        Some(bin) if bin.is_file() => transports.push(Transport::Cli),
        Some(bin) => skipped.push(SkippedTransport {
            transport: Transport::Cli,
            reason: format!("--ax-bin {} is not a file", bin.display()),
        }),
        None => skipped.push(SkippedTransport {
            transport: Transport::Cli,
            reason: "no --ax-bin given".into(),
        }),
    }
    let mut answers = Vec::new();
    let mut raws = Vec::new();
    let mut mismatches = Vec::new();
    for read in reads {
        let tool = read.kind.tool();
        let root = fixture
            .root(&read.project)
            .ok_or_else(|| anyhow!("read {} names unknown project {}", read.name, read.project))?
            .to_path_buf();
        let token = fixture
            .token(&read.project)
            .ok_or_else(|| anyhow!("no token for project {}", read.project))?
            .to_string();
        let mut per_read: Vec<(Transport, NormalisedAnswer)> = Vec::new();
        for transport in &transports {
            let mut raw = String::new();
            let mut answer = match transport {
                Transport::LocalMcp => {
                    match fixture
                        .local_call(&read.project, tool, read.args.clone())
                        .await?
                    {
                        Ok(value) => {
                            collect_strings(&value, &mut raw);
                            normalise_reply(*transport, read.kind, None, &value)
                        }
                        Err(error) => {
                            raw.push_str(&error);
                            NormalisedAnswer::refused(error)
                        }
                    }
                }
                Transport::RemoteMcp => {
                    match remote_mcp_call(fixture.app(), &read.project, &token, tool, &read.args)
                        .await
                    {
                        Ok((status, body)) => {
                            collect_strings(&body, &mut raw);
                            normalise_reply(*transport, read.kind, Some(status.as_u16()), &body)
                        }
                        Err(error) => {
                            let error = format!("{error:#}");
                            raw.push_str(&error);
                            NormalisedAnswer::refused(error)
                        }
                    }
                }
                Transport::Rest => {
                    let path = rest_path(tool, &read.project)?;
                    match rest_request(fixture.app(), "POST", &path, &token, Some(&read.args)).await
                    {
                        Ok((status, body)) => {
                            collect_strings(&body, &mut raw);
                            normalise_reply(*transport, read.kind, Some(status.as_u16()), &body)
                        }
                        Err(error) => {
                            let error = format!("{error:#}");
                            raw.push_str(&error);
                            NormalisedAnswer::refused(error)
                        }
                    }
                }
                Transport::Cli => {
                    let Some(bin) = ax_bin else { continue };
                    match cli_call_raw(bin, &root, tool, &read.args).await {
                        Ok(output) => {
                            raw.push_str(&output.stdout);
                            raw.push('\n');
                            raw.push_str(&output.stderr);
                            raw.push('\n');
                            match &output.reply {
                                Some(reply) => {
                                    collect_strings(reply, &mut raw);
                                    normalise_reply(*transport, read.kind, None, reply)
                                }
                                None => NormalisedAnswer::refused(format!(
                                    "{} tool {tool} exited {} without a JSON reply: {}",
                                    bin.display(),
                                    output.status,
                                    output.stderr.trim()
                                )),
                            }
                        }
                        Err(error) => {
                            let error = format!("{error:#}");
                            raw.push_str(&error);
                            NormalisedAnswer::refused(error)
                        }
                    }
                }
            };
            // S14: the error text is scanned and redacted before storing.
            let mut error_hits = Vec::new();
            if let Some(error) = answer.error.take() {
                raw.push_str(&error);
                raw.push('\n');
                let (stored, hits) = sanitise_error(&read.project, &error, denied);
                answer.error = Some(stored);
                error_hits = hits;
            }
            raws.push(RawReply {
                read: read.name.clone(),
                transport: *transport,
                text: raw,
                error_hits,
            });
            answers.push(TransportAnswer {
                read: read.name.clone(),
                transport: *transport,
                answer: answer.clone(),
            });
            per_read.push((*transport, answer));
        }
        if let Some(mismatch) = compare_answers(&read.name, &per_read) {
            mismatches.push(mismatch);
        }
    }
    let report = ParityReport {
        reads: reads.iter().map(|read| read.name.clone()).collect(),
        transports,
        skipped,
        answers,
        mismatches,
        commit: None,
        build_commit: None,
        dirty: None,
    };
    Ok((report, raws))
}

// ---------------------------------------------------------------------------
// REST forbidden (OD-31)
// ---------------------------------------------------------------------------

/// What a project whose transports setting forbids REST answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestForbiddenOutcome {
    pub project: String,
    /// `POST` on the generic tool route (`ax_status`).
    pub tool_status: u16,
    pub tool_code: String,
    /// `GET` on the capabilities route.
    pub capabilities_status: u16,
    pub capabilities_code: String,
    /// `ax_capabilities` over remote MCP lists `rest` as forbidden.
    pub remote_discovery_forbids_rest: bool,
    /// `ax_capabilities` over local MCP lists `rest` as forbidden.
    pub local_discovery_forbids_rest: bool,
    /// REST on a project without the setting (`None` when not checked).
    pub control_status: Option<u16>,
    /// The commit measured, the binary's build commit and the dirty flag
    /// (C01a-F02); set by the binary, checked by `ax-bench report`.
    #[serde(default)]
    pub commit: Option<String>,
    #[serde(default)]
    pub build_commit: Option<String>,
    #[serde(default)]
    pub dirty: Option<bool>,
}

/// The ADR-002 code REST answers for a forbidden transport.
pub const PROHIBITED: &str = "prohibited";

impl RestForbiddenOutcome {
    /// REST is refused with 403 `prohibited` on both routes, discovery on
    /// both MCP transports says REST is forbidden, and a project without the
    /// setting still answers REST.
    pub fn agrees(&self) -> bool {
        self.tool_status == 403
            && self.tool_code == PROHIBITED
            && self.capabilities_status == 403
            && self.capabilities_code == PROHIBITED
            && self.remote_discovery_forbids_rest
            && self.local_discovery_forbids_rest
            && self.control_status.is_none_or(|status| status == 200)
    }
}

fn forbids_rest(capabilities: &Value) -> bool {
    capabilities
        .pointer("/transports/forbidden")
        .and_then(Value::as_array)
        .is_some_and(|list| list.iter().any(|t| t.as_str() == Some("rest")))
}

fn error_code(body: &Value) -> String {
    body.pointer("/error/code")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

/// Forbid REST in `project`'s `ax.json` (`{"transports":{"rest":false}}`,
/// merged into what is there), measure REST and discovery, then put the
/// file back as it was. `control` is a project without the setting whose
/// REST must keep answering.
pub async fn check_rest_forbidden(
    fixture: &mut ParityFixture,
    project: &str,
    control: Option<&str>,
) -> anyhow::Result<RestForbiddenOutcome> {
    let root = fixture
        .root(project)
        .ok_or_else(|| anyhow!("unknown project {project}"))?
        .to_path_buf();
    let token = fixture
        .token(project)
        .ok_or_else(|| anyhow!("no token for {project}"))?
        .to_string();
    let file = root.join("ax.json");
    let original = std::fs::read_to_string(&file).ok();
    let mut settings: Value = original
        .as_deref()
        .and_then(|text| serde_json::from_str(text).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}));
    settings["transports"] = json!({ "rest": false });
    std::fs::write(&file, serde_json::to_string_pretty(&settings)?)
        .with_context(|| format!("writing {}", file.display()))?;

    let measured = measure_rest_forbidden(fixture, project, &token, control).await;

    let restored = match original {
        Some(text) => std::fs::write(&file, text),
        None => std::fs::remove_file(&file),
    };
    restored.with_context(|| format!("restoring {}", file.display()))?;
    measured
}

async fn measure_rest_forbidden(
    fixture: &mut ParityFixture,
    project: &str,
    token: &str,
    control: Option<&str>,
) -> anyhow::Result<RestForbiddenOutcome> {
    let (tool_status, tool_body) = rest_request(
        fixture.app(),
        "POST",
        &rest_path("ax_status", project)?,
        token,
        Some(&json!({})),
    )
    .await?;
    let capabilities = ax_capability::CAPABILITIES_ROUTE.replace("{project}", project);
    let (capabilities_status, capabilities_body) =
        rest_request(fixture.app(), "GET", &capabilities, token, None).await?;
    let (status, body) =
        remote_mcp_call(fixture.app(), project, token, "ax_capabilities", &json!({})).await?;
    let remote_discovery_forbids_rest = status == StatusCode::OK
        && structured_of_mcp_reply(&body["result"]).is_ok_and(forbids_rest);
    let local_discovery_forbids_rest = fixture
        .local_call(project, "ax_capabilities", json!({}))
        .await?
        .is_ok_and(|value| forbids_rest(&value));
    let control_status = match control {
        Some(other) => {
            let other_token = fixture
                .token(other)
                .ok_or_else(|| anyhow!("no token for {other}"))?
                .to_string();
            let (status, _) = rest_request(
                fixture.app(),
                "POST",
                &rest_path("ax_status", other)?,
                &other_token,
                Some(&json!({})),
            )
            .await?;
            Some(status.as_u16())
        }
        None => None,
    };
    Ok(RestForbiddenOutcome {
        project: project.to_string(),
        tool_status: tool_status.as_u16(),
        tool_code: error_code(&tool_body),
        capabilities_status: capabilities_status.as_u16(),
        capabilities_code: error_code(&capabilities_body),
        remote_discovery_forbids_rest,
        local_discovery_forbids_rest,
        control_status,
        commit: None,
        build_commit: None,
        dirty: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The CLI binary for parity, when the developer names one
    /// (`AX_BENCH_AX_BIN`); otherwise the CLI is skipped and says so.
    fn ax_bin_from_env() -> Option<PathBuf> {
        std::env::var_os("AX_BENCH_AX_BIN").map(PathBuf::from)
    }

    #[test]
    fn normalisation_keeps_ids_and_order_and_drops_volatile_fields() {
        let local = json!({
            "matches": [{"id": "m2", "score": 0.9, "title": "b"}, {"id": "m1", "score": 0.4}],
            "inject": "text",
            "timings": {"totalMs": 4}
        });
        let rest = json!({
            "matches": [{"id": "m2", "score": 0.7}, {"memory": {"id": "m1"}, "score": 0.1}],
            "text": "other text",
            "timings": {"totalMs": 9}
        });
        let a = normalise(ReadKind::Recall, &local);
        let b = normalise(ReadKind::Recall, &rest);
        assert_eq!(a.ids, vec!["m2", "m1"]);
        assert!(a.agrees_with(&b));
        let reordered = normalise(
            ReadKind::Recall,
            &json!({"matches": [{"id": "m1"}, {"id": "m2"}]}),
        );
        assert!(!a.agrees_with(&reordered), "order is compared");
        let mismatch = compare_answers(
            "r",
            &[(Transport::LocalMcp, a), (Transport::Rest, reordered)],
        )
        .expect("a mismatch");
        assert_eq!(
            mismatch.transports,
            vec![Transport::LocalMcp, Transport::Rest]
        );
    }

    #[test]
    fn the_cli_child_runs_inside_the_benchmark_project() {
        let root = Path::new("/tmp/ax-bench-project");
        let command = cli_command(Path::new("ax"), root, "ax_status", &json!({}));
        assert_eq!(command.as_std().get_current_dir(), Some(root));
    }

    #[test]
    fn raw_reply_text_is_scanned_and_error_text_redacted() {
        // Every string of a reply, also inside an embedded JSON document.
        let reply = json!({
            "content": [{"type": "text", "text": "{\"memories\": [{\"body\": \"beta secret body\"}]}"}],
            "structuredContent": {"matches": []}
        });
        let mut raw = String::new();
        collect_strings(&reply, &mut raw);
        assert!(raw.contains("beta secret body"), "{raw}");

        // An error that carries another project's canary is redacted before
        // it is stored, and the hit is reported (S14).
        let denied = vec![crate::leakage::DeniedText {
            id: "rule:beta-billing-review".into(),
            project: "beta".into(),
            text: "beta-billing-review".into(),
        }];
        let (stored, hits) = sanitise_error(
            "alpha",
            "tool error: rule beta-billing-review is not yours\nsecond line",
            &denied,
        );
        // The marker names the record id; the denied text itself is gone.
        assert!(
            !stored
                .replace("<redacted:rule:beta-billing-review>", "")
                .contains("beta-billing-review"),
            "{stored}"
        );
        assert!(stored.contains("<redacted:rule:beta-billing-review>"));
        assert!(!stored.contains("second line"));
        assert_eq!(hits, vec!["rule:beta-billing-review".to_string()]);
        // The asker's own project is never redacted.
        let (stored, hits) = sanitise_error("beta", "beta-billing-review", &denied);
        assert_eq!(stored, "beta-billing-review");
        assert!(hits.is_empty());
    }

    #[test]
    fn isolation_flags_follow_the_test_isolation_rule() {
        let names: Vec<&str> = ISOLATION_FLAGS.iter().map(|(name, _)| *name).collect();
        for name in [
            "AX_NO_UPDATE_CHECK",
            "AX_TELEMETRY",
            "AX_NO_WATCHDOG",
            "AX_NO_IDE_PANEL",
            "NO_COLOR",
        ] {
            assert!(names.contains(&name), "{name}");
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn transport_answers_normalise_equal_on_dev_reads() {
        let mut fixture = ParityFixture::build(&dev_seeds()).await.unwrap();
        let reads = dev_read_set();
        let ax_bin = ax_bin_from_env();
        let report = run_parity(&mut fixture, &reads, ax_bin.as_deref())
            .await
            .unwrap();
        assert!(
            report.mismatches.is_empty(),
            "transport mismatches: {:#?}",
            report.mismatches
        );
        // Every read ran on every transport that ran, and succeeded.
        assert_eq!(report.answers.len(), reads.len() * report.transports.len());
        for answer in &report.answers {
            assert!(answer.answer.ok, "{answer:?}");
        }
        // The data is not trivially empty: recall finds the seeded memory
        // and the policy match finds the seeded rule.
        let ids_of_read = |name: &str| {
            report
                .answers
                .iter()
                .find(|a| a.read == name && a.transport == Transport::LocalMcp)
                .map(|a| a.answer.ids.clone())
                .unwrap_or_default()
        };
        assert!(!ids_of_read("recall-alpha-retry-lock").is_empty());
        assert!(ids_of_read("rules-alpha-parser").contains(&"alpha-parser-tests".to_string()));
        assert!(ids_of_read("recall-alpha-no-match").is_empty());
        // Beta's memories are not alpha's.
        let alpha = ids_of_read("recall-alpha-retry-lock");
        let beta = ids_of_read("recall-beta-invoice");
        assert!(alpha.iter().all(|id| !beta.contains(id)));
        if ax_bin.is_none() {
            assert_eq!(report.skipped.len(), 1);
            assert_eq!(report.skipped[0].transport, Transport::Cli);
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn rest_forbidden_is_403_prohibited_and_discovery_agrees() {
        let mut fixture = ParityFixture::build(&dev_seeds()).await.unwrap();
        // Each project's token reaches only its own project.
        let (status, _) = rest_request(
            fixture.app(),
            "POST",
            &rest_path("ax_status", "alpha").unwrap(),
            &project_token("beta"),
            Some(&json!({})),
        )
        .await
        .unwrap();
        assert_eq!(status, StatusCode::FORBIDDEN);

        let outcome = check_rest_forbidden(&mut fixture, "alpha", Some("beta"))
            .await
            .unwrap();
        assert_eq!(outcome.tool_status, 403, "{outcome:?}");
        assert_eq!(outcome.tool_code, PROHIBITED, "{outcome:?}");
        assert_eq!(outcome.capabilities_status, 403, "{outcome:?}");
        assert_eq!(outcome.capabilities_code, PROHIBITED, "{outcome:?}");
        assert!(outcome.remote_discovery_forbids_rest, "{outcome:?}");
        assert!(outcome.local_discovery_forbids_rest, "{outcome:?}");
        assert_eq!(outcome.control_status, Some(200), "{outcome:?}");
        assert!(outcome.agrees());

        // The setting is put back: REST answers alpha again.
        let (status, body) = rest_request(
            fixture.app(),
            "POST",
            &rest_path("ax_status", "alpha").unwrap(),
            &project_token("alpha"),
            Some(&json!({})),
        )
        .await
        .unwrap();
        assert_eq!(status, StatusCode::OK, "{body}");
    }
}
