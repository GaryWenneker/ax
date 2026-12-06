//! P05-R05 (step H) library scenarios for the IDE instruction seeding:
//! a CRLF file with an ax block survives refresh and removal with its line
//! endings intact, and the project `.continue/mcpServers/ax.json` that
//! `ax install` writes counts as ax's own text (refreshed and removed, not
//! kept as modified).
//!
//! The process runs with a private home folder (set before `main`), so the
//! developer's `~/.ax/config.json` (Learned Memory, audiences) never changes
//! what the seed writes here.

use std::path::Path;
use std::sync::OnceLock;

use ax_policy::config::{Integrations, Mode};
use ax_policy::ide_seed::{remove_owned_surface, seed_ide_agent_workflow};
use ax_policy::instructions::managed::{self, Removal, AX_MARKERS};

static HOME: OnceLock<tempfile::TempDir> = OnceLock::new();

fn new_home() -> tempfile::TempDir {
    let home = tempfile::tempdir().expect("temporary home");
    for name in ["HOME", "AX_HOME_DIR", "USERPROFILE"] {
        std::env::set_var(name, home.path());
    }
    std::env::set_var("XDG_CONFIG_HOME", home.path().join(".config"));
    home
}

/// The private home of this test process.
fn isolated_home() -> &'static Path {
    HOME.get_or_init(new_home).path()
}

/// Sets the private home before `main`, while the process has one thread.
extern "C" fn isolate_before_main() {
    HOME.get_or_init(new_home);
}

#[used]
#[cfg_attr(target_vendor = "apple", link_section = "__DATA,__mod_init_func")]
#[cfg_attr(all(unix, not(target_vendor = "apple")), link_section = ".init_array")]
#[cfg_attr(windows, link_section = ".CRT$XCU")]
static ISOLATE_BEFORE_MAIN: extern "C" fn() = isolate_before_main;

/// A project that recorded `ides` in MCP mode.
fn project(ides: &[&str]) -> tempfile::TempDir {
    assert!(isolated_home().is_dir());
    let dir = tempfile::tempdir().unwrap();
    select(dir.path(), ides);
    dir
}

fn select(root: &Path, ides: &[&str]) {
    ax_policy::config::record_integrations(
        root,
        &Integrations {
            ides: ides.iter().map(|id| id.to_string()).collect(),
            mode: Mode::Mcp,
            recorded: true,
        },
    )
    .unwrap();
}

/// `text` with every line ending as CRLF.
fn crlf(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\n', "\r\n")
}

/// Whether `text` has a line feed that is not part of a CRLF pair.
fn has_lone_lf(text: &str) -> bool {
    text.replace("\r\n", "").contains('\n')
}

/// An unmodified block an earlier ax wrote with an older text.
fn older_block() -> String {
    managed::stamped_block(
        "<!-- AX_START -->\n## ax\n\nAn older text ax wrote.\n<!-- AX_END -->",
        &AX_MARKERS,
    )
}

const BEFORE: &str = "# Our notes\r\n\r\nKeep this line.\r\n\r\n";
const AFTER: &str = "\r\n\r\n## Below the block\r\nOur closing line.\r\n";

