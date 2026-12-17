//! Validation of the generated agent instructions (AX-SPEC-INTELLIGENCE-001,
//! P03.H), through the public API only:
//!
//! - golden outline: the headings of each transport reference (fixture) and
//!   the id lists in it, against the capability registry;
//! - no secret-like strings, no real hosts and no URLs in any generated text,
//!   for every transport and both audiences;
//! - user text around the managed block in `.claude/CLAUDE.md` and
//!   `AGENTS.md` kept byte for byte by the public seed function, a second run
//!   idempotent, an edited block kept and reported;
//! - internal governance in no surface of a project without the opt-in, and
//!   in every shared surface of a project with it.
//!
//! The checks against the real MCP dispatch, the REST router and the clap
//! tree live in `ax-mcp` (`tests/instructions_transports.rs`) and `ax-cli`
//! (`src/instructions_cli_tests.rs`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use ax_capability::{Capability, Discovery, RemoteTier, CAPABILITIES};
use ax_policy::ide_seed::{seed_ide_agent_workflow, IdeSeedResult};
use ax_policy::instructions::managed::{self, AX_MARKERS};
use ax_policy::instructions::sections::AX_REPOSITORY_GOVERNANCE;
use ax_policy::instructions::{self, reference, workflow, Audiences, Transport};

const OUTLINE: &str = include_str!("fixtures/instructions_reference_outline.txt");

fn none(_: &str) -> bool {
    false
}

fn all(_: &str) -> bool {
    true
}

// ---------------------------------------------------------------------------
// Golden outline (features off)
// ---------------------------------------------------------------------------

/// The fixture: transport label to its headings, in order.
fn outline() -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut current: Option<String> = None;
    for line in OUTLINE.lines() {
        if line.starts_with("//") || line.trim().is_empty() {
            continue;
        }
        if let Some(label) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            current = Some(label.to_string());
            out.entry(label.to_string()).or_default();
            continue;
        }
        let label = current.clone().expect("a heading before any [transport]");
        out.get_mut(&label).unwrap().push(line.to_string());
    }
    out
}

fn headings(text: &str) -> Vec<String> {
    text.lines()
        .filter(|l| l.starts_with('#'))
        .map(str::to_string)
        .collect()
}

#[test]
fn each_reference_has_the_golden_headings_in_order() {
    let golden = outline();
    assert_eq!(golden.len(), Transport::ALL.len(), "{golden:?}");
    for transport in Transport::ALL {
        let text = reference::reference(transport, &none);
        let expected = golden
            .get(transport.label())
            .unwrap_or_else(|| panic!("no outline for {}", transport.label()));
        assert_eq!(&headings(&text), expected, "{}", transport.label());
        // The exceptions come last, with features on as well.
        let on = reference::reference(transport, &all);
        assert_eq!(
            &headings(&on),
            expected,
            "{} (features on)",
            transport.label()
        );
        assert!(
            text.lines()
                .rev()
                .find(|l| l.starts_with('#'))
                .is_some_and(|l| l.starts_with("### Not available here")),
            "{}",
            transport.label()
        );
    }
}

/// The ids of the list bullet that starts with `prefix` (`- <label>: a, b`).
fn list(text: &str, prefix: &str) -> Vec<String> {
    let line = text
        .lines()
        .find(|l| l.starts_with(prefix))
        .unwrap_or_else(|| panic!("no line starting with {prefix:?} in\n{text}"));
    let (_, items) = line.rsplit_once(": ").expect("a list line");
    if items == "none" {
        return Vec::new();
    }
    items.split(", ").map(str::to_string).collect()
}

/// Every `- <prefix>…: ids` bullet, ids flattened.
fn lists(text: &str, prefix: &str) -> Vec<String> {
    text.lines()
        .filter(|l| l.starts_with(prefix))
        .flat_map(|l| list(l, prefix))
        .collect()
}

fn ids_where(keep: impl Fn(&Capability) -> bool) -> Vec<String> {
    CAPABILITIES
        .iter()
        .filter(|c| keep(c))
        .map(|c| c.id.to_string())
        .collect()
}

