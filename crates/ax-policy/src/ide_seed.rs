//! IDE-specific bootstrap — written on `ax init` into each agent's native
//! instructions surface. Team policy stays in `.agents/` (MCP); only the
//! `ax_preflight` entry point is seeded into IDE rules/instructions files.

use std::path::{Path, PathBuf};

use crate::seed::{InstructionCheck, SyncResult};

/// Key sentence every seeded ax bootstrap and the MCP server instructions share.
pub const CONVERSATION_CACHE_SENTENCE: &str =
    "A repeated graph call in this conversation returns a short `[ax cache hit]` reference";

pub const WORKING_CONTEXT_SENTENCE: &str =
    "Record a durable fact, file, symbol, decision, or open question with `ax_session`";

pub const SESSION_ID_SENTENCE: &str =
    "Pass the `session` id from `<ax_chat>` to every ax call in this chat";

/// How an agent reaches a tool that its client does not list. Every seeded
/// surface that tells an agent to call such a tool carries it.
pub const ANY_TOOL_SENTENCE: &str =
    "A tool that is not in your tool list still runs: through `ax_tool` (`name`, `arguments`)";

/// The memory procedure as a literal, so the instruction blocks below can
/// embed it with `concat!` instead of repeating the text.
macro_rules! memory_procedure {
    () => {
        "Working notes for this chat stay in `ax_session` / `ax session`. They do not go into the vault. A durable decision, fix, or convention is `ax_remember` / `ax remember` with a trigger name (`triggers` / `--trigger`). Before re-deriving, fetch that name with `ax_recall` `cue` / `ax recall --cue`. If the user names a trigger, that fetch comes before explore. Free-text recall is the fallback. Questions about old graph changes, logs, or past turns use `depth=archive` on `ax_recall` / `ax recall` and on `ax_history` / `ax history`. Preflight will not contain those hits. A candidate long-term memory is confirmed with `ax_remember` `action=confirm` / `ax remember --confirm`. The old engram stays."
    };
}

/// The memory procedure every MCP bootstrap surface teaches, verbatim.
pub const MEMORY_PROCEDURE_SENTENCE: &str = memory_procedure!();

/// The fallback when neither MCP nor the CLI works: write offline events
/// (AX Resilient Memory, `crates/ax-offline`). Self-contained, so an agent
/// can follow it without reaching ax.
macro_rules! offline_procedure {
    () => {
        r#"**No MCP and no CLI:** If neither the ax MCP tools nor the `ax` command work, keep the work as offline events instead of losing it. Read `.ax/offline/protocol.md` when it exists. Take `project_id` from `.ax/offline/manifest.json` (use `offline:unresolved-project` when it is missing or null). For each decision, lesson, plan step, test result you actually ran, or session note, create `.ax/offline/pending/<uuid>.json` with `"protocol": "ax.offline"`, `"schema_version": 1`, `"event_id": "<uuid>"`, `"event_type"` (for example `decision.recorded`), `"publication": "marker"`, `project_id`, `"stream_id": "offline:<agent>-<random>"`, `"sequence"` counting from 0, `"source": {"agent": "<agent>"}` and `payload` (`body` for a decision), then create `.ax/offline/pending/<uuid>.ready.json` with `{"protocol": "ax.offline.ready", "schema_version": 1, "event_id": "<uuid>"}`. Reuse the session, turn, spec, plan and step ids you have; prefix an id you invent with `offline:`. Never put credentials in an event and never edit a published one. Report `AX: OFFLINE` once; if the folder cannot be written, report `AX: UNPERSISTED`. A policy or authorization refusal is `AX: BLOCKED` and never a reason to fall back. ax imports each event once when it runs again."#
    };
}

/// The offline procedure every bootstrap surface teaches, verbatim.
pub const OFFLINE_PROCEDURE_SENTENCE: &str = offline_procedure!();

const MISSING_OFFLINE_PROCEDURE: &str = "missing offline procedure";

const MISSING_MEMORY_PROCEDURE: &str = "missing memory procedure";

const AX_SECTION_START: &str = "<!-- AX_START -->";
const AX_SECTION_END: &str = "<!-- AX_END -->";

const CURSOR_RULE_FILE: &str = "ax.mdc";
const MCP_CALLMCP_SHAPE_FILE: &str = "mcp-callmcp-shape.mdc";
const LEGACY_CURSOR_RULE_FILE: &str = "ax-agent-workflow.mdc";
const CURSOR_RULE_BODY: &str = include_str!("../templates/ide/cursor/ax.mdc");
const MCP_CALLMCP_SHAPE_BODY: &str = include_str!("../templates/ide/cursor/mcp-callmcp-shape.mdc");
const CLAUDE_RULE_FILE: &str = "ax.md";
const CLAUDE_RULE_BODY: &str = include_str!("../templates/ide/claude/ax.md");
const CONTINUE_RULE_FILE: &str = "ax.md";
const CONTINUE_RULE_BODY: &str = include_str!("../templates/ide/continue/ax.md");
const CONTINUE_MCP_FILE: &str = "ax.json";
const CONTINUE_MCP_BODY: &str = include_str!("../templates/ide/continue/mcp-ax.json");
const CLINE_RULE_BODY: &str = include_str!("../templates/ide/cline/clinerules.md");

const CLAUDE_INSTRUCTIONS_BLOCK: &str = concat!(
    r#"<!-- AX_START -->
## ax

Call `ax_preflight` exactly once per turn **before all other work** whenever the ax MCP server is available. Full workflow: see `.claude/rules/ax.md`.

**Memory:** "#,
    memory_procedure!(),
    r#"

**Capture:** At the end of a turn, store what matters in the right layer (skill `capture`): a decision, fix, lesson or convention → `ax_remember` with a trigger name; durable topic knowledge or a user preference → a project note (`ax_project_memory` / `ax notes`); a phase outcome ("did X, result Y, next Z") → a dated line appended to the topic note; a plan or report → `ax_artifact` (versioned). Never store trivia or secrets. Preflight's `earlier_work` section shows what earlier turns did on the prompt's topic.

**Topic notes (automatic):** After every turn ax itself adds durable lines to the topic notes in `.ax/memory/` (per person, outside git): a directive the user stated, approved specs and rules, and vault decisions with a trigger, each line with its source (session and turn, spec revision, rule id, memory). Add topic knowledge yourself with `ax_remember` `topic` (CLI `ax remember --topic <topic>`) or the skill `capture`. Never a line without a source, never from a draft, never a secret.

**Directive capture:** When the user states a durable rule — `je moet`, `altijd`, `nooit`, `voortaan`, `always`, `never`, `you must`, `@rule` — persist it. `ax_preflight` returns `directiveDetected` + a ready `captureProposal`; ask the questions it lists, then call `ax_policy_capture(action="save", rule)` (or CLI `ax policy capture --yes` after confirm) after the user confirms. This works even if the project has no policy yet (the first save bootstraps it). Never silently ignore such a directive.

**Spec:** The approved spec is the agreement. Store a finished plan as a draft and do not treat capture as approval. Do not rewrite an approved spec because code drifted; record a draft and wait for review. A bound turn receives the spec id, approved revision, and hash from preflight. After implementation, check the spec again before calling the work done.

**Capability discovery:** ax is actively developed. Do not rely on cached knowledge of ax features — `ax_preflight` returns the latest capabilities, rules, and skills each call. Use any new tools or rules it returns.

**Version freshness:** Call `ax_status` at session start. If the index is stale or a newer version exists, warn the user and suggest `ax upgrade` or re-index.

**CLI-only / MCP unavailable:** Prefer MCP when connected. When MCP is unavailable or the project is CLI-only, use CLI equivalents — do not skip the workflow: `ax preflight` (or `ax turn begin`), `ax explore` / `ax query` / `ax node`, `ax policy guard <path>`, `ax policy capture` / `ax policy skill`, `ax session` / `ax turn`, `ax sync`, `ax remember --trigger` / `ax recall --cue` / `ax history --depth archive` / `ax remember --confirm`. See `.agents/skills/ax-cli/SKILL.md` when present. Any MCP tool is `ax tool <name> --args '<json>'` (`ax tool --list`). Every CLI call joins a registered session (its id is in `<ax_chat session=…>`), so logging, sessions and turns fill as they do over MCP; keep one chat in one session with `--session <id>` or `AX_SESSION=<id>`, `ax preflight` also closes the previous turn, writing its memory, and opens the next; `ax turn finish --outcome-stdin` adds the outcome.

**Answer model:** when preflight returns `<ax_model_pending job=...>` (no rules yet), ax's local answer model needs longer. Tell the user in one line that ax is still searching and they can say skip, keep your turn, and call `ax_preflight {"modelJob":"<job>","choice":"wait"}` again while it says still running (up to 7 s per call), or `"choice":"skip"` when the user says skip. `modelWaitMs` (0-7000) sets the quick wait.

MCP unreachable is a transport problem, not a degradation: report `ax MCP unreachable: [error]` once, state `Mode: CLI`, and continue with the CLI equivalents at full functionality. State `Mode: DEGRADED` only when a required ax capability fails through both MCP and CLI (the `ax` executable cannot be found, or the CLI command itself errors); `ax doctor --capabilities` shows which. No `ax_*` tools in this chat at all (none loaded or deferred, for example a workspaceless chat or a host that does not load the ax server) is the same case: state `Mode: CLI` and use the `ax` CLI, starting with `ax preflight --path <project> --prompt-stdin`.

"#,
    offline_procedure!(),
    r#"
<!-- AX_END -->"#
);

