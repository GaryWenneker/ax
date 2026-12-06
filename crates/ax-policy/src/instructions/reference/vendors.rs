//! The vendor table (P05 decision 6): every instruction surface ax writes,
//! which integration selects it, in which mode, where the vendor documents
//! that its agent reads it, and whether ax verified that.
//!
//! No vendor agent runs where ax is built or tested, so ax cannot observe a
//! vendor's agent loading a file. What ax controls is checked by its own
//! tests and by `ax doctor`: the file is written, found, valid, inside the
//! project and refreshable. Whether the agent loads it comes from the
//! documentation named in [`VendorSurface::source`]. Every row is therefore
//! [`Status::DocumentedUnverified`]; a row becomes [`Status::Verified`] only
//! when a check ax runs observes the vendor's agent reading the file.
//!
//! The seeding (`crate::ide_seed`, `ax_installer::cli_only`), `ax doctor`,
//! `ax instructions --integration` and the reference document all read this
//! one table.

use crate::config::Mode;

/// The limitation every report about vendor discovery states.
pub const LIMITATION: &str = "vendor discovery is documented, not verified by ax";

/// How ax writes a surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SurfaceKind {
    /// A marked ax block in a file the user may share with ax.
    Block,
    /// A whole Markdown or `.mdc` file ax owns, with a stamp line.
    File,
    /// A whole JSON file ax owns, without a stamp (JSON has no comments).
    Json,
}

impl SurfaceKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            SurfaceKind::Block => "block",
            SurfaceKind::File => "file",
            SurfaceKind::Json => "json",
        }
    }
}

/// What ax knows about a vendor's agent reading a surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// A check ax runs observed the vendor's agent reading the file.
    Verified,
    /// The vendor documents the location; ax did not observe its agent
    /// reading it.
    DocumentedUnverified,
}

impl Status {
    pub const fn as_str(self) -> &'static str {
        match self {
            Status::Verified => "verified",
            Status::DocumentedUnverified => "documented-unverified",
        }
    }
}

/// One instruction surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VendorSurface {
    /// Path relative to the project root.
    pub path: &'static str,
    /// The integration ids whose selection writes it. Empty: the baseline
    /// every integration reads (`AGENTS.md` and the shared CLI skill).
    pub integrations: &'static [&'static str],
    /// The mode that writes it (`agents.mode`).
    pub mode: Mode,
    pub kind: SurfaceKind,
    /// Where the vendor documents the location: a URL, or `repo docs` when
    /// only ax's own documentation states it.
    pub source: &'static str,
    pub status: Status,
    /// A short remark for the reference table (may be empty).
    pub note: &'static str,
}

impl VendorSurface {
    /// Whether every integration reads it.
    pub fn baseline(&self) -> bool {
        self.integrations.is_empty()
    }

    /// Whether `ides` (recorded integration ids) select this surface.
    pub fn selected_by(&self, ides: &[String]) -> bool {
        self.baseline()
            || ides.iter().any(|id| {
                let id = id.trim().to_ascii_lowercase();
                self.names(canonical(&id))
            })
    }

    /// Whether `id` (lower case, canonical) is one of its integrations.
    fn names(&self, id: &str) -> bool {
        self.integrations.iter().any(|own| *own == id)
    }
}

