//! IDE-specific bootstrap — written on `ax init` into each agent's native
//! instructions surface. Team policy stays in `.agents/` (MCP); only the
//! `ax_preflight` entry point is seeded into IDE rules/instructions files.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use crate::config::Mode;
use crate::instructions::audience::{self, Audiences};
use crate::instructions::managed::{
    self, CommentStyle, Refresh, Removal, RemoveOptions, AX_CLI_MARKERS, AX_MARKERS,
};
use crate::instructions::reference::vendors;
use crate::instructions::sections::LearnedMemoryText;
use crate::instructions::{legacy, managed_sections, Transport};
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

// Main's paragraphs of the MCP-mode blocks (topic notes, the capture skill,
// the answer model), next to the generated procedures.
macro_rules! capture_text {
    () => {
        r#"At the end of a turn, store what matters in the right layer (skill `capture`): a decision, fix, lesson or convention → `ax_remember` with a trigger name; durable topic knowledge or a user preference → a project note (`ax_project_memory` / `ax notes`); a phase outcome ("did X, result Y, next Z") → a dated line appended to the topic note; a plan or report → `ax_artifact` (versioned). Never store trivia or secrets. Preflight's `earlier_work` section shows what earlier turns did on the prompt's topic."#
    };
}

macro_rules! topic_notes_text {
    () => {
        r#"After every turn ax itself adds durable lines to the topic notes in `.ax/memory/` (per person, outside git): a directive the user stated, approved specs and rules, and vault decisions with a trigger, each line with its source (session and turn, spec revision, rule id, memory). Add topic knowledge yourself with `ax_remember` `topic` (CLI `ax remember --topic <topic>`) or the skill `capture`. Never a line without a source, never from a draft, never a secret."#
    };
}

macro_rules! answer_model_text {
    () => {
        r#"when preflight returns `<ax_model_pending job=...>` (no rules yet), ax's local answer model needs longer. Tell the user in one line that ax is still searching and they can say skip, keep your turn, and call `ax_preflight {"modelJob":"<job>","choice":"wait"}` again while it says still running (up to 7 s per call), or `"choice":"skip"` when the user says skip. `modelWaitMs` (0-7000) sets the quick wait."#
    };
}

const AX_SECTION_START: &str = AX_MARKERS.start;
const AX_SECTION_END: &str = AX_MARKERS.end;

/// Fingerprints ([`managed::legacy_fingerprint`]) of the text between the
/// markers of every ax block that ax wrote before blocks carried a version
/// stamp: the CLAUDE, AGENTS/GEMINI/Copilot/Windsurf and Cline blocks of
/// every release tag and of every commit up to P03-R02 that changed them.
/// Taken from the history of `ide_seed.rs` and the Cline templates, and
/// checked against this repository's own seeded files. P15-C01b adds the
/// blocks main wrote (unstamped) from every main commit since the previous
/// merge base that changed them, up to the merge of main f0748efa. A block
/// without a stamp is refreshed only when its text is one of these (or the
/// current text); any other is the user's and is kept.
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
    // P15-C01b: main's unstamped blocks up to the merge of main f0748efa.
    0xe0cf_ccd1_94ce_e5cd, // f7cc46d6 (main):CLAUDE
    0xdba4_661f_d2b0_9160, // f7cc46d6 (main):AGENTS
    0xb8ba_db07_a0ec_f506, // f7cc46d6 (main):CLINE
    0x07ea_294e_aebf_51bc, // f7cc46d6 (main):CLINE rule
    0xf027_7363_8c17_c6b9, // 7601b97f (main):CLAUDE
    0xa6e0_dd0b_3f4f_31ec, // 7601b97f (main):AGENTS
    0x6bfe_ee1b_10d6_2737, // 94b19a13 (main, = f0748efa):CLAUDE
    0xd4ba_b42d_d073_d87e, // 94b19a13 (main, = f0748efa):AGENTS
    0xe0cc_f4c1_9924_0fd0, // 94b19a13 (main, = f0748efa):CLINE
    0x6529_43ac_2635_9e0e, // 94b19a13 (main, = f0748efa):CLINE rule
];

// Fingerprints ([`managed::legacy_fingerprint`] of the text without its
// trailing whitespace) of the whole files ax wrote before they carried a
// stamp: every release tag and every later commit that changed the template,
// from the history of `templates/ide/`, and this repository's own checked-in
// copies, plus main's texts up to the merge of main f0748efa (P15-C01b).
// An unstamped file is refreshed (or removed) only when its text is
// one of these or the current template; any other is the user's and is kept.

/// `.cursor/rules/ax.mdc`.
const LEGACY_CURSOR_RULE: &[u64] = &[
    0x5153_f795_f61c_3122,
    0xcc05_4cf4_24a3_ec54,
    0x0c57_9535_3b44_5d0a,
    0x50fa_d512_3af2_1d11,
    0xeeec_e8bc_3aff_ea91,
    0x8787_65b1_0e89_c455,
    0xed53_349b_0fdf_64da,
    0xf2e0_46db_dbb5_658c,
    0xbdde_3cf4_e935_07d5,
    0xdfba_382d_4b49_bd75,
    0x705e_04b4_f3c6_4ff5,
    0x4d01_b497_645b_1126,
    0xec92_dfa7_f67b_22c6,
    0xd064_afa7_abd9_0ecb,
    0x18ce_d5cf_4fc9_0455,
    0x5ea9_9778_1008_f0ce,
    0x6c2e_0068_9497_d425,
    0x7117_ab4e_3043_dc28,
    0x8297_a633_c3b6_d4e9,
    0x95f6_6c43_4ef1_2ba5,
    0xab1f_2be4_4ecc_a919,
    0x2a2c_c45f_6945_b54e,
    0x3e62_8641_51e5_66b8,
    0xb176_4cd9_f531_7d29,
    0x7813_ca29_4db0_29ec, // f7cc46d6 (main)
    0x13e2_6413_828e_4c3a, // 94b19a13 (main, = f0748efa)
];

/// `.cursor/rules/mcp-callmcp-shape.mdc`.
const LEGACY_MCP_CALLMCP_SHAPE: &[u64] = &[0x4f4b_b5ee_eaa3_b185, 0x9425_71f2_b374_7dfa];

/// `.continue/rules/ax.md`.
const LEGACY_CONTINUE_RULE: &[u64] = &[
    0xb293_4ec6_e2f7_aabd,
    0x0537_e23d_5e47_dad7,
    0x7984_565c_85fb_f997,
    0x14bb_689b_d7d8_c0c5,
    0x5f0c_2114_57a2_dbbb,
    0xeeca_ad17_56fa_5068,
    0x5ea2_3197_cabd_8682,
    0xc2e4_3d28_06d0_08db,
    0x07ab_1e12_5a3a_1a1b,
    0x0b4d_f520_2696_36c6,
    0x669c_befd_d73d_393b,
    0xf2d0_7cf9_9254_9582,
    0x8dd9_2303_6731_0aef,
    0x4650_5516_b355_968d,
    0xa9bd_c095_ae66_6933,
    0x3435_802a_44b4_1442,
    0x7ce1_ee7a_3f76_725c,
    0x403a_4109_7543_b45b,
    0xce53_6224_852a_79df,
    0x31d4_2df4_bb64_0cb0, // f7cc46d6 (main)
    0x7b4a_1cdb_b5dc_3ee2, // 94b19a13 (main, = f0748efa)
];

/// `.claude/rules/ax.md`.
const LEGACY_CLAUDE_RULE: &[u64] = &[
    0xa8e3_54d3_3c48_4db4,
    0x2ce2_b89d_4e60_f508,
    0x15f6_b824_bb44_361b,
    0x90b7_668f_b76c_e98a,
    0x3797_5bec_f7ea_8940,
    0x1983_9ab8_2e5d_2957,
    0x7546_9ba9_77ea_b302,
    0xc76e_57de_c112_6b0c,
    0x2a63_7f15_9469_a5be,
    0xf9ba_9b9d_a0af_64a7,
    0x0581_205d_9838_f9cb,
    0xc49b_bbad_17c8_2760,
    0x06d5_2018_2106_b7ab,
    0xa15d_4c36_182f_f467,
    0x67b2_924b_ac85_3e00,
    0xf8a9_9e14_166b_0653,
    0xa7c5_f918_3af9_585d,
    0x523d_8b14_ea61_97b0,
    0x6711_cfbd_f28b_e6bb,
    0x68a3_1f0f_3098_b4e6,
    0x9962_5a4e_17d2_aead,
    0xaaa5_74c0_d4dc_b15b,
    0x9b64_c8c8_c7ba_f49e,
    0xb8e0_15a5_5633_a3bf, // f7cc46d6 (main)
    0x6588_b117_9921_5e49, // 94b19a13 (main, = f0748efa)
];

/// `.continue/mcpServers/ax.json` (unstamped: JSON has no comments). Besides
/// the seed's own text, the project entry `ax install` writes
/// (`ax_installer` `continue_mcp_entry(true)` through
/// `serde_json::to_string_pretty`): the same server, but pretty-printed with
/// the arguments one per line. Both key orders are listed, because the order
/// depends on whether serde_json's `preserve_order` is on in the build.
const LEGACY_CONTINUE_MCP: &[u64] = &[
    0x3b79_9d28_c079_7919, // the seed template
    0xb74b_75b7_2c87_9c0f, // ax install: name, type, command, args
    0x4f29_ad21_c622_b337, // ax install: keys sorted
];

const CURSOR_RULE_FILE: &str = "ax.mdc";
const LEGACY_CURSOR_RULE_FILE: &str = "ax-agent-workflow.mdc";
const MCP_CALLMCP_SHAPE_BODY: &str = include_str!("../templates/ide/cursor/mcp-callmcp-shape.mdc");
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
    "\n\n**Capture:** ",
    capture_text!(),
    "\n\n**Topic notes (automatic):** ",
    topic_notes_text!(),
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
    "\n\n**Answer model:** ",
    answer_model_text!(),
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
    "\n\n**Capture:** ",
    capture_text!(),
    "\n\n**Topic notes (automatic):** ",
    topic_notes_text!(),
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
    "\n\n**Answer model:** ",
    answer_model_text!(),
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
/// only after an opt-in, the ax repository's governance) and, only where the
/// learned memory provider is enabled, the Learned Memory section (with
/// its training text only where training is enabled), before its end
/// marker. Not yet stamped.
fn composed_block(base: &str, audiences: Audiences, learned: LearnedMemoryText) -> String {
    let Some(head) = base.strip_suffix(AX_SECTION_END) else {
        return base.to_string();
    };
    let learned = learned
        .section()
        .map(|section| format!("\n\n{section}"))
        .unwrap_or_default();
    format!(
        "{}\n\n{}{learned}\n{AX_SECTION_END}",
        head.trim_end_matches('\n'),
        managed_sections(Transport::Mcp, audiences)
    )
}

/// The block ax writes for `base` in a project with `audiences`: composed
/// and stamped with the instructions version and body hash.
fn managed_block(base: &str, audiences: Audiences, learned: LearnedMemoryText) -> String {
    managed::stamped_block(&composed_block(base, audiences, learned), &AX_MARKERS)
}