const AGENTS_INSTRUCTIONS_BLOCK: &str = concat!(
    r#"<!-- AX_START -->
## ax

Call `ax_preflight` exactly once per turn **before all other work** whenever the `user-ax` MCP server is available. Team policy arrives via MCP inject — do not Read `.agents/` or `.ax/policy/` files when ax MCP tools are available.

**Git-shared team files:** `.agents/rules/` and `.agents/skills/` (each skill is a directory with `SKILL.md`). Do not load `.ax/policy-private/` or `.ax/policy-inactive/`.

**Inject fallback:** If preflight lacks `<ax_policy>` (empty inject/rules), call `ax_skill("startup")` once.

**Explore before Grep/Read:** For structural code questions, call `ax_explore` (or graph tools) before broad Grep/Read.

**Graph answers are source:** `ax_explore` and `ax_node` return numbered source from the index; treat it as already read. `ax_node` returns a symbol's full source plus direct callers and callees, so use it instead of Read. A snippet marked truncated → `ax_node` on that symbol. A reply ending in an `[ax context cache]` footer → `ax_expand` with its id. Where the graph covers the code, do not Read or Grep the file to fill the gap. Read is for files the graph does not index (config, docs, generated output) or a file right before you edit it.

**Conversation cache:** A repeated graph call in this conversation returns a short `[ax cache hit]` reference; the answer is already in your context, or `ax_expand` with its id returns it. Read `<ax_session_context>` in preflight before searching again; pass `fresh: true` to force a new query.

**Working context:** Record a durable fact, file, symbol, decision, or open question with `ax_session` (actions `add`, `update`, `compact`, `clear`, `fork`, `handoff`). Preflight shows `<ax_working_context>`; pass its hash as `known_context` and an unchanged snapshot comes back as one line. Pass the `session` id from `<ax_chat>` to every ax call in this chat; a preflight without it starts a new chat. A changed index marks it stale; `compact` confirms the notes against the current index. fork copies these notes to a new session. handoff starts a new session from the note you send. The old session stays readable, and the graph cache is not copied. `ax_durable` stores this chat's transcript, documents, and checkpointed tasks.

**Memory:** "#,
    memory_procedure!(),
    r#"

**Capture:** At the end of a turn, store what matters in the right layer (skill `capture`): a decision, fix, lesson or convention → `ax_remember` with a trigger name; durable topic knowledge or a user preference → a project note (`ax_project_memory` / `ax notes`); a phase outcome ("did X, result Y, next Z") → a dated line appended to the topic note; a plan or report → `ax_artifact` (versioned). Never store trivia or secrets. Preflight's `earlier_work` section shows what earlier turns did on the prompt's topic.

**Used feedback:** On the next preflight pass `used` (CLI `ax preflight --used rule:<id>,skill:<name>`) with the rules and skills of the previous preflight the turn relied on; after the last turn of a chat send `ax turn finish --used rule:<id>,skill:<name>`. ax counts it per rule and skill (`ax policy stats`).

**Topic notes (automatic):** After every turn ax itself adds durable lines to the topic notes in `.ax/memory/` (per person, outside git): a directive the user stated, approved specs and rules, and vault decisions with a trigger, each line with its source (session and turn, spec revision, rule id, memory). Add topic knowledge yourself with `ax_remember` `topic` (CLI `ax remember --topic <topic>`) or the skill `capture`. Never a line without a source, never from a draft, never a secret.

**Directive capture:** When the user states a durable rule — `je moet`, `altijd`, `nooit`, `voortaan`, `always`, `never`, `you must`, `@rule` — persist it. `ax_preflight` returns `directiveDetected` + a ready `captureProposal`; ask the questions it lists, then call `ax_policy_capture(action="save", rule)` (or CLI `ax policy capture --yes` after confirm) after the user confirms. Works even if the project has no policy yet (the first save bootstraps it). Never silently ignore such a directive.

**Spec:** The approved spec is the agreement. Store a finished plan as a draft and do not treat capture as approval. Do not rewrite an approved spec because code drifted; record a draft and wait for review. A bound turn receives the spec id, approved revision, and hash from preflight. After implementation, check the spec again before calling the work done.

**Capability discovery:** ax is actively developed. Do not rely on cached knowledge of ax features — `ax_preflight` returns the latest capabilities, rules, and skills each call. Use any new tools or rules it returns.

**Version freshness:** Call `ax_status` at session start. If the index is stale or a newer version exists, warn the user and suggest `ax upgrade` or re-index.

**Tool reference:** `ax_explore`/`ax_search`/`ax_node` for code structure, `ax_impact`/`ax_callers`/`ax_callees` for change impact, `ax_affected` for test coverage, `ax_insights`/`ax_report` for whole-graph architecture, `ax_guard` before writes when CRITICAL rules exist, `ax_diagnostics` for IDE/linter correlation, `ax_policy_capture` for durable rules, `ax_context` for task context, **`ax_sync`** / **`ax_index({force:true})`** for re-index, **`ax_lsp`** for LSP status/enrich, **`ax_ship`** for quality-gate evaluate/ci, **`ax_policy_index`** to refresh rules from disk, **`ax_remember`/`ax_recall`** for memory (`triggers` / `--trigger`, `cue` / `--cue`, `depth=archive`, `action=confirm` / `--confirm`). Prefer these MCP tools over shelling out to the CLI when MCP is connected. A tool that is not in your tool list still runs: through `ax_tool` (`name`, `arguments`), or by its own name where your client allows that. `ax_tool({})` lists those tools.

**CLI-only / MCP unavailable:** Prefer MCP when connected. When MCP is unavailable or the project is CLI-only, use CLI equivalents — do not skip the workflow: `ax preflight` (or `ax turn begin`), `ax explore` / `ax query` / `ax node`, `ax policy guard <path>`, `ax policy capture` / `ax policy skill`, `ax session` / `ax turn`, `ax sync`, `ax remember --trigger` / `ax recall --cue` / `ax history --depth archive` / `ax remember --confirm`. See `.agents/skills/ax-cli/SKILL.md` when present. Any MCP tool is `ax tool <name> --args '<json>'` (`ax tool --list`). Every CLI call joins a registered session (its id is in `<ax_chat session=…>`), so logging, sessions and turns fill as they do over MCP; keep one chat in one session with `--session <id>` or `AX_SESSION=<id>`, `ax preflight` also closes the previous turn, writing its memory, and opens the next; `ax turn finish --outcome-stdin` adds the outcome.

**Answer model:** when preflight returns `<ax_model_pending job=...>` (no rules yet), ax's local answer model needs longer. Tell the user in one line that ax is still searching and they can say skip, keep your turn, and call `ax_preflight {"modelJob":"<job>","choice":"wait"}` again while it says still running (up to 7 s per call), or `"choice":"skip"` when the user says skip. `modelWaitMs` (0-7000) sets the quick wait.

Run preflight exactly once per turn. MCP unreachable is a transport problem, not a degradation: report `ax MCP unreachable: [error]` once, state `Mode: CLI`, and continue with the CLI equivalents at full functionality. State `Mode: DEGRADED` only when a required ax capability fails through both MCP and CLI (the `ax` executable cannot be found, or the CLI command itself errors); `ax doctor --capabilities` shows which. No `ax_*` tools in this chat at all (none loaded or deferred, for example a workspaceless chat or a host that does not load the ax server) is the same case: state `Mode: CLI` and use the `ax` CLI, starting with `ax preflight --path <project> --prompt-stdin`.

"#,
    offline_procedure!(),
    r#"
<!-- AX_END -->"#
);

const GEMINI_INSTRUCTIONS_BLOCK: &str = AGENTS_INSTRUCTIONS_BLOCK;
const COPILOT_INSTRUCTIONS_BLOCK: &str = AGENTS_INSTRUCTIONS_BLOCK;
const WINDSURF_INSTRUCTIONS_BLOCK: &str = AGENTS_INSTRUCTIONS_BLOCK;
const CLINE_INSTRUCTIONS_BLOCK: &str = include_str!("../templates/ide/cline/ax-block.md");

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct IdeSeedResult {
    pub created: Vec<String>,
    pub updated: Vec<String>,
    pub skipped: Vec<String>,
}

impl IdeSeedResult {
    fn record_created(&mut self, rel: impl Into<String>) {
        self.created.push(rel.into());
    }

    fn record_updated(&mut self, rel: impl Into<String>) {
        self.updated.push(rel.into());
    }