/// The Cline rule surfaces follow a recorded `cline`, an instruction-only
/// integration ([`crate::config::INSTRUCTION_ONLY_INTEGRATIONS`]: no MCP
/// target). Earlier they also followed `antigravity`, only because `cline`
/// could not be recorded; Antigravity documents no `.clinerules`, so it
/// reads the baseline (P05-R06-F04).
const CLINE: &[&str] = &["cline"];
const AGENTS_MD: &str = "https://agents.md";
const CLAUDE_MEMORY: &str = "https://docs.anthropic.com/en/docs/claude-code/memory";
const CURSOR_RULES: &str = "https://docs.cursor.com/context/rules";
const CONTINUE_RULES: &str = "https://docs.continue.dev/customize/deep-dives/rules";
const CONTINUE_MCP: &str = "https://docs.continue.dev/customize/deep-dives/mcp";
const COPILOT: &str = "https://docs.github.com/en/copilot/customizing-copilot/adding-repository-custom-instructions-for-github-copilot";
const WINDSURF: &str = "https://docs.windsurf.com/windsurf/cascade/memories";
const GEMINI: &str = "https://github.com/google-gemini/gemini-cli";
const CLINE_RULES: &str = "https://docs.cline.bot/features/cline-rules";
const REPO_DOCS: &str = "repo docs";

const fn row(
    path: &'static str,
    integrations: &'static [&'static str],
    mode: Mode,
    kind: SurfaceKind,
    source: &'static str,
    note: &'static str,
) -> VendorSurface {
    VendorSurface {
        path,
        integrations,
        mode,
        kind,
        source,
        status: Status::DocumentedUnverified,
        note,
    }
}

/// Every surface, MCP mode first, in seeding order.
pub const SURFACES: &[VendorSurface] = &[
    row(
        "AGENTS.md",
        &[],
        Mode::Mcp,
        SurfaceKind::Block,
        AGENTS_MD,
        "baseline for every integration",
    ),
    row(
        ".claude/CLAUDE.md",
        &["claude"],
        Mode::Mcp,
        SurfaceKind::Block,
        CLAUDE_MEMORY,
        "",
    ),
    row(
        ".claude/rules/ax.md",
        &["claude"],
        Mode::Mcp,
        SurfaceKind::File,
        REPO_DOCS,
        "named by the .claude/CLAUDE.md block",
    ),
    row(
        ".cursor/rules/ax.mdc",
        &["cursor"],
        Mode::Mcp,
        SurfaceKind::File,
        CURSOR_RULES,
        "",
    ),
    row(
        ".cursor/rules/mcp-callmcp-shape.mdc",
        &["cursor"],
        Mode::Mcp,
        SurfaceKind::File,
        CURSOR_RULES,
        "",
    ),
    row(
        ".continue/rules/ax.md",
        &["continue"],
        Mode::Mcp,
        SurfaceKind::File,
        CONTINUE_RULES,
        "",
    ),
    row(
        ".continue/mcpServers/ax.json",
        &["continue"],
        Mode::Mcp,
        SurfaceKind::Json,
        CONTINUE_MCP,
        "project MCP server entry",
    ),
    row(
        "GEMINI.md",
        &["gemini"],
        Mode::Mcp,
        SurfaceKind::Block,
        GEMINI,
        "",
    ),
    row(
        ".github/copilot-instructions.md",
        &["vscode", "copilot"],
        Mode::Mcp,
        SurfaceKind::Block,
        COPILOT,
        "",
    ),
    row(
        ".windsurfrules",
        &["windsurf"],
        Mode::Mcp,
        SurfaceKind::Block,
        WINDSURF,
        "",
    ),
    row(
        ".clinerules",
        CLINE,
        Mode::Mcp,
        SurfaceKind::Block,
        CLINE_RULES,
        "when .clinerules is a file; no Cline MCP target (configure the ax server in Cline by hand)",
    ),
    row(
        ".clinerules/ax.md",
        CLINE,
        Mode::Mcp,
        SurfaceKind::Block,
        CLINE_RULES,
        "when .clinerules is a folder of rule files",
    ),
    row(
        "AGENTS.md",
        &[],
        Mode::CliOnly,
        SurfaceKind::Block,
        AGENTS_MD,
        "baseline for every integration",
    ),
    row(
        ".agents/skills/ax-cli/SKILL.md",
        &[],
        Mode::CliOnly,
        SurfaceKind::File,
        REPO_DOCS,
        "the shared CLI skill",
    ),
    row(
        ".claude/CLAUDE.md",
        &["claude"],
        Mode::CliOnly,
        SurfaceKind::Block,
        CLAUDE_MEMORY,
        "",
    ),
    row(
        ".claude/rules/ax-cli.md",
        &["claude"],
        Mode::CliOnly,
        SurfaceKind::File,
        REPO_DOCS,
        "",
    ),
    row(
        ".cursor/rules/ax-cli.mdc",
        &["cursor"],
        Mode::CliOnly,
        SurfaceKind::File,
        CURSOR_RULES,
        "",
    ),
    row(
        ".continue/rules/ax-cli.md",
        &["continue"],
        Mode::CliOnly,
        SurfaceKind::File,
        CONTINUE_RULES,
        "",
    ),
    row(
        "GEMINI.md",
        &["gemini"],
        Mode::CliOnly,
        SurfaceKind::Block,
        GEMINI,
        "",
    ),
    row(
        ".github/copilot-instructions.md",
        &["vscode", "copilot"],
        Mode::CliOnly,
        SurfaceKind::Block,
        COPILOT,
        "",
    ),
    row(
        ".github/skills/ax-cli/SKILL.md",
        &["vscode", "copilot"],
        Mode::CliOnly,
        SurfaceKind::File,
        REPO_DOCS,
        "",
    ),
    row(
        ".windsurfrules",
        &["windsurf"],
        Mode::CliOnly,
        SurfaceKind::Block,
        WINDSURF,
        "",
    ),
    row(
        ".clinerules",
        CLINE,
        Mode::CliOnly,
        SurfaceKind::Block,
        CLINE_RULES,
        "when .clinerules is a file",
    ),
    row(
        ".clinerules/ax-cli.md",
        CLINE,
        Mode::CliOnly,
        SurfaceKind::Block,
        CLINE_RULES,
        "when .clinerules is a folder of rule files",
    ),
];

