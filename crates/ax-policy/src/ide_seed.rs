//! IDE-specific bootstrap — written on `ax init` into each agent's native
//! instructions surface. Team policy stays in `.agents/` (MCP); only the
//! `ax_preflight` entry point is seeded into IDE rules/instructions files.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use crate::instructions::audience::{self, Audiences};
use crate::instructions::managed::{self, Refresh, AX_MARKERS};
use crate::instructions::{managed_sections, Transport};
use crate::seed::{InstructionCheck, SyncResult};

// The shared procedures come from `crate::instructions::workflow`, the one
// source for every seeded surface (P03.A). Blocks without a generated part
// stay `const` (`concat!` of the workflow macros). A block or rule file with
// a generated tool list (P03-R05-F04) is built once, on first use, into a
// `LazyLock<String>`; its accessor hands out `&'static str`, so the seeding
// and verify paths keep comparing and writing `&'static str`.
use crate::instructions::workflow::{
    capability_discovery_text, cli_fallback_text, directive_capture_text, memory_procedure_text,
    offline_procedure_text, server_name_text, spec_text, transport_mode_text, turn_start_text,
    version_freshness_text,
};

pub use crate::instructions::workflow::{
    CONVERSATION_CACHE_SENTENCE, SESSION_ID_SENTENCE, WORKING_CONTEXT_SENTENCE,
};

/// The memory procedure every MCP bootstrap surface teaches, verbatim.
pub const MEMORY_PROCEDURE_SENTENCE: &str = crate::instructions::workflow::MEMORY_PROCEDURE;

/// The offline procedure every bootstrap surface teaches, verbatim.
pub const OFFLINE_PROCEDURE_SENTENCE: &str = crate::instructions::workflow::OFFLINE_PROCEDURE;

const MISSING_OFFLINE_PROCEDURE: &str = "missing offline procedure";

const MISSING_MEMORY_PROCEDURE: &str = "missing memory procedure";

const AX_SECTION_START: &str = AX_MARKERS.start;
const AX_SECTION_END: &str = AX_MARKERS.end;

/// Fingerprints ([`managed::legacy_fingerprint`]) of the text between the
/// markers of every ax block that ax wrote before blocks carried a version
/// stamp: the CLAUDE, AGENTS/GEMINI/Copilot/Windsurf and Cline blocks of
/// every release tag and of every commit up to P03-R02 that changed them.
/// Taken from the history of `ide_seed.rs` and the Cline templates, and
/// checked against this repository's own seeded files. A block without a
/// stamp is refreshed only when its text is one of these (or the current
/// text); any other is the user's and is kept.
const LEGACY_BLOCK_FINGERPRINTS: &[u64] = &[
    0x03c7_ea6e_82c2_b789, // v10.0.2:CLINE
    0x05f0_e02f_ea52_24ee, // v4.11.3:CLINE
    0x0959_3f49_ddf4_680a, // fcf17028:CLINE
    0x0cea_2649_ffc0_78ea, // v4.1.0:AGENTS
    0x17bb_5f6a_4b25_109b, // 1264823e:AGENTS
    0x1c4d_4946_d2d6_a4b0, // v2.1.10:AGENTS
    0x2389_9bbb_b76f_fbbf, // 92a1cf9f:AGENTS
    0x2a2f_aa7c_5b5e_ac34, // v8.4.5:AGENTS
    0x2d22_13f8_e01f_6671, // v8.4.2:CLINE
    0x2d2a_a5b4_0fa9_abe1, // 92a1cf9f:CLINE rule
    0x36b5_fd90_8a90_5410, // 1264823e:CLAUDE
    0x39e3_558a_6988_8b7d, // v8.4.5:CLAUDE
    0x47da_82ab_c540_4004, // v2.1.8:AGENTS
    0x4ca0_95f7_5c87_f384, // v10.0.0:CLINE
    0x517c_a90a_025c_bcc4, // 5717401a:CLINE
    0x5240_8c97_8e50_54f6, // v6.2.0:CLINE
    0x55d8_e3fc_64ec_061c, // v4.11.3:AGENTS
    0x5640_1324_ff69_cebe, // v10.0.2:CLAUDE
    0x5c9e_da47_26e7_79e3, // v10.0.2:AGENTS
    0x6061_5d2f_b5d3_c544, // fcf17028:AGENTS
    0x6969_283a_c3e3_c67f, // v2.1.8:CLAUDE
    0x6cb0_ae44_f88b_8959, // fcf17028:CLAUDE
    0x6e17_7a26_1cd7_f77e, // v8.4.5:CLINE rule
    0x6fdc_b632_90b6_d5af, // v2.1.10:CLAUDE
    0x8005_543a_7adf_e117, // 5717401a:CLAUDE
    0x861b_639a_e6ef_901c, // v2.0.14:CLAUDE
    0x869f_74f8_817b_a028, // fcf17028:CLINE rule
    0x8a40_b8de_7061_ed9f, // v2.0.14:AGENTS
    0x9a59_4880_ae55_531d, // 1264823e:CLINE
    0x9d95_aa5c_4398_f604, // da502611:CLINE
    0xa132_e8ca_2ec6_8e3d, // v5.0.0:CLINE
    0xa75b_61a8_6816_5776, // 5717401a:CLINE rule
    0xafbe_de4d_6e86_7406, // v10.0.0:AGENTS
    0xb30d_9982_87ae_e1b5, // v10.0.0:CLAUDE
    0xb50d_c060_d365_97fc, // v8.4.2:CLAUDE
    0xb8f5_c4a9_e18b_51af, // v8.4.2:AGENTS
    0xc441_7ee2_c116_a80a, // v3.1.0:AGENTS
    0xc8b6_8237_15d3_65b9, // da502611:CLAUDE
    0xca90_daa9_90f4_faac, // v10.0.0:CLINE rule
    0xce97_12e0_cafc_2ab5, // 92a1cf9f:CLINE
    0xd25e_599d_1dea_17ba, // 5717401a:AGENTS
    0xd479_6ea3_2d69_c08b, // v10.0.2:CLINE rule
    0xd596_8899_4adb_c4ab, // v8.4.2:CLINE rule
    0xd6a3_e388_5eb0_e7e8, // v8.4.5:CLINE
    0xdae0_58dd_63a6_6d2c, // da502611:CLINE rule
    0xe337_0a30_dd16_6004, // v3.0.0:AGENTS
    0xe647_f975_385d_6271, // 1264823e:CLINE rule
    0xea8d_7783_aefe_24c3, // f281cf0d:AGENTS
    0xf0e5_265e_8188_f3f7, // v5.0.0:AGENTS
    0xf497_1816_ecfa_67fc, // 92a1cf9f:CLAUDE
    0xf762_87ae_baff_4b80, // v6.2.0:AGENTS
    0xf9de_6881_bcd6_ef8e, // da502611:AGENTS
];