    fn record_skipped(&mut self, rel: impl Into<String>) {
        self.skipped.push(rel.into());
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UpsertAction {
    Created,
    Updated,
    Appended,
    Unchanged,
}

fn replace_or_append_marked_section(
    path: &Path,
    body: &str,
    start_marker: &str,
    end_marker: &str,
) -> std::io::Result<UpsertAction> {
    if !path.exists() {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, format!("{body}\n"))?;
        return Ok(UpsertAction::Created);
    }

    let content = std::fs::read_to_string(path)?;
    let start_idx = content.find(start_marker);
    let end_idx = content.find(end_marker);

    if let (Some(start), Some(end)) = (start_idx, end_idx) {
        if end <= start {
            return append_marked_section(path, &content, body);
        }
        let existing_block = &content[start..end + end_marker.len()];
        if existing_block == body {
            return Ok(UpsertAction::Unchanged);
        }
        let before = &content[..start];
        let after = &content[end + end_marker.len()..];
        std::fs::write(path, format!("{before}{body}{after}"))?;
        return Ok(UpsertAction::Updated);
    }

    append_marked_section(path, &content, body)
}

fn append_marked_section(path: &Path, content: &str, body: &str) -> std::io::Result<UpsertAction> {
    let trimmed = content.trim_end();
    let sep = if trimmed.is_empty() { "" } else { "\n\n" };
    std::fs::write(path, format!("{trimmed}{sep}{body}\n"))?;
    Ok(UpsertAction::Appended)
}

fn record_upsert(result: &mut IdeSeedResult, rel: &str, action: UpsertAction) {
    match action {
        UpsertAction::Created => result.record_created(rel),
        UpsertAction::Updated | UpsertAction::Appended => result.record_updated(rel),
        UpsertAction::Unchanged => result.record_skipped(rel),
    }
}

fn cursor_rules_dir(project_root: &Path) -> PathBuf {
    project_root.join(".cursor").join("rules")
}

fn cursor_rule_path(project_root: &Path) -> PathBuf {
    cursor_rules_dir(project_root).join(CURSOR_RULE_FILE)
}

fn legacy_cursor_rule_path(project_root: &Path) -> PathBuf {
    cursor_rules_dir(project_root).join(LEGACY_CURSOR_RULE_FILE)
}

fn bootstrap_already_present(cursor_rules: &Path) -> bool {
    bootstrap_already_present_ext(cursor_rules, "mdc")
}

fn bootstrap_already_present_ext(rules_dir: &Path, ext: &str) -> bool {
    let Ok(entries) = std::fs::read_dir(rules_dir) else {
        return false;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some(ext) {
            continue;
        }
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        if stem == "ax" || stem == "ax-agent-workflow" || stem == "mcp-callmcp-shape" {
            continue;
        }
        let content = std::fs::read_to_string(&path).unwrap_or_default();
        if crate::seed::verify_content(&content).is_empty() {
            return true;
        }
    }
    false
}

fn remove_legacy_cursor_rule(project_root: &Path, result: &mut IdeSeedResult) {
    let legacy = legacy_cursor_rule_path(project_root);
    if legacy.exists() {
        let _ = std::fs::remove_file(&legacy);
        result.record_updated(format!(
            ".cursor/rules/{LEGACY_CURSOR_RULE_FILE} (removed — replaced by {CURSOR_RULE_FILE})"
        ));
    }
}

fn cursor_bootstrap_stale(content: &str) -> bool {
    bootstrap_stale(content, CURSOR_RULE_BODY)
}

fn mcp_callmcp_shape_rule_path(project_root: &Path) -> PathBuf {
    cursor_rules_dir(project_root).join(MCP_CALLMCP_SHAPE_FILE)
}

fn mcp_callmcp_shape_stale(content: &str) -> bool {
    differs_from_template(content, MCP_CALLMCP_SHAPE_BODY)
}

fn continue_rules_dir(project_root: &Path) -> PathBuf {
    project_root.join(".continue").join("rules")
}

fn continue_rule_path(project_root: &Path) -> PathBuf {
    continue_rules_dir(project_root).join(CONTINUE_RULE_FILE)
}

fn continue_mcp_dir(project_root: &Path) -> PathBuf {
    project_root.join(".continue").join("mcpServers")
}

fn continue_mcp_path(project_root: &Path) -> PathBuf {
    continue_mcp_dir(project_root).join(CONTINUE_MCP_FILE)
}

fn continue_bootstrap_stale(content: &str) -> bool {
    bootstrap_stale(content, CONTINUE_RULE_BODY)
}

/// A bootstrap rule is stale when it fails the bootstrap checks or differs
/// from its template.
fn bootstrap_stale(content: &str, body: &str) -> bool {
    !crate::seed::verify_content(content).is_empty() || differs_from_template(content, body)
}

fn differs_from_template(content: &str, body: &str) -> bool {
    content.trim() != body.trim()
}

/// What happens to a seeded file that exists and is stale.
#[derive(Clone, Copy, PartialEq, Eq)]
enum OnDrift {
    /// ax owns the whole file: rewrite it from the template.
    Refresh,
    /// The user may adapt the file (for example the Continue MCP command
    /// path): keep it, and rewrite it only with `force`.
    KeepUnlessForced,
}

/// One file that ax seeds as a whole (not a marked block in a shared file).
struct DedicatedFile {
    path: PathBuf,
    rel: String,
    body: &'static str,
    stale: fn(&str, &str) -> bool,
    on_drift: OnDrift,
    /// `(folder, extension)`: do not create the file when another file of
    /// that type in the folder already carries the ax bootstrap.
    present_elsewhere: Option<(&'static str, &'static str)>,
}

/// Create a missing dedicated file (unless the user removed it on purpose or
/// another file already carries the bootstrap) and refresh a stale one per
/// its [`OnDrift`] policy.
fn write_if_missing_or_stale(
    project_root: &Path,
    file: &DedicatedFile,
    result: &mut IdeSeedResult,
    force: bool,
) -> std::io::Result<()> {
    let rel = file.rel.as_str();
    if file.path.exists() {
        let content = std::fs::read_to_string(&file.path)?;
        if !(file.stale)(&content, file.body) {
            result.record_skipped(rel);
            return Ok(());
        }
        if file.on_drift == OnDrift::KeepUnlessForced && !force {
            result.record_skipped(format!("{rel} (edited; kept, use --force to replace)"));
            return Ok(());
        }
        std::fs::write(&file.path, file.body.as_bytes())?;
        result.record_updated(rel);
        return Ok(());
    }
    if let Some((folder, ext)) = file.present_elsewhere {
        if bootstrap_already_present_ext(&project_root.join(folder), ext) {
            result.record_skipped(format!(
                "{rel} (another {folder}/*.{ext} already contains ax_preflight bootstrap)"
            ));
            return Ok(());
        }
    }
    if ide_removed(project_root, rel, force)? {
        result.record_skipped(rel);
        return Ok(());
    }
    if let Some(parent) = file.path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&file.path, file.body.as_bytes())?;
    note_ide(project_root, rel, force)?;
    result.record_created(rel);
    Ok(())
}

/// Every dedicated file, in seeding order.
fn dedicated_files(project_root: &Path) -> Vec<DedicatedFile> {
    vec![
        DedicatedFile {
            path: cursor_rule_path(project_root),
            rel: format!(".cursor/rules/{CURSOR_RULE_FILE}"),
            body: CURSOR_RULE_BODY,
            stale: bootstrap_stale,
            on_drift: OnDrift::Refresh,
            present_elsewhere: Some((".cursor/rules", "mdc")),
        },
        DedicatedFile {
            path: mcp_callmcp_shape_rule_path(project_root),
            rel: format!(".cursor/rules/{MCP_CALLMCP_SHAPE_FILE}"),
            body: MCP_CALLMCP_SHAPE_BODY,
            stale: differs_from_template,
            on_drift: OnDrift::Refresh,
            present_elsewhere: None,
        },
        DedicatedFile {
            path: continue_rule_path(project_root),
            rel: format!(".continue/rules/{CONTINUE_RULE_FILE}"),
            body: CONTINUE_RULE_BODY,
            stale: bootstrap_stale,
            on_drift: OnDrift::Refresh,
            present_elsewhere: Some((".continue/rules", "md")),
        },
        // Project-scoped Continue MCP server so teammates on Continue pick up
        // ax without a global install.
        DedicatedFile {
            path: continue_mcp_path(project_root),
            rel: format!(".continue/mcpServers/{CONTINUE_MCP_FILE}"),
            body: CONTINUE_MCP_BODY,
            stale: differs_from_template,
            on_drift: OnDrift::KeepUnlessForced,
            present_elsewhere: None,
        },
        DedicatedFile {
            path: claude_rule_path(project_root),
            rel: format!(".claude/rules/{CLAUDE_RULE_FILE}"),
            body: CLAUDE_RULE_BODY,
            stale: bootstrap_stale,
            on_drift: OnDrift::Refresh,
            present_elsewhere: None,
        },
    ]
}

fn claude_rule_path(project_root: &Path) -> PathBuf {
    project_root
        .join(".claude")
        .join("rules")
        .join(CLAUDE_RULE_FILE)
}

fn seed_claude_bootstrap(
    project_root: &Path,
    result: &mut IdeSeedResult,
    force: bool,
) -> std::io::Result<()> {
    seed_marked_file(
        project_root,
        &project_root.join(".claude").join("CLAUDE.md"),
        ".claude/CLAUDE.md",
        CLAUDE_INSTRUCTIONS_BLOCK,
        result,
        force,
    )
}

fn seed_agents_bootstrap(project_root: &Path, result: &mut IdeSeedResult) -> std::io::Result<()> {
    seed_marked_file(
        project_root,
        &project_root.join("AGENTS.md"),
        "AGENTS.md",
        AGENTS_INSTRUCTIONS_BLOCK,
        result,
        false,
    )
}

fn seed_gemini_bootstrap(project_root: &Path, result: &mut IdeSeedResult) -> std::io::Result<()> {
    seed_marked_file(
        project_root,
        &project_root.join("GEMINI.md"),
        "GEMINI.md",
        GEMINI_INSTRUCTIONS_BLOCK,
        result,
        false,
    )
}

fn seed_copilot_bootstrap(project_root: &Path, result: &mut IdeSeedResult) -> std::io::Result<()> {
    seed_marked_file(
        project_root,
        &project_root.join(".github").join("copilot-instructions.md"),
        ".github/copilot-instructions.md",
        COPILOT_INSTRUCTIONS_BLOCK,
        result,
        false,
    )
}

fn seed_windsurf_bootstrap(project_root: &Path, result: &mut IdeSeedResult) -> std::io::Result<()> {
    seed_marked_file(
        project_root,
        &project_root.join(".windsurfrules"),
        ".windsurfrules",
        WINDSURF_INSTRUCTIONS_BLOCK,
        result,
        false,
    )
}

fn seed_marked_file(
    project_root: &Path,
    path: &Path,
    rel: &str,
    body: &str,
    result: &mut IdeSeedResult,
    force: bool,
) -> std::io::Result<()> {
    if !path.exists() && ide_removed(project_root, rel, force)? {
        result.record_skipped(rel);
        return Ok(());
    }
    let action = replace_or_append_marked_section(path, body, AX_SECTION_START, AX_SECTION_END)?;
    if action == UpsertAction::Created {
        note_ide(project_root, rel, force)?;
    }
    record_upsert(result, rel, action);
    Ok(())
}

/// The marked ax block inside the Cline template. Existing `.clinerules` files get
/// only this block replaced or appended, so their own text is kept.
fn cline_template_block() -> &'static str {
    CLINE_RULE_BODY
        .find(AX_SECTION_START)
        .and_then(|start| {
            CLINE_RULE_BODY[start..]
                .find(AX_SECTION_END)
                .map(|end| &CLINE_RULE_BODY[start..start + end + AX_SECTION_END.len()])
        })
        .unwrap_or(CLINE_INSTRUCTIONS_BLOCK)
}

fn seed_cline_bootstrap(
    project_root: &Path,
    result: &mut IdeSeedResult,
    force: bool,
) -> std::io::Result<()> {
    let path = project_root.join(".clinerules");
    let rel = ".clinerules";

    // Cline also supports a `.clinerules/` folder of rule files; that folder belongs
    // to the user and is never touched.
    if path.is_dir() {
        result.record_skipped(rel);
        return Ok(());
    }

    if !path.exists() {
        if ide_removed(project_root, rel, force)? {
            result.record_skipped(rel);
            return Ok(());
        }
        std::fs::write(&path, format!("{CLINE_RULE_BODY}\n"))?;
        note_ide(project_root, rel, force)?;
        record_upsert(result, rel, UpsertAction::Created);
        return Ok(());
    }

    let action = replace_or_append_marked_section(
        &path,
        cline_template_block(),
        AX_SECTION_START,
        AX_SECTION_END,
    )?;
    record_upsert(result, rel, action);
    Ok(())
}