/// The id a lower-case integration name stands for (`copilot` is
/// `vscode`'s alias in the installer; everything else is itself).
pub fn canonical(id: &str) -> &str {
    match id {
        "copilot" => "vscode",
        other => other,
    }
}

/// The integration names ax can describe: every integration id ax records
/// ([`crate::config::KNOWN_INTEGRATIONS`], `cline` included).
pub fn integration_names() -> Vec<&'static str> {
    crate::config::KNOWN_INTEGRATIONS.to_vec()
}

/// Whether ax can describe `name` (any case).
pub fn is_integration(name: &str) -> bool {
    let name = name.trim().to_ascii_lowercase();
    let name = canonical(&name);
    integration_names().iter().any(|known| *known == name)
}

/// The surfaces `integration` gets in `mode`, the baseline included, in
/// table order. Empty for an unknown name.
pub fn surfaces_for(integration: &str, mode: Mode) -> Vec<&'static VendorSurface> {
    if !is_integration(integration) {
        return Vec::new();
    }
    let id = integration.trim().to_ascii_lowercase();
    let id = canonical(&id);
    SURFACES
        .iter()
        .filter(|s| s.mode == mode && (s.baseline() || s.names(id)))
        .collect()
}

/// The MCP-mode surface at `path`, when the table has one.
pub fn surface(path: &str, mode: Mode) -> Option<&'static VendorSurface> {
    SURFACES.iter().find(|s| s.path == path && s.mode == mode)
}