const CURSOR_RULE_FILE: &str = "ax.mdc";
const MCP_CALLMCP_SHAPE_FILE: &str = "mcp-callmcp-shape.mdc";
const LEGACY_CURSOR_RULE_FILE: &str = "ax-agent-workflow.mdc";
const MCP_CALLMCP_SHAPE_BODY: &str = include_str!("../templates/ide/cursor/mcp-callmcp-shape.mdc");
const CLAUDE_RULE_FILE: &str = "ax.md";
const CONTINUE_RULE_FILE: &str = "ax.md";
const CONTINUE_MCP_FILE: &str = "ax.json";
const CONTINUE_MCP_BODY: &str = include_str!("../templates/ide/continue/mcp-ax.json");

/// An MCP-mode template with its placeholders filled
/// ([`crate::instructions::expand`]: the generated tool reference and CLI
/// lifecycle).
fn mcp_template(template: &str) -> String {
    crate::instructions::expand(template, Transport::Mcp)
}

static CURSOR_RULE_TEXT: LazyLock<String> =
    LazyLock::new(|| mcp_template(include_str!("../templates/ide/cursor/ax.mdc")));
static CLAUDE_RULE_TEXT: LazyLock<String> =
    LazyLock::new(|| mcp_template(include_str!("../templates/ide/claude/ax.md")));
static CONTINUE_RULE_TEXT: LazyLock<String> =
    LazyLock::new(|| mcp_template(include_str!("../templates/ide/continue/ax.md")));
static CLINE_RULE_TEXT: LazyLock<String> =
    LazyLock::new(|| mcp_template(include_str!("../templates/ide/cline/clinerules.md")));
static CLINE_BLOCK_TEXT: LazyLock<String> =
    LazyLock::new(|| mcp_template(include_str!("../templates/ide/cline/ax-block.md")));

fn cursor_rule_body() -> &'static str {
    CURSOR_RULE_TEXT.as_str()
}

fn claude_rule_body() -> &'static str {
    CLAUDE_RULE_TEXT.as_str()
}

fn continue_rule_body() -> &'static str {
    CONTINUE_RULE_TEXT.as_str()
}

fn cline_rule_body() -> &'static str {
    CLINE_RULE_TEXT.as_str()
}

fn cline_instructions_block() -> &'static str {
    CLINE_BLOCK_TEXT.as_str()
}

const CLAUDE_INSTRUCTIONS_BLOCK: &str = concat!(
    "<!-- AX_START -->\n## ax\n\n",
    turn_start_text!(),
    " Full workflow: see `.claude/rules/ax.md`.\n\n**Memory:** ",
    memory_procedure_text!(),
    "\n\n**Directive capture:** ",
    directive_capture_text!(),
    "\n\n**Spec:** ",
    spec_text!(),
    "\n\n**Capability discovery:** ",
    capability_discovery_text!(),
    "\n\n**Version freshness:** ",
    version_freshness_text!(),
    "\n\n**CLI-only / MCP unavailable:** ",
    cli_fallback_text!(),
    "\n\n",
    transport_mode_text!(),
    "\n\n",
    offline_procedure_text!(),
    "\n<!-- AX_END -->"
);

/// The AGENTS/GEMINI/Copilot/Windsurf block up to its tool reference.
const AGENTS_BLOCK_HEAD: &str = concat!(
    "<!-- AX_START -->\n## ax\n\n",
    turn_start_text!(),
    " ",
    server_name_text!(),
    r#" Team policy arrives via MCP inject — do not Read `.agents/` or `.ax/policy/` files when ax MCP tools are available.

**Git-shared team files:** `.agents/rules/` and `.agents/skills/` (each skill is a directory with `SKILL.md`). Do not load `.ax/policy-private/` or `.ax/policy-inactive/`.

**Inject fallback:** If preflight lacks `<ax_policy>` (empty inject/rules), call `ax_skill("startup")` once.

**Explore before Grep/Read:** For structural code questions, call `ax_explore` (or graph tools) before broad Grep/Read.

**Graph answers are source:** `ax_explore` and `ax_node` return numbered source from the index; treat it as already read. `ax_node` returns a symbol's full source plus direct callers and callees, so use it instead of Read. A snippet marked truncated → `ax_node` on that symbol. A reply ending in an `[ax context cache]` footer → `ax_expand` with its id. Where the graph covers the code, do not Read or Grep the file to fill the gap. Read is for files the graph does not index (config, docs, generated output) or a file right before you edit it.

**Conversation cache:** A repeated graph call in this conversation returns a short `[ax cache hit]` reference; the answer is already in your context, or `ax_expand` with its id returns it. Read `<ax_session_context>` in preflight before searching again; pass `fresh: true` to force a new query.

**Working context:** Record a durable fact, file, symbol, decision, or open question with `ax_session` (actions `add`, `update`, `compact`, `clear`, `fork`, `handoff`). Preflight shows `<ax_working_context>`; pass its hash as `known_context` and an unchanged snapshot comes back as one line. Pass the `session` id from `<ax_chat>` to every ax call in this chat; a preflight without it starts a new chat. A changed index marks it stale; `compact` confirms the notes against the current index. fork copies these notes to a new session. handoff starts a new session from the note you send. The old session stays readable, and the graph cache is not copied. `ax_durable` stores this chat's transcript, documents, and checkpointed tasks.

**Memory:** "#,
    memory_procedure_text!(),
    "\n\n**Directive capture:** ",
    directive_capture_text!(),
    "\n\n**Spec:** ",
    spec_text!(),
    "\n\n**Capability discovery:** ",
    capability_discovery_text!(),
    "\n\n**Version freshness:** ",
    version_freshness_text!(),
    "\n\n"
);

/// The AGENTS/GEMINI/Copilot/Windsurf block after its tool reference.
const AGENTS_BLOCK_TAIL: &str = concat!(
    "\n\nPrefer these MCP tools over shelling out to the CLI when MCP is connected.\n\n**CLI-only / MCP unavailable:** ",
    cli_fallback_text!(),
    "\n\nRun preflight exactly once per turn. ",
    transport_mode_text!(),
    "\n\n",
    offline_procedure_text!(),
    "\n<!-- AX_END -->"
);

/// The block every client that reads AGENTS.md, GEMINI.md, Copilot or
/// Windsurf instructions gets: the fixed text with the tool reference
/// generated from the capability registry (always-built tools only, so the
/// seeded text does not depend on this build's features).
static AGENTS_BLOCK_TEXT: LazyLock<String> = LazyLock::new(|| {
    format!(
        "{AGENTS_BLOCK_HEAD}{}{AGENTS_BLOCK_TAIL}",
        crate::instructions::reference::tool_reference(
            Transport::Mcp,
            &crate::instructions::reference::no_features
        )
        .trim_end()
    )
});

fn agents_instructions_block() -> &'static str {
    AGENTS_BLOCK_TEXT.as_str()
}

fn gemini_instructions_block() -> &'static str {
    agents_instructions_block()
}

fn copilot_instructions_block() -> &'static str {
    agents_instructions_block()
}

fn windsurf_instructions_block() -> &'static str {
    agents_instructions_block()
}