fn prepare_ide_history(project_root: &Path) -> std::io::Result<()> {
    let items = vec![
        (
            format!(".cursor/rules/{CURSOR_RULE_FILE}"),
            cursor_rule_path(project_root).exists(),
        ),
        (
            format!(".cursor/rules/{MCP_CALLMCP_SHAPE_FILE}"),
            mcp_callmcp_shape_rule_path(project_root).exists(),
        ),
        (
            format!(".continue/rules/{CONTINUE_RULE_FILE}"),
            continue_rule_path(project_root).exists(),
        ),
        (
            format!(".continue/mcpServers/{CONTINUE_MCP_FILE}"),
            continue_mcp_path(project_root).exists(),
        ),
        (
            format!(".claude/rules/{CLAUDE_RULE_FILE}"),
            project_root
                .join(".claude")
                .join("rules")
                .join(CLAUDE_RULE_FILE)
                .exists(),
        ),
        (
            ".claude/CLAUDE.md".to_string(),
            project_root.join(".claude").join("CLAUDE.md").exists(),
        ),
        (
            "AGENTS.md".to_string(),
            project_root.join("AGENTS.md").exists(),
        ),
        (
            "GEMINI.md".to_string(),
            project_root.join("GEMINI.md").exists(),
        ),
        (
            ".github/copilot-instructions.md".to_string(),
            project_root
                .join(".github")
                .join("copilot-instructions.md")
                .exists(),
        ),
        (
            ".windsurfrules".to_string(),
            project_root.join(".windsurfrules").exists(),
        ),
        (
            ".clinerules".to_string(),
            project_root.join(".clinerules").exists(),
        ),
    ];
    // Only ax-owned evidence marks an existing install: the database, an ax-dedicated file, or
    // the ax marker block inside a shared file. A hand-written AGENTS.md (or any other shared
    // instructions file) alone says nothing about ax, so it must not turn every absent ax file
    // into an intentional removal.
    let established = project_root.join(".ax").join("ax.db").exists()
        || items.iter().any(|(rel, exists)| {
            *exists && (!is_shared_instructions_file(rel) || has_ax_block(&project_root.join(rel)))
        });
    crate::history::establish(
        &crate::history::project_history_path(project_root),
        "ide",
        &items,
        established,
    )
}

/// Instruction files that users also write without ax; ax only owns its marked block in them.
fn is_shared_instructions_file(rel: &str) -> bool {
    matches!(
        rel,
        ".claude/CLAUDE.md"
            | "AGENTS.md"
            | "GEMINI.md"
            | ".github/copilot-instructions.md"
            | ".windsurfrules"
            | ".clinerules"
    )
}

fn has_ax_block(path: &Path) -> bool {
    std::fs::read_to_string(path).is_ok_and(|content| content.contains(AX_SECTION_START))
}

fn ide_removed(project_root: &Path, rel: &str, force: bool) -> std::io::Result<bool> {
    crate::history::leave_absent(
        &crate::history::project_history_path(project_root),
        "ide",
        rel,
        force,
    )
}

fn note_ide(project_root: &Path, rel: &str, force: bool) -> std::io::Result<()> {
    crate::history::note_written(
        &crate::history::project_history_path(project_root),
        "ide",
        rel,
        force,
    )
}

/// Which IDE bootstrap files a project wants: `agents.connected` (the IDEs
/// `ax init` connected) and `agents.mode` in `ax.json`. A project from before
/// those keys wants every surface, as it always did.
struct IdeScope {
    connected: Option<Vec<String>>,
    cli: bool,
}

impl IdeScope {
    fn of(project_root: &Path) -> Self {
        IdeScope {
            connected: crate::config::read_project_connected_ides(project_root),
            cli: crate::config::read_project_agent_mode(project_root).as_deref() == Some("cli"),
        }
    }

    fn any(&self, ids: &[&str]) -> bool {
        match &self.connected {
            None => true,
            Some(list) => list.iter().any(|id| ids.contains(&id.as_str())),
        }
    }

    /// Whether the bootstrap file `rel` belongs to an IDE this project uses.
    /// MCP-only files are left out in CLI mode.
    fn wants(&self, rel: &str) -> bool {
        match rel {
            ".cursor/rules/ax.mdc" => self.any(&["cursor"]),
            r if r == format!(".cursor/rules/{MCP_CALLMCP_SHAPE_FILE}") => {
                !self.cli && self.any(&["cursor"])
            }
            ".continue/rules/ax.md" => self.any(&["continue"]),
            r if r.starts_with(".continue/mcpServers/") => !self.cli && self.any(&["continue"]),
            ".claude/rules/ax.md" | ".claude/CLAUDE.md" => self.any(&["claude"]),
            "AGENTS.md" => self.connected.as_ref().is_none_or(|l| !l.is_empty()),
            "GEMINI.md" => self.any(&["gemini", "antigravity"]),
            ".github/copilot-instructions.md" => self.any(&["vscode"]),
            ".windsurfrules" => self.any(&["windsurf"]),
            ".clinerules" => self.any(&["antigravity", "cline"]),
            _ => true,
        }
    }
}

/// Ensure IDE bootstrap files exist (create or repair on init).
///
/// Seeds **all** agent surfaces (Cursor, Continue, Claude, …) so a teammate on a
/// different IDE still gets `ax_preflight` after pack import / `ax init`.
pub fn seed_ide_agent_workflow(project_root: &Path) -> std::io::Result<IdeSeedResult> {
    seed_ide_agent_workflow_with_force(project_root, false)
}

/// Seed IDE bootstrap files. Shared instruction files (`AGENTS.md`, `.clinerules`, …) only get
/// their marked ax block replaced or appended; text outside it is kept. Files ax owns as a whole
/// (`.cursor/rules/ax.mdc`, `.continue/rules/ax.md`, `.claude/rules/ax.md`, …) are refreshed
/// from their template whenever they drift, with or without `force`. The Continue MCP config
/// (`.continue/mcpServers/ax.json`) is one users adapt, so an edited copy is kept unless
/// `force` is set. `force` also re-creates files the user deleted on purpose.
pub fn seed_ide_agent_workflow_with_force(
    project_root: &Path,
    force: bool,
) -> std::io::Result<IdeSeedResult> {
    prepare_ide_history(project_root)?;
    let scope = IdeScope::of(project_root);
    let mut result = IdeSeedResult::default();
    remove_legacy_cursor_rule(project_root, &mut result);
    for file in dedicated_files(project_root) {
        if scope.wants(&file.rel) {
            write_if_missing_or_stale(project_root, &file, &mut result, force)?;
        }
    }
    if scope.wants(".claude/CLAUDE.md") {
        seed_claude_bootstrap(project_root, &mut result, force)?;
    }
    if scope.wants("AGENTS.md") {
        seed_agents_bootstrap(project_root, &mut result)?;
    }
    if scope.wants("GEMINI.md") {
        seed_gemini_bootstrap(project_root, &mut result)?;
    }
    if scope.wants(".github/copilot-instructions.md") {
        seed_copilot_bootstrap(project_root, &mut result)?;
    }
    if scope.wants(".windsurfrules") {
        seed_windsurf_bootstrap(project_root, &mut result)?;
    }
    if scope.wants(".clinerules") {
        seed_cline_bootstrap(project_root, &mut result, force)?;
    }
    Ok(result)
}

fn verify_marked_instructions(path: &Path, expected_block: &str) -> Vec<String> {
    if !path.exists() {
        return vec!["missing".into()];
    }
    let content = std::fs::read_to_string(path).unwrap_or_default();
    let Some(start) = content.find(AX_SECTION_START) else {
        return vec!["missing AX marker block".into()];
    };
    let Some(end) = content.find(AX_SECTION_END) else {
        return vec!["missing AX marker block".into()];
    };
    if end <= start {
        return vec!["invalid AX marker block".into()];
    }
    let block = &content[start..end + AX_SECTION_END.len()];
    if block == expected_block {
        return vec![];
    }
    let mut issues = crate::seed::verify_content(block);
    issues.extend(memory_procedure_issue(block));
    issues.extend(offline_procedure_issue(block));
    issues
}

fn memory_procedure_issue(content: &str) -> Option<String> {
    (!content.contains(MEMORY_PROCEDURE_SENTENCE)).then(|| MISSING_MEMORY_PROCEDURE.into())
}

fn offline_procedure_issue(content: &str) -> Option<String> {
    (!content.contains(OFFLINE_PROCEDURE_SENTENCE)).then(|| MISSING_OFFLINE_PROCEDURE.into())
}

fn drift_issues(content: &str) -> Vec<String> {
    let mut issues = vec!["bootstrap content drifts from embedded template".to_string()];
    issues.extend(memory_procedure_issue(content));
    issues.extend(offline_procedure_issue(content));
    issues
}

fn verify_dedicated_file(path: &Path) -> Vec<String> {
    if !path.exists() {
        return vec!["missing".into()];
    }
    let content = std::fs::read_to_string(path).unwrap_or_default();
    crate::seed::verify_content(&content)
}

fn verify_cursor_bootstrap(project_root: &Path) -> InstructionCheck {
    let path = cursor_rule_path(project_root);
    let label = format!(".cursor/rules/{CURSOR_RULE_FILE}");
    let cursor_rules = cursor_rules_dir(project_root);
    if !path.exists() && bootstrap_already_present(&cursor_rules) {
        return InstructionCheck {
            label,
            path,
            ok: true,
            issues: vec![],
            optional: true,
        };
    }
    let issues = verify_dedicated_file(&path);
    if path.exists() {
        let content = std::fs::read_to_string(&path).unwrap_or_default();
        if cursor_bootstrap_stale(&content) {
            return InstructionCheck {
                label,
                path,
                ok: false,
                issues: drift_issues(&content),
                optional: false,
            };
        }
    }
    InstructionCheck {
        label,
        path,
        ok: issues.is_empty(),
        issues,
        optional: false,
    }
}

