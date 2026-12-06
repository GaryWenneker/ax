use ax_installer::ax_command::{AxCommand, AxCommandSource};
use ax_offline::{LoadedTransports, Transport};

use crate::commands::resolve_project_root;
use crate::ui::{dim, info_line, kv_line, ok_line, warn_line, SpinnerGuard};

pub async fn run(path: Option<String>, json: bool) -> Result<(), String> {
    let root = resolve_project_root(path);
    ax_usage::log_cli(Some(&root), "cmd=status start");
    let _spinner = SpinnerGuard::new("Loading index stats...", json);
    let ax = match ax_core::Ax::open(&root).await {
        Ok(ax) => ax,
        Err(e) => {
            ax_usage::log_cli(Some(&root), "cmd=status fail stage=open");
            return Err(e.to_string());
        }
    };
    let stats = ax.get_stats().await.map_err(|e| e.to_string())?;
    let last = ax.get_last_indexed_at().await.map_err(|e| e.to_string())?;
    let pending = ax.get_pending_files().await;
    drop(_spinner);
    ax_usage::log_cli(
        Some(&root),
        format!(
            "cmd=status ok nodes={} pending={}",
            stats.node_count,
            pending.len()
        ),
    );
    let incident = ax_core::database_incident_value(&root);
    let notice = ax_core::database_incident_notice(&root);
    let transports = ax_offline::config::load_transports(&root);
    let cli = ax_installer::ax_command::current();
    if json {
        let (pending, pending_total) = ax_core::stats_format::listed_pending(&pending);
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "stats": stats,
                "lastIndexedAt": last,
                "pendingFiles": pending,
                "pendingFilesTotal": pending_total,
                "integrity": incident,
                "transports": transports_json(&transports, &cli),
            }))
            .unwrap_or_default()
        );
    } else {
        let mut text = ax_core::stats_format::format_status_text(&stats, last, &pending);
        if let Some(note) = notice {
            text.push_str(&note);
        }
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&transports_text(&transports, &cli));
        print_colored_status(&text);
    }
    Ok(())
}

fn transport_names(list: &[Transport]) -> Vec<&'static str> {
    list.iter().map(|t| t.as_str()).collect()
}

/// Where the `ax` executable of the CLI transport comes from.
fn cli_source(source: AxCommandSource) -> &'static str {
    match source {
        AxCommandSource::Override => "AX_BIN",
        AxCommandSource::Path => "PATH",
        AxCommandSource::Running => "this binary, not on PATH",
        AxCommandSource::InstallLocation => "install location, not on PATH",
        AxCommandSource::Bare => "not found; agents run ax by name",
    }
}

/// The transports section of `ax status --json` (OD-15): the effective
/// order, the forbidden transports, whether a configuration changed the
/// defaults, the files that set it, what was noticed reading them, and the
/// `ax` executable the CLI transport runs.
fn transports_json(loaded: &LoadedTransports, cli: &AxCommand) -> serde_json::Value {
    let order = ax_mcp::tools::effective_transport_order(&loaded.config);
    serde_json::json!({
        "order": transport_names(&order),
        "forbidden": transport_names(&loaded.config.forbidden()),
        "configured": ax_mcp::tools::transports_notice(&loaded.config).is_some(),
        "sources": loaded
            .sources
            .iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>(),
        "warnings": loaded.warnings,
        "cli": { "path": cli.path, "source": cli.source },
    })
}

/// The transports section of `ax status`, as status text lines.
fn transports_text(loaded: &LoadedTransports, cli: &AxCommand) -> String {
    let config = &loaded.config;
    let order = ax_mcp::tools::effective_transport_order(config);
    let configured = ax_mcp::tools::transports_notice(config).is_some();
    let mut out = String::from("\n## Transports\n");
    out.push_str(&format!(
        "Order: {}{}\n",
        ax_mcp::tools::transport_list(&order, " > "),
        if configured { "" } else { " (default)" }
    ));
    out.push_str(&format!(
        "Forbidden: {}\n",
        ax_mcp::tools::transport_list(&config.forbidden(), ", ")
    ));
    if !loaded.sources.is_empty() {
        let files: Vec<String> = loaded
            .sources
            .iter()
            .map(|p| p.display().to_string())
            .collect();
        out.push_str(&format!("Set in: {}\n", files.join(", ")));
    }
    out.push_str(&format!(
        "CLI executable: {} ({}){}\n",
        cli.path,
        cli_source(cli.source),
        if config.allows(Transport::Cli) {
            ""
        } else {
            ", forbidden"
        }
    ));
    for warning in &loaded.warnings {
        out.push_str(&format!("### transports: {warning}\n"));
    }
    out
}