/// Every `ax_…` word of `text`, tags such as `<ax_chat>` left out.
fn tool_words(text: &str) -> BTreeSet<String> {
    let text = text.replace("<ax_", "<tag_");
    text.split(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'))
        .filter(|w| w.starts_with("ax_") && w.len() > 3)
        .map(str::to_string)
        .collect()
}

const EXCEPTIONS: &str = "### Not available here";

fn split_exceptions(text: &str) -> (&str, &str) {
    let at = text.find(EXCEPTIONS).expect("an exceptions section");
    (&text[..at], &text[at..])
}

#[test]
fn mcp_discovery_lists_equal_the_registry_tiers() {
    let text = reference::mcp::discovery_text_for(&none);
    // `c.cli.tool` false is the local-MCP exception (`ax_admin`): remote MCP only.
    let local = |c: &Capability| {
        !matches!(c.remote, RemoteTier::RemoteOnly(_)) && c.cli.tool && c.feature.is_none()
    };
    assert_eq!(
        list(&text, "- Core (listed by default): "),
        ids_where(|c| local(c) && c.discovery == Discovery::Core)
    );
    assert_eq!(
        list(
            &text,
            "- Gated by design (listed only through `AX_MCP_TOOLS`): "
        ),
        ids_where(|c| local(c) && c.discovery == Discovery::GatedByDesign)
    );
    assert_eq!(
        list(
            &text,
            "- Unlisted by default but callable (or opt in through `AX_MCP_TOOLS`): "
        ),
        ids_where(|c| local(c) && c.discovery == Discovery::Unlisted)
    );
    assert_eq!(
        list(&text, "- Named by the shipped policy: "),
        ids_where(|c| local(c) && c.policy_referenced)
    );
}

#[test]
fn cli_lists_equal_the_registry_mappings() {
    let discovery = reference::cli::discovery_text_for(&none);
    assert_eq!(
        list(&discovery, "- Callable through `ax tool <name>`: "),
        ids_where(|c| c.feature.is_none() && c.cli.tool)
    );
    let invocation = reference::cli::invocation_text_for(&none);
    let natives = list(
        &invocation,
        "- Native subcommands (same purpose, own flags; see `--help`): ",
    );
    let expected: Vec<String> = CAPABILITIES
        .iter()
        .filter(|c| c.feature.is_none())
        .filter_map(|c| c.cli.native.map(|n| format!("`ax {n}` ({})", c.id)))
        .collect();
    assert_eq!(natives, expected);
}

#[test]
fn rest_grant_lists_cover_every_remotely_served_tool_once() {
    let text = reference::rest::invocation_text_for(&none);
    let named = lists(&text, "- Needs ");
    let unique: BTreeSet<&String> = named.iter().collect();
    assert_eq!(unique.len(), named.len(), "a tool in two grant lines");
    let expected: BTreeSet<String> = ids_where(|c| {
        c.feature.is_none() && (c.rest.is_some() || c.remote != RemoteTier::NotRemote)
    })
    .into_iter()
    .collect();
    assert_eq!(
        unique.into_iter().cloned().collect::<BTreeSet<_>>(),
        expected
    );
}

/// Whether a cargo feature is on, as the reference renderers take it.
type FeatureCheck<'a> = &'a dyn Fn(&str) -> bool;

#[test]
fn every_registered_tool_is_named_once_as_reachable_or_as_an_exception() {
    let registry: BTreeSet<String> = CAPABILITIES.iter().map(|c| c.id.to_string()).collect();
    assert_eq!(registry.len(), CAPABILITIES.len(), "duplicate registry ids");
    let feature_sets: [(FeatureCheck, &str); 2] = [(&none, "off"), (&all, "on")];
    for transport in Transport::ALL {
        for (features, name) in feature_sets {
            let text = reference::reference(transport, features);
            let (body, exceptions) = split_exceptions(&text);
            let reachable = tool_words(body);
            let excepted: BTreeSet<String> =
                lists(exceptions, "- Not reachable, ").into_iter().collect();
            let listed: BTreeSet<String> = reference::exceptions_for(transport, features)
                .into_iter()
                .map(str::to_string)
                .collect();
            let label = format!("{} features {name}", transport.label());
            assert_eq!(excepted, listed, "{label}");
            assert!(reachable.is_disjoint(&excepted), "{label}");
            let union: BTreeSet<String> = reachable.union(&excepted).cloned().collect();
            assert_eq!(union, registry, "{label}");
        }
    }
}

// ---------------------------------------------------------------------------
// Secrets and hosts
// ---------------------------------------------------------------------------

/// Every text the instructions module generates, for every transport and
/// both audiences, with a name for failure messages.
fn generated() -> Vec<(String, String)> {
    let mut out = Vec::new();
    for t in Transport::ALL {
        let l = t.label();
        out.push((format!("reference {l} on"), reference::reference(t, &all)));
        out.push((format!("reference {l} off"), reference::reference(t, &none)));
        out.push((format!("workflows {l}"), instructions::render_all(t)));
        out.push((format!("turn order {l}"), instructions::turn_order(t)));
        out.push((format!("memory {l}"), instructions::memory_procedure(t)));
        out.push((format!("directive {l}"), instructions::directive_capture(t)));
        out.push((
            format!("sections {l} customer"),
            instructions::managed_sections(t, Audiences::CUSTOMER),
        ));
        out.push((
            format!("sections {l} internal"),
            instructions::managed_sections(t, Audiences::WITH_INTERNAL),
        ));
        out.push((
            format!("tool reference {l} on"),
            instructions::tool_reference(t, &all),
        ));
        out.push((
            format!("tool reference {l} off"),
            instructions::tool_reference(t, &none),
        ));
    }
    out.push(("fallback order".into(), instructions::fallback_order()));
    out.push((
        "fallback order on".into(),
        instructions::fallback_order_for(&all),
    ));
    out.push((
        "compact bootstrap".into(),
        instructions::compact_bootstrap(),
    ));
    out.push((
        "compact bootstrap on".into(),
        instructions::compact_bootstrap_for(&all),
    ));
    out.push(("cli lifecycle".into(), instructions::cli_lifecycle()));
    out.push((
        "reference document on".into(),
        instructions::reference_document(&Transport::ALL, &all),
    ));
    out.push((
        "offline procedure".into(),
        instructions::offline_procedure().to_string(),
    ));
    for (name, text) in workflow::FRAGMENTS {
        out.push((format!("fragment {name}"), text.to_string()));
    }
    out
}

/// Credential shapes: ax client tokens, GitHub tokens, OpenAI-style keys,
/// AWS access keys, Slack tokens, private keys, JWTs. The bare prefix the
/// REST reference names (`axc_`) is not a token.
fn token_patterns() -> Vec<regex::Regex> {
    [
        r"\baxc_[A-Za-z0-9]{8,}",
        r"\bgh[pousr]_[A-Za-z0-9]{16,}",
        r"\bgithub_pat_[A-Za-z0-9_]{16,}",
        r"\bsk-[A-Za-z0-9_-]{16,}",
        r"\bAKIA[0-9A-Z]{16}\b",
        r"\bxox[abprs]-[A-Za-z0-9-]{10,}",
        r"-----BEGIN [A-Z ]*PRIVATE KEY-----",
        r"\beyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}",
    ]
    .iter()
    .map(|p| regex::Regex::new(p).expect("pattern"))
    .collect()
}

fn assert_no_token(name: &str, text: &str) {
    for pattern in token_patterns() {
        if let Some(found) = pattern.find(text) {
            panic!("{name}: token-like `{}`", found.as_str());
        }
    }
    for (at, _) in text.match_indices("Bearer ") {
        assert!(
            text[at + "Bearer ".len()..].starts_with("<token>"),
            "{name}: a bearer value that is not the placeholder"
        );
    }
}

#[test]
fn no_generated_text_holds_a_secret_a_host_or_a_url() {
    let tokens_run = regex::Regex::new(r"[A-Za-z0-9+/=]{40,}").unwrap();
    let domain = regex::Regex::new(
        r"(?i)\b[a-z0-9-]+(\.[a-z0-9-]+)*\.(com|io|net|org|dev|ai|app|cloud|co|sh)\b",
    )
    .unwrap();
    let ip = regex::Regex::new(r"\b\d{1,3}(\.\d{1,3}){3}\b").unwrap();
    for (name, text) in generated() {
        assert!(!text.trim().is_empty(), "{name} is empty");
        assert_no_token(&name, &text);
        assert!(!text.contains("http://"), "{name}");
        assert!(!text.contains("https://"), "{name}");
        assert!(
            !text.contains("wss://") && !text.contains("ws://"),
            "{name}"
        );
        if let Some(found) = domain.find(&text) {
            panic!("{name}: host name `{}`", found.as_str());
        }
        for found in ip.find_iter(&text) {
            assert_eq!(
                found.as_str(),
                "127.0.0.1",
                "{name}: an address other than loopback"
            );
        }
        let longest = text
            .split(|c: char| !c.is_ascii_alphanumeric())
            .map(str::len)
            .max()
            .unwrap_or(0);
        assert!(longest < 32, "{name}: a token-like run of {longest}");
        if let Some(found) = tokens_run.find(&text) {
            panic!("{name}: a base64-like run `{}`", found.as_str());
        }
    }
}

#[test]
fn the_token_check_catches_what_it_should() {
    // The patterns are only worth something if they fire.
    for sample in [
        "use axc_0123456789abcdef",
        "ghp_0123456789abcdefABCDEF",
        "key sk-proj-0123456789abcdefgh",
        "AKIA0123456789ABCDEF",
        "-----BEGIN RSA PRIVATE KEY-----",
        "Authorization: Bearer abc",
    ] {
        let caught = std::panic::catch_unwind(|| assert_no_token("sample", sample)).is_err();
        assert!(caught, "{sample} was not caught");
    }
    assert_no_token(
        "prefix",
        "a client token (prefix `axc_`), on disk-backed task-sk-1",
    );
}

// ---------------------------------------------------------------------------
// Seeded surfaces: preservation and audience
// ---------------------------------------------------------------------------

/// The governance lines that must never reach a customer project.
const GOVERNANCE_NEEDLES: &[&str] = &[
    "AX repository governance",
    "Pink Gate",
    "rebase checkpoint",
    "phase boundary",
    "specs/AX-SPEC-",
];

/// The shared instruction files ax writes a managed block into.
const SHARED_FILES: &[&str] = &[
    ".claude/CLAUDE.md",
    "AGENTS.md",
    "GEMINI.md",
    ".github/copilot-instructions.md",
    ".windsurfrules",
    ".clinerules",
];

/// Every file under `root` with its bytes, by path relative to `root`.
fn tree(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    walkdir::WalkDir::new(root)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_file())
        .map(|e| {
            let rel = e.path().strip_prefix(root).unwrap().to_path_buf();
            (rel, std::fs::read(e.path()).unwrap())
        })
        .collect()
}