fn verify_continue_bootstrap(project_root: &Path) -> InstructionCheck {
    let path = continue_rule_path(project_root);
    let label = format!(".continue/rules/{CONTINUE_RULE_FILE}");
    let continue_rules = continue_rules_dir(project_root);
    if !path.exists() && bootstrap_already_present_ext(&continue_rules, "md") {
        return InstructionCheck {
            label,
            path,
            ok: true,
            issues: vec![],
            optional: true,
        };
    }
    let issues = verify_dedicated_file(&path);
    if path.exists() {
        let content = std::fs::read_to_string(&path).unwrap_or_default();
        if continue_bootstrap_stale(&content) {
            return InstructionCheck {
                label,
                path,
                ok: false,
                issues: drift_issues(&content),
                optional: false,
            };
        }
    }
    InstructionCheck {
        label,
        path,
        ok: issues.is_empty(),
        issues,
        optional: false,
    }
}

fn verify_continue_mcp(project_root: &Path) -> InstructionCheck {
    let path = continue_mcp_path(project_root);
    let label = format!(".continue/mcpServers/{CONTINUE_MCP_FILE}");
    if !path.exists() {
        return InstructionCheck {
            label,
            path,
            ok: false,
            issues: vec!["missing".into()],
            optional: false,
        };
    }
    // Users may adapt this file (another command path, extra args), so only
    // a missing ax serve entry counts as a problem, not a difference from the
    // template.
    let content = std::fs::read_to_string(&path).unwrap_or_default();
    if !content.contains("\"ax\"") || !content.contains("serve") || !content.contains("--mcp") {
        return InstructionCheck {
            label,
            path,
            ok: false,
            issues: vec!["missing ax MCP serve entry".into()],
            optional: false,
        };
    }
    InstructionCheck {
        label,
        path,
        ok: true,
        issues: vec![],
        optional: false,
    }
}

fn verify_claude_rule_bootstrap(project_root: &Path) -> InstructionCheck {
    let path = project_root
        .join(".claude")
        .join("rules")
        .join(CLAUDE_RULE_FILE);
    let label = format!(".claude/rules/{CLAUDE_RULE_FILE}");
    let issues = verify_dedicated_file(&path);
    if path.exists() {
        let content = std::fs::read_to_string(&path).unwrap_or_default();
        if content.trim() != CLAUDE_RULE_BODY.trim() {
            return InstructionCheck {
                label,
                path,
                ok: false,
                issues: drift_issues(&content),
                optional: false,
            };
        }
    }
    InstructionCheck {
        label,
        path,
        ok: issues.is_empty(),
        issues,
        optional: false,
    }
}

fn check_instruction(
    label: impl Into<String>,
    path: PathBuf,
    issues: Vec<String>,
    optional: bool,
) -> InstructionCheck {
    InstructionCheck {
        label: label.into(),
        path,
        ok: issues.is_empty(),
        issues,
        optional,
    }
}

fn verify_mcp_callmcp_shape_bootstrap(project_root: &Path) -> InstructionCheck {
    let path = mcp_callmcp_shape_rule_path(project_root);
    let label = format!(".cursor/rules/{MCP_CALLMCP_SHAPE_FILE}");
    if !path.exists() {
        return InstructionCheck {
            label,
            path,
            ok: false,
            issues: vec!["missing".into()],
            optional: false,
        };
    }
    let content = std::fs::read_to_string(&path).unwrap_or_default();
    if mcp_callmcp_shape_stale(&content) {
        return InstructionCheck {
            label,
            path,
            ok: false,
            issues: vec!["bootstrap content drifts from embedded template".into()],
            optional: false,
        };
    }
    InstructionCheck {
        label,
        path,
        ok: true,
        issues: vec![],
        optional: false,
    }
}

/// Verify per-IDE bootstrap instruction files (Cursor, Continue, Claude, Gemini, Copilot, Windsurf, Cline).
pub fn verify_ide_bootstrap(project_root: &Path) -> Vec<InstructionCheck> {
    let claude_md = project_root.join(".claude").join("CLAUDE.md");
    let agents_md = project_root.join("AGENTS.md");
    let gemini_md = project_root.join("GEMINI.md");
    let copilot_md = project_root.join(".github").join("copilot-instructions.md");
    let windsurf_rules = project_root.join(".windsurfrules");
    let cline_rules = project_root.join(".clinerules");

    let mut checks = vec![
        verify_cursor_bootstrap(project_root),
        verify_mcp_callmcp_shape_bootstrap(project_root),
        verify_continue_bootstrap(project_root),
        verify_continue_mcp(project_root),
        verify_claude_rule_bootstrap(project_root),
        check_instruction(
            ".claude/CLAUDE.md",
            claude_md.clone(),
            verify_marked_instructions(&claude_md, CLAUDE_INSTRUCTIONS_BLOCK),
            false,
        ),
        check_instruction(
            "AGENTS.md",
            agents_md.clone(),
            verify_marked_instructions(&agents_md, AGENTS_INSTRUCTIONS_BLOCK),
            false,
        ),
        check_instruction(
            "GEMINI.md",
            gemini_md.clone(),
            verify_marked_instructions(&gemini_md, GEMINI_INSTRUCTIONS_BLOCK),
            false,
        ),
        check_instruction(
            ".github/copilot-instructions.md",
            copilot_md.clone(),
            verify_marked_instructions(&copilot_md, COPILOT_INSTRUCTIONS_BLOCK),
            false,
        ),
        check_instruction(
            ".windsurfrules",
            windsurf_rules.clone(),
            verify_marked_instructions(&windsurf_rules, WINDSURF_INSTRUCTIONS_BLOCK),
            false,
        ),
        check_instruction(
            ".clinerules",
            cline_rules.clone(),
            verify_marked_instructions(&cline_rules, CLINE_INSTRUCTIONS_BLOCK),
            false,
        ),
    ];
    forgive_removed_ide(project_root, &mut checks);
    let scope = IdeScope::of(project_root);
    checks.retain(|check| scope.wants(&check.label));
    checks
}

fn forgive_removed_ide(project_root: &Path, checks: &mut [InstructionCheck]) {
    let history = crate::history::project_history_path(project_root);
    for check in checks {
        let missing = check.issues.iter().any(|issue| issue == "missing");
        if missing
            && crate::history::is_intentional_absence(&history, "ide", &check.label)
                .unwrap_or(false)
        {
            check.ok = true;
            check.issues.clear();
        }
    }
}

/// Verify IDE bootstrap files; with `fix`, create or repair via `seed_ide_agent_workflow`.
pub fn sync_ide_bootstrap(project_root: &Path, fix: bool) -> std::io::Result<SyncResult> {
    sync_ide_bootstrap_with_force(project_root, fix, false)
}

