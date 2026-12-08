//! `ax capabilities [--capability X] [--operation Y] [--json]`: discovery
//! (AX-SPEC-INTELLIGENCE-001 P12.B, plan decision 5).
//!
//! The same answer as the MCP tool `ax_capabilities`
//! (`ax_mcp::capabilities::build`), for the configuration of the project in
//! the current directory and this machine, with the CLI as the surface: the
//! resolved transport order is the one ax's own CLI would see (no MCP
//! connection). `--json` prints the answer; without it a summary.

use ax_mcp::capabilities::{self, Facts, Filter, Surface};
use ax_mcp::tools::error_code_for;
use serde_json::Value;

use crate::commands::resolve_project_root;

/// Print the discovery answer. An unknown capability or operation is an
/// invalid argument (exit 9).
pub fn run(
    capability: Option<String>,
    operation: Option<String>,
    json: bool,
) -> Result<(), String> {
    let root = resolve_project_root(None);
    let facts = Facts::gather(&root, Surface::Cli);
    let filter = Filter {
        capability,
        operation,
    };
    let found = answer(&facts, &filter)?;
    if json {
        let text = serde_json::to_string_pretty(&found).map_err(|e| e.to_string())?;
        println!("{text}");
    } else {
        print!("{}", summary_text(&found));
    }
    Ok(())
}

/// [`capabilities::build`] with its error coded for the exit status.
fn answer(facts: &Facts, filter: &Filter) -> Result<Value, String> {
    capabilities::build(facts, filter).map_err(|error| {
        match error_code_for("ax_capabilities", &error) {
            Some(code) => crate::coded_error(code, error),
            None => error,
        }
    })
}

fn str_of<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or("")
}