/// The tree without ax's own bookkeeping under `.ax/`.
fn surfaces(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    tree(root)
        .into_iter()
        .filter(|(rel, _)| !rel.starts_with(".ax"))
        .collect()
}

fn block_of(content: &str) -> &str {
    let (start, end) = managed::block_range(content, &AX_MARKERS).expect("an ax block");
    &content[start..end]
}

fn outside(content: &str) -> (&str, &str) {
    let (start, end) = managed::block_range(content, &AX_MARKERS).expect("an ax block");
    (&content[..start], &content[end..])
}

/// Record every integration in MCP mode (P05): the seed then writes every
/// surface.
fn select_all(root: &Path) {
    ax_policy::config::record_integrations(
        root,
        &ax_policy::config::Integrations {
            ides: ax_policy::config::KNOWN_INTEGRATIONS
                .iter()
                .map(|id| id.to_string())
                .collect(),
            mode: ax_policy::config::Mode::Mcp,
            recorded: true,
        },
    )
    .unwrap();
}

/// A temporary project directory. The seeded text depends on the machine's
/// Learned Memory setting (`~/.ax/config.json`), so this thread reads no
/// machine configuration (P05-R06-F14): the developer's own setting never
/// changes what these tests see.
fn isolated_tempdir() -> tempfile::TempDir {
    ax_policy::instructions::sections::set_test_machine_config(Some(None));
    tempfile::tempdir().unwrap()
}