fn read(root: &Path, rel: &str) -> String {
    std::fs::read_to_string(root.join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

fn names(list: &[String], rel: &str) -> bool {
    list.iter().any(|entry| entry == rel)
}

fn mentions(list: &[String], rel: &str) -> bool {
    list.iter().any(|entry| entry.starts_with(rel))
}

#[test]
fn a_crlf_block_is_refreshed_and_removed_with_crlf_intact() {
    let dir = project(&["claude"]);
    let root = dir.path();
    std::fs::create_dir_all(root.join(".claude")).unwrap();
    for rel in ["AGENTS.md", ".claude/CLAUDE.md"] {
        std::fs::write(
            root.join(rel),
            format!("{BEFORE}{}{AFTER}", crlf(&older_block())),
        )
        .unwrap();
    }

    // Refresh: the unmodified older block gets the current text, in CRLF.
    let first = seed_ide_agent_workflow(root).unwrap();
    for rel in ["AGENTS.md", ".claude/CLAUDE.md"] {
        assert!(names(&first.updated, rel), "{rel}: {first:?}");
        let content = read(root, rel);
        assert!(!has_lone_lf(&content), "{rel} has an LF line: {content:?}");
        assert!(content.starts_with(BEFORE), "{rel}: {content:?}");
        assert!(content.ends_with(AFTER), "{rel}: {content:?}");
        assert!(!content.contains("An older text ax wrote."), "{rel}");
        assert!(content.contains("ax_preflight"), "{rel}: {content:?}");
    }

    // A second run changes no byte.
    let once: Vec<String> = ["AGENTS.md", ".claude/CLAUDE.md"]
        .iter()
        .map(|rel| read(root, rel))
        .collect();
    let second = seed_ide_agent_workflow(root).unwrap();
    assert!(second.updated.is_empty(), "{second:?}");
    assert!(second.kept.is_empty(), "{second:?}");
    let twice: Vec<String> = ["AGENTS.md", ".claude/CLAUDE.md"]
        .iter()
        .map(|rel| read(root, rel))
        .collect();
    assert_eq!(once, twice, "a second run changed a CRLF file");

    // Deselection removes the CLAUDE.md block; the user's text stays CRLF.
    select(root, &[]);
    let deselected = seed_ide_agent_workflow(root).unwrap();
    assert!(
        names(&deselected.removed, ".claude/CLAUDE.md"),
        "{deselected:?}"
    );
    let claude = read(root, ".claude/CLAUDE.md");
    assert!(!claude.contains(AX_MARKERS.start), "{claude:?}");
    assert!(!has_lone_lf(&claude), "{claude:?}");
    assert!(claude.contains("Keep this line.\r\n"), "{claude:?}");
    assert!(claude.contains("Our closing line.\r\n"), "{claude:?}");

    // Removal (`ax uninit`, `ax uninstall`): AGENTS.md loses its block and
    // keeps the user's text with CRLF.
    let removed = ax_policy::remove_ide_surfaces(root, false).unwrap();
    assert!(names(&removed.removed, "AGENTS.md"), "{removed:?}");
    let agents = read(root, "AGENTS.md");
    assert!(!agents.contains(AX_MARKERS.start), "{agents:?}");
    assert!(!has_lone_lf(&agents), "{agents:?}");
    assert!(agents.contains("# Our notes\r\n"), "{agents:?}");
    assert!(agents.contains("## Below the block\r\n"), "{agents:?}");
}

#[test]
fn an_edited_crlf_block_is_kept_byte_for_byte() {
    let dir = project(&["claude"]);
    let root = dir.path();
    seed_ide_agent_workflow(root).unwrap();
    let seeded = read(root, "AGENTS.md");
    let edited = crlf(&format!(
        "{BEFORE}{}",
        seeded.replacen("<!-- AX_END -->", "Our own line.\n<!-- AX_END -->", 1)
    ));
    std::fs::write(root.join("AGENTS.md"), &edited).unwrap();

    let result = seed_ide_agent_workflow(root).unwrap();
    assert!(mentions(&result.kept, "AGENTS.md ("), "{result:?}");
    assert_eq!(read(root, "AGENTS.md"), edited);

    let removed = ax_policy::remove_ide_surfaces(root, false).unwrap();
    assert!(mentions(&removed.kept, "AGENTS.md ("), "{removed:?}");
    assert_eq!(read(root, "AGENTS.md"), edited);
}

/// The project `.continue/mcpServers/ax.json` as `ax install` writes it
/// (`serde_json::to_string_pretty` of the Continue entry), in both key
/// orders serde_json can produce.
const INSTALLER_CONTINUE_MCP: &[&str] = &[
    "{\n  \"name\": \"ax\",\n  \"type\": \"stdio\",\n  \"command\": \"ax\",\n  \"args\": [\n    \"serve\",\n    \"--mcp\",\n    \"--path\",\n    \".\"\n  ]\n}",
    "{\n  \"args\": [\n    \"serve\",\n    \"--mcp\",\n    \"--path\",\n    \".\"\n  ],\n  \"command\": \"ax\",\n  \"name\": \"ax\",\n  \"type\": \"stdio\"\n}",
];

const CONTINUE_MCP: &str = ".continue/mcpServers/ax.json";

fn write_installer_text(root: &Path, text: &str) {
    std::fs::create_dir_all(root.join(".continue/mcpServers")).unwrap();
    std::fs::write(root.join(CONTINUE_MCP), text).unwrap();
}

fn json(text: &str) -> serde_json::Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("{e}: {text}"))
}

#[test]
fn the_installer_continue_mcp_file_is_refreshed_not_kept() {
    for text in INSTALLER_CONTINUE_MCP {
        let dir = project(&["continue"]);
        let root = dir.path();
        write_installer_text(root, text);

        let result = seed_ide_agent_workflow(root).unwrap();
        assert!(
            !mentions(&result.kept, CONTINUE_MCP),
            "the installer's text was kept as modified: {result:?}"
        );
        assert!(
            !result
                .skipped
                .iter()
                .any(|s| s.starts_with(CONTINUE_MCP) && s.contains("edited")),
            "{result:?}"
        );
        // The same server either way; the seed's own text afterwards.
        let after = read(root, CONTINUE_MCP);
        assert_eq!(json(&after), json(text), "{after}");

        let again = seed_ide_agent_workflow(root).unwrap();
        assert!(!mentions(&again.updated, CONTINUE_MCP), "{again:?}");
        assert_eq!(read(root, CONTINUE_MCP), after, "a second run changed it");
    }
}

#[test]
fn the_installer_continue_mcp_file_is_removed_as_ax_content() {
    for text in INSTALLER_CONTINUE_MCP {
        let dir = project(&["continue"]);
        let root = dir.path();
        write_installer_text(root, text);
        let removal = remove_owned_surface(root, CONTINUE_MCP, false).unwrap();
        assert!(
            matches!(removal, Removal::Removed | Removal::RemovedFile),
            "{removal:?}"
        );
        assert!(!root.join(CONTINUE_MCP).exists());
    }

    // A file the user changed is still kept.
    let dir = project(&["continue"]);
    let root = dir.path();
    let edited =
        INSTALLER_CONTINUE_MCP[0].replace("\"ax\",\n  \"type\"", "\"ax-dev\",\n  \"type\"");
    write_installer_text(root, &edited);
    let removal = remove_owned_surface(root, CONTINUE_MCP, false).unwrap();
    assert!(
        !matches!(removal, Removal::Removed | Removal::RemovedFile),
        "{removal:?}"
    );
    assert_eq!(read(root, CONTINUE_MCP), edited);
}