/// The reference table in Markdown, generated from [`SURFACES`], followed
/// by the integrations that read only the baseline.
pub fn markdown_table() -> String {
    let mut out = String::from(
        "| Path | Integrations | Mode | Kind | Documented source | Status | Note |\n|---|---|---|---|---|---|---|\n",
    );
    for s in SURFACES {
        let integrations = if s.baseline() {
            "all (baseline)".to_string()
        } else {
            s.integrations.join(", ")
        };
        out.push_str(&format!(
            "| `{}` | {} | {} | {} | {} | {} | {} |\n",
            s.path,
            integrations,
            s.mode.as_str(),
            s.kind.as_str(),
            s.source,
            s.status.as_str(),
            s.note
        ));
    }
    let baseline_only: Vec<&str> = integration_names()
        .into_iter()
        .filter(|id| !SURFACES.iter().any(|s| !s.baseline() && s.names(id)))
        .collect();
    out.push_str(&format!(
        "\nIntegrations that read only the baseline (`AGENTS.md`, and in CLI-only mode the shared skill): {}.\n\nLimitation: {LIMITATION}. ax checks that its files are written, inside the project, valid and refreshable; that a vendor's agent loads them is taken from the source above. Print the exact text and location for one integration with `ax instructions --integration <name>`.\n",
        baseline_only.join(", ")
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_integration_is_described_and_every_surface_names_known_ids() {
        for s in SURFACES {
            for id in s.integrations {
                assert!(is_integration(id), "{}: {id}", s.path);
            }
            assert!(!s.source.is_empty(), "{}", s.path);
            assert!(
                s.source == REPO_DOCS || s.source.starts_with("https://"),
                "{}",
                s.path
            );
        }
        for id in crate::config::KNOWN_INTEGRATIONS {
            for mode in [Mode::Mcp, Mode::CliOnly] {
                let list = surfaces_for(id, mode);
                assert!(
                    list.iter().any(|s| s.path == "AGENTS.md"),
                    "{id} {mode:?}: the baseline"
                );
            }
        }
        assert!(surfaces_for("notepad", Mode::Mcp).is_empty());
        assert!(surfaces_for("Copilot", Mode::Mcp)
            .iter()
            .any(|s| s.path == ".github/copilot-instructions.md"));
    }

    #[test]
    fn nothing_is_claimed_verified_without_an_ax_check() {
        // No check in this repository observes a vendor's agent reading a
        // file; a row may only say `verified` once one does.
        assert!(SURFACES
            .iter()
            .all(|s| s.status == Status::DocumentedUnverified));
        let table = markdown_table();
        assert!(table.contains(LIMITATION));
        assert!(!table.contains("| verified |"));
        for s in SURFACES {
            assert!(table.contains(&format!("`{}`", s.path)), "{}", s.path);
        }
        assert!(table.contains("codex"), "{table}");
    }

    /// The user docs carry the table as this code renders it.
    #[test]
    fn the_user_docs_carry_the_current_vendor_table() {
        let doc = include_str!("../../../../../docs/INSTRUCTIONS.md");
        assert!(
            doc.contains(&markdown_table()),
            "docs/INSTRUCTIONS.md: regenerate the vendor table from markdown_table()"
        );
    }

    #[test]
    fn a_surface_is_selected_by_its_integrations_or_is_the_baseline() {
        let agents = surface("AGENTS.md", Mode::Mcp).unwrap();
        assert!(agents.selected_by(&[]));
        let cursor = surface(".cursor/rules/ax.mdc", Mode::Mcp).unwrap();
        assert!(cursor.selected_by(&["cursor".to_string()]));
        assert!(!cursor.selected_by(&["claude".to_string()]));
        let copilot = surface(".github/copilot-instructions.md", Mode::Mcp).unwrap();
        assert!(copilot.selected_by(&["copilot".to_string()]));
        let cline = surface(".clinerules", Mode::Mcp).unwrap();
        assert!(cline.selected_by(&["cline".to_string()]));
        // P05-R06-F04: only a recorded `cline` selects the Cline rules.
        assert!(!cline.selected_by(&["antigravity".to_string()]));
        assert!(!cline.selected_by(&["claude".to_string()]));
        assert!(surfaces_for("cline", Mode::CliOnly)
            .iter()
            .any(|s| s.path == ".clinerules"));
        assert!(!surfaces_for("antigravity", Mode::Mcp)
            .iter()
            .any(|s| s.path.starts_with(".clinerules")));
    }
}