/// A project that selected every integration.
fn project() -> tempfile::TempDir {
    let dir = isolated_tempdir();
    select_all(dir.path());
    dir
}

/// The block a fresh customer project gets in `rel`.
fn fresh_block(rel: &str) -> String {
    let dir = project();
    seed_ide_agent_workflow(dir.path()).unwrap();
    block_of(&std::fs::read_to_string(dir.path().join(rel)).unwrap()).to_string()
}

const BEFORE: &str = "# Our notes\r\nKeep this line exactly  \n\n<!-- not an ax marker -->\n\n";
const AFTER: &str = "\n\n## Below the block\n\ttabbed line\nno newline at the end";

/// An unmodified block an earlier ax wrote with an older text.
fn older_block() -> String {
    managed::stamped_block(
        "<!-- AX_START -->\n## ax\n\nAn older text ax wrote.\n<!-- AX_END -->",
        &AX_MARKERS,
    )
}

fn names(list: &[String], rel: &str) -> bool {
    list.iter().any(|p| p == rel)
}

#[test]
fn seeding_keeps_user_text_around_the_block_and_is_idempotent() {
    let dir = project();
    let root = dir.path();
    std::fs::create_dir_all(root.join(".claude")).unwrap();
    for rel in [".claude/CLAUDE.md", "AGENTS.md"] {
        std::fs::write(root.join(rel), format!("{BEFORE}{}{AFTER}", older_block())).unwrap();
    }

    let first = seed_ide_agent_workflow(root).unwrap();
    for rel in [".claude/CLAUDE.md", "AGENTS.md"] {
        assert!(names(&first.updated, rel), "{rel}: {first:?}");
        let content = std::fs::read_to_string(root.join(rel)).unwrap();
        assert_eq!(outside(&content), (BEFORE, AFTER), "{rel}");
        assert_eq!(block_of(&content), fresh_block(rel), "{rel}");
        assert!(!content.contains("An older text ax wrote."), "{rel}");
    }

    let once = surfaces(root);
    let second: IdeSeedResult = seed_ide_agent_workflow(root).unwrap();
    assert!(second.updated.is_empty(), "{second:?}");
    assert!(second.created.is_empty(), "{second:?}");
    assert!(second.kept.is_empty(), "{second:?}");
    for rel in [".claude/CLAUDE.md", "AGENTS.md"] {
        assert!(names(&second.skipped, rel), "{rel}: {second:?}");
    }
    assert_eq!(surfaces(root), once, "a second run changed a file");
}