fn list_of(value: &Value, separator: &str) -> String {
    let items: Vec<&str> = value
        .as_array()
        .map(|list| list.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    if items.is_empty() {
        "none".to_string()
    } else {
        items.join(separator)
    }
}

/// `state` with ` (reason)` when the entry has one.
fn state_text(entry: &Value) -> String {
    match entry["reason"].as_str() {
        Some(reason) => format!("{} ({reason})", str_of(entry, "state")),
        None => str_of(entry, "state").to_string(),
    }
}

/// The mapping fields of a transport entry, as one line.
fn mapping_text(entry: &Value) -> String {
    let mut parts = Vec::new();
    for key in ["command", "tool", "route", "action"] {
        if let Some(text) = entry[key].as_str() {
            parts.push(match key {
                "action" => format!("action={text}"),
                _ => text.to_string(),
            });
        }
    }
    if let Some(methods) = entry["methods"].as_array() {
        let methods: Vec<&str> = methods.iter().filter_map(Value::as_str).collect();
        parts.push(format!("[{}]", methods.join(", ")));
    }
    parts.join("  ")
}

/// The answer as text: the configuration, one line per capability (its
/// detail when filtered), the parity operations, the deferred operations
/// and the deferred admin sections (P13 plan decision 3).
pub fn summary_text(answer: &Value) -> String {
    let mut out = String::new();
    let config = &answer["config"];
    let transports = &answer["transports"];
    out.push_str(&format!(
        "ax capabilities ({} surface)\n{}\n\n",
        str_of(answer, "surface"),
        str_of(answer, "text")
    ));
    out.push_str(&format!(
        "Transports: {}; forbidden: {}\n",
        list_of(&transports["order"], " > "),
        list_of(&transports["forbidden"], ", ")
    ));
    for warning in transports["warnings"].as_array().into_iter().flatten() {
        out.push_str(&format!("  warning: {}\n", warning.as_str().unwrap_or("")));
    }
    let intelligence = match config["intelligence"].as_bool() {
        None => "not built",
        Some(true) => "on",
        Some(false) => "off",
    };
    let on = |key: &str| {
        if config[key].as_bool() == Some(true) {
            "on"
        } else {
            "off"
        }
    };
    out.push_str(&format!(
        "Learned memory: {}; training: {}; intelligence: {intelligence}; offline import: {}\n",
        on("learnedMemory"),
        on("training"),
        on("offlineSync")
    ));
    let detail = answer["detail"].as_bool() == Some(true);
    let rows = answer["capabilities"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    if !rows.is_empty() {
        out.push_str(&format!("\nCapabilities ({}):\n", rows.len()));
    }
    for row in rows {
        out.push_str(&format!(
            "  {:<28} {:<11} {:<16} order: {}\n",
            str_of(row, "id"),
            str_of(row, "state"),
            row["tier"].as_str().unwrap_or(""),
            list_of(&row["resolvedOrder"], " > ")
        ));
        if let Some(reason) = row["reason"].as_str() {
            out.push_str(&format!("      {reason}\n"));
        }
        if detail {
            out.push_str(&format!(
                "      version {}; idempotent {}; writes {}; errors: {}\n",
                row["version"],
                row["idempotent"],
                str_of(row, "writes"),
                list_of(&row["errors"], ", ")
            ));
            for transport in ["mcp", "cli", "rest"] {
                let entry = &row["transports"][transport];
                out.push_str(&format!(
                    "      {transport:<4} {}  {}\n",
                    state_text(entry),
                    mapping_text(entry)
                ));
            }
        }
        let actions = row["actions"].as_array().map_or(&[][..], Vec::as_slice);
        for action in actions.iter().filter(|_| detail) {
            out.push_str(&format!(
                "      - {:<18} {}; grant {}; idempotent {}\n",
                str_of(action, "name"),
                state_text(action),
                str_of(action, "grant"),
                action["idempotent"]
            ));
            for transport in ["mcp", "cli", "rest"] {
                let entry = &action["transports"][transport];
                out.push_str(&format!(
                    "          {transport:<4} {}  {}\n",
                    state_text(entry),
                    mapping_text(entry)
                ));
            }
            if let Some(exception) = action["exception"].as_str() {
                out.push_str(&format!("          exception: {exception}\n"));
            }
        }
        if !detail && !actions.is_empty() {
            let names: Vec<String> = actions
                .iter()
                .map(|a| format!("{} {}", str_of(a, "name"), str_of(a, "state")))
                .collect();
            out.push_str(&format!("      actions: {}\n", names.join(", ")));
        }
    }
    let parity = answer["parity"].as_array().map_or(&[][..], Vec::as_slice);
    if !parity.is_empty() {
        out.push_str(&format!("\nParity operations ({}):\n", parity.len()));
    }
    for op in parity {
        out.push_str(&format!("  {}\n", str_of(op, "id")));
        for transport in ["mcp", "cli", "rest"] {
            let binding = &op[transport];
            let text = match str_of(binding, "kind") {
                "mapping" => binding["mappings"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|m| {
                        format!(
                            "{} [{}]",
                            m["mapping"].as_str().unwrap_or("none"),
                            str_of(m, "state")
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(", "),
                "command" => format!(
                    "{} [{}]",
                    list_of(&binding["commands"], ", "),
                    str_of(binding, "state")
                ),
                _ => format!("exception: {}", str_of(binding, "reason")),
            };
            out.push_str(&format!("      {transport:<4} {text}\n"));
        }
    }
    let deferred = answer["deferred"].as_array().map_or(&[][..], Vec::as_slice);
    if !deferred.is_empty() {
        out.push_str(&format!(
            "\nDeferred operations ({}; a call answers unsupported):\n",
            deferred.len()
        ));
    }
    for d in deferred {
        out.push_str(&format!(
            "  {} {:<16} {}: {}\n",
            str_of(d, "capability"),
            str_of(d, "action"),
            str_of(d, "step"),
            str_of(d, "reason")
        ));
    }
    let sections = answer["deferredSections"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    if !sections.is_empty() {
        out.push_str(&format!(
            "\nDeferred sections ({}; not built, no page or command):\n",
            sections.len()
        ));
    }
    for section in sections {
        out.push_str(&format!(
            "  {:<22} {}: {} ({}; operations: {})\n",
            str_of(section, "id"),
            str_of(section, "step"),
            str_of(section, "title"),
            str_of(section, "reason"),
            list_of(&section["operations"], ", ")
        ));
    }
    let unsupported = answer["unsupported"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    if !unsupported.is_empty() {
        out.push_str(&format!(
            "\nUnsupported operations ({}; not planned, a call answers unsupported):\n",
            unsupported.len()
        ));
    }
    for u in unsupported {
        out.push_str(&format!(
            "  {} {:<16} {}\n",
            str_of(u, "capability"),
            str_of(u, "action"),
            str_of(u, "reason")
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_summary_names_every_capability_parity_and_deferred_operation() {
        let answer =
            capabilities::build(&Facts::defaults(Surface::Cli), &Filter::default()).unwrap();
        let text = summary_text(&answer);
        for row in answer["capabilities"].as_array().unwrap() {
            assert!(text.contains(str_of(row, "id")), "{}", str_of(row, "id"));
        }
        for op in answer["parity"].as_array().unwrap() {
            assert!(text.contains(&format!("  {}\n", str_of(op, "id"))));
        }
        for d in answer["deferred"].as_array().unwrap() {
            assert!(text.contains(str_of(d, "action")));
        }
        for u in answer["unsupported"].as_array().unwrap() {
            assert!(text.contains(str_of(u, "action")));
        }
        assert!(text.contains("ax capabilities (cli surface)"), "{text}");
    }

    /// P13 plan decision 3: the text names every deferred admin section with
    /// its step, as the JSON answer's `deferredSections` does.
    #[test]
    fn the_summary_names_every_deferred_section() {
        let answer =
            capabilities::build(&Facts::defaults(Surface::Cli), &Filter::default()).unwrap();
        let text = summary_text(&answer);
        let sections = answer["deferredSections"].as_array().unwrap();
        // models_and_approval, evaluation_comparison, scheduling,
        // learned_routing, benchmarks, learned_artifact_replication (P14)
        // (ax_capability::DEFERRED_SECTIONS).
        assert_eq!(sections.len(), 6);
        assert!(
            text.contains(&format!("Deferred sections ({};", sections.len())),
            "{text}"
        );
        for section in sections {
            let line = text
                .lines()
                .find(|line| line.trim_start().starts_with(str_of(section, "id")))
                .unwrap_or_else(|| panic!("{}: {text}", str_of(section, "id")));
            assert!(line.contains(str_of(section, "step")), "{line}");
            assert!(line.contains(str_of(section, "title")), "{line}");
        }
    }

    #[test]
    fn the_detail_shows_errors_mappings_and_actions() {
        let answer = capabilities::build(
            &Facts::defaults(Surface::Cli),
            &Filter {
                capability: Some("ax_learned_memory".into()),
                operation: None,
            },
        )
        .unwrap();
        let text = summary_text(&answer);
        assert!(text.contains("errors: unsupported"), "{text}");
        assert!(text.contains("ax learned-memory train"), "{text}");
        assert!(text.contains("exception: "), "{text}");
        assert!(text.contains("models_list"), "{text}");
    }

    #[test]
    fn an_unknown_capability_is_an_invalid_argument() {
        let error = answer(
            &Facts::defaults(Surface::Cli),
            &Filter {
                capability: Some("ax_nothing".into()),
                operation: None,
            },
        )
        .unwrap_err();
        assert!(error.contains("invalid capability `ax_nothing`"), "{error}");
        // Coded for the exit path: `invalid` (exit 9).
        assert!(
            error.starts_with(&crate::coded_error(ax_mcp::tools::ErrorCode::Invalid, "")),
            "{error:?}"
        );
    }
}