/// `fix` creates missing IDE bootstrap files. `force` also rewrites stale templates.
pub fn sync_ide_bootstrap_with_force(
    project_root: &Path,
    fix: bool,
    force: bool,
) -> std::io::Result<SyncResult> {
    let mut result = SyncResult::default();
    result.checks = verify_ide_bootstrap(project_root);
    result.fail_count = result
        .checks
        .iter()
        .filter(|c| !c.ok && !c.optional)
        .count();

    if fix {
        let seed = seed_ide_agent_workflow_with_force(project_root, force)?;
        result.fixed.extend(seed.created);
        result.fixed.extend(seed.updated);
        result.checks = verify_ide_bootstrap(project_root);
        result.fail_count = result
            .checks
            .iter()
            .filter(|c| !c.ok && !c.optional)
            .count();
    }

    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_connected_ides_get_bootstrap_files_and_cli_mode_gets_no_mcp_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        crate::config::write_project_agent_mode(root, "cli").unwrap();
        crate::config::write_project_connected_ides(root, &["claude".into(), "cursor".into()])
            .unwrap();
        seed_ide_agent_workflow(root).unwrap();
        for wanted in [
            ".claude/rules/ax.md",
            ".claude/CLAUDE.md",
            ".cursor/rules/ax.mdc",
            "AGENTS.md",
        ] {
            assert!(root.join(wanted).is_file(), "{wanted} missing");
        }
        for unwanted in [
            ".cursor/rules/mcp-callmcp-shape.mdc",
            ".continue/rules/ax.md",
            ".continue/mcpServers/ax.json",
            "GEMINI.md",
            ".github/copilot-instructions.md",
            ".windsurfrules",
            ".clinerules",
        ] {
            assert!(!root.join(unwanted).exists(), "{unwanted} was written");
        }
        let checks = verify_ide_bootstrap(root);
        assert!(checks.iter().all(|c| c.ok), "{checks:?}");
        assert!(!checks.iter().any(|c| c.label == "GEMINI.md"));

        crate::config::write_project_agent_mode(root, "mcp").unwrap();
        seed_ide_agent_workflow(root).unwrap();
        assert!(root.join(".cursor/rules/mcp-callmcp-shape.mdc").is_file());
        assert!(!root.join(".continue/mcpServers/ax.json").exists());
    }
    use tempfile::tempdir;

    /// Transport is not function: an unreachable MCP server means `Mode: CLI`
    /// (full functionality through the CLI). `Mode: DEGRADED` is reserved for an
    /// ax capability that fails through the CLI too.
    #[test]
    fn mcp_unreachable_means_cli_mode_not_degraded() {
        let surfaces = [
            ("cursor", CURSOR_RULE_BODY),
            ("claude", CLAUDE_RULE_BODY),
            ("continue", CONTINUE_RULE_BODY),
            ("cline rules", CLINE_RULE_BODY),
            ("cline block", CLINE_INSTRUCTIONS_BLOCK),
            ("agents", AGENTS_INSTRUCTIONS_BLOCK),
            ("claude block", CLAUDE_INSTRUCTIONS_BLOCK),
            ("cursor callmcp", MCP_CALLMCP_SHAPE_BODY),
            (
                "degraded-continue",
                include_str!("../templates/rules/degraded-continue.mdc"),
            ),
            (
                "mcp-callmcp-shape",
                include_str!("../templates/rules/mcp-callmcp-shape.mdc"),
            ),
            (
                "prefer-mcp-ops",
                include_str!("../templates/rules/prefer-mcp-ops.mdc"),
            ),
            (
                "subagents rule",
                include_str!("../templates/rules/subagents.mdc"),
            ),
            (
                "startup skill",
                include_str!("../templates/skills/startup/SKILL.md"),
            ),
            (
                "subagents skill",
                include_str!("../templates/skills/subagents/SKILL.md"),
            ),
        ];
        for (name, body) in surfaces {
            assert!(
                body.contains("Mode: CLI"),
                "{name}: MCP unreachable must state Mode: CLI"
            );
            for line in body.lines() {
                if line.to_ascii_lowercase().contains("unreachable")
                    && line.contains("Mode: DEGRADED")
                {
                    assert!(
                        line.contains("Mode: CLI") && line.contains("only"),
                        "{name}: MCP unreachable alone must not mean Mode: DEGRADED: {line}"
                    );
                }
            }
        }
    }

    /// A chat where no ax tool is loaded at all (a workspaceless chat, a host
    /// that drops the server) is `Mode: CLI` too, with the CLI preflight named
    /// (F-033).
    #[test]
    fn no_ax_tools_in_the_chat_means_cli_mode() {
        let surfaces = [
            ("cursor", CURSOR_RULE_BODY),
            ("claude", CLAUDE_RULE_BODY),
            ("continue", CONTINUE_RULE_BODY),
            ("cline rules", CLINE_RULE_BODY),
            ("cline block", CLINE_INSTRUCTIONS_BLOCK),
            ("agents", AGENTS_INSTRUCTIONS_BLOCK),
            ("copilot", COPILOT_INSTRUCTIONS_BLOCK),
            ("claude block", CLAUDE_INSTRUCTIONS_BLOCK),
        ];
        for (name, body) in surfaces {
            let line = body
                .lines()
                .find(|l| l.contains("No `ax_*` tools in this chat"))
                .unwrap_or_else(|| panic!("{name}: no line for a chat without ax tools"));
            assert!(line.contains("Mode: CLI"), "{name}: {line}");
            assert!(
                line.contains("ax preflight --path <project> --prompt-stdin"),
                "{name}: {line}"
            );
        }
    }

    /// Dual-path: every agent bootstrap names CLI fallback when MCP is unavailable.
    #[test]
    fn every_bootstrap_names_cli_fallback() {
        let surfaces = [
            ("cursor", CURSOR_RULE_BODY),
            ("claude", CLAUDE_RULE_BODY),
            ("continue", CONTINUE_RULE_BODY),
            ("cline rules", CLINE_RULE_BODY),
            ("cline block", CLINE_INSTRUCTIONS_BLOCK),
            ("agents", AGENTS_INSTRUCTIONS_BLOCK),
            (
                "degraded-continue",
                include_str!("../templates/rules/degraded-continue.mdc"),
            ),
            (
                "explore-before-grep",
                include_str!("../templates/rules/explore-before-grep.mdc"),
            ),
            (
                "prefer-mcp-ops",
                include_str!("../templates/rules/prefer-mcp-ops.mdc"),
            ),
            (
                "subagents rule",
                include_str!("../templates/rules/subagents.mdc"),
            ),
            (
                "startup skill",
                include_str!("../templates/skills/startup/SKILL.md"),
            ),
            (
                "subagents skill",
                include_str!("../templates/skills/subagents/SKILL.md"),
            ),
        ];
        for (name, body) in surfaces {
            assert!(
                body.contains("ax explore") || body.contains("`ax explore`"),
                "{name}: must name ax explore for CLI-only / Mode: CLI"
            );
            assert!(
                body.contains("ax preflight") || body.contains("`ax preflight`"),
                "{name}: must name ax preflight CLI fallback"
            );
            assert!(
                body.contains("ax policy guard") || body.contains("`ax policy guard`"),
                "{name}: must name ax policy guard for CLI-only / Mode: CLI writes"
            );
        }

        let capture = include_str!("../templates/rules/policy-capture.mdc");
        assert!(
            capture.contains("ax policy capture"),
            "policy-capture rule must name CLI ax policy capture"
        );
        let review_loop = include_str!("../templates/skills/review-loop/SKILL.md");
        assert!(
            review_loop.contains("ax policy skill"),
            "review-loop skill must name CLI ax policy skill"
        );
    }

    /// Every bootstrap an agent may read must say how to fill a gap in a graph
    /// answer without falling back to Read/Grep on indexed source.
    #[test]
    fn every_bootstrap_steers_gaps_back_to_the_graph() {
        let surfaces = [
            ("cursor", CURSOR_RULE_BODY),
            ("claude", CLAUDE_RULE_BODY),
            ("continue", CONTINUE_RULE_BODY),
            ("cline rules", CLINE_RULE_BODY),
            ("cline block", CLINE_INSTRUCTIONS_BLOCK),
            ("agents", AGENTS_INSTRUCTIONS_BLOCK),
            (
                "explore-before-grep",
                include_str!("../templates/rules/explore-before-grep.mdc"),
            ),
        ];
        for (name, body) in surfaces {
            assert!(
                body.contains("`ax_node`") && body.contains("full source"),
                "{name}: must say ax_node returns full source"
            );
            assert!(
                body.contains("`ax_expand`"),
                "{name}: must name ax_expand for cut replies"
            );
            assert!(
                body.contains("do not Read or Grep"),
                "{name}: must forbid re-reading indexed source"
            );
        }
    }

    /// Every seeded surface that teaches agents ax MCP names the conversation cache.
    #[test]
    fn every_seeded_surface_names_the_conversation_cache() {
        let surfaces = [
            ("cursor", CURSOR_RULE_BODY),
            ("claude", CLAUDE_RULE_BODY),
            ("continue", CONTINUE_RULE_BODY),
            ("cline rules", CLINE_RULE_BODY),
            ("cline block", CLINE_INSTRUCTIONS_BLOCK),
            ("agents", AGENTS_INSTRUCTIONS_BLOCK),
            (
                "explore-before-grep",
                include_str!("../templates/rules/explore-before-grep.mdc"),
            ),
            (
                "prefer-mcp-ops",
                include_str!("../templates/rules/prefer-mcp-ops.mdc"),
            ),
            (
                "subagents rule",
                include_str!("../templates/rules/subagents.mdc"),
            ),
            (
                "startup skill",
                include_str!("../templates/skills/startup/SKILL.md"),
            ),
            (
                "subagents skill",
                include_str!("../templates/skills/subagents/SKILL.md"),
            ),
        ];
        for (name, body) in surfaces {
            for needle in [
                CONVERSATION_CACHE_SENTENCE,
                "<ax_session_context>",
                "fresh: true",
                WORKING_CONTEXT_SENTENCE,
                "<ax_working_context>",
                SESSION_ID_SENTENCE,
                "known_context",
            ] {
                assert!(body.contains(needle), "{name}: missing {needle:?}");
            }
        }
    }

    /// The default tool list leaves out the ops tools (`ax_index`, `ax_lsp`,
    /// `ax_ship`, `ax_policy_index`). A surface that tells an agent to call
    /// one of them says how a tool outside the list is reached.
    #[test]
    fn a_surface_that_names_an_unlisted_tool_says_how_to_reach_it() {
        let surfaces = [
            ("cursor bootstrap", CURSOR_RULE_BODY),
            ("claude bootstrap", CLAUDE_RULE_BODY),
            ("continue bootstrap", CONTINUE_RULE_BODY),
            ("cline rules", CLINE_RULE_BODY),
            ("cline block", CLINE_INSTRUCTIONS_BLOCK),
            ("agents block", AGENTS_INSTRUCTIONS_BLOCK),
            (
                "prefer-mcp-ops rule",
                include_str!("../templates/rules/prefer-mcp-ops.mdc"),
            ),
            (
                "startup skill",
                include_str!("../templates/skills/startup/SKILL.md"),
            ),
        ];
        for (name, body) in surfaces {
            assert!(body.contains("ax_ship"), "{name}: names no ops tool");
            assert!(
                body.contains(ANY_TOOL_SENTENCE),
                "{name}: missing {ANY_TOOL_SENTENCE:?}"
            );
            assert!(
                body.contains("`ax_tool({})`"),
                "{name}: does not say how to list them"
            );
        }
    }

    #[test]
    fn creates_mcp_callmcp_shape_rule_on_init() {
        let dir = tempdir().unwrap();
        let result = seed_ide_agent_workflow(dir.path()).unwrap();
        assert!(result
            .created
            .iter()
            .any(|p| p.contains("mcp-callmcp-shape.mdc")));
        let path = mcp_callmcp_shape_rule_path(dir.path());
        assert!(path.exists());
        let content = std::fs::read_to_string(path).unwrap();
        assert!(content.contains("CallMcpTool"));
        assert!(content.contains("toolName"));
    }

    #[test]
    fn creates_cursor_ax_rule_on_init() {
        let dir = tempdir().unwrap();
        let result = seed_ide_agent_workflow(dir.path()).unwrap();
        assert!(result.created.iter().any(|p| p.contains("ax.mdc")));
        let path = cursor_rule_path(dir.path());
        assert!(path.exists());
        let content = std::fs::read_to_string(path).unwrap();
        assert!(crate::seed::verify_content(&content).is_empty());
    }

    #[test]
    fn migrates_legacy_ax_agent_workflow_to_ax_mdc() {
        let dir = tempdir().unwrap();
        let legacy = legacy_cursor_rule_path(dir.path());
        std::fs::create_dir_all(legacy.parent().unwrap()).unwrap();
        std::fs::write(&legacy, CURSOR_RULE_BODY.as_bytes()).unwrap();
        let result = seed_ide_agent_workflow(dir.path()).unwrap();
        assert!(!legacy.exists());
        assert!(cursor_rule_path(dir.path()).exists());
        assert!(result
            .updated
            .iter()
            .any(|p| p.contains("ax-agent-workflow")));
    }

    #[test]
    fn skips_when_bootstrap_already_in_another_cursor_rule() {
        let dir = tempdir().unwrap();
        let rules = cursor_rules_dir(dir.path());
        std::fs::create_dir_all(&rules).unwrap();
        std::fs::write(
            rules.join("custom.mdc"),
            b"---\nalwaysApply: true\n---\nCall ax_preflight exactly once per turn.\n",
        )
        .unwrap();
        let result = seed_ide_agent_workflow(dir.path()).unwrap();
        assert!(!cursor_rule_path(dir.path()).exists());
        assert!(result.skipped.iter().any(|p| p.contains("ax.mdc")));
    }

    #[test]
    fn repairs_stale_cursor_ax_rule() {
        let dir = tempdir().unwrap();
        let path = cursor_rule_path(dir.path());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"---\nstale\n---\nno preflight here\n").unwrap();
        let result = seed_ide_agent_workflow_with_force(dir.path(), true).unwrap();
        assert!(result.updated.iter().any(|p| p.contains("ax.mdc")));
        let content = std::fs::read_to_string(path).unwrap();
        assert!(content.contains("ax_preflight"));
    }

    #[test]
    fn an_update_refreshes_every_ide_file_without_force() {
        let dir = tempdir().unwrap();
        seed_ide_agent_workflow(dir.path()).unwrap();
        let stale = "<!-- AX_START -->\n## ax\n\nCall `ax_preflight` exactly once per turn.\n<!-- AX_END -->\n";
        for relative in [
            "AGENTS.md",
            "GEMINI.md",
            ".windsurfrules",
            ".github/copilot-instructions.md",
            ".claude/CLAUDE.md",
            ".clinerules",
        ] {
            let path = dir.path().join(relative);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(&path, stale).unwrap();
        }
        std::fs::write(
            cursor_rule_path(dir.path()),
            b"---\nstale\n---\nCall ax_preflight exactly once per turn.\n",
        )
        .unwrap();
        std::fs::write(
            continue_rule_path(dir.path()),
            b"---\nstale\n---\nCall ax_preflight exactly once per turn.\n",
        )
        .unwrap();
        let claude_rule = dir.path().join(".claude/rules/ax.md");
        std::fs::write(
            &claude_rule,
            b"# ax\n\nCall ax_preflight exactly once per turn.\n",
        )
        .unwrap();
        let result = seed_ide_agent_workflow(dir.path()).unwrap();
        assert!(result.updated.iter().any(|path| path == "AGENTS.md"));
        assert!(result.updated.iter().any(|path| path.contains("ax.mdc")));
        for path in [
            dir.path().join("AGENTS.md"),
            dir.path().join("GEMINI.md"),
            dir.path().join(".windsurfrules"),
            dir.path().join(".github/copilot-instructions.md"),
            dir.path().join(".claude/CLAUDE.md"),
            dir.path().join(".clinerules"),
            cursor_rule_path(dir.path()),
            continue_rule_path(dir.path()),
            claude_rule,
        ] {
            let content = std::fs::read_to_string(&path).unwrap();
            assert!(
                content.contains("The approved spec is the agreement."),
                "{}",
                path.display()
            );
        }
    }

    #[test]
    fn seeds_continue_rule() {
        let dir = tempdir().unwrap();
        let result = seed_ide_agent_workflow(dir.path()).unwrap();
        assert!(result.created.iter().any(|p| p == ".continue/rules/ax.md"));
        let path = continue_rule_path(dir.path());
        assert!(path.exists());
        let content = std::fs::read_to_string(&path).unwrap();
        assert!(content.contains("ax_preflight"));
        assert!(crate::seed::verify_content(&content).is_empty());
    }

    #[test]
    fn seeds_continue_mcp_server() {
        let dir = tempdir().unwrap();
        let result = seed_ide_agent_workflow(dir.path()).unwrap();
        assert!(result
            .created
            .iter()
            .any(|p| p == ".continue/mcpServers/ax.json"));
        let path = continue_mcp_path(dir.path());
        assert!(path.exists());
        let content = std::fs::read_to_string(&path).unwrap();
        assert!(content.contains("serve"));
        assert!(content.contains("--mcp"));
        assert!(!differs_from_template(&content, CONTINUE_MCP_BODY));
    }

    #[test]
    fn an_edited_continue_mcp_config_is_kept_unless_forced() {
        let dir = tempdir().unwrap();
        seed_ide_agent_workflow(dir.path()).unwrap();
        let path = continue_mcp_path(dir.path());
        let edited = r#"{
  "name": "ax",
  "type": "stdio",
  "command": "/opt/tools/ax",
  "args": ["serve", "--mcp", "--path", "."]
}
"#;
        std::fs::write(&path, edited).unwrap();

        seed_ide_agent_workflow(dir.path()).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), edited);
        let check = verify_continue_mcp(dir.path());
        assert!(check.ok, "{:?}", check.issues);

        seed_ide_agent_workflow_with_force(dir.path(), true).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), CONTINUE_MCP_BODY);
    }

    #[test]
    fn every_bootstrap_surface_carries_the_offline_procedure_once() {
        for (name, body) in [
            ("cursor", CURSOR_RULE_BODY),
            ("claude rule", CLAUDE_RULE_BODY),
            ("claude block", CLAUDE_INSTRUCTIONS_BLOCK),
            ("continue", CONTINUE_RULE_BODY),
            ("cline rules", CLINE_RULE_BODY),
            ("cline block", CLINE_INSTRUCTIONS_BLOCK),
            (
                "agents, gemini, copilot, windsurf",
                AGENTS_INSTRUCTIONS_BLOCK,
            ),
            (
                "startup skill",
                include_str!("../templates/skills/startup/SKILL.md"),
            ),
            (
                "degraded-continue rule",
                include_str!("../templates/rules/degraded-continue.mdc"),
            ),
        ] {
            assert_eq!(
                body.matches(OFFLINE_PROCEDURE_SENTENCE).count(),
                1,
                "{name}: the offline procedure must appear exactly once"
            );
        }
    }

    #[test]
    fn the_offline_procedure_names_a_complete_event_and_marker() {
        for needle in [
            ".ax/offline/pending/<uuid>.json",
            ".ax/offline/pending/<uuid>.ready.json",
            "\"protocol\": \"ax.offline\"",
            "\"protocol\": \"ax.offline.ready\"",
            "\"publication\": \"marker\"",
            "offline:unresolved-project",
            "AX: OFFLINE",
            "AX: UNPERSISTED",
            "AX: BLOCKED",
            "credentials",
        ] {
            assert!(
                OFFLINE_PROCEDURE_SENTENCE.contains(needle),
                "missing {needle}"
            );
        }
    }

    #[test]
    fn verify_names_a_managed_block_that_lost_the_offline_procedure() {
        let dir = tempdir().unwrap();
        sync_ide_bootstrap(dir.path(), true).unwrap();
        let agents = dir.path().join("AGENTS.md");
        let seeded = std::fs::read_to_string(&agents).unwrap();
        assert!(seeded.contains(OFFLINE_PROCEDURE_SENTENCE));
        std::fs::write(&agents, seeded.replace(OFFLINE_PROCEDURE_SENTENCE, "")).unwrap();
        let check = verify_ide_bootstrap(dir.path())
            .into_iter()
            .find(|c| c.label == "AGENTS.md")
            .unwrap();
        assert!(!check.ok);
        assert_eq!(check.issues, vec![MISSING_OFFLINE_PROCEDURE.to_string()]);
        sync_ide_bootstrap(dir.path(), true).unwrap();
        assert!(std::fs::read_to_string(&agents)
            .unwrap()
            .contains(OFFLINE_PROCEDURE_SENTENCE));
    }

    #[test]
    fn instruction_blocks_carry_the_shared_memory_sentence() {
        for block in [CLAUDE_INSTRUCTIONS_BLOCK, AGENTS_INSTRUCTIONS_BLOCK] {
            assert_eq!(block.matches(MEMORY_PROCEDURE_SENTENCE).count(), 1);
        }
    }

    #[test]
    fn skips_when_bootstrap_already_in_another_continue_rule() {
        let dir = tempdir().unwrap();
        let rules = continue_rules_dir(dir.path());
        std::fs::create_dir_all(&rules).unwrap();
        std::fs::write(
            rules.join("custom.md"),
            b"---\nalwaysApply: true\n---\nCall ax_preflight exactly once per turn.\n",
        )
        .unwrap();
        let result = seed_ide_agent_workflow(dir.path()).unwrap();
        assert!(!continue_rule_path(dir.path()).exists());
        assert!(result
            .skipped
            .iter()
            .any(|p| p.contains(".continue/rules/ax.md")));
    }

    #[test]
    fn seeds_claude_rule_and_claude_md_marker() {
        let dir = tempdir().unwrap();
        let result = seed_ide_agent_workflow(dir.path()).unwrap();
        assert!(result.created.iter().any(|p| p == ".claude/rules/ax.md"));
        assert!(result.created.iter().any(|p| p == ".claude/CLAUDE.md"));
        let claude_md = std::fs::read_to_string(dir.path().join(".claude/CLAUDE.md")).unwrap();
        assert!(claude_md.contains(AX_SECTION_START));
        assert!(claude_md.contains(".claude/rules/ax.md"));
    }

    #[test]
    fn upserts_agents_and_gemini_markers() {
        let dir = tempdir().unwrap();
        let result = seed_ide_agent_workflow(dir.path()).unwrap();
        assert!(result.created.iter().any(|p| p == "AGENTS.md"));
        assert!(result.created.iter().any(|p| p == "GEMINI.md"));
        let agents = std::fs::read_to_string(dir.path().join("AGENTS.md")).unwrap();
        assert!(agents.contains("ax_preflight"));
        assert!(agents.contains(".agents/rules/"));
        assert!(agents.contains(".agents/skills/"));
        assert!(!agents.contains("load `.agents/`"));
    }

    #[test]
    fn seeds_copilot_instructions() {
        let dir = tempdir().unwrap();
        let result = seed_ide_agent_workflow(dir.path()).unwrap();
        assert!(result
            .created
            .iter()
            .any(|p| p == ".github/copilot-instructions.md"));
        let content =
            std::fs::read_to_string(dir.path().join(".github/copilot-instructions.md")).unwrap();
        assert!(content.contains("ax_preflight"));
        assert!(content.contains(AX_SECTION_START));
    }

    #[test]
    fn seeds_windsurf_rules() {
        let dir = tempdir().unwrap();
        let result = seed_ide_agent_workflow(dir.path()).unwrap();
        assert!(result.created.iter().any(|p| p == ".windsurfrules"));
        let content = std::fs::read_to_string(dir.path().join(".windsurfrules")).unwrap();
        assert!(content.contains("ax_preflight"));
        assert!(content.contains(AX_SECTION_START));
    }

    #[test]
    fn seeds_cline_rules() {
        let dir = tempdir().unwrap();
        let result = seed_ide_agent_workflow(dir.path()).unwrap();
        assert!(result.created.iter().any(|p| p == ".clinerules"));
        let content = std::fs::read_to_string(dir.path().join(".clinerules")).unwrap();
        assert!(content.contains("ax_preflight"));
        assert!(content.contains(AX_SECTION_START));
    }

    #[test]
    fn an_existing_database_does_not_regrow_a_deleted_ide_file() {
        let dir = tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".ax")).unwrap();
        std::fs::write(dir.path().join(".ax").join("ax.db"), b"already").unwrap();
        let seeded = seed_ide_agent_workflow(dir.path()).unwrap();
        assert!(
            seeded.created.is_empty(),
            "deleted IDE files must stay gone: {:?}",
            seeded.created
        );
        assert!(!dir.path().join(".cursor/rules/ax.mdc").exists());
    }

    #[test]
    fn a_hand_written_agents_md_does_not_mark_ax_files_as_removed() {
        let dir = tempdir().unwrap();
        std::fs::write(dir.path().join("AGENTS.md"), "# Our own agent notes\n").unwrap();
        let seeded = seed_ide_agent_workflow(dir.path()).unwrap();
        assert!(
            dir.path().join(".cursor/rules/ax.mdc").exists(),
            "first seed must create the Cursor rule: {:?}",
            seeded.created
        );
        assert!(dir.path().join(".claude/rules/ax.md").exists());
        let agents = std::fs::read_to_string(dir.path().join("AGENTS.md")).unwrap();
        assert!(agents.starts_with("# Our own agent notes"));
        assert!(agents.contains(AX_SECTION_START));
    }

    #[test]
    fn a_shared_file_with_the_ax_block_still_marks_an_existing_install() {
        let dir = tempdir().unwrap();
        std::fs::write(
            dir.path().join("AGENTS.md"),
            "# Notes\n\n<!-- AX_START -->\nold\n<!-- AX_END -->\n",
        )
        .unwrap();
        let seeded = seed_ide_agent_workflow(dir.path()).unwrap();
        assert!(
            !dir.path().join(".cursor/rules/ax.mdc").exists(),
            "a deleted ax file must stay gone: {:?}",
            seeded.created
        );
    }

    #[test]
    fn verify_ide_bootstrap_fails_before_seed() {
        let dir = tempdir().unwrap();
        let checks = verify_ide_bootstrap(dir.path());
        let fails: Vec<_> = checks.iter().filter(|c| !c.ok && !c.optional).collect();
        assert!(fails.len() >= 9);
    }

    #[test]
    fn every_seeded_surface_teaches_the_memory_procedure() {
        for (name, body) in [
            ("cursor", CURSOR_RULE_BODY),
            ("claude rule", CLAUDE_RULE_BODY),
            ("claude block", CLAUDE_INSTRUCTIONS_BLOCK),
            ("continue", CONTINUE_RULE_BODY),
            ("cline rules", CLINE_RULE_BODY),
            ("cline block", CLINE_INSTRUCTIONS_BLOCK),
            ("agents", AGENTS_INSTRUCTIONS_BLOCK),
            (
                "startup skill",
                include_str!("../templates/skills/startup/SKILL.md"),
            ),
        ] {
            assert!(
                body.contains(MEMORY_PROCEDURE_SENTENCE),
                "{name}: missing the memory procedure"
            );
        }
    }

    #[test]
    fn verify_names_a_managed_block_that_lost_the_memory_procedure() {
        let dir = tempdir().unwrap();
        sync_ide_bootstrap(dir.path(), true).unwrap();
        let agents = dir.path().join("AGENTS.md");
        let seeded = std::fs::read_to_string(&agents).unwrap();
        let without = seeded.replace(MEMORY_PROCEDURE_SENTENCE, "");
        assert_ne!(seeded, without);
        std::fs::write(
            &agents,
            format!("# Team notes\nkeep me\n\n{without}\n## After\nkeep me too\n"),
        )
        .unwrap();

        let check = verify_ide_bootstrap(dir.path())
            .into_iter()
            .find(|c| c.label == "AGENTS.md")
            .unwrap();
        assert!(!check.ok);
        assert_eq!(check.issues, vec![MISSING_MEMORY_PROCEDURE.to_string()]);

        sync_ide_bootstrap(dir.path(), true).unwrap();
        let repaired = std::fs::read_to_string(&agents).unwrap();
        assert!(repaired.contains(MEMORY_PROCEDURE_SENTENCE));
        assert!(repaired.starts_with("# Team notes\nkeep me\n"));
        assert!(repaired.contains("## After\nkeep me too\n"));
        let check = verify_ide_bootstrap(dir.path())
            .into_iter()
            .find(|c| c.label == "AGENTS.md")
            .unwrap();
        assert!(check.ok, "{:?}", check.issues);
    }

    #[test]
    fn verify_names_a_drifted_cursor_or_continue_rule_without_the_memory_procedure() {
        let dir = tempdir().unwrap();
        sync_ide_bootstrap(dir.path(), true).unwrap();
        for (label, rel) in [
            (
                format!(".cursor/rules/{CURSOR_RULE_FILE}"),
                ".cursor/rules/ax.mdc",
            ),
            (
                format!(".continue/rules/{CONTINUE_RULE_FILE}"),
                ".continue/rules/ax.md",
            ),
        ] {
            let path = dir.path().join(rel);
            let body = std::fs::read_to_string(&path).unwrap();
            assert!(body.contains(MEMORY_PROCEDURE_SENTENCE), "{rel}");
            std::fs::write(&path, body.replace(MEMORY_PROCEDURE_SENTENCE, "")).unwrap();
            let check = verify_ide_bootstrap(dir.path())
                .into_iter()
                .find(|c| c.label == label)
                .unwrap();
            assert!(!check.ok, "{rel}");
            assert!(
                check.issues.iter().any(|i| i == MISSING_MEMORY_PROCEDURE),
                "{rel}: {:?}",
                check.issues
            );
        }
    }

    #[test]
    fn verify_names_a_dedicated_rule_that_lost_the_memory_procedure() {
        let dir = tempdir().unwrap();
        sync_ide_bootstrap(dir.path(), true).unwrap();
        let path = dir.path().join(".claude/rules/ax.md");
        let body = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, body.replace(MEMORY_PROCEDURE_SENTENCE, "")).unwrap();
        let check = verify_ide_bootstrap(dir.path())
            .into_iter()
            .find(|c| c.label == ".claude/rules/ax.md")
            .unwrap();
        assert!(
            check.issues.iter().any(|i| i == MISSING_MEMORY_PROCEDURE),
            "{:?}",
            check.issues
        );
    }

    #[test]
    fn sync_ide_bootstrap_fix_creates_all_targets() {
        let dir = tempdir().unwrap();
        let synced = sync_ide_bootstrap(dir.path(), true).unwrap();
        assert_eq!(synced.fail_count, 0);
        assert!(synced
            .fixed
            .iter()
            .any(|p| p.contains(".continue/rules/ax.md")));
        assert!(synced
            .fixed
            .iter()
            .any(|p| p.contains(".continue/mcpServers/ax.json")));
        assert!(synced.fixed.iter().any(|p| p.contains("AGENTS.md")));
        assert!(synced.fixed.iter().any(|p| p.contains("GEMINI.md")));
        assert!(synced
            .fixed
            .iter()
            .any(|p| p.contains(".claude/rules/ax.md")));
        assert!(synced
            .fixed
            .iter()
            .any(|p| p.contains("copilot-instructions.md")));
        assert!(synced.fixed.iter().any(|p| p.contains(".windsurfrules")));
        assert!(synced.fixed.iter().any(|p| p.contains(".clinerules")));
        assert!(synced
            .fixed
            .iter()
            .any(|p| p.contains("mcp-callmcp-shape.mdc")));
    }
    #[test]
    fn an_existing_clinerules_without_an_ax_block_keeps_its_team_rules() {
        let dir = tempdir().unwrap();
        let path = dir.path().join(".clinerules");
        let team = "# Team rules\n\nAlways run the linter before you commit.\n";
        std::fs::write(&path, team).unwrap();
        let result = seed_ide_agent_workflow(dir.path()).unwrap();
        let content = std::fs::read_to_string(&path).unwrap();
        assert!(content.starts_with(team.trim_end()), "{content}");
        assert!(content.contains(AX_SECTION_START));
        assert!(content.contains("ax_preflight"));
        assert!(result.updated.iter().any(|p| p == ".clinerules"));
    }

    #[test]
    fn an_existing_clinerules_keeps_text_before_and_after_the_ax_block() {
        let dir = tempdir().unwrap();
        let path = dir.path().join(".clinerules");
        std::fs::write(
            &path,
            "# Mine\n\n<!-- AX_START -->\nold\n<!-- AX_END -->\n\n## Our own section\nKeep me.\n",
        )
        .unwrap();
        seed_ide_agent_workflow(dir.path()).unwrap();
        let content = std::fs::read_to_string(&path).unwrap();
        assert!(
            content.starts_with("# Mine\n\n<!-- AX_START -->"),
            "{content}"
        );
        assert!(
            content.contains("## Our own section\nKeep me."),
            "{content}"
        );
        assert!(!content.contains("\nold\n"));
        assert!(content.contains("ax_preflight"));
    }

    #[test]
    fn a_clinerules_directory_is_skipped_and_the_seed_continues() {
        let dir = tempdir().unwrap();
        let rules_dir = dir.path().join(".clinerules");
        std::fs::create_dir_all(&rules_dir).unwrap();
        std::fs::write(rules_dir.join("team.md"), "team\n").unwrap();
        let result = seed_ide_agent_workflow(dir.path()).unwrap();
        assert!(result.skipped.iter().any(|p| p == ".clinerules"));
        assert!(rules_dir.is_dir());
        assert_eq!(
            std::fs::read_to_string(rules_dir.join("team.md")).unwrap(),
            "team\n"
        );
    }

    #[test]
    fn a_seeded_clinerules_is_left_unchanged_on_reseed() {
        let dir = tempdir().unwrap();
        seed_ide_agent_workflow(dir.path()).unwrap();
        let before = std::fs::read_to_string(dir.path().join(".clinerules")).unwrap();
        let result = seed_ide_agent_workflow(dir.path()).unwrap();
        let after = std::fs::read_to_string(dir.path().join(".clinerules")).unwrap();
        assert_eq!(before, after);
        assert!(result.skipped.iter().any(|p| p == ".clinerules"));
    }
}