fn print_colored_status(text: &str) {
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("## ") {
            println!("{}", info_line(rest));
        } else if let Some(rest) = line.strip_prefix("### ") {
            println!("{}", warn_line(rest));
        } else if let Some(rest) = line.strip_prefix("- ") {
            println!("  {}", dim(rest));
        } else if line.contains("up to date") {
            println!("{}", ok_line(line));
        } else if let Some((label, value)) = line.split_once(':') {
            if !label.contains(' ') || label.split(' ').count() <= 4 {
                println!("{}", kv_line(label, value.trim()));
                continue;
            }
            println!("{line}");
        } else if line.is_empty() {
            println!();
        } else {
            println!("{line}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ax_offline::{Permissions, TransportConfig};

    fn cli(source: AxCommandSource) -> AxCommand {
        AxCommand {
            path: "/opt/ax/bin/ax".into(),
            running: None,
            on_path: source == AxCommandSource::Path,
            source,
            path_hit: None,
            override_ignored: None,
        }
    }

    fn loaded(config: TransportConfig) -> LoadedTransports {
        LoadedTransports {
            config,
            warnings: Vec::new(),
            sources: Vec::new(),
        }
    }

    #[test]
    fn the_defaults_are_shown_as_the_default_order() {
        let defaults = loaded(TransportConfig::default());
        let text = transports_text(&defaults, &cli(AxCommandSource::Path));
        assert!(text.contains("## Transports\n"), "{text}");
        assert!(
            text.contains("Order: mcp > cli > rest > offline (default)\n"),
            "{text}"
        );
        assert!(text.contains("Forbidden: none\n"), "{text}");
        assert!(
            text.contains("CLI executable: /opt/ax/bin/ax (PATH)\n"),
            "{text}"
        );
        assert!(!text.contains("Set in:"), "{text}");
        let json = transports_json(&defaults, &cli(AxCommandSource::Path));
        assert_eq!(
            json["order"],
            serde_json::json!(["mcp", "cli", "rest", "offline"])
        );
        assert_eq!(json["forbidden"], serde_json::json!([]));
        assert_eq!(json["configured"], false);
        assert_eq!(json["cli"]["path"], "/opt/ax/bin/ax");
        assert_eq!(json["cli"]["source"], "path");
    }

    #[test]
    fn a_restriction_names_the_order_the_forbidden_and_the_files() {
        let mut restricted = loaded(TransportConfig {
            order: vec![Transport::Mcp, Transport::Rest],
            permissions: Permissions {
                cli: false,
                spool: false,
                ..Permissions::default()
            },
        });
        restricted.sources = vec![std::path::PathBuf::from("/work/ax.json")];
        restricted.warnings = vec!["/work/ax.json: unknown transports key `grpc`".into()];
        let text = transports_text(&restricted, &cli(AxCommandSource::Bare));
        assert!(text.contains("Order: mcp > rest\n"), "{text}");
        assert!(text.contains("Forbidden: cli, offline\n"), "{text}");
        assert!(text.contains("Set in: /work/ax.json\n"), "{text}");
        assert!(
            text.contains(
                "CLI executable: /opt/ax/bin/ax (not found; agents run ax by name), forbidden\n"
            ),
            "{text}"
        );
        assert!(
            text.contains("### transports: /work/ax.json: unknown transports key `grpc`\n"),
            "{text}"
        );
        let json = transports_json(&restricted, &cli(AxCommandSource::Bare));
        assert_eq!(json["order"], serde_json::json!(["mcp", "rest"]));
        assert_eq!(json["forbidden"], serde_json::json!(["cli", "offline"]));
        assert_eq!(json["configured"], true);
        assert_eq!(json["sources"], serde_json::json!(["/work/ax.json"]));
        assert_eq!(json["cli"]["source"], "bare");
    }
}