#[test]
fn an_edited_claude_block_is_kept_byte_for_byte_and_reported() {
    let dir = project();
    let root = dir.path();
    seed_ide_agent_workflow(root).unwrap();
    let path = root.join(".claude/CLAUDE.md");
    let seeded = std::fs::read_to_string(&path).unwrap();
    let block = block_of(&seeded).to_string();
    let edited_block = block.replacen("## ax", "## ax\n\nOur own line inside the block.", 1);
    assert_ne!(edited_block, block);
    let edited = format!("{BEFORE}{edited_block}{AFTER}");
    std::fs::write(&path, &edited).unwrap();

    let result = seed_ide_agent_workflow(root).unwrap();
    assert!(
        result
            .kept
            .iter()
            .any(|k| k.starts_with(".claude/CLAUDE.md (")),
        "{result:?}"
    );
    assert!(!names(&result.updated, ".claude/CLAUDE.md"), "{result:?}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), edited);
}

#[test]
fn no_surface_of_a_customer_project_carries_internal_governance() {
    let dir = project();
    seed_ide_agent_workflow(dir.path()).unwrap();
    let files = tree(dir.path());
    for rel in SHARED_FILES {
        assert!(files.contains_key(Path::new(rel)), "{rel} was not written");
    }
    for (rel, bytes) in &files {
        let text = String::from_utf8_lossy(bytes);
        for needle in GOVERNANCE_NEEDLES {
            assert!(!text.contains(needle), "{}: {needle}", rel.display());
        }
        assert_no_token(&rel.display().to_string(), &text);
    }
}

#[test]
fn every_shared_surface_of_an_opted_in_project_carries_the_governance() {
    let dir = isolated_tempdir();
    std::fs::write(
        dir.path().join("ax.json"),
        r#"{"instructions": {"audience": ["customer", "internal"]}}"#,
    )
    .unwrap();
    select_all(dir.path());
    seed_ide_agent_workflow(dir.path()).unwrap();
    let governance = AX_REPOSITORY_GOVERNANCE.trim_end();
    for rel in SHARED_FILES {
        let content = std::fs::read_to_string(dir.path().join(rel)).unwrap();
        let block = block_of(&content);
        assert!(block.contains(governance), "{rel}");
        // Inside the managed block, after the customer sections.
        assert!(
            block.find("**Fallback order:**").unwrap() < block.find(governance).unwrap(),
            "{rel}"
        );
    }
}

#[test]
fn internal_governance_is_only_in_the_opted_in_sections() {
    for (name, text) in generated() {
        if name.ends_with(" internal") {
            assert!(text.contains(AX_REPOSITORY_GOVERNANCE.trim_end()), "{name}");
            continue;
        }
        for needle in GOVERNANCE_NEEDLES {
            assert!(!text.contains(needle), "{name}: {needle}");
        }
    }
}

// ---------------------------------------------------------------------------
// Configured transports (OD-15)
// ---------------------------------------------------------------------------

/// The seeded blocks say that the fallback order is only the default, that a
/// forbidden transport is never used, and where ax names the forbidden ones.
#[test]
fn seeded_blocks_tell_agents_to_honour_forbidden_transports() {
    use ax_policy::instructions::sections::CONFIGURED_TRANSPORTS;
    for rel in [".claude/CLAUDE.md", "AGENTS.md"] {
        let block = fresh_block(rel);
        let order = block.find("**Fallback order:**").expect(rel);
        let rule = block
            .find(CONFIGURED_TRANSPORTS)
            .unwrap_or_else(|| panic!("{rel}: {block}"));
        assert!(order < rule, "{rel}: the rule follows the default order");
    }
    for text in [
        instructions::compact_bootstrap(),
        instructions::render_all(Transport::Mcp),
    ] {
        assert!(text.contains("`ax status`"), "{text}");
        assert!(
            text.to_lowercase().contains("never use a transport"),
            "{text}"
        );
    }
}