fn claude_instructions_block() -> &'static str {
    CLAUDE_INSTRUCTIONS_BLOCK
}

/// A base block (an `AX_START`…`AX_END` const above) with the managed
/// sections the project receives (fallback order, continuity, evidence and,
/// only after an opt-in, the ax repository's governance) before its end
/// marker. Not yet stamped.
fn composed_block(base: &str, audiences: Audiences) -> String {
    let Some(head) = base.strip_suffix(AX_SECTION_END) else {
        return base.to_string();
    };
    format!(
        "{}\n\n{}\n{AX_SECTION_END}",
        head.trim_end_matches('\n'),
        managed_sections(Transport::Mcp, audiences)
    )
}

/// The block ax writes for `base` in a project with `audiences`: composed
/// and stamped with the instructions version and body hash.
fn managed_block(base: &str, audiences: Audiences) -> String {
    managed::stamped_block(&composed_block(base, audiences), &AX_MARKERS)
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct IdeSeedResult {
    pub created: Vec<String>,
    pub updated: Vec<String>,
    pub skipped: Vec<String>,
    /// Managed blocks left as they are although their text is not current:
    /// the user edited them, or a newer ax wrote them. Each entry is the
    /// file with the reason; `--force` replaces them.
    pub kept: Vec<String>,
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

    fn record_kept(&mut self, rel: &str, reason: &str) {
        self.kept.push(format!("{rel} ({reason})"));
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum UpsertAction {
    Created,
    Updated,
    Appended,
    Unchanged,
    /// The block was kept as it is; the reason is reported.
    Kept(String),
}

/// Write the ax block for `template` (an unstamped, composed block) into
/// `path`: create the file, append a block when it has none, or refresh the
/// existing block through [`managed::refresh`]. A block the user edited is
/// kept unless `force` is set. Bytes outside the block are never changed,
/// and every write is atomic ([`managed::write_shared`]). Returns the action
/// and the number of further ax blocks in the file, which are left alone.
fn replace_or_append_marked_section(
    project_root: &Path,
    path: &Path,
    template: &str,
    force: bool,
) -> std::io::Result<(UpsertAction, usize)> {
    // P03-C01-F02: a shared file that links outside the project is the
    // user's; it is reported and left alone, and the seed goes on.
    if let Some(reason) = outside_project(project_root, path) {
        return Ok((UpsertAction::Kept(reason), 0));
    }
    let block = managed::stamped_block(template, &AX_MARKERS);
    if !path.exists() {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        managed::write_shared(project_root, path, &format!("{block}\n"))?;
        return Ok((UpsertAction::Created, 0));
    }

    let content = std::fs::read_to_string(path)?;
    let outcome = managed::refresh(
        &content,
        template,
        &AX_MARKERS,
        LEGACY_BLOCK_FINGERPRINTS,
        force,
    );
    let action = match outcome.state {
        Refresh::Absent => append_marked_section(project_root, path, &content, &block)?,
        Refresh::Current => UpsertAction::Unchanged,
        Refresh::Updated { .. } => {
            let written = outcome.content.unwrap_or(content);
            managed::write_shared(project_root, path, &written)?;
            UpsertAction::Updated
        }
        kept => UpsertAction::Kept(kept.reason().unwrap_or_default()),
    };
    Ok((action, outcome.duplicates))
}

/// Append `body` after the file's own text, keeping every byte of it
/// (trailing whitespace included).
fn append_marked_section(
    project_root: &Path,
    path: &Path,
    content: &str,
    body: &str,
) -> std::io::Result<UpsertAction> {
    managed::write_shared(project_root, path, &managed::append_block(content, body))?;
    Ok(UpsertAction::Appended)
}

/// The report line for further ax blocks in one file.
fn duplicate_blocks_reason(duplicates: usize) -> String {
    format!(
        "{duplicates} more ax block(s) further down were left as they are; \
         only the first is refreshed, remove the extra copies by hand"
    )
}

fn record_upsert(
    result: &mut IdeSeedResult,
    rel: &str,
    (action, duplicates): (UpsertAction, usize),
) {
    match action {
        UpsertAction::Created => result.record_created(rel),
        UpsertAction::Updated | UpsertAction::Appended => result.record_updated(rel),
        UpsertAction::Unchanged => result.record_skipped(rel),
        UpsertAction::Kept(reason) => result.record_kept(rel, &reason),
    }
    if duplicates > 0 {
        result.record_kept(rel, &duplicate_blocks_reason(duplicates));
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
    // P03-C03-A-F01: a legacy rule under a link that leads outside the
    // project (a shared dotfiles folder) is not ax's to delete.
    if legacy.exists() && outside_project(project_root, &legacy).is_none() {
        let _ = std::fs::remove_file(&legacy);
        result.record_updated(format!(
            ".cursor/rules/{LEGACY_CURSOR_RULE_FILE} (removed — replaced by {CURSOR_RULE_FILE})"
        ));
    }
}

fn cursor_bootstrap_stale(content: &str) -> bool {
    bootstrap_stale(content, cursor_rule_body())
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
    bootstrap_stale(content, continue_rule_body())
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
    if let Some(reason) = outside_project(project_root, &file.path) {
        result.record_kept(rel, &reason);
        return Ok(());
    }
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
        managed::write_shared(project_root, &file.path, file.body)?;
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
    managed::write_shared(project_root, &file.path, file.body)?;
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
            body: cursor_rule_body(),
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
            body: continue_rule_body(),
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
            body: claude_rule_body(),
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

/// One shared instructions file that carries the ax block.
struct MarkedFile {
    rel: &'static str,
    /// The base block (some carry a generated tool list, so it is built on
    /// first use).
    base: fn() -> &'static str,
    /// `force` also re-creates the file after the user deleted it on purpose
    /// (only `.claude/CLAUDE.md`, as before).
    recreate_with_force: bool,
}

/// The shared instruction files, in seeding order.
const MARKED_FILES: &[MarkedFile] = &[
    MarkedFile {
        rel: ".claude/CLAUDE.md",
        base: claude_instructions_block,
        recreate_with_force: true,
    },
    MarkedFile {
        rel: "AGENTS.md",
        base: agents_instructions_block,
        recreate_with_force: false,
    },
    MarkedFile {
        rel: "GEMINI.md",
        base: gemini_instructions_block,
        recreate_with_force: false,
    },
    MarkedFile {
        rel: ".github/copilot-instructions.md",
        base: copilot_instructions_block,
        recreate_with_force: false,
    },
    MarkedFile {
        rel: ".windsurfrules",
        base: windsurf_instructions_block,
        recreate_with_force: false,
    },
];

/// Why ax leaves `path` alone: it is, or lies under, a link that leads
/// outside the project (P03-C01-F02, P03-C02-A-F01). Such a file is the
/// user's; the seed reports it and goes on. Other errors are left to the
/// write itself.
fn outside_project(project_root: &Path, path: &Path) -> Option<String> {
    match managed::resolve_within(project_root, path) {
        Err(e) if managed::is_outside_project(&e) => Some(e.to_string()),
        _ => None,
    }
}

/// Create, append or refresh the ax block of one shared file.
/// `force_blocks` replaces a block the user edited; `force` re-creates a
/// file the user deleted on purpose.
fn seed_marked_file(
    project_root: &Path,
    file: &MarkedFile,
    audiences: Audiences,
    result: &mut IdeSeedResult,
    force: bool,
    force_blocks: bool,
) -> std::io::Result<()> {
    let rel = file.rel;
    let path = project_root.join(rel);
    let recreate = force && file.recreate_with_force;
    if !path.exists() && ide_removed(project_root, rel, recreate)? {
        result.record_skipped(rel);
        return Ok(());
    }
    let template = composed_block((file.base)(), audiences);
    let upsert = replace_or_append_marked_section(project_root, &path, &template, force_blocks)?;
    if upsert.0 == UpsertAction::Created {
        note_ide(project_root, rel, recreate)?;
    }
    record_upsert(result, rel, upsert);
    Ok(())
}

/// The marked ax block inside the Cline template. Existing `.clinerules` files get
/// only this block replaced or appended, so their own text is kept.
fn cline_template_block() -> &'static str {
    let body = cline_rule_body();
    body.find(AX_SECTION_START)
        .and_then(|start| {
            body[start..]
                .find(AX_SECTION_END)
                .map(|end| &body[start..start + end + AX_SECTION_END.len()])
        })
        .unwrap_or_else(cline_instructions_block)
}

/// The `.clinerules` file ax writes for a new project: the Cline template
/// with its ax block composed and stamped.
fn cline_rule_file(audiences: Audiences) -> String {
    let block = cline_template_block();
    cline_rule_body().replacen(block, &managed_block(block, audiences), 1)
}

fn seed_cline_bootstrap(
    project_root: &Path,
    audiences: Audiences,
    result: &mut IdeSeedResult,
    force: bool,
    force_blocks: bool,
) -> std::io::Result<()> {
    let path = project_root.join(".clinerules");
    let rel = ".clinerules";

    // Cline also supports a `.clinerules/` folder of rule files; that folder belongs
    // to the user and is never touched.
    if path.is_dir() {
        result.record_skipped(rel);
        return Ok(());
    }

    if let Some(reason) = outside_project(project_root, &path) {
        result.record_kept(rel, &reason);
        return Ok(());
    }

    if !path.exists() {
        if ide_removed(project_root, rel, force)? {
            result.record_skipped(rel);
            return Ok(());
        }
        managed::write_shared(
            project_root,
            &path,
            &format!("{}\n", cline_rule_file(audiences)),
        )?;
        note_ide(project_root, rel, force)?;
        record_upsert(result, rel, (UpsertAction::Created, 0));
        return Ok(());
    }

    let template = composed_block(cline_template_block(), audiences);
    let upsert = replace_or_append_marked_section(project_root, &path, &template, force_blocks)?;
    record_upsert(result, rel, upsert);
    Ok(())
}

fn prepare_ide_history(project_root: &Path) -> std::io::Result<()> {
    // P03-C03-A-F02: a file under a link that leads outside the project
    // is not evidence about this project's install.
    let present = |path: &Path| path.exists() && outside_project(project_root, path).is_none();
    let items = vec![
        (
            format!(".cursor/rules/{CURSOR_RULE_FILE}"),
            present(&cursor_rule_path(project_root)),
        ),
        (
            format!(".cursor/rules/{MCP_CALLMCP_SHAPE_FILE}"),
            present(&mcp_callmcp_shape_rule_path(project_root)),
        ),
        (
            format!(".continue/rules/{CONTINUE_RULE_FILE}"),
            present(&continue_rule_path(project_root)),
        ),
        (
            format!(".continue/mcpServers/{CONTINUE_MCP_FILE}"),
            present(&continue_mcp_path(project_root)),
        ),
        (
            format!(".claude/rules/{CLAUDE_RULE_FILE}"),
            present(
                &project_root
                    .join(".claude")
                    .join("rules")
                    .join(CLAUDE_RULE_FILE),
            ),
        ),
        (
            ".claude/CLAUDE.md".to_string(),
            present(&project_root.join(".claude").join("CLAUDE.md")),
        ),
        (
            "AGENTS.md".to_string(),
            present(&project_root.join("AGENTS.md")),
        ),
        (
            "GEMINI.md".to_string(),
            present(&project_root.join("GEMINI.md")),
        ),
        (
            ".github/copilot-instructions.md".to_string(),
            present(&project_root.join(".github").join("copilot-instructions.md")),
        ),
        (
            ".windsurfrules".to_string(),
            present(&project_root.join(".windsurfrules")),
        ),
        (
            ".clinerules".to_string(),
            present(&project_root.join(".clinerules")),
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

/// Ensure IDE bootstrap files exist (create or repair on init).
///
/// Seeds **all** agent surfaces (Cursor, Continue, Claude, …) so a teammate on a
/// different IDE still gets `ax_preflight` after pack import / `ax init`.
pub fn seed_ide_agent_workflow(project_root: &Path) -> std::io::Result<IdeSeedResult> {
    seed_ide_agent_workflow_with_force(project_root, false)
}

/// Seed IDE bootstrap files. Shared instruction files (`AGENTS.md`, `.clinerules`, …) only get
/// their marked ax block replaced or appended; text outside it is kept byte for byte. The block
/// carries a version stamp and body hash ([`managed`]): it is refreshed only while the user has
/// not edited it; an edited block is kept and listed in [`IdeSeedResult::kept`] unless `force`
/// is set. Files ax owns as a whole
/// (`.cursor/rules/ax.mdc`, `.continue/rules/ax.md`, `.claude/rules/ax.md`, …) are refreshed
/// from their template whenever they drift, with or without `force`. The Continue MCP config
/// (`.continue/mcpServers/ax.json`) is one users adapt, so an edited copy is kept unless
/// `force` is set. `force` also re-creates files the user deleted on purpose.
pub fn seed_ide_agent_workflow_with_force(
    project_root: &Path,
    force: bool,
) -> std::io::Result<IdeSeedResult> {
    seed_ide(project_root, force, force)
}

/// Seed IDE bootstrap files like [`seed_ide_agent_workflow`], but replace
/// the ax block in shared instruction files even where the user edited it
/// (`ax policy sync --fix --force-ide`). Nothing else is forced: files the
/// user deleted on purpose stay deleted, an edited Continue MCP config is
/// kept, and the `.agents` policy templates are not touched.
pub fn seed_ide_agent_workflow_forcing_blocks(
    project_root: &Path,
) -> std::io::Result<IdeSeedResult> {
    seed_ide(project_root, false, true)
}

/// `force`: re-create deleted files and replace an edited Continue MCP
/// config. `force_blocks`: replace edited ax blocks in shared files.
fn seed_ide(
    project_root: &Path,
    force: bool,
    force_blocks: bool,
) -> std::io::Result<IdeSeedResult> {
    prepare_ide_history(project_root)?;
    let audiences = audience::for_project(project_root);
    let mut result = IdeSeedResult::default();
    remove_legacy_cursor_rule(project_root, &mut result);
    for file in dedicated_files(project_root) {
        write_if_missing_or_stale(project_root, &file, &mut result, force)?;
    }
    for file in MARKED_FILES {
        seed_marked_file(
            project_root,
            file,
            audiences,
            &mut result,
            force,
            force_blocks,
        )?;
    }
    seed_cline_bootstrap(project_root, audiences, &mut result, force, force_blocks)?;
    Ok(result)
}

fn verify_marked_instructions(path: &Path, expected_block: &str) -> Vec<String> {
    if !path.exists() {
        return vec!["missing".into()];
    }
    let content = std::fs::read_to_string(path).unwrap_or_default();
    if !content.contains(AX_SECTION_START) || !content.contains(AX_SECTION_END) {
        return vec!["missing AX marker block".into()];
    }
    let Some((start, end)) = managed::block_range(&content, &AX_MARKERS) else {
        return vec!["invalid AX marker block".into()];
    };
    let block = &content[start..end];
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
        if content.trim() != claude_rule_body().trim() {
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
    let audiences = audience::for_project(project_root);
    let expected = |base: &str| managed_block(base, audiences);

    let mut checks = vec![
        verify_cursor_bootstrap(project_root),
        verify_mcp_callmcp_shape_bootstrap(project_root),
        verify_continue_bootstrap(project_root),
        verify_continue_mcp(project_root),
        verify_claude_rule_bootstrap(project_root),
        check_instruction(
            ".claude/CLAUDE.md",
            claude_md.clone(),
            verify_marked_instructions(&claude_md, &expected(CLAUDE_INSTRUCTIONS_BLOCK)),
            false,
        ),
        check_instruction(
            "AGENTS.md",
            agents_md.clone(),
            verify_marked_instructions(&agents_md, &expected(agents_instructions_block())),
            false,
        ),
        check_instruction(
            "GEMINI.md",
            gemini_md.clone(),
            verify_marked_instructions(&gemini_md, &expected(gemini_instructions_block())),
            false,
        ),
        check_instruction(
            ".github/copilot-instructions.md",
            copilot_md.clone(),
            verify_marked_instructions(&copilot_md, &expected(copilot_instructions_block())),
            false,
        ),
        check_instruction(
            ".windsurfrules",
            windsurf_rules.clone(),
            verify_marked_instructions(&windsurf_rules, &expected(windsurf_instructions_block())),
            false,
        ),
        check_instruction(
            ".clinerules",
            cline_rules.clone(),
            verify_marked_instructions(&cline_rules, &expected(cline_template_block())),
            false,
        ),
    ];
    forgive_removed_ide(project_root, &mut checks);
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
    sync_ide(project_root, fix, force, force)
}

/// Verify and repair the IDE bootstrap files, replacing edited ax blocks
/// in shared instruction files ([`seed_ide_agent_workflow_forcing_blocks`]).
/// This is `ax policy sync --fix --force-ide`; it forces nothing else.
pub fn sync_ide_bootstrap_forcing_blocks(project_root: &Path) -> std::io::Result<SyncResult> {
    sync_ide(project_root, true, false, true)
}

fn sync_ide(
    project_root: &Path,
    fix: bool,
    force: bool,
    force_blocks: bool,
) -> std::io::Result<SyncResult> {
    let mut result = SyncResult::default();
    result.checks = verify_ide_bootstrap(project_root);
    result.fail_count = result
        .checks
        .iter()
        .filter(|c| !c.ok && !c.optional)
        .count();

    if fix {
        let seed = seed_ide(project_root, force, force_blocks)?;
        result.fixed.extend(seed.created);
        result.fixed.extend(seed.updated);
        result.kept.extend(seed.kept);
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
    use tempfile::tempdir;

    /// Transport is not function: an unreachable MCP server means `Mode: CLI`
    /// (full functionality through the CLI). `Mode: DEGRADED` is reserved for an
    /// ax capability that fails through the CLI too.
    #[test]
    fn mcp_unreachable_means_cli_mode_not_degraded() {
        let surfaces = [
            ("cursor", cursor_rule_body()),
            ("claude", claude_rule_body()),
            ("continue", continue_rule_body()),
            ("cline rules", cline_rule_body()),
            ("cline block", cline_instructions_block()),
            ("agents", agents_instructions_block()),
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

    /// Dual-path: every agent bootstrap names CLI fallback when MCP is unavailable.
    #[test]
    fn every_bootstrap_names_cli_fallback() {
        let surfaces = [
            ("cursor", cursor_rule_body()),
            ("claude", claude_rule_body()),
            ("continue", continue_rule_body()),
            ("cline rules", cline_rule_body()),
            ("cline block", cline_instructions_block()),
            ("agents", agents_instructions_block()),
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
            ("cursor", cursor_rule_body()),
            ("claude", claude_rule_body()),
            ("continue", continue_rule_body()),
            ("cline rules", cline_rule_body()),
            ("cline block", cline_instructions_block()),
            ("agents", agents_instructions_block()),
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
            ("cursor", cursor_rule_body()),
            ("claude", claude_rule_body()),
            ("continue", continue_rule_body()),
            ("cline rules", cline_rule_body()),
            ("cline block", cline_instructions_block()),
            ("agents", agents_instructions_block()),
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
        std::fs::write(&legacy, cursor_rule_body().as_bytes()).unwrap();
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
        // The blocks an earlier ax wrote, without a version stamp. Changed in
        // P03-R03: an arbitrary hand-written block is no longer overwritten
        // (it is kept and reported, see
        // `a_hand_edited_block_is_kept_and_reported_until_forced`), so this
        // test now starts from texts ax is known to have written. Changed in
        // P03-R05: the current base blocks carry a generated tool list and the
        // new offline condition, which no unstamped ax wrote, so the test uses
        // the unstamped blocks of the previous version (fixtures).
        for (relative, stale) in [
            ("AGENTS.md", LEGACY_AGENTS_BLOCK),
            ("GEMINI.md", LEGACY_AGENTS_BLOCK),
            (".windsurfrules", LEGACY_AGENTS_BLOCK),
            (".github/copilot-instructions.md", LEGACY_AGENTS_BLOCK),
            (".claude/CLAUDE.md", LEGACY_CLAUDE_BLOCK),
            (".clinerules", LEGACY_CLINE_BLOCK),
        ] {
            let path = dir.path().join(relative);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(&path, format!("{stale}\n")).unwrap();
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
        assert!(result.updated.iter().any(|path| path == ".clinerules"));
        assert!(result.updated.iter().any(|path| path.contains("ax.mdc")));
        assert!(result.kept.is_empty(), "{:?}", result.kept);
        for relative in [
            "AGENTS.md",
            "GEMINI.md",
            ".windsurfrules",
            ".github/copilot-instructions.md",
            ".claude/CLAUDE.md",
            ".clinerules",
        ] {
            let content = std::fs::read_to_string(dir.path().join(relative)).unwrap();
            assert!(
                content.contains("<!-- AX_START -->\n<!-- ax:instructions v="),
                "{relative}"
            );
            assert!(content.contains("**Fallback order:**"), "{relative}");
        }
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
            ("cursor", cursor_rule_body()),
            ("claude rule", claude_rule_body()),
            ("claude block", CLAUDE_INSTRUCTIONS_BLOCK),
            ("continue", continue_rule_body()),
            ("cline rules", cline_rule_body()),
            ("cline block", cline_instructions_block()),
            (
                "agents, gemini, copilot, windsurf",
                agents_instructions_block(),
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
        // Changed in P03-R03: the edit is the user's, so `--fix` alone keeps
        // the block; `--force` replaces it.
        sync_ide_bootstrap(dir.path(), true).unwrap();
        assert!(!std::fs::read_to_string(&agents)
            .unwrap()
            .contains(OFFLINE_PROCEDURE_SENTENCE));
        sync_ide_bootstrap_with_force(dir.path(), true, true).unwrap();
        assert!(std::fs::read_to_string(&agents)
            .unwrap()
            .contains(OFFLINE_PROCEDURE_SENTENCE));
    }

    #[test]
    fn instruction_blocks_carry_the_shared_memory_sentence() {
        for block in [CLAUDE_INSTRUCTIONS_BLOCK, agents_instructions_block()] {
            assert_eq!(block.matches(MEMORY_PROCEDURE_SENTENCE).count(), 1);
        }
    }

    /// The MCP-mode blocks take every shared procedure from
    /// `crate::instructions::workflow`, each exactly once (P03.A).
    #[test]
    fn instruction_blocks_take_the_shared_workflow_fragments() {
        use crate::instructions::workflow as wf;
        let mcp_memory = crate::instructions::memory_procedure(crate::instructions::Transport::Mcp);
        for (name, block) in [
            ("claude block", CLAUDE_INSTRUCTIONS_BLOCK),
            (
                "agents, gemini, copilot, windsurf",
                agents_instructions_block(),
            ),
        ] {
            for (fragment, text) in [
                ("turn start", wf::TURN_START_SENTENCE),
                ("memory", wf::MEMORY_PROCEDURE),
                ("memory (rendered)", mcp_memory.as_str()),
                ("directive capture", wf::DIRECTIVE_CAPTURE),
                ("spec", wf::SPEC_SENTENCE),
                ("capability discovery", wf::CAPABILITY_DISCOVERY_SENTENCE),
                ("version freshness", wf::VERSION_FRESHNESS_SENTENCE),
                ("CLI fallback", wf::CLI_FALLBACK_SENTENCE),
                ("transport mode", wf::TRANSPORT_MODE_SENTENCE),
                ("offline", wf::OFFLINE_PROCEDURE),
            ] {
                assert_eq!(
                    block.matches(text).count(),
                    1,
                    "{name}: the {fragment} fragment must appear exactly once"
                );
            }
            for id in wf::backticked_tool_names(block) {
                assert!(
                    ax_capability::get(id).is_some(),
                    "{name}: names `{id}`, which is not in the capability registry"
                );
            }
        }
    }

    /// P03-R05-F04: the tool lists are generated from the capability
    /// registry, not written by hand, and no placeholder is left unexpanded.
    #[test]
    fn the_tool_lists_are_generated_from_the_registry() {
        let generated = crate::instructions::reference::tool_reference(
            Transport::Mcp,
            &crate::instructions::reference::no_features,
        );
        let generated = generated.trim_end();
        for (name, body) in [
            ("agents", agents_instructions_block()),
            ("claude rule", claude_rule_body()),
            ("cursor", cursor_rule_body()),
            ("continue", continue_rule_body()),
            ("cline rules", cline_rule_body()),
            ("cline block", cline_instructions_block()),
        ] {
            assert_eq!(body.matches(generated).count(), 1, "{name}");
            assert!(!body.contains("{{ax:"), "{name}: unexpanded placeholder");
            assert!(!body.contains("| `ax_preflight` |"), "{name}: hand table");
            assert!(
                !body.contains("**Tool reference:** `ax_explore`"),
                "{name}: hand list"
            );
        }
        let lifecycle = crate::instructions::reference::cli_lifecycle();
        assert!(cursor_rule_body().contains(&lifecycle));
    }

    /// P01-F311: AGENTS.md, GEMINI.md, Copilot and Windsurf are read by many
    /// clients; only Cursor calls the server `user-ax`.
    #[test]
    fn shared_block_names_the_server_for_every_client() {
        for block in [
            agents_instructions_block(),
            gemini_instructions_block(),
            copilot_instructions_block(),
            windsurf_instructions_block(),
        ] {
            assert!(!block.contains("whenever the `user-ax` MCP server"));
            assert!(block.contains(crate::instructions::workflow::SERVER_NAME_SENTENCE));
            assert!(block.contains("register the server as `ax`"));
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
            ("cursor", cursor_rule_body()),
            ("claude rule", claude_rule_body()),
            ("claude block", CLAUDE_INSTRUCTIONS_BLOCK),
            ("continue", continue_rule_body()),
            ("cline rules", cline_rule_body()),
            ("cline block", cline_instructions_block()),
            ("agents", agents_instructions_block()),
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

        // Changed in P03-R03: removing the sentence is an edit inside the
        // block, so `--fix` keeps it (and the check keeps failing); `--force`
        // repairs it.
        let kept = sync_ide_bootstrap(dir.path(), true).unwrap();
        assert!(!std::fs::read_to_string(&agents)
            .unwrap()
            .contains(MEMORY_PROCEDURE_SENTENCE));
        assert!(kept.fail_count > 0);
        sync_ide_bootstrap_with_force(dir.path(), true, true).unwrap();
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
        // An unstamped block in a text an earlier ax wrote: refreshed. (Before
        // P03-R03 this test used a hand-written `old` block, which is now
        // kept; see `a_hand_edited_block_is_kept_and_reported_until_forced`.)
        std::fs::write(
            &path,
            format!(
                "# Mine\n\n{}\n\n## Our own section\nKeep me.\n",
                // The current template (base block plus managed sections),
                // unstamped; the bare base block alone is no text any ax
                // wrote and is kept, not refreshed.
                composed_block(cline_template_block(), Audiences::CUSTOMER).replace("\n", "\r\n")
            ),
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
        assert!(content.contains("<!-- ax:instructions v="));
        assert!(content.ends_with("\n\n## Our own section\nKeep me.\n"));
        assert!(content.contains("ax_preflight"));
    }

    /// P03-C02-A-F01: a project whose `.claude` folder links outside it
    /// (dotfiles) seeds everything else; nothing is written outside, and
    /// the files under the link are reported as kept.
    #[cfg(unix)]
    #[test]
    fn a_folder_linked_outside_the_project_is_left_alone_and_the_seed_continues() {
        let dir = tempdir().unwrap();
        let elsewhere = tempdir().unwrap();
        std::os::unix::fs::symlink(elsewhere.path(), dir.path().join(".claude")).unwrap();
        let result = seed_ide_agent_workflow(dir.path()).unwrap();
        assert_eq!(
            std::fs::read_dir(elsewhere.path()).unwrap().count(),
            0,
            "written outside the project"
        );
        assert!(
            result
                .kept
                .iter()
                .any(|k| k.starts_with(".claude/") && k.contains("outside the project")),
            "{:?}",
            result.kept
        );
        assert!(dir.path().join("AGENTS.md").is_file());
        assert!(dir.path().join(".clinerules").is_file());
    }

    /// P03-C03-A-F01/F02: files in linked dotfiles folders neither get
    /// deleted nor make a fresh project look like an existing install.
    #[cfg(unix)]
    #[test]
    fn linked_dotfiles_are_not_deleted_and_do_not_mark_an_install() {
        let dir = tempdir().unwrap();
        let claude = tempdir().unwrap();
        let cursor = tempdir().unwrap();
        std::fs::create_dir_all(claude.path().join("rules")).unwrap();
        std::fs::write(
            claude.path().join("rules").join(CLAUDE_RULE_FILE),
            "theirs\n",
        )
        .unwrap();
        std::fs::create_dir_all(cursor.path().join("rules")).unwrap();
        let legacy = cursor.path().join("rules").join(LEGACY_CURSOR_RULE_FILE);
        std::fs::write(&legacy, "theirs\n").unwrap();
        std::os::unix::fs::symlink(claude.path(), dir.path().join(".claude")).unwrap();
        std::os::unix::fs::symlink(cursor.path(), dir.path().join(".cursor")).unwrap();

        let result = seed_ide_agent_workflow(dir.path()).unwrap();
        assert_eq!(std::fs::read_to_string(&legacy).unwrap(), "theirs\n");
        assert!(dir.path().join("AGENTS.md").is_file(), "{result:?}");
        assert!(dir.path().join("GEMINI.md").is_file(), "{result:?}");
        assert!(dir.path().join(".clinerules").is_file(), "{result:?}");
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
    /// The unstamped base blocks the previous ax version seeded (P03-R04, at
    /// 50819032): known legacy texts that a refresh replaces.
    const LEGACY_AGENTS_BLOCK: &str = include_str!("../tests/fixtures/legacy_blocks/agents.md");
    const LEGACY_CLAUDE_BLOCK: &str = include_str!("../tests/fixtures/legacy_blocks/claude.md");
    const LEGACY_CLINE_BLOCK: &str = include_str!("../tests/fixtures/legacy_blocks/cline.md");

    /// Text the user wrote around and inside the ax block (P03-R03 refresh).
    const BEFORE: &str = "# Team notes\r\nKeep this line  \n\n";
    const AFTER: &str = "\n\n## After\nTrailing text without a newline";

    fn outside_block(content: &str) -> (String, String) {
        let (start, end) = managed::block_range(content, &AX_MARKERS).unwrap();
        (content[..start].to_string(), content[end..].to_string())
    }

    #[test]
    fn a_refresh_keeps_every_byte_outside_the_block_and_is_idempotent() {
        let dir = tempdir().unwrap();
        let agents = dir.path().join("AGENTS.md");
        // Changed in P03-R05: an unstamped block must be a known legacy text
        // to refresh; the current base (generated tool list) is not one.
        std::fs::write(&agents, format!("{BEFORE}{LEGACY_AGENTS_BLOCK}{AFTER}")).unwrap();
        let first = seed_ide_agent_workflow(dir.path()).unwrap();
        assert!(first.updated.iter().any(|p| p == "AGENTS.md"));
        let once = std::fs::read_to_string(&agents).unwrap();
        assert_eq!(
            outside_block(&once),
            (BEFORE.to_string(), AFTER.to_string())
        );
        assert!(once.contains(&managed_block(
            agents_instructions_block(),
            Audiences::CUSTOMER
        )));

        let second = seed_ide_agent_workflow(dir.path()).unwrap();
        assert!(second.skipped.iter().any(|p| p == "AGENTS.md"));
        assert!(second.updated.iter().all(|p| p != "AGENTS.md"));
        assert_eq!(std::fs::read_to_string(&agents).unwrap(), once);
    }

    #[test]
    fn an_unmodified_stamped_block_with_an_older_text_is_updated() {
        let dir = tempdir().unwrap();
        let agents = dir.path().join("AGENTS.md");
        // What an ax with the same version but an older text wrote.
        let older = managed::stamped_block(agents_instructions_block(), &AX_MARKERS);
        std::fs::write(&agents, format!("{BEFORE}{older}{AFTER}")).unwrap();
        let result = seed_ide_agent_workflow(dir.path()).unwrap();
        assert!(result.updated.iter().any(|p| p == "AGENTS.md"));
        let content = std::fs::read_to_string(&agents).unwrap();
        assert!(content.contains("**Fallback order:**"));
        assert_eq!(
            outside_block(&content),
            (BEFORE.to_string(), AFTER.to_string())
        );
    }

    #[test]
    fn a_hand_edited_block_is_kept_and_reported_until_forced() {
        let dir = tempdir().unwrap();
        seed_ide_agent_workflow(dir.path()).unwrap();
        let agents = dir.path().join("AGENTS.md");
        let seeded = std::fs::read_to_string(&agents).unwrap();
        let edited = seeded.replace("## ax\n", "## ax\n\nOur team adds a line here.\n");
        assert_ne!(seeded, edited);
        std::fs::write(&agents, format!("{BEFORE}{edited}")).unwrap();

        let kept = seed_ide_agent_workflow(dir.path()).unwrap();
        assert!(
            kept.kept.iter().any(|p| p.starts_with("AGENTS.md (")),
            "{:?}",
            kept.kept
        );
        assert!(kept.updated.iter().all(|p| p != "AGENTS.md"));
        assert_eq!(
            std::fs::read_to_string(&agents).unwrap(),
            format!("{BEFORE}{edited}")
        );

        // A legacy (unstamped) block whose text ax never wrote is kept too.
        let gemini = dir.path().join("GEMINI.md");
        let hand = "<!-- AX_START -->\n## ax\n\nCall `ax_preflight` exactly once per turn.\n<!-- AX_END -->\n";
        std::fs::write(&gemini, hand).unwrap();
        let kept = seed_ide_agent_workflow(dir.path()).unwrap();
        assert!(kept.kept.iter().any(|p| p.starts_with("GEMINI.md (")));
        assert_eq!(std::fs::read_to_string(&gemini).unwrap(), hand);

        let forced = seed_ide_agent_workflow_with_force(dir.path(), true).unwrap();
        assert!(forced.kept.is_empty(), "{:?}", forced.kept);
        let replaced = std::fs::read_to_string(&agents).unwrap();
        assert!(!replaced.contains("Our team adds a line here."));
        assert!(replaced.starts_with(BEFORE));
        assert!(!std::fs::read_to_string(&gemini)
            .unwrap()
            .contains("Call `ax_preflight` exactly once per turn.\n<!-- AX_END -->"));
    }

    #[test]
    fn forcing_blocks_replaces_edited_blocks_and_nothing_else() {
        // P03-R05-F09: `ax policy sync --fix --force-ide`.
        let dir = tempdir().unwrap();
        seed_ide_agent_workflow(dir.path()).unwrap();
        let agents = dir.path().join("AGENTS.md");
        let seeded = std::fs::read_to_string(&agents).unwrap();
        let edited = seeded.replace("## ax\n", "## ax\n\nOur team adds a line here.\n");
        std::fs::write(&agents, format!("{BEFORE}{edited}")).unwrap();
        let continue_mcp = continue_mcp_path(dir.path());
        let custom_mcp = "{\"name\": \"ax\", \"command\": \"/opt/tools/ax\"}\n";
        std::fs::write(&continue_mcp, custom_mcp).unwrap();

        // P03-R05-F12: `--fix` reports the kept block in the sync result.
        let fixed = sync_ide_bootstrap(dir.path(), true).unwrap();
        assert!(
            fixed.kept.iter().any(|p| p.starts_with("AGENTS.md (")),
            "{:?}",
            fixed.kept
        );

        let forced = sync_ide_bootstrap_forcing_blocks(dir.path()).unwrap();
        assert!(forced.kept.is_empty(), "{:?}", forced.kept);
        let replaced = std::fs::read_to_string(&agents).unwrap();
        assert!(replaced.starts_with(BEFORE), "{replaced}");
        assert!(!replaced.contains("Our team adds a line here."));
        assert_eq!(
            std::fs::read_to_string(&continue_mcp).unwrap(),
            custom_mcp,
            "--force-ide forces only the ax blocks"
        );
    }

    #[test]
    fn appending_a_block_keeps_the_trailing_whitespace() {
        // P03-R05-F14: the append used to trim the user's file end.
        let dir = tempdir().unwrap();
        let agents = dir.path().join("AGENTS.md");
        let team = "# Our own agent notes\n\nTabs\tand spaces  ";
        std::fs::write(&agents, team).unwrap();
        seed_ide_agent_workflow(dir.path()).unwrap();
        let written = std::fs::read_to_string(&agents).unwrap();
        assert!(
            written.starts_with(&format!("{team}\n\n{AX_SECTION_START}")),
            "{written}"
        );
    }

    #[test]
    fn a_fenced_example_and_duplicate_blocks_are_left_alone_and_reported() {
        let dir = tempdir().unwrap();
        seed_ide_agent_workflow(dir.path()).unwrap();
        let agents = dir.path().join("AGENTS.md");
        let seeded = std::fs::read_to_string(&agents).unwrap();
        let example = format!("```md\n{AX_SECTION_START}\nexample\n{AX_SECTION_END}\n```\n\n");
        let copy = format!("{AX_SECTION_START}\nour copy\n{AX_SECTION_END}\n");
        let content = format!("{example}{seeded}\n{copy}");
        std::fs::write(&agents, &content).unwrap();

        let result = seed_ide_agent_workflow(dir.path()).unwrap();
        assert_eq!(std::fs::read_to_string(&agents).unwrap(), content);
        assert!(
            result
                .kept
                .iter()
                .any(|p| p.starts_with("AGENTS.md (1 more ax block")),
            "{:?}",
            result.kept
        );
        assert!(!result.updated.iter().any(|p| p == "AGENTS.md"));
    }

    #[test]
    fn every_block_this_repository_seeded_is_a_known_legacy_text() {
        // The checked-in files of this repository were written by an earlier
        // ax (before stamps); their blocks must refresh, not be kept.
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for rel in [
            "AGENTS.md",
            "GEMINI.md",
            ".claude/CLAUDE.md",
            ".clinerules",
            ".windsurfrules",
            ".github/copilot-instructions.md",
        ] {
            let Ok(content) = std::fs::read_to_string(repo.join(rel)) else {
                continue;
            };
            let Some((start, end)) = managed::block_range(&content, &AX_MARKERS) else {
                continue;
            };
            let inner = &content[start + AX_SECTION_START.len()..end - AX_SECTION_END.len()];
            if managed::parse_stamp(inner.trim_start().lines().next().unwrap_or("")).is_some() {
                continue;
            }
            assert!(
                LEGACY_BLOCK_FINGERPRINTS.contains(&managed::legacy_fingerprint(inner)),
                "{rel}: its ax block is not a known legacy text"
            );
        }
    }

    #[test]
    fn the_blocks_of_this_version_are_known_legacy_texts_for_the_next() {
        // The unstamped blocks seeded up to P03-R04 refresh after an upgrade.
        // Changed in P03-R05: the test reads those blocks from fixtures. Since
        // P03-R03 every block ax writes is stamped, so the current base texts
        // (now with a generated tool list) never reach a project unstamped
        // and need no legacy fingerprint.
        for base in [LEGACY_CLAUDE_BLOCK, LEGACY_AGENTS_BLOCK, LEGACY_CLINE_BLOCK] {
            let inner = &base[AX_SECTION_START.len()..base.len() - AX_SECTION_END.len()];
            assert!(
                LEGACY_BLOCK_FINGERPRINTS.contains(&managed::legacy_fingerprint(inner)),
                "{}",
                &base[..60]
            );
        }
        let mut sorted = LEGACY_BLOCK_FINGERPRINTS.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), LEGACY_BLOCK_FINGERPRINTS.len(), "duplicates");
    }

    #[test]
    fn internal_governance_reaches_only_a_project_that_opted_in() {
        let customer = tempdir().unwrap();
        seed_ide_agent_workflow(customer.path()).unwrap();
        let internal = tempdir().unwrap();
        std::fs::write(
            internal.path().join("ax.json"),
            r#"{"instructions": {"audience": ["customer", "internal"]}}"#,
        )
        .unwrap();
        seed_ide_agent_workflow(internal.path()).unwrap();
        for rel in ["AGENTS.md", ".claude/CLAUDE.md", ".clinerules"] {
            let c = std::fs::read_to_string(customer.path().join(rel)).unwrap();
            assert!(!c.contains("Pink Gate"), "{rel}");
            assert!(!c.contains("AX repository governance"), "{rel}");
            assert!(c.contains("**Fallback order:**"), "{rel}");
            let i = std::fs::read_to_string(internal.path().join(rel)).unwrap();
            assert!(i.contains("Pink Gate is PAUSED"), "{rel}");
            assert!(i.contains("**Fallback order:**"), "{rel}");
        }
        for check in verify_ide_bootstrap(internal.path()) {
            assert!(check.ok, "{}: {:?}", check.label, check.issues);
        }

        // Opting out again rewrites the unmodified blocks without it.
        std::fs::write(internal.path().join("ax.json"), "{}").unwrap();
        seed_ide_agent_workflow(internal.path()).unwrap();
        let after = std::fs::read_to_string(internal.path().join("AGENTS.md")).unwrap();
        assert!(!after.contains("Pink Gate"));
    }
}
