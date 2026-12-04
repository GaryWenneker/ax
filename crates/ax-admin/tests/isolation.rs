//! ax-admin's own diagnostics never reach AX's activity storage: ax-admin does
//! not link a crate that can write it (docs/specs/ax-admin/SPEC.md, "Event
//! sources"). It talks to AX only over the remote MCP endpoint.
use std::{collections::BTreeSet, path::Path};

/// Crates that write AX's activity log, call log, usage or index databases.
const AX_STORAGE: &[&str] = &[
    "ax-usage",
    "ax-mcp",
    "ax-core",
    "ax-db",
    "ax-global-db",
    "ax-telemetry",
    "ax-memory",
    "ax-sync",
];

/// The workspace crates in a manifest's `[dependencies]` (not dev or build).
fn ax_dependencies(manifest: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(manifest).unwrap();
    let mut in_dependencies = false;
    let mut found = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_dependencies = line == "[dependencies]";
            continue;
        }
        if in_dependencies {
            if let Some(name) = line.split(['=', ' ', '.']).next() {
                if name.starts_with("ax-") || name == "ratatouille" {
                    found.push(name.to_owned());
                }
            }
        }
    }
    found
}

#[test]
fn ax_admin_links_no_crate_that_writes_ax_activity() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut seen = BTreeSet::new();
    let mut queue = vec!["ax-admin".to_owned()];
    while let Some(name) = queue.pop() {
        if !seen.insert(name.clone()) {
            continue;
        }
        let manifest = crates.join(&name).join("Cargo.toml");
        assert!(manifest.is_file(), "{}", manifest.display());
        queue.extend(ax_dependencies(&manifest));
    }
    for storage in AX_STORAGE {
        assert!(
            !seen.contains(*storage),
            "ax-admin links {storage} through {seen:?}"
        );
    }
    assert!(seen.contains("ax-remote-client"), "{seen:?}");
}