/// A whole rule file's template with the Learned Memory section appended
/// when the learned memory provider is enabled (with its training text only
/// where training is enabled); the template itself otherwise.
fn with_learned(body: &str, learned: LearnedMemoryText) -> String {
    match learned.section() {
        Some(section) => format!("{}\n\n{section}\n", body.trim_end()),
        None => body.to_string(),
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct IdeSeedResult {
    pub created: Vec<String>,
    /// Refreshed files and blocks, and (with the reason) the ax content the
    /// seed removed (also listed in [`IdeSeedResult::removed`]).
    pub updated: Vec<String>,
    pub skipped: Vec<String>,
    /// Managed blocks left as they are although their text is not current:
    /// the user edited them, or a newer ax wrote them. Each entry is the
    /// file with the reason; `--force` replaces them.
    pub kept: Vec<String>,
    /// Surfaces whose ax content the seed removed because their integration
    /// is not selected or the project uses the other mode (P05).
    pub removed: Vec<String>,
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

    fn record_removed(&mut self, rel: &str, why: &str) {
        self.removed.push(rel.to_string());
        self.updated.push(format!("{rel} (removed — {why})"));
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
/// and every write is atomic ([`managed::write_shared`], which creates
/// missing folders only inside the project). Returns the action and the
/// number of further ax blocks in the file, which are left alone.
fn replace_or_append_marked_section(
    project_root: &Path,
    path: &Path,
    template: &str,
    force: bool,
) -> std::io::Result<(UpsertAction, usize)> {
    // P03-C01-F02: a shared file that links outside the project is the
    // user's; it is reported and left alone, and the seed goes on.
    if let Some(reason) = managed::outside_reason(project_root, path) {
        return Ok((UpsertAction::Kept(reason), 0));
    }
    let block = managed::stamped_block(template, &AX_MARKERS);
    if !path.exists() {
        return match managed::write_shared(project_root, path, &format!("{block}\n")) {
            Ok(()) => Ok((UpsertAction::Created, 0)),
            Err(e) if managed::is_outside_project(&e) => Ok((UpsertAction::Kept(e.to_string()), 0)),
            Err(e) => Err(e),
        };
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

fn legacy_cursor_rule_path(project_root: &Path) -> PathBuf {
    cursor_rules_dir(project_root).join(LEGACY_CURSOR_RULE_FILE)
}

/// Whether another rule file in `rules_dir` (not one ax writes) already
/// carries the ax bootstrap; ax then does not add its own.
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
        if matches!(
            stem,
            "ax" | "ax-agent-workflow" | "mcp-callmcp-shape" | "ax-cli"
        ) {
            continue;
        }
        let content = std::fs::read_to_string(&path).unwrap_or_default();
        if crate::seed::verify_content(&content).is_empty() {
            return true;
        }
    }
    false
}

/// The pre-`ax.mdc` Cursor rule is replaced by `ax.mdc`. One under a link
/// that leads outside the project (a shared dotfiles folder) is not ax's to
/// delete (P03-C03-A-F01); it is reported as kept (P03-C04-A-F01).
fn remove_legacy_cursor_rule(project_root: &Path, result: &mut IdeSeedResult) {
    let legacy = legacy_cursor_rule_path(project_root);
    let rel = format!(".cursor/rules/{LEGACY_CURSOR_RULE_FILE}");
    if std::fs::symlink_metadata(&legacy).is_err() {
        return;
    }
    if let Some(reason) = managed::outside_reason(project_root, &legacy) {
        result.record_kept(&rel, &format!("{reason}; replaced by {CURSOR_RULE_FILE}"));
        return;
    }
    if legacy.exists() && std::fs::remove_file(&legacy).is_ok() {
        result.record_updated(format!("{rel} (removed — replaced by {CURSOR_RULE_FILE})"));
    }
}

/// The issues of a whole rule file that carries the ax bootstrap.
fn bootstrap_issues(content: &str) -> Vec<String> {
    let mut issues = crate::seed::verify_content(content);
    issues.extend(memory_procedure_issue(content));
    issues.extend(offline_procedure_issue(content));
    issues
}

/// The issues of the Continue MCP config: users may adapt it (another
/// command path, extra arguments), so only a missing ax serve entry counts.
fn continue_mcp_issues(content: &str) -> Vec<String> {
    if !content.contains("\"ax\"") || !content.contains("serve") || !content.contains("--mcp") {
        return vec!["missing ax MCP serve entry".into()];
    }
    Vec::new()
}

/// A file without checks of its own content beyond its template.
fn no_issues(_: &str) -> Vec<String> {
    Vec::new()
}

/// One file that ax owns as a whole (not a marked block in a shared file),
/// refreshed and removed through its stamp ([`managed::refresh_file`],
/// [`managed::remove_owned_file`]).
struct OwnedFile {
    rel: &'static str,
    /// The template (without a stamp).
    body: String,
    style: CommentStyle,
    /// Fingerprints of the texts earlier ax versions wrote without a stamp.
    legacy: &'static [u64],
    /// What a copy the user changed must still carry to pass verification.
    issues: fn(&str) -> Vec<String>,
    /// `(folder, extension)`: do not create the file when another file of
    /// that type in the folder already carries the ax bootstrap.
    present_elsewhere: Option<(&'static str, &'static str)>,
}

/// Every whole file of MCP mode, in seeding order.
fn owned_files(learned: LearnedMemoryText) -> Vec<OwnedFile> {
    vec![
        OwnedFile {
            rel: ".cursor/rules/ax.mdc",
            body: with_learned(cursor_rule_body(), learned),
            style: CommentStyle::Html,
            legacy: LEGACY_CURSOR_RULE,
            issues: bootstrap_issues,
            present_elsewhere: Some((".cursor/rules", "mdc")),
        },
        OwnedFile {
            rel: ".cursor/rules/mcp-callmcp-shape.mdc",
            body: MCP_CALLMCP_SHAPE_BODY.to_string(),
            style: CommentStyle::Html,
            legacy: LEGACY_MCP_CALLMCP_SHAPE,
            issues: no_issues,
            present_elsewhere: None,
        },
        OwnedFile {
            rel: ".continue/rules/ax.md",
            body: with_learned(continue_rule_body(), learned),
            style: CommentStyle::Html,
            legacy: LEGACY_CONTINUE_RULE,
            issues: bootstrap_issues,
            present_elsewhere: Some((".continue/rules", "md")),
        },
        // Project-scoped Continue MCP server so teammates on Continue pick up
        // ax without a global install. JSON has no comments: no stamp.
        OwnedFile {
            rel: ".continue/mcpServers/ax.json",
            body: CONTINUE_MCP_BODY.to_string(),
            style: CommentStyle::Unstamped,
            legacy: LEGACY_CONTINUE_MCP,
            issues: continue_mcp_issues,
            present_elsewhere: None,
        },
        OwnedFile {
            rel: ".claude/rules/ax.md",
            body: with_learned(claude_rule_body(), learned),
            style: CommentStyle::Html,
            legacy: LEGACY_CLAUDE_RULE,
            issues: bootstrap_issues,
            present_elsewhere: None,
        },
    ]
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

/// The `.clinerules` file, when it is a file.
const CLINE_FILE: &str = ".clinerules";
/// ax's rule file inside a `.clinerules/` folder of rule files (P05).
const CLINE_FOLDER_FILE: &str = ".clinerules/ax.md";

/// The CLI-only family's marked files: an `AX_CLI_START` block that MCP
/// mode removes (P05 decision 3).
const CLI_BLOCK_FILES: &[&str] = &[
    "AGENTS.md",
    ".claude/CLAUDE.md",
    "GEMINI.md",
    ".github/copilot-instructions.md",
    ".windsurfrules",
    CLINE_FILE,
    ".clinerules/ax-cli.md",
];

/// The CLI-only family's whole files that MCP mode removes, with the texts
/// earlier releases wrote. The shared `.agents/skills/ax-cli/SKILL.md` stays:
/// MCP mode names the CLI as its fallback.
const CLI_OWNED_FILES: &[(&str, &[u64])] = &[
    (".claude/rules/ax-cli.md", legacy::CLI_CLAUDE_RULE),
    (".cursor/rules/ax-cli.mdc", legacy::CLI_CURSOR_RULE),
    (".continue/rules/ax-cli.md", legacy::CLI_CONTINUE_RULE),
    (".github/skills/ax-cli/SKILL.md", legacy::CLI_COPILOT_SKILL),
];

/// The CLI-only family's files earlier releases wrote whole over a shared
/// file (`.github/copilot-instructions.md`, `.clinerules`).
const CLI_WHOLE_SHARED: &[&str] = &[".github/copilot-instructions.md", CLINE_FILE];

/// What the seed does with one surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Want {
    /// Create it when missing, refresh it when present.
    Write,
    /// Refresh it only when it already holds ax content; never create it
    /// (a project from before P05 that recorded no integrations).
    RefreshOnly,
    /// Remove ax's unmodified content (deselected, or the other mode).
    Remove,
    /// Leave it alone.
    Leave,
}

/// What a project selected, as the seed reads it.
struct Plan {
    ides: Vec<String>,
    /// `agents.ides` exists.
    recorded: bool,
    /// The mode the seed acts on: the recorded one, else `cli-only` for a
    /// project whose `AGENTS.md` carries only the CLI-only block, else MCP.
    mode: Mode,
    /// `agents.mode` exists. Only a recorded mode removes the other family.
    mode_recorded: bool,
    audiences: Audiences,
    learned: LearnedMemoryText,
    history: PathBuf,
    /// Why the install history is not written: `.ax` (or the history file)
    /// links outside the project (P03-C04-A-F02).
    history_outside: Option<String>,
}

/// `agents.mode` as the project recorded it; `None` when it is absent
/// ([`crate::config::integrations`] defaults it to MCP).
fn recorded_mode(project_root: &Path) -> Option<Mode> {
    let text = std::fs::read_to_string(crate::config::config_path(project_root)).ok()?;
    let root: serde_json::Value = serde_json::from_str(&text).ok()?;
    root.get("agents")?
        .get("mode")?
        .as_str()
        .and_then(Mode::parse)
}

/// A project `ax install --mode cli-only` set up before the mode was
/// recorded: its `AGENTS.md` carries the CLI-only block and no MCP block.
fn cli_only_install(project_root: &Path) -> bool {
    std::fs::read_to_string(project_root.join("AGENTS.md")).is_ok_and(|content| {
        managed::block_range(&content, &AX_CLI_MARKERS).is_some()
            && managed::block_range(&content, &AX_MARKERS).is_none()
    })
}

/// The mode the seed acts on for `project_root`: the recorded `agents.mode`,
/// else `cli-only` for a project whose `AGENTS.md` carries only the CLI-only
/// block (an `ax install --mode cli-only` from before the mode was recorded),
/// else MCP. `ax init`, `ax doctor` and the CLI-only reseed of the ax
/// commands read the mode through this, so they agree with the seed.
pub fn project_mode(project_root: &Path) -> Mode {
    match recorded_mode(project_root) {
        Some(mode) => mode,
        None if cli_only_install(project_root) => Mode::CliOnly,
        None => Mode::Mcp,
    }
}

/// Where ax's Cline rules can be, in either mode: the `.clinerules` file,
/// or ax's file in a `.clinerules/` folder.
const CLINE_AX_SURFACES: &[&str] = &[CLINE_FILE, CLINE_FOLDER_FILE, ".clinerules/ax-cli.md"];

/// The file in `.ax/` that records that the Cline migration notice
/// ([`cline_migration_notice`]) was shown.
const CLINE_NOTICE_STAMP: &str = "cline-integration-notice";

/// Whether `ides` name `antigravity` but not `cline` (any case).
fn antigravity_without_cline(ides: &[String]) -> bool {
    let has = |name: &str| ides.iter().any(|id| id.trim().eq_ignore_ascii_case(name));
    has("antigravity") && !has("cline")
}

/// Whether one of ax's Cline rule surfaces inside the project holds an ax
/// block (either mode's) whose stamp still matches its text.
fn unmodified_cline_block(project_root: &Path) -> bool {
    CLINE_AX_SURFACES.iter().any(|rel| {
        let path = project_root.join(rel);
        if !path.is_file() || managed::outside_reason(project_root, &path).is_some() {
            return false;
        }
        std::fs::read_to_string(&path).is_ok_and(|content| {
            [&AX_MARKERS, &AX_CLI_MARKERS].into_iter().any(|markers| {
                matches!(
                    managed::block_stamp_state(&content, markers),
                    Some(managed::StampState::Unmodified { .. })
                )
            })
        })
    })
}

/// P05-C01-A-F06: a project that recorded `antigravity` to get the Cline
/// rules before `cline` could be recorded. While `antigravity` is recorded,
/// `cline` is not, and a Cline rule surface still holds ax's unmodified
/// block, the seeds treat `cline` as recorded: the rules are refreshed, not
/// removed. [`cline_migration_notice`] tells the user once to record it.
pub fn cline_follows_antigravity(project_root: &Path) -> bool {
    let integrations = crate::config::integrations(project_root);
    integrations.recorded
        && antigravity_without_cline(&integrations.ides)
        && unmodified_cline_block(project_root)
}

/// The notice that asks to record `cline` ([`cline_follows_antigravity`]),
/// once per project: the first call that returns it records that in `.ax/`
/// (a project whose `.ax/` is missing or leads outside gets it every time).
/// `None` when the migration does not apply or the notice was shown.
pub fn cline_migration_notice(project_root: &Path) -> Option<String> {
    if !cline_follows_antigravity(project_root) {
        return None;
    }
    let ax_dir = project_root.join(".ax");
    let stamp = ax_dir.join(CLINE_NOTICE_STAMP);
    if std::fs::symlink_metadata(&stamp).is_ok() {
        return None;
    }
    if ax_dir.is_dir() && managed::outside_reason(project_root, &stamp).is_none() {
        let _ = ax_utils::atomic_write(&stamp, b"shown\n");
    }
    let ides = crate::config::integrations(project_root).ides;
    let mut list: Vec<String> = ides.iter().map(|id| id.trim().to_string()).collect();
    list.push("cline".to_string());
    Some(format!(
        "`antigravity` no longer selects the Cline rules (.clinerules); ax keeps refreshing \
         them in this project because they are still ax's. Record Cline to keep them: \
         `ax configure --integrations {}`.",
        list.join(",")
    ))
}

impl Plan {
    fn read(project_root: &Path) -> Plan {
        let mut integrations = crate::config::integrations(project_root);
        // P05-C01-A-F06: the Cline rules a project got through `antigravity`.
        if integrations.recorded
            && antigravity_without_cline(&integrations.ides)
            && unmodified_cline_block(project_root)
        {
            integrations.ides.push("cline".to_string());
        }
        let recorded = recorded_mode(project_root);
        let mode = project_mode(project_root);
        let history = crate::history::project_history_path(project_root);
        Plan {
            ides: integrations.ides,
            recorded: integrations.recorded,
            mode,
            mode_recorded: recorded.is_some(),
            audiences: audience::for_project(project_root),
            learned: LearnedMemoryText::for_project(project_root),
            history_outside: managed::outside_reason(project_root, &history),
            history,
        }
    }

    /// What happens to the MCP-mode surface `rel`.
    fn want(&self, rel: &str) -> Want {
        if self.mode == Mode::CliOnly {
            return if self.mode_recorded {
                Want::Remove
            } else {
                Want::Leave
            };
        }
        let Some(surface) = vendors::surface(rel, Mode::Mcp) else {
            return Want::Leave;
        };
        if surface.baseline() {
            Want::Write
        } else if !self.recorded {
            Want::RefreshOnly
        } else if surface.selected_by(&self.ides) {
            Want::Write
        } else {
            Want::Remove
        }
    }

    /// Why a surface is removed, for reports.
    fn removal_reason(&self) -> &'static str {
        if self.mode == Mode::CliOnly {
            "the project uses cli-only mode"
        } else {
            "its integration is not selected"
        }
    }

    /// The latest install-history action for `rel`.
    fn latest(&self, rel: &str) -> Option<String> {
        let events = crate::history::read_events(&self.history).ok()?;
        crate::history::latest(&events, "ide", rel).map(str::to_string)
    }

    /// Whether a missing `rel` must stay missing
    /// ([`crate::history::leave_absent`]). With the history outside the
    /// project it is only read: a file the history knows is not re-created.
    fn left_absent(&self, rel: &str, force: bool) -> std::io::Result<bool> {
        if self.history_outside.is_none() {
            return crate::history::leave_absent(&self.history, "ide", rel, force);
        }
        Ok(!force
            && matches!(
                self.latest(rel).as_deref(),
                Some("removed" | "present" | "restored")
            ))
    }

    fn note_written(&self, rel: &str, force: bool) -> std::io::Result<()> {
        if self.history_outside.is_some() {
            return Ok(());
        }
        crate::history::note_written(&self.history, "ide", rel, force)
    }

    fn note_withdrawn(&self, rel: &str) -> std::io::Result<()> {
        if self.history_outside.is_some() {
            return Ok(());
        }
        crate::history::note_withdrawn(&self.history, "ide", rel)
    }

    /// ax created `rel` (the history saw it written by ax): an emptied file
    /// may be deleted.
    fn created_by_ax(&self, rel: &str) -> bool {
        matches!(self.latest(rel).as_deref(), Some("present" | "restored"))
    }
}

/// Remove the ax blocks (`markers`) of `rel` that ax still owns (decision
/// 5), one after the other until none is left or one is kept, so extra
/// copies go too. A kept block is reported with its reason. Returns whether
/// something was removed.
#[allow(clippy::too_many_arguments)]
fn withdraw_blocks(
    plan: &Plan,
    project_root: &Path,
    rel: &str,
    markers: &managed::Markers,
    template: Option<&str>,
    legacy_texts: &[u64],
    why: &str,
    result: &mut IdeSeedResult,
) -> std::io::Result<bool> {
    let path = project_root.join(rel);
    if std::fs::symlink_metadata(&path).is_err() || path.is_dir() {
        return Ok(false);
    }
    let options = RemoveOptions {
        template,
        legacy: legacy_texts,
        created_by_ax: plan.created_by_ax(rel),
        force: false,
    };
    // P03-C01-F06: the v8.4.5 Windsurf/Gemini snippet left its lifecycle
    // paragraph after the end marker; it goes with an ax-owned block.
    if markers.start == AX_CLI_MARKERS.start
        && managed::outside_reason(project_root, &path).is_none()
    {
        if let Ok(content) = std::fs::read_to_string(&path) {
            if let Some(stripped) = legacy::without_lifecycle_after_end(&content) {
                if managed::strip_block(&stripped, markers, &options).0 == Removal::Removed {
                    managed::write_shared(project_root, &path, &stripped)?;
                }
            }
        }
    }
    let mut removed = false;
    loop {
        match managed::remove_block(project_root, &path, markers, &options)? {
            Removal::Removed => removed = true,
            Removal::RemovedFile => {
                plan.note_withdrawn(rel)?;
                removed = true;
                break;
            }
            Removal::Absent => break,
            kept => {
                result.record_kept(rel, &kept.reason().unwrap_or_default());
                break;
            }
        }
    }
    if removed {
        result.record_removed(rel, why);
    }
    Ok(removed)
}

/// Delete the whole file ax owns at `rel` while it is still ax's; report it
/// kept otherwise.
#[allow(clippy::too_many_arguments)]
fn withdraw_file(
    plan: &Plan,
    project_root: &Path,
    rel: &str,
    template: &str,
    style: CommentStyle,
    legacy_texts: &[u64],
    why: &str,
    result: &mut IdeSeedResult,
) -> std::io::Result<()> {
    let path = project_root.join(rel);
    if std::fs::symlink_metadata(&path).is_err() || path.is_dir() {
        return Ok(());
    }
    match managed::remove_owned_file(project_root, &path, template, style, legacy_texts, false)? {
        Removal::Removed | Removal::RemovedFile => {
            plan.note_withdrawn(rel)?;
            result.record_removed(rel, why);
        }
        Removal::Absent => {}
        kept => result.record_kept(rel, &kept.reason().unwrap_or_default()),
    }
    Ok(())
}

/// Create, refresh or remove one whole file ax owns, per `want`. A file the
/// user changed is kept unless `force` (`--force`, not `--force-ide`);
/// `force` also re-creates a file the user deleted on purpose.
fn seed_owned_file(
    plan: &Plan,
    project_root: &Path,
    file: &OwnedFile,
    want: Want,
    result: &mut IdeSeedResult,
    force: bool,
) -> std::io::Result<()> {
    let rel = file.rel;
    let path = project_root.join(rel);
    match want {
        Want::Leave => return Ok(()),
        Want::Remove => {
            return withdraw_file(
                plan,
                project_root,
                rel,
                &file.body,
                file.style,
                file.legacy,
                plan.removal_reason(),
                result,
            )
        }
        Want::Write | Want::RefreshOnly => {}
    }
    match managed::refresh_file(
        project_root,
        &path,
        &file.body,
        file.style,
        file.legacy,
        force,
    ) {
        Err(e) if managed::is_outside_project(&e) => {
            result.record_kept(rel, &e.to_string());
            return Ok(());
        }
        Err(e) => return Err(e),
        Ok(Refresh::Absent) => {}
        Ok(Refresh::Current) => {
            result.record_skipped(rel);
            return Ok(());
        }
        Ok(Refresh::Updated { .. }) => {
            result.record_updated(rel);
            return Ok(());
        }
        Ok(kept) => {
            // P05-R06-F12: a whole file has no ax block to be edited in.
            result.record_kept(rel, &kept.file_reason().unwrap_or_default());
            return Ok(());
        }
    }
    if want == Want::RefreshOnly {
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
    if plan.left_absent(rel, force)? {
        result.record_skipped(rel);
        return Ok(());
    }
    match managed::create_owned_file(project_root, &path, &file.body, file.style) {
        Ok(()) => {}
        Err(e) if managed::is_outside_project(&e) => {
            result.record_kept(rel, &e.to_string());
            return Ok(());
        }
        Err(e) => return Err(e),
    }
    plan.note_written(rel, force)?;
    result.record_created(rel);
    Ok(())
}

/// Create, append, refresh or remove the ax block of one shared file, per
/// `want`. `force_blocks` replaces a block the user edited; `recreate`
/// re-creates a file the user deleted on purpose.
#[allow(clippy::too_many_arguments)]
fn seed_marked_file(
    plan: &Plan,
    project_root: &Path,
    rel: &str,
    base: &str,
    want: Want,
    recreate: bool,
    result: &mut IdeSeedResult,
    force_blocks: bool,
) -> std::io::Result<()> {
    let path = project_root.join(rel);
    let template = composed_block(base, plan.audiences, plan.learned);
    match want {
        Want::Leave => return Ok(()),
        Want::Remove => {
            withdraw_blocks(
                plan,
                project_root,
                rel,
                &AX_MARKERS,
                Some(&template),
                LEGACY_BLOCK_FINGERPRINTS,
                plan.removal_reason(),
                result,
            )?;
            return Ok(());
        }
        Want::RefreshOnly => {
            if let Some(reason) = managed::outside_reason(project_root, &path) {
                if path.exists() {
                    result.record_kept(rel, &reason);
                }
                return Ok(());
            }
            let has_block = std::fs::read_to_string(&path)
                .is_ok_and(|content| managed::block_range(&content, &AX_MARKERS).is_some());
            if !has_block {
                return Ok(());
            }
        }
        Want::Write => {
            if !path.exists() && plan.left_absent(rel, recreate)? {
                result.record_skipped(rel);
                return Ok(());
            }
        }
    }
    let upsert = replace_or_append_marked_section(project_root, &path, &template, force_blocks)?;
    if upsert.0 == UpsertAction::Created {
        plan.note_written(rel, recreate)?;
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
fn cline_rule_file(audiences: Audiences, learned: LearnedMemoryText) -> String {
    let block = cline_template_block();
    cline_rule_body().replacen(block, &managed_block(block, audiences, learned), 1)
}

/// After its ax block went, delete a `.clinerules` file ax created when
/// what remains is the rest of the Cline template, unchanged.
fn remove_cline_remainder(
    plan: &Plan,
    project_root: &Path,
    result: &mut IdeSeedResult,
) -> std::io::Result<()> {
    let path = project_root.join(CLINE_FILE);
    if !plan.created_by_ax(CLINE_FILE) {
        return Ok(());
    }
    let Ok(content) = std::fs::read_to_string(&path) else {
        return Ok(());
    };
    let outer = cline_rule_body().replacen(cline_template_block(), "", 1);
    if !content.split_whitespace().eq(outer.split_whitespace()) {
        return Ok(());
    }
    // The remainder is ax's own text: remove it as a whole file (a link
    // or a file outside the project is still never deleted).
    if managed::remove_owned_file(
        project_root,
        &path,
        &content,
        CommentStyle::Unstamped,
        &[],
        false,
    )? == Removal::RemovedFile
    {
        plan.note_withdrawn(CLINE_FILE)?;
        if !result.removed.iter().any(|rel| rel == CLINE_FILE) {
            result.record_removed(CLINE_FILE, plan.removal_reason());
        }
    }
    Ok(())
}

fn seed_cline_bootstrap(
    plan: &Plan,
    project_root: &Path,
    result: &mut IdeSeedResult,
    force: bool,
    force_blocks: bool,
) -> std::io::Result<()> {
    let path = project_root.join(CLINE_FILE);

    // Cline also reads a `.clinerules/` folder of rule files: ax keeps its
    // block in its own `ax.md` there and leaves the user's files alone.
    if path.is_dir() {
        let want = plan.want(CLINE_FOLDER_FILE);
        return seed_marked_file(
            plan,
            project_root,
            CLINE_FOLDER_FILE,
            cline_template_block(),
            want,
            force,
            result,
            force_blocks,
        );
    }

    let want = plan.want(CLINE_FILE);
    match want {
        Want::Leave => return Ok(()),
        Want::Remove => {
            let template = composed_block(cline_template_block(), plan.audiences, plan.learned);
            if withdraw_blocks(
                plan,
                project_root,
                CLINE_FILE,
                &AX_MARKERS,
                Some(&template),
                LEGACY_BLOCK_FINGERPRINTS,
                plan.removal_reason(),
                result,
            )? {
                remove_cline_remainder(plan, project_root, result)?;
            }
            return Ok(());
        }
        Want::Write | Want::RefreshOnly => {}
    }

    if let Some(reason) = managed::outside_reason(project_root, &path) {
        result.record_kept(CLINE_FILE, &reason);
        return Ok(());
    }

    if !path.exists() {
        if want == Want::RefreshOnly || plan.left_absent(CLINE_FILE, force)? {
            if want == Want::Write {
                result.record_skipped(CLINE_FILE);
            }
            return Ok(());
        }
        match managed::write_shared(
            project_root,
            &path,
            &format!("{}\n", cline_rule_file(plan.audiences, plan.learned)),
        ) {
            Ok(()) => {}
            Err(e) if managed::is_outside_project(&e) => {
                result.record_kept(CLINE_FILE, &e.to_string());
                return Ok(());
            }
            Err(e) => return Err(e),
        }
        plan.note_written(CLINE_FILE, force)?;
        record_upsert(result, CLINE_FILE, (UpsertAction::Created, 0));
        return Ok(());
    }

    seed_marked_file(
        plan,
        project_root,
        CLINE_FILE,
        cline_template_block(),
        want,
        false,
        result,
        force_blocks,
    )
}

/// MCP mode, recorded: remove the CLI-only family's unmodified blocks and
/// files (P05 decision 3). Edited ones are kept and reported.
fn withdraw_cli_family(
    plan: &Plan,
    project_root: &Path,
    result: &mut IdeSeedResult,
) -> std::io::Result<()> {
    let why = "the project uses MCP mode";
    let cline_folder = project_root.join(CLINE_FILE).is_dir();
    for rel in CLI_BLOCK_FILES {
        let in_folder = rel.starts_with(".clinerules/");
        if (*rel == CLINE_FILE && cline_folder) || (in_folder && !cline_folder) {
            continue;
        }
        withdraw_blocks(
            plan,
            project_root,
            rel,
            &AX_CLI_MARKERS,
            None,
            legacy::CLI_BLOCKS,
            why,
            result,
        )?;
    }
    for rel in CLI_WHOLE_SHARED {
        let path = project_root.join(rel);
        if path.is_dir() || managed::outside_reason(project_root, &path).is_some() {
            continue;
        }
        let Ok(content) = std::fs::read_to_string(&path) else {
            continue;
        };
        let fingerprint = managed::legacy_fingerprint(content.trim_end());
        if legacy::CLI_WHOLE_SHARED_FILES.contains(&fingerprint) {
            withdraw_file(
                plan,
                project_root,
                rel,
                "",
                CommentStyle::Html,
                legacy::CLI_WHOLE_SHARED_FILES,
                why,
                result,
            )?;
        }
    }
    for (rel, texts) in CLI_OWNED_FILES {
        withdraw_file(
            plan,
            project_root,
            rel,
            "",
            CommentStyle::Html,
            texts,
            why,
            result,
        )?;
    }
    Ok(())
}

fn prepare_ide_history(plan: &Plan, project_root: &Path) -> std::io::Result<()> {
    // P03-C04-A-F02: with `.ax` linked outside the project, neither the
    // history nor the database there is this project's evidence, and ax
    // writes nothing there.
    if plan.history_outside.is_some() {
        return Ok(());
    }
    // P03-C03-A-F02: a file under a link that leads outside the project
    // is not evidence about this project's install.
    let present = |rel: &str| {
        let path = project_root.join(rel);
        path.is_file() && managed::outside_reason(project_root, &path).is_none()
    };
    let rels = [
        ".cursor/rules/ax.mdc",
        ".cursor/rules/mcp-callmcp-shape.mdc",
        ".continue/rules/ax.md",
        ".continue/mcpServers/ax.json",
        ".claude/rules/ax.md",
        ".claude/CLAUDE.md",
        "AGENTS.md",
        "GEMINI.md",
        ".github/copilot-instructions.md",
        ".windsurfrules",
        CLINE_FILE,
        CLINE_FOLDER_FILE,
    ];
    let items: Vec<(String, bool)> = rels
        .iter()
        .map(|rel| ((*rel).to_string(), present(rel)))
        .collect();
    // Only ax-owned evidence marks an existing install: the database, an ax-dedicated file, or
    // the ax marker block inside a shared file. A hand-written AGENTS.md (or any other shared
    // instructions file) alone says nothing about ax, so it must not turn every absent ax file
    // into an intentional removal.
    let established = project_root.join(".ax").join("ax.db").exists()
        || items.iter().any(|(rel, exists)| {
            *exists && (!is_shared_instructions_file(rel) || has_ax_block(&project_root.join(rel)))
        });
    crate::history::establish(&plan.history, "ide", &items, established)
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
            | CLINE_FILE
            | CLINE_FOLDER_FILE
    )
}

/// Whether the file at `path` holds the ax CLI-only block.
fn has_cli_block(path: &Path) -> bool {
    std::fs::read_to_string(path)
        .is_ok_and(|content| managed::block_range(&content, &AX_CLI_MARKERS).is_some())
}

fn has_ax_block(path: &Path) -> bool {
    std::fs::read_to_string(path).is_ok_and(|content| content.contains(AX_SECTION_START))
}

/// Ensure IDE bootstrap files exist (create or repair on init).
///
/// Seeds the surfaces of the integrations the project selected
/// (`agents.ides`, P05) in its mode (`agents.mode`): `AGENTS.md` for every
/// project, plus each selected integration's own surfaces (see
/// [`vendors::SURFACES`]). A project that recorded no integrations (from
/// before P05) gets its existing surfaces refreshed and no new vendor file.
pub fn seed_ide_agent_workflow(project_root: &Path) -> std::io::Result<IdeSeedResult> {
    seed_ide_agent_workflow_with_force(project_root, false)
}

/// Seed IDE bootstrap files. Shared instruction files (`AGENTS.md`, `.clinerules`, …) only get
/// their marked ax block replaced or appended; text outside it is kept byte for byte. The block
/// carries a version stamp and body hash ([`managed`]): it is refreshed only while the user has
/// not edited it; an edited block is kept and listed in [`IdeSeedResult::kept`] unless `force`
/// is set. Files ax owns as a whole (`.cursor/rules/ax.mdc`, `.continue/rules/ax.md`,
/// `.claude/rules/ax.md`, the Continue MCP config, …) carry a stamp too (the JSON config is
/// compared by its text): an unmodified one is refreshed, an edited one is kept unless `force`.
/// `force` also re-creates files the user deleted on purpose.
///
/// Surfaces of an integration the project no longer selects, and the MCP-mode surfaces of a
/// project that recorded `cli-only` mode, lose their unmodified ax content
/// ([`IdeSeedResult::removed`]); edited content is kept and reported. In recorded MCP mode the
/// CLI-only family's unmodified blocks and files go the same way.
pub fn seed_ide_agent_workflow_with_force(
    project_root: &Path,
    force: bool,
) -> std::io::Result<IdeSeedResult> {
    seed_ide(project_root, force, force)
}

/// Seed IDE bootstrap files like [`seed_ide_agent_workflow`], but replace
/// the ax block in shared instruction files even where the user edited it
/// (`ax policy sync --fix --force-ide`). Nothing else is forced: files the
/// user deleted on purpose stay deleted, an edited whole file is kept, and
/// the `.agents` policy templates are not touched.
pub fn seed_ide_agent_workflow_forcing_blocks(
    project_root: &Path,
) -> std::io::Result<IdeSeedResult> {
    seed_ide(project_root, false, true)
}

/// `force`: re-create deleted files and replace edited whole files.
/// `force_blocks`: replace edited ax blocks in shared files.
fn seed_ide(
    project_root: &Path,
    force: bool,
    force_blocks: bool,
) -> std::io::Result<IdeSeedResult> {
    let plan = Plan::read(project_root);
    prepare_ide_history(&plan, project_root)?;
    let mut result = IdeSeedResult::default();
    if let Some(reason) = &plan.history_outside {
        result.record_kept(
            ".ax/policy-history.jsonl",
            &format!("{reason}; the install history is not read for evidence or written"),
        );
    }
    if plan.mode == Mode::CliOnly && !plan.mode_recorded {
        // An `ax install --mode cli-only` project from before the mode was
        // recorded: its CLI-only surfaces are the installer's; nothing of
        // MCP mode is written or removed until a mode is recorded.
        result.record_skipped(
            "MCP-mode surfaces (cli-only install; record a mode with `ax configure --mode`)",
        );
        return Ok(result);
    }
    if plan.mode == Mode::Mcp && plan.mode_recorded {
        withdraw_cli_family(&plan, project_root, &mut result)?;
    }
    if plan.want(".cursor/rules/ax.mdc") != Want::Leave {
        remove_legacy_cursor_rule(project_root, &mut result);
    }
    for file in owned_files(plan.learned) {
        let want = plan.want(file.rel);
        seed_owned_file(&plan, project_root, &file, want, &mut result, force)?;
    }
    for file in MARKED_FILES {
        let want = plan.want(file.rel);
        seed_marked_file(
            &plan,
            project_root,
            file.rel,
            (file.base)(),
            want,
            force && file.recreate_with_force,
            &mut result,
            force_blocks,
        )?;
    }
    seed_cline_bootstrap(&plan, project_root, &mut result, force, force_blocks)?;
    Ok(result)
}

/// Remove the MCP-mode ax content from every instruction surface of the
/// project (`ax uninit`, `ax uninstall`): ax blocks from shared files and
/// the whole files ax owns, only while they are unmodified (decision 5)
/// unless `force`. Edited content, links and files outside the project are
/// kept and listed in [`IdeSeedResult::kept`]. The CLI-only family is the
/// installer's (`ax_installer::cli_only`).
pub fn remove_ide_surfaces(project_root: &Path, force: bool) -> std::io::Result<IdeSeedResult> {
    let plan = Plan::read(project_root);
    let why = "ax instructions removed";
    let mut result = IdeSeedResult::default();
    for file in owned_files(plan.learned) {
        let path = project_root.join(file.rel);
        if std::fs::symlink_metadata(&path).is_err() || path.is_dir() {
            continue;
        }
        match managed::remove_owned_file(
            project_root,
            &path,
            &file.body,
            file.style,
            file.legacy,
            force,
        )? {
            Removal::Removed | Removal::RemovedFile => result.record_removed(file.rel, why),
            Removal::Absent => {}
            kept => result.record_kept(file.rel, &kept.reason().unwrap_or_default()),
        }
    }
    let cline_folder = project_root.join(CLINE_FILE).is_dir();
    let mut marked: Vec<(&str, &str)> = MARKED_FILES
        .iter()
        .map(|file| (file.rel, (file.base)()))
        .collect();
    marked.push((
        if cline_folder {
            CLINE_FOLDER_FILE
        } else {
            CLINE_FILE
        },
        cline_template_block(),
    ));
    for (rel, base) in marked {
        let path = project_root.join(rel);
        if std::fs::symlink_metadata(&path).is_err() || path.is_dir() {
            continue;
        }
        let template = composed_block(base, plan.audiences, plan.learned);
        let options = RemoveOptions {
            template: Some(&template),
            legacy: LEGACY_BLOCK_FINGERPRINTS,
            created_by_ax: plan.created_by_ax(rel),
            force,
        };
        let mut removed = false;
        loop {
            match managed::remove_block(project_root, &path, &AX_MARKERS, &options)? {
                Removal::Removed => removed = true,
                Removal::RemovedFile => {
                    removed = true;
                    break;
                }
                Removal::Absent => break,
                kept => {
                    result.record_kept(rel, &kept.reason().unwrap_or_default());
                    break;
                }
            }
        }
        if removed {
            result.record_removed(rel, why);
            if rel == CLINE_FILE {
                remove_cline_remainder(&plan, project_root, &mut result)?;
            }
        }
    }
    Ok(result)
}

/// Remove one whole MCP-mode file ax owns (`rel`, for example
/// `.continue/mcpServers/ax.json`) only while it is still ax's text
/// (decision 5) unless `force`. [`Removal::Absent`] for a missing file or a
/// path that is not one of ax's whole files.
pub fn remove_owned_surface(
    project_root: &Path,
    rel: &str,
    force: bool,
) -> std::io::Result<Removal> {
    let learned = LearnedMemoryText::for_project(project_root);
    let Some(file) = owned_files(learned)
        .into_iter()
        .find(|file| file.rel == rel)
    else {
        return Ok(Removal::Absent);
    };
    let path = project_root.join(rel);
    if std::fs::symlink_metadata(&path).is_err() || path.is_dir() {
        return Ok(Removal::Absent);
    }
    managed::remove_owned_file(
        project_root,
        &path,
        &file.body,
        file.style,
        file.legacy,
        force,
    )
}

/// One surface `ax instructions --integration <name>` prints: where it goes
/// and the exact text ax writes there (P05 decision 6).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ManualSurface {
    /// Path relative to the project root.
    pub path: String,
    /// `block` (an ax block inside a shared file), `file` (a whole file ax
    /// owns, stamped) or `json` (a whole file without a stamp).
    pub kind: &'static str,
    /// Where the vendor documents the location.
    pub source: &'static str,
    /// `verified` or `documented-unverified`.
    pub status: &'static str,
    pub note: &'static str,
    /// The exact text: the stamped block, or the whole stamped file.
    pub text: String,
}

/// The MCP-mode surfaces of `integration`, with the exact text ax writes,
/// for a manual setup (`ax instructions --integration <name>`). The texts
/// are those of `project_root` (its audiences and Learned Memory setting)
/// when given, else of a project without opt-ins. `None` for an unknown
/// integration ([`vendors::is_integration`]).
pub fn manual_bootstrap(
    project_root: Option<&Path>,
    integration: &str,
) -> Option<Vec<ManualSurface>> {
    if !vendors::is_integration(integration) {
        return None;
    }
    let (audiences, learned) = match project_root {
        Some(root) => (
            audience::for_project(root),
            LearnedMemoryText::for_project(root),
        ),
        None => (Audiences::CUSTOMER, LearnedMemoryText::Off),
    };
    let files = owned_files(learned);
    let surfaces = vendors::surfaces_for(integration, Mode::Mcp)
        .into_iter()
        .filter_map(|surface| {
            let text = match surface.path {
                ".claude/CLAUDE.md" => managed_block(CLAUDE_INSTRUCTIONS_BLOCK, audiences, learned),
                "AGENTS.md"
                | "GEMINI.md"
                | ".github/copilot-instructions.md"
                | ".windsurfrules" => {
                    managed_block(agents_instructions_block(), audiences, learned)
                }
                CLINE_FILE | CLINE_FOLDER_FILE => {
                    managed_block(cline_template_block(), audiences, learned)
                }
                path => {
                    let file = files.iter().find(|file| file.rel == path)?;
                    managed::stamped_file(&file.body, file.style)
                }
            };
            Some(ManualSurface {
                path: surface.path.to_string(),
                kind: surface.kind.as_str(),
                source: surface.source,
                status: surface.status.as_str(),
                note: surface.note,
                text,
            })
        })
        .collect();
    Some(surfaces)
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

/// A check of a file ax never writes because it lies outside the project:
/// kept, reported with the reason, and not counted as a failure (optional).
fn outside_check(label: &str, path: PathBuf, reason: String) -> InstructionCheck {
    InstructionCheck {
        label: label.to_string(),
        path,
        ok: false,
        issues: vec![reason],
        optional: true,
    }
}

/// Verify one whole file through its stamp: current is fine; a copy the
/// user changed (or a newer ax wrote) is fine while it still carries what
/// [`OwnedFile::issues`] asks; an older text ax would refresh drifts.
fn verify_owned_file(project_root: &Path, file: &OwnedFile) -> InstructionCheck {
    let path = project_root.join(file.rel);
    if let Some(reason) = managed::outside_reason(project_root, &path) {
        return outside_check(file.rel, path, reason);
    }
    let Ok(content) = std::fs::read_to_string(&path) else {
        if let Some((folder, ext)) = file.present_elsewhere {
            if bootstrap_already_present_ext(&project_root.join(folder), ext) {
                return check_instruction(file.rel, path, Vec::new(), true);
            }
        }
        return check_instruction(file.rel, path, vec!["missing".into()], false);
    };
    let state =
        managed::refresh_file_content(&content, &file.body, file.style, file.legacy, false).state;
    let issues = match state {
        Refresh::Current => Vec::new(),
        Refresh::KeptModified { .. } | Refresh::KeptNewer { .. } => (file.issues)(&content),
        Refresh::Updated { .. } | Refresh::Absent => {
            // An older text ax refreshes on the next fix; name what it lacks.
            let mut issues = vec!["bootstrap content drifts from embedded template".to_string()];
            issues.extend((file.issues)(&content).into_iter().filter(|issue| {
                issue == MISSING_MEMORY_PROCEDURE || issue == MISSING_OFFLINE_PROCEDURE
            }));
            issues
        }
    };
    check_instruction(file.rel, path, issues, false)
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

/// Verify the ax block of one shared file.
fn verify_marked_file(project_root: &Path, rel: &str, expected: &str) -> InstructionCheck {
    let path = project_root.join(rel);
    if let Some(reason) = managed::outside_reason(project_root, &path) {
        return outside_check(rel, path, reason);
    }
    let issues = verify_marked_instructions(&path, expected);
    check_instruction(rel, path, issues, false)
}

/// Whether verification checks the surface `rel`: written ones always,
/// refresh-only ones when they hold ax content (a project without recorded
/// integrations is not asked for files it never selected, nor for an ax
/// block in a shared file the seed would not add one to).
fn verified(plan: &Plan, project_root: &Path, rel: &str) -> bool {
    let path = project_root.join(rel);
    match plan.want(rel) {
        Want::Write => true,
        Want::RefreshOnly if is_shared_instructions_file(rel) => has_ax_block(&path),
        Want::RefreshOnly => std::fs::symlink_metadata(&path).is_ok(),
        Want::Remove | Want::Leave => false,
    }
}

/// Issues of one CLI-only surface: a shared file needs the ax CLI-only
/// block, and the block (or the whole file) must teach the CLI memory
/// procedure, as `ax_installer::cli_only::verify_cli_only` asks.
fn cli_surface_issues(content: &str, kind: vendors::SurfaceKind) -> Vec<String> {
    let section = match kind {
        vendors::SurfaceKind::Block => match managed::block_range(content, &AX_CLI_MARKERS) {
            Some((start, end)) => &content[start..end],
            None => return vec!["missing AX CLI-only block".to_string()],
        },
        vendors::SurfaceKind::File | vendors::SurfaceKind::Json => content,
    };
    if section.contains(crate::instructions::workflow::MEMORY_PROCEDURE_CLI) {
        Vec::new()
    } else {
        vec![MISSING_MEMORY_PROCEDURE.to_string()]
    }
}

/// Verify the CLI-only surfaces of a project in cli-only mode
/// (P05-R06-F06): the baseline (`AGENTS.md`, the shared CLI skill) and each
/// selected integration's CLI-only surfaces, or, without recorded
/// integrations, every CLI-only surface that holds ax's CLI-only content (a
/// shared file with the block, a whole CLI-only file). The text is the
/// installer's (`ax_installer::cli_only`), which this crate cannot render,
/// so a surface is checked for its block and the CLI memory procedure; the
/// ax commands that reseed (`ax init`, `ax upgrade`, `ax policy sync --fix`)
/// write it through the installer.
fn verify_cli_family(plan: &Plan, project_root: &Path) -> Vec<InstructionCheck> {
    let cline_folder = project_root.join(CLINE_FILE).is_dir();
    let mut checks = Vec::new();
    for surface in vendors::SURFACES.iter().filter(|s| s.mode == Mode::CliOnly) {
        let rel = surface.path;
        let in_folder = rel.starts_with(".clinerules/");
        if (rel == CLINE_FILE && cline_folder) || (in_folder && !cline_folder) {
            continue;
        }
        let path = project_root.join(rel);
        // P05-C01-A-F03: without recorded integrations, the same evidence as
        // the reseed's (`ax_installer::cli_only`): a shared file counts only
        // while it holds the ax CLI-only block (a file of the user's without
        // it is not checked), a whole CLI-only file while it exists.
        let selected = if plan.recorded {
            surface.selected_by(&plan.ides)
        } else {
            surface.baseline()
                || match surface.kind {
                    vendors::SurfaceKind::Block => has_cli_block(&path),
                    vendors::SurfaceKind::File | vendors::SurfaceKind::Json => {
                        std::fs::symlink_metadata(&path).is_ok()
                    }
                }
        };
        if !selected {
            continue;
        }
        if let Some(reason) = managed::outside_reason(project_root, &path) {
            checks.push(outside_check(rel, path, reason));
            continue;
        }
        let issues = match std::fs::read_to_string(&path) {
            Ok(content) => cli_surface_issues(&content, surface.kind),
            Err(_) => vec!["missing".to_string()],
        };
        checks.push(check_instruction(rel, path, issues, false));
    }
    checks
}

/// Verify the per-IDE bootstrap instruction files the project selected
/// (P05): `AGENTS.md`, and each selected integration's surfaces, in the
/// project's mode. In cli-only mode these are the CLI-only surfaces
/// ([`verify_cli_family`], P05-R06-F06).
pub fn verify_ide_bootstrap(project_root: &Path) -> Vec<InstructionCheck> {
    let plan = Plan::read(project_root);
    if plan.mode == Mode::CliOnly {
        let mut checks = verify_cli_family(&plan, project_root);
        forgive_removed_ide(&plan, &mut checks);
        return checks;
    }
    let mut checks = Vec::new();
    for file in owned_files(plan.learned) {
        if verified(&plan, project_root, file.rel) {
            checks.push(verify_owned_file(project_root, &file));
        }
    }
    for file in MARKED_FILES {
        if verified(&plan, project_root, file.rel) {
            let expected = managed_block((file.base)(), plan.audiences, plan.learned);
            checks.push(verify_marked_file(project_root, file.rel, &expected));
        }
    }
    let cline = if project_root.join(CLINE_FILE).is_dir() {
        CLINE_FOLDER_FILE
    } else {
        CLINE_FILE
    };
    if verified(&plan, project_root, cline) {
        let expected = managed_block(cline_template_block(), plan.audiences, plan.learned);
        checks.push(verify_marked_file(project_root, cline, &expected));
    }
    forgive_removed_ide(&plan, &mut checks);
    checks
}

fn forgive_removed_ide(plan: &Plan, checks: &mut [InstructionCheck]) {
    for check in checks {
        let missing = check.issues.iter().any(|issue| issue == "missing");
        if missing
            && crate::history::is_intentional_absence(&plan.history, "ide", &check.label)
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

/// `fix` creates missing IDE bootstrap files. `force` also replaces edited
/// whole files and blocks.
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

/// Failing checks that count: not optional (a check kept because it lies
/// outside the project is optional, see [`outside_check`]).
fn fail_count(checks: &[InstructionCheck]) -> usize {
    checks.iter().filter(|c| !c.ok && !c.optional).count()
}

fn sync_ide(
    project_root: &Path,
    fix: bool,
    force: bool,
    force_blocks: bool,
) -> std::io::Result<SyncResult> {
    let mut result = SyncResult::default();
    result.checks = verify_ide_bootstrap(project_root);
    result.fail_count = fail_count(&result.checks);

    if fix {
        let seed = seed_ide(project_root, force, force_blocks)?;
        result.fixed.extend(seed.created);
        result.fixed.extend(seed.updated);
        result.kept.extend(seed.kept);
        result.checks = verify_ide_bootstrap(project_root);
        result.fail_count = fail_count(&result.checks);
    }

    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instructions::sections;
    use tempfile::TempDir;

    /// A project that selected every integration in MCP mode (P05), so the
    /// seed writes every surface, on a machine without Learned Memory.
    fn tempdir() -> std::io::Result<TempDir> {
        let dir = tempfile::tempdir()?;
        select(dir.path(), crate::config::KNOWN_INTEGRATIONS, Mode::Mcp);
        Ok(dir)
    }

    /// Record `ides` and `mode` in the project's `ax.json`, and read no
    /// machine configuration in this thread.
    fn select(root: &Path, ides: &[&str], mode: Mode) {
        sections::set_test_machine_config(Some(None));
        crate::config::record_integrations(
            root,
            &crate::config::Integrations {
                ides: ides.iter().map(|id| id.to_string()).collect(),
                mode,
                recorded: true,
            },
        )
        .unwrap();
    }

    fn cursor_rule_path(root: &Path) -> PathBuf {
        root.join(".cursor/rules/ax.mdc")
    }

    fn mcp_callmcp_shape_rule_path(root: &Path) -> PathBuf {
        root.join(".cursor/rules/mcp-callmcp-shape.mdc")
    }

    fn continue_rules_dir(root: &Path) -> PathBuf {
        root.join(".continue/rules")
    }

    fn continue_rule_path(root: &Path) -> PathBuf {
        root.join(".continue/rules/ax.md")
    }

    fn continue_mcp_path(root: &Path) -> PathBuf {
        root.join(".continue/mcpServers/ax.json")
    }

    fn check(root: &Path, label: &str) -> InstructionCheck {
        verify_ide_bootstrap(root)
            .into_iter()
            .find(|check| check.label == label)
            .unwrap_or_else(|| panic!("no check for {label}"))
    }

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
        // P05-R03: whole files carry a stamp too. An unstamped file is
        // refreshed only when it is a text ax wrote (here the current
        // template without its stamp); a hand-written one is kept.
        std::fs::write(cursor_rule_path(dir.path()), cursor_rule_body()).unwrap();
        std::fs::write(continue_rule_path(dir.path()), continue_rule_body()).unwrap();
        let claude_rule = dir.path().join(".claude/rules/ax.md");
        std::fs::write(&claude_rule, claude_rule_body()).unwrap();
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
        assert_eq!(content.trim(), CONTINUE_MCP_BODY.trim());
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
        let check = check(dir.path(), ".continue/mcpServers/ax.json");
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
            (".continue/rules/ax.md".to_string(), ".continue/rules/ax.md"),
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
                composed_block(
                    cline_template_block(),
                    Audiences::CUSTOMER,
                    LearnedMemoryText::Off
                )
                .replace("\n", "\r\n")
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
        let elsewhere = tempfile::tempdir().unwrap();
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
        let claude = tempfile::tempdir().unwrap();
        let cursor = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(claude.path().join("rules")).unwrap();
        std::fs::write(claude.path().join("rules").join("ax.md"), "theirs\n").unwrap();
        std::fs::create_dir_all(cursor.path().join("rules")).unwrap();
        let legacy = cursor.path().join("rules").join(LEGACY_CURSOR_RULE_FILE);
        std::fs::write(&legacy, "theirs\n").unwrap();
        std::os::unix::fs::symlink(claude.path(), dir.path().join(".claude")).unwrap();
        std::os::unix::fs::symlink(cursor.path(), dir.path().join(".cursor")).unwrap();

        let result = seed_ide_agent_workflow(dir.path()).unwrap();
        assert_eq!(std::fs::read_to_string(&legacy).unwrap(), "theirs\n");
        // P03-C04-A-F01: the skipped legacy rule is reported, not silent.
        assert!(
            result
                .kept
                .iter()
                .any(|k| k.starts_with(".cursor/rules/ax-agent-workflow.mdc")
                    && k.contains("outside the project")),
            "{:?}",
            result.kept
        );
        assert!(dir.path().join("AGENTS.md").is_file(), "{result:?}");
        assert!(dir.path().join("GEMINI.md").is_file(), "{result:?}");
        assert!(dir.path().join(".clinerules").is_file(), "{result:?}");
        // P03-C04-A-F03: nothing was written into the linked folders; each
        // still holds exactly the one file the user put there.
        for (folder, only) in [
            (claude.path(), "ax.md"),
            (cursor.path(), LEGACY_CURSOR_RULE_FILE),
        ] {
            let names = |path: &Path| -> Vec<std::ffi::OsString> {
                std::fs::read_dir(path)
                    .unwrap()
                    .flatten()
                    .map(|entry| entry.file_name())
                    .collect()
            };
            assert_eq!(
                names(folder),
                vec![std::ffi::OsString::from("rules")],
                "{}",
                folder.display()
            );
            assert_eq!(
                names(&folder.join("rules")),
                vec![std::ffi::OsString::from(only)],
                "{}",
                folder.display()
            );
            assert_eq!(
                std::fs::read_to_string(folder.join("rules").join(only)).unwrap(),
                "theirs\n"
            );
        }
    }

    /// P05: Cline also reads a `.clinerules/` folder of rule files. ax
    /// writes its block into its own `ax.md` there (parity with the file
    /// form) and leaves the team's files alone.
    #[test]
    fn a_clinerules_folder_gets_its_own_ax_rule_file_and_the_team_files_stay() {
        let dir = tempdir().unwrap();
        let rules_dir = dir.path().join(".clinerules");
        std::fs::create_dir_all(&rules_dir).unwrap();
        std::fs::write(rules_dir.join("team.md"), "team\n").unwrap();
        let result = seed_ide_agent_workflow(dir.path()).unwrap();
        assert!(
            result.created.iter().any(|p| p == ".clinerules/ax.md"),
            "{result:?}"
        );
        assert!(rules_dir.is_dir());
        assert_eq!(
            std::fs::read_to_string(rules_dir.join("team.md")).unwrap(),
            "team\n"
        );
        let ours = std::fs::read_to_string(rules_dir.join("ax.md")).unwrap();
        assert!(ours.contains(AX_SECTION_START) && ours.contains("ax_preflight"));
        let check = check(dir.path(), ".clinerules/ax.md");
        assert!(check.ok, "{:?}", check.issues);
        let again = seed_ide_agent_workflow(dir.path()).unwrap();
        assert!(again.skipped.iter().any(|p| p == ".clinerules/ax.md"));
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
    /// P15-C01b: the unstamped blocks main wrote at f0748efa, the main
    /// commit merged into this branch.
    const MAIN_CLAUDE_BLOCK: &str =
        include_str!("../tests/fixtures/legacy_blocks/main_f0748efa_claude.md");
    const MAIN_AGENTS_BLOCK: &str =
        include_str!("../tests/fixtures/legacy_blocks/main_f0748efa_agents.md");
    const MAIN_CLINE_BLOCK: &str =
        include_str!("../tests/fixtures/legacy_blocks/main_f0748efa_cline.md");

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
            Audiences::CUSTOMER,
            LearnedMemoryText::Off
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
        // P05-R03: the edited Continue config is a whole file; only
        // `--force` replaces it, so it is still reported as kept.
        assert!(
            forced
                .kept
                .iter()
                .all(|p| p.starts_with(".continue/mcpServers/ax.json (")),
            "{:?}",
            forced.kept
        );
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
        for base in [
            LEGACY_CLAUDE_BLOCK,
            LEGACY_AGENTS_BLOCK,
            LEGACY_CLINE_BLOCK,
            MAIN_CLAUDE_BLOCK,
            MAIN_AGENTS_BLOCK,
            MAIN_CLINE_BLOCK,
        ] {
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
        select(
            internal.path(),
            crate::config::KNOWN_INTEGRATIONS,
            Mode::Mcp,
        );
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
        select(
            internal.path(),
            crate::config::KNOWN_INTEGRATIONS,
            Mode::Mcp,
        );
        seed_ide_agent_workflow(internal.path()).unwrap();
        let after = std::fs::read_to_string(internal.path().join("AGENTS.md")).unwrap();
        assert!(!after.contains("Pink Gate"));
    }

    fn read(root: &Path, rel: &str) -> String {
        std::fs::read_to_string(root.join(rel)).unwrap_or_default()
    }

    /// P05: a project from before P05 (no `agents.ides`) gets `AGENTS.md`
    /// and a refresh of the surfaces it already has, and no new vendor file.
    #[test]
    fn without_recorded_integrations_only_existing_surfaces_are_refreshed() {
        sections::set_test_machine_config(Some(None));
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join(".cursor/rules")).unwrap();
        std::fs::write(cursor_rule_path(root), cursor_rule_body()).unwrap();
        std::fs::write(root.join("GEMINI.md"), "# Our Gemini notes\n").unwrap();
        std::fs::write(root.join("AGENTS.md"), "# Team\n").unwrap();

        let result = seed_ide_agent_workflow(root).unwrap();
        assert!(result.created.is_empty(), "{result:?}");
        assert!(result.updated.iter().any(|p| p == "AGENTS.md"));
        assert!(result.updated.iter().any(|p| p == ".cursor/rules/ax.mdc"));
        assert!(result.removed.is_empty(), "{result:?}");
        for rel in [
            ".claude/CLAUDE.md",
            ".claude/rules/ax.md",
            ".continue/rules/ax.md",
            ".continue/mcpServers/ax.json",
            ".github/copilot-instructions.md",
            ".windsurfrules",
            ".clinerules",
            ".cursor/rules/mcp-callmcp-shape.mdc",
        ] {
            assert!(!root.join(rel).exists(), "{rel} must not be created");
        }
        // A shared file without an ax block is not given one.
        assert_eq!(read(root, "GEMINI.md"), "# Our Gemini notes\n");
        // Only what holds ax content is checked, and it passes.
        let checks = verify_ide_bootstrap(root);
        let mut labels: Vec<&str> = checks.iter().map(|c| c.label.as_str()).collect();
        labels.sort_unstable();
        assert_eq!(labels, [".cursor/rules/ax.mdc", "AGENTS.md"]);
        for check in &checks {
            assert!(check.ok, "{}: {:?}", check.label, check.issues);
        }
    }

    /// P05: deselecting an integration removes its unmodified ax content
    /// (extra copies included); edited content is kept and reported.
    #[test]
    fn a_deselected_integration_loses_only_its_unmodified_ax_content() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        seed_ide_agent_workflow(root).unwrap();
        // GEMINI.md: the user's text around two unmodified copies.
        let block = managed_block(
            agents_instructions_block(),
            Audiences::CUSTOMER,
            LearnedMemoryText::Off,
        );
        std::fs::write(
            root.join("GEMINI.md"),
            format!("# Gemini\n\n{block}\n\n{block}\n"),
        )
        .unwrap();
        // The Cursor rule was edited: kept.
        let cursor = cursor_rule_path(root);
        let edited = format!(
            "{}\nOur own Cursor line.\n",
            read(root, ".cursor/rules/ax.mdc")
        );
        std::fs::write(&cursor, &edited).unwrap();

        select(root, &["claude"], Mode::Mcp);
        let result = seed_ide_agent_workflow(root).unwrap();
        assert_eq!(read(root, "GEMINI.md"), "# Gemini\n");
        for rel in [
            ".continue/rules/ax.md",
            ".continue/mcpServers/ax.json",
            ".cursor/rules/mcp-callmcp-shape.mdc",
            ".windsurfrules",
            ".github/copilot-instructions.md",
            ".clinerules",
        ] {
            assert!(!root.join(rel).exists(), "{rel}: {result:?}");
            assert!(result.removed.iter().any(|p| p == rel), "{rel}: {result:?}");
        }
        assert_eq!(std::fs::read_to_string(&cursor).unwrap(), edited);
        assert!(
            result
                .kept
                .iter()
                .any(|k| k.starts_with(".cursor/rules/ax.mdc (")),
            "{:?}",
            result.kept
        );
        assert!(root.join(".claude/rules/ax.md").is_file());
        assert!(read(root, ".claude/CLAUDE.md").contains(AX_SECTION_START));
        assert!(read(root, "AGENTS.md").contains(AX_SECTION_START));
        // Only the selected surfaces are checked; all pass.
        for check in verify_ide_bootstrap(root) {
            assert!(check.ok, "{}: {:?}", check.label, check.issues);
            assert!(
                ["AGENTS.md", ".claude/CLAUDE.md", ".claude/rules/ax.md"]
                    .contains(&check.label.as_str()),
                "{}",
                check.label
            );
        }

        // Selected again: ax may write the withdrawn files again.
        select(root, &["claude", "continue"], Mode::Mcp);
        let again = seed_ide_agent_workflow(root).unwrap();
        assert!(
            again.created.iter().any(|p| p == ".continue/rules/ax.md"),
            "{again:?}"
        );
    }

    /// P05: recorded cli-only mode removes the MCP family (unmodified only)
    /// and writes nothing of it.
    #[test]
    fn recorded_cli_only_mode_removes_the_mcp_family() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        std::fs::write(root.join("AGENTS.md"), "# Team\n").unwrap();
        seed_ide_agent_workflow(root).unwrap();
        let claude_md = root.join(".claude/CLAUDE.md");
        let edited = read(root, ".claude/CLAUDE.md").replace("## ax\n", "## ax\n\nOurs.\n");
        std::fs::write(&claude_md, &edited).unwrap();

        select(root, crate::config::KNOWN_INTEGRATIONS, Mode::CliOnly);
        let result = seed_ide_agent_workflow(root).unwrap();
        assert!(result.created.is_empty(), "{result:?}");
        assert_eq!(read(root, "AGENTS.md"), "# Team\n");
        assert!(!cursor_rule_path(root).exists());
        assert!(!root.join(".clinerules").exists());
        assert_eq!(std::fs::read_to_string(&claude_md).unwrap(), edited);
        assert!(result
            .kept
            .iter()
            .any(|k| k.starts_with(".claude/CLAUDE.md (")));
        // P05-R06-F06: verify asks for the CLI-only family, which this
        // crate does not write (the ax commands write it through the
        // installer); nothing of the MCP family is checked.
        let checks = verify_ide_bootstrap(root);
        assert!(!checks.is_empty());
        for check in &checks {
            assert!(
                vendors::surface(&check.label, Mode::CliOnly).is_some(),
                "{}",
                check.label
            );
        }
        let agents = checks.iter().find(|c| c.label == "AGENTS.md").unwrap();
        assert_eq!(agents.issues, vec!["missing AX CLI-only block".to_string()]);
        let skill = checks
            .iter()
            .find(|c| c.label == ".agents/skills/ax-cli/SKILL.md")
            .unwrap();
        assert_eq!(skill.issues, vec!["missing".to_string()]);
        assert!(checks.iter().any(|c| c.label == ".clinerules"));
    }

    /// P05-R06-F06: in cli-only mode a CLI-only surface that teaches the
    /// memory procedure passes; one without the procedure is named.
    #[test]
    fn cli_only_verify_checks_the_block_and_the_memory_procedure() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        select(root, &["claude"], Mode::CliOnly);
        let procedure = crate::instructions::workflow::MEMORY_PROCEDURE_CLI;
        let block = managed::stamped_block(
            &format!("<!-- AX_CLI_START -->\n## ax (CLI-only)\n\n{procedure}\n<!-- AX_CLI_END -->"),
            &AX_CLI_MARKERS,
        );
        std::fs::write(root.join("AGENTS.md"), format!("# Team\n\n{block}\n")).unwrap();
        std::fs::create_dir_all(root.join(".claude/rules")).unwrap();
        std::fs::write(root.join(".claude/CLAUDE.md"), format!("{block}\n")).unwrap();
        std::fs::write(root.join(".claude/rules/ax-cli.md"), "# ax CLI\n").unwrap();
        let checks = verify_ide_bootstrap(root);
        let issues = |rel: &str| {
            checks
                .iter()
                .find(|c| c.label == rel)
                .unwrap_or_else(|| panic!("no {rel} in {checks:?}"))
                .issues
                .clone()
        };
        assert!(issues("AGENTS.md").is_empty());
        assert!(issues(".claude/CLAUDE.md").is_empty());
        assert_eq!(
            issues(".claude/rules/ax-cli.md"),
            vec![MISSING_MEMORY_PROCEDURE.to_string()]
        );
        assert_eq!(
            issues(".agents/skills/ax-cli/SKILL.md"),
            vec!["missing".to_string()]
        );
        // Not selected: no check for another integration's surfaces.
        assert!(!checks.iter().any(|c| c.label == ".cursor/rules/ax-cli.mdc"));
    }

    /// P05-C01-A-F03: without recorded integrations the cli-only verify
    /// checks only the surfaces that hold ax's CLI-only content: a shared
    /// file of the user's without the ax CLI-only block is not checked, so
    /// it never fails (the reseed would not add a block to it either).
    #[test]
    fn an_unrecorded_cli_only_verify_skips_a_users_own_shared_file() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        sections::set_test_machine_config(Some(None));
        crate::config::record_integrations(
            root,
            &crate::config::Integrations {
                ides: Vec::new(),
                mode: Mode::CliOnly,
                recorded: false,
            },
        )
        .unwrap();
        std::fs::create_dir_all(root.join(".claude")).unwrap();
        std::fs::write(root.join(".claude/CLAUDE.md"), "# Our Claude notes\n").unwrap();
        std::fs::create_dir_all(root.join(".github")).unwrap();
        std::fs::write(root.join(".github/copilot-instructions.md"), "# Ours\n").unwrap();
        let procedure = crate::instructions::workflow::MEMORY_PROCEDURE_CLI;
        let block = managed::stamped_block(
            &format!("<!-- AX_CLI_START -->\n## ax (CLI-only)\n\n{procedure}\n<!-- AX_CLI_END -->"),
            &AX_CLI_MARKERS,
        );
        std::fs::write(root.join("GEMINI.md"), format!("{block}\n")).unwrap();

        let checks = verify_ide_bootstrap(root);
        let labels: Vec<&str> = checks.iter().map(|c| c.label.as_str()).collect();
        assert!(!labels.contains(&".claude/CLAUDE.md"), "{labels:?}");
        assert!(
            !labels.contains(&".github/copilot-instructions.md"),
            "{labels:?}"
        );
        assert!(labels.contains(&"AGENTS.md"), "the baseline: {labels:?}");
        let gemini = checks
            .iter()
            .find(|c| c.label == "GEMINI.md")
            .unwrap_or_else(|| panic!("GEMINI.md holds the block: {labels:?}"));
        assert!(gemini.ok, "{gemini:?}");
    }

    /// P05-C01-A-F06: a project that recorded `antigravity` for the Cline
    /// rules keeps them while they are ax's and unmodified, and is told once
    /// to record `cline`; an edited block is not adopted.
    #[test]
    fn cline_rules_recorded_through_antigravity_are_kept_and_noticed_once() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join(".ax")).unwrap();
        select(root, &["antigravity", "cline"], Mode::Mcp);
        seed_ide_agent_workflow(root).unwrap();
        let written = read(root, ".clinerules");
        assert!(written.contains(AX_SECTION_START), "{written}");

        // An upgrade from before `cline` could be recorded.
        select(root, &["antigravity"], Mode::Mcp);
        assert!(cline_follows_antigravity(root));
        let result = seed_ide_agent_workflow(root).unwrap();
        assert!(
            !result.removed.iter().any(|r| r == ".clinerules"),
            "{result:?}"
        );
        assert_eq!(read(root, ".clinerules"), written);
        assert!(verify_ide_bootstrap(root)
            .iter()
            .any(|c| c.label == ".clinerules" && c.ok));
        let notice = cline_migration_notice(root).expect("the notice");
        assert!(
            notice.contains("ax configure --integrations antigravity,cline"),
            "{notice}"
        );
        assert_eq!(cline_migration_notice(root), None, "shown once");

        // An edited block is the user's: not adopted, and kept by the seed.
        let edited = written.replacen("## ax", "## ax\n\nOurs.", 1);
        assert_ne!(edited, written);
        std::fs::write(root.join(".clinerules"), &edited).unwrap();
        assert!(!cline_follows_antigravity(root));
        seed_ide_agent_workflow(root).unwrap();
        assert_eq!(read(root, ".clinerules"), edited);

        // Recording `cline` ends the migration.
        select(root, &["antigravity", "cline"], Mode::Mcp);
        assert!(!cline_follows_antigravity(root));
    }

    /// P05: recorded MCP mode removes the CLI-only family's unmodified blocks
    /// and files; the shared CLI skill stays.
    #[test]
    fn recorded_mcp_mode_removes_the_cli_only_family() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        let cli_block = managed::stamped_block(
            "<!-- AX_CLI_START -->\n## ax (CLI-only)\n\nRun `ax preflight`.\n<!-- AX_CLI_END -->",
            &AX_CLI_MARKERS,
        );
        std::fs::write(root.join("AGENTS.md"), format!("# Team\n\n{cli_block}\n")).unwrap();
        let rule = root.join(".claude/rules/ax-cli.md");
        std::fs::create_dir_all(rule.parent().unwrap()).unwrap();
        std::fs::write(
            &rule,
            managed::stamped_file("# ax CLI\n", CommentStyle::Html),
        )
        .unwrap();
        let cursor_cli = root.join(".cursor/rules/ax-cli.mdc");
        std::fs::create_dir_all(cursor_cli.parent().unwrap()).unwrap();
        std::fs::write(&cursor_cli, "# Our own CLI notes\n").unwrap();
        let skill = root.join(".agents/skills/ax-cli/SKILL.md");
        std::fs::create_dir_all(skill.parent().unwrap()).unwrap();
        std::fs::write(&skill, "# skill\n").unwrap();

        let result = seed_ide_agent_workflow(root).unwrap();
        let agents = read(root, "AGENTS.md");
        assert!(!agents.contains("AX_CLI_START"), "{agents}");
        assert!(agents.starts_with("# Team\n") && agents.contains(AX_SECTION_START));
        assert!(!rule.exists());
        assert!(result
            .removed
            .iter()
            .any(|p| p == ".claude/rules/ax-cli.md"));
        // Not a text ax wrote: kept and reported.
        assert!(cursor_cli.exists());
        assert!(result
            .kept
            .iter()
            .any(|k| k.starts_with(".cursor/rules/ax-cli.mdc (")));
        assert!(skill.exists());
    }

    /// P03-C01-F06: the stray lifecycle paragraph of the v8.4.5 snippet goes
    /// with its block.
    #[test]
    fn the_stray_cli_lifecycle_paragraph_goes_with_its_block() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        let cli_block = managed::stamped_block(
            "<!-- AX_CLI_START -->\n## ax (CLI-only)\n<!-- AX_CLI_END -->",
            &AX_CLI_MARKERS,
        );
        std::fs::write(
            root.join(".windsurfrules"),
            format!(
                "# Rules\n\n{cli_block}\n\n{}\n",
                legacy::CLI_LIFECYCLE_AFTER_END
            ),
        )
        .unwrap();
        seed_ide_agent_workflow(root).unwrap();
        let content = read(root, ".windsurfrules");
        assert!(!content.contains("CLI lifecycle (no MCP)"), "{content}");
        assert!(content.starts_with("# Rules\n"), "{content}");
        assert!(content.contains(AX_SECTION_START));
    }

    /// P05 decision 4: the Learned Memory section appears only where the
    /// learned provider is enabled, and nowhere otherwise.
    #[test]
    fn learned_memory_text_follows_the_provider_switch() {
        let surfaces = [
            "AGENTS.md",
            ".claude/CLAUDE.md",
            ".clinerules",
            ".claude/rules/ax.md",
            ".cursor/rules/ax.mdc",
            ".continue/rules/ax.md",
        ];
        let off = tempdir().unwrap();
        seed_ide_agent_workflow(off.path()).unwrap();
        for rel in surfaces {
            assert!(
                !read(off.path(), rel).contains(sections::LEARNED_MEMORY_HEADING),
                "{rel}"
            );
        }

        let machine = tempfile::tempdir().unwrap();
        let config = machine.path().join("config.json");
        std::fs::write(
            &config,
            r#"{"memoryProviders": {"enabled": true, "providers": {"learned": true}}}"#,
        )
        .unwrap();
        let on = tempdir().unwrap();
        sections::set_test_machine_config(Some(Some(config.clone())));
        seed_ide_agent_workflow(on.path()).unwrap();
        for rel in surfaces {
            let text = read(on.path(), rel);
            assert_eq!(
                text.matches(sections::LEARNED_MEMORY_HEADING).count(),
                1,
                "{rel}"
            );
            assert!(text.contains("never authoritative"), "{rel}");
            // P08-SV-F05: training is off, so no training text.
            assert!(
                !text.contains(sections::LEARNED_MEMORY_TRAINING_SECTION),
                "{rel}"
            );
            assert!(!text.contains("`train_status`"), "{rel}");
        }
        for check in verify_ide_bootstrap(on.path()) {
            assert!(check.ok, "{}: {:?}", check.label, check.issues);
        }
        // Training enabled on the machine, with a trainer: the training
        // text joins the section, once.
        std::fs::write(
            &config,
            r#"{"memoryProviders": {"enabled": true, "providers": {"learned": true}}, "learnedMemory": {"training": {"enabled": true, "trainer": {"command": ["/opt/trainer/bin/train"]}}}}"#,
        )
        .unwrap();
        seed_ide_agent_workflow(on.path()).unwrap();
        for rel in surfaces {
            let text = read(on.path(), rel);
            assert_eq!(
                text.matches(sections::LEARNED_MEMORY_TRAINING_SECTION)
                    .count(),
                1,
                "{rel}"
            );
        }
        for check in verify_ide_bootstrap(on.path()) {
            assert!(check.ok, "{}: {:?}", check.label, check.issues);
        }
        // The project switches training off: the training text goes, the
        // section stays.
        std::fs::write(on.path().join("ax.json"), {
            let mut project: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(on.path().join("ax.json")).unwrap())
                    .unwrap();
            project["learnedMemory"] = serde_json::json!({"training": {"enabled": false}});
            project.to_string()
        })
        .unwrap();
        seed_ide_agent_workflow(on.path()).unwrap();
        for rel in surfaces {
            let text = read(on.path(), rel);
            assert!(text.contains(sections::LEARNED_MEMORY_HEADING), "{rel}");
            assert!(
                !text.contains(sections::LEARNED_MEMORY_TRAINING_SECTION),
                "{rel}"
            );
        }
        // Switched off again: the unmodified texts lose the section.
        sections::set_test_machine_config(Some(None));
        seed_ide_agent_workflow(on.path()).unwrap();
        for rel in surfaces {
            assert!(
                !read(on.path(), rel).contains(sections::LEARNED_MEMORY_HEADING),
                "{rel}"
            );
        }
    }

    /// P03-C04-A-F02: with `.ax` linked outside the project, the seed writes
    /// no history there, reports it, and seeds the project.
    #[cfg(unix)]
    #[test]
    fn an_ax_folder_linked_outside_is_reported_and_not_written() {
        let dir = tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        // `tempdir()` made `.ax` for the config lock while recording the
        // integrations; the link takes its place.
        std::fs::remove_dir_all(dir.path().join(".ax")).unwrap();
        std::os::unix::fs::symlink(elsewhere.path(), dir.path().join(".ax")).unwrap();
        let result = seed_ide_agent_workflow(dir.path()).unwrap();
        assert_eq!(std::fs::read_dir(elsewhere.path()).unwrap().count(), 0);
        assert!(
            result
                .kept
                .iter()
                .any(|k| k.starts_with(".ax/policy-history.jsonl (")),
            "{:?}",
            result.kept
        );
        assert!(dir.path().join("AGENTS.md").is_file());
    }

    /// P05 decision 6: the exact text and locations for one integration.
    #[test]
    fn manual_bootstrap_prints_the_exact_text_per_location() {
        let cursor = manual_bootstrap(None, "Cursor").unwrap();
        let paths: Vec<&str> = cursor.iter().map(|s| s.path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "AGENTS.md",
                ".cursor/rules/ax.mdc",
                ".cursor/rules/mcp-callmcp-shape.mdc"
            ]
        );
        assert_eq!(
            cursor[0].text,
            managed_block(
                agents_instructions_block(),
                Audiences::CUSTOMER,
                LearnedMemoryText::Off,
            )
        );
        assert_eq!(
            cursor[1].text,
            managed::stamped_file(cursor_rule_body(), CommentStyle::Html)
        );
        assert!(cursor.iter().all(|s| s.status == "documented-unverified"));
        assert!(manual_bootstrap(None, "notepad").is_none());
        let codex = manual_bootstrap(None, "codex").unwrap();
        assert_eq!(codex.len(), 1);
        assert_eq!(codex[0].path, "AGENTS.md");
    }

    /// `ax uninit`: only unmodified ax content goes; the rest is reported.
    #[test]
    fn removing_the_surfaces_keeps_edited_content() {
        let dir = tempdir().unwrap();
        let root = dir.path();
        std::fs::write(root.join("AGENTS.md"), "# Team\n").unwrap();
        seed_ide_agent_workflow(root).unwrap();
        let gemini = read(root, "GEMINI.md").replace("## ax\n", "## ax\n\nOurs.\n");
        std::fs::write(root.join("GEMINI.md"), &gemini).unwrap();

        let result = remove_ide_surfaces(root, false).unwrap();
        assert_eq!(read(root, "AGENTS.md"), "# Team\n");
        assert_eq!(read(root, "GEMINI.md"), gemini);
        assert!(result.kept.iter().any(|k| k.starts_with("GEMINI.md (")));
        for rel in [
            ".cursor/rules/ax.mdc",
            ".claude/rules/ax.md",
            ".claude/CLAUDE.md",
            ".clinerules",
            ".continue/mcpServers/ax.json",
        ] {
            assert!(!root.join(rel).exists(), "{rel}: {result:?}");
        }
    }
}
