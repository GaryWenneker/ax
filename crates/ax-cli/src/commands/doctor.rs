//! `ax doctor` — CLI-only health diagnostics.

use std::path::Path;

use ax_policy::instructions::managed::{
    self, Markers, StampState, AX_CLI_MARKERS, AX_MARKERS, INSTRUCTIONS_VERSION,
};
use serde_json::json;

use crate::commands::resolve_project_root;

/// The limitation `ax doctor` states for every project (P05 decision 6).
pub const VENDOR_LIMITATION: &str = "vendor discovery is documented, not verified by ax";

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum DoctorMode {
    /// Host and policy checks for a CLI-only setup
    Cli,
    /// Every check, including the MCP wiring
    All,
}

pub async fn run(mode: DoctorMode, path: Option<String>, json: bool) -> Result<(), String> {
    let root = resolve_project_root(path);
    let mut checks = Vec::new();

    checks.push(check(
        "cli_version",
        "operational",
        format!("ax {}", env!("CARGO_PKG_VERSION")),
        None,
    ));

    let ax_dir = root.join(".ax");
    if ax_dir.is_dir() {
        checks.push(check(
            "project_init",
            "operational",
            format!(".ax present at {}", ax_dir.display()),
            None,
        ));
    } else {
        checks.push(check(
            "project_init",
            "misconfigured",
            ".ax missing — run ax init".into(),
            Some("ax init".into()),
        ));
    }

    match ax_core::Ax::open(&root).await {
        Ok(ax) => {
            checks.push(check("database", "operational", "ax.db open".into(), None));
            match ax.get_stats().await {
                Ok(stats) => checks.push(check(
                    "index",
                    "operational",
                    format!("nodes={} files={}", stats.node_count, stats.file_count),
                    None,
                )),
                Err(e) => checks.push(check(
                    "index",
                    "degraded",
                    e.to_string(),
                    Some("ax sync".into()),
                )),
            }
            match ax.policy_status().await {
                Ok(s) => checks.push(check(
                    "policy_engine",
                    if s.indexed { "operational" } else { "degraded" },
                    format!("rules={} skills={} mode={}", s.rules, s.skills, s.mode),
                    if s.indexed {
                        None
                    } else {
                        Some("ax policy index".into())
                    },
                )),
                Err(e) => checks.push(check(
                    "policy_engine",
                    "degraded",
                    e.to_string(),
                    Some("ax policy index".into()),
                )),
            }
        }
        Err(e) => {
            checks.push(check(
                "database",
                "misconfigured",
                e.to_string(),
                Some("ax init".into()),
            ));
        }
    }

    let project_db = root.join(".ax").join("ax.db");
    if project_db.is_file() {
        let (_, model) = ax_memory::embed::embed_labeled("ax");
        let integrity = ax_db::integrity::check_database(
            &project_db,
            &ax_db::integrity::CheckOptions {
                quick: true,
                embedding_model: Some(model.to_string()),
            },
        )
        .await;
        if integrity.ok {
            checks.push(check(
                "database_integrity",
                "operational",
                "quick check passed".into(),
                None,
            ));
        } else {
            let detail = integrity
                .findings
                .iter()
                .map(|finding| finding.code.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            checks.push(check(
                "database_integrity",
                "degraded",
                detail,
                Some("ax db repair".into()),
            ));
        }
        if let Ok(db) = ax_db::Database::open(&project_db).await {
            let mine = ax_db::builds::current_build_stamp(env!("CARGO_PKG_VERSION"));
            match ax_db::builds::mcp_stamps(db.pool()).await {
                Ok(rows) => {
                    let lines = ax_db::builds::stale_mcp_lines(&mine, &rows);
                    if lines.is_empty() {
                        checks.push(check(
                            "mcp_builds",
                            "operational",
                            "no older MCP build is registered".into(),
                            None,
                        ));
                    } else {
                        checks.push(check(
                            "mcp_builds",
                            "degraded",
                            lines.join(" "),
                            Some("Restart the MCP server in Cursor".into()),
                        ));
                    }
                }
                Err(error) => checks.push(check(
                    "mcp_builds",
                    "degraded",
                    format!("could not read registered builds: {error}"),
                    None,
                )),
            }
            db.close().await;
        }
    }

    match ax_usage::load_cache_status(None).await.context_error {
        None => checks.push(check(
            "usage_db",
            "operational",
            "usage.db readable".into(),
            None,
        )),
        Some(err) => checks.push(check("usage_db", "degraded", err, None)),
    }

    // Activity write probe (idempotent).
    match ax_usage::record_activity(
        &root,
        ax_usage::ActivityRecord {
            idempotency_key: format!("doctor.probe:{}", ax_usage::project_scope(&root)),
            source: Some(ax_usage::ActivitySource::Cli),
            operation: "doctor.probe".into(),
            status: Some(ax_usage::ActivityStatus::Success),
            summary: "doctor activity probe".into(),
            ..ax_usage::ActivityRecord::default()
        },
    )
    .await
    {
        Ok(_) => checks.push(check(
            "activity",
            "operational",
            "activity write ok".into(),
            None,
        )),
        Err(e) => checks.push(check("activity", "degraded", e, None)),
    }

    // Incomplete turns across sessions under .ax/cli-turns
    let turns_root = root.join(".ax").join("cli-turns");
    let mut incomplete = 0usize;
    if turns_root.is_dir() {
        if let Ok(sessions) = std::fs::read_dir(&turns_root) {
            for session in sessions.flatten() {
                if let Some(name) = session.file_name().to_str() {
                    if let Ok(status) = ax_usage::turn_status(&root, name, None) {
                        incomplete += status
                            .get("open")
                            .and_then(|v| v.as_array())
                            .map(|a| a.len())
                            .unwrap_or(0);
                    }
                }
            }
        }
    }
    checks.push(check(
        "incomplete_turns",
        if incomplete == 0 {
            "operational"
        } else {
            "degraded"
        },
        format!("{incomplete} open turn(s)"),
        if incomplete == 0 {
            None
        } else {
            Some("ax turn status --session <id>".into())
        },
    ));

    if matches!(mode, DoctorMode::Cli | DoctorMode::All) {
        checks.push(check(
            "cli_only_constraints",
            "operational",
            "no MCP transport, plugin, daemon, or network listener required for CLI workflow"
                .into(),
            None,
        ));
        let missing = ax_installer::cli_only::verify_cli_only(&root);
        checks.push(check(
            "cli_memory_procedure",
            if missing.is_empty() {
                "operational"
            } else {
                "degraded"
            },
            if missing.is_empty() {
                "every CLI-only instruction file teaches the memory procedure".into()
            } else {
                missing
                    .iter()
                    .map(|(rel, issue)| format!("{rel}: {issue}"))
                    .collect::<Vec<_>>()
                    .join("; ")
            },
            (!missing.is_empty()).then(|| "ax install --mode cli-only".into()),
        ));
        // Detect if something is listening is out of scope; we only assert CLI path independence.
        checks.push(check(
            "restricted_mode",
            "operational",
            "CLI commands use in-process shared engine + local SQLite only".into(),
            None,
        ));
    }

    checks.extend(ide_bootstrap_checks(&root));

    let worst = checks
        .iter()
        .map(|c| c["status"].as_str().unwrap_or("operational"))
        .max_by_key(|s| match *s {
            "misconfigured" => 3,
            "unsupported" => 3,
            "degraded" => 2,
            "restricted" => 1,
            _ => 0,
        })
        .unwrap_or("operational");

    let report = json!({
        "mode": match mode {
            DoctorMode::Cli => "cli",
            DoctorMode::All => "all",
        },
        "project": root.display().to_string(),
        "overall": worst,
        "checks": checks,
    });

    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?
        );
    } else {
        println!("ax doctor ({})", report["mode"]);
        println!("overall: {worst}");
        for c in &checks {
            println!(
                "- [{}] {}: {}",
                c["status"].as_str().unwrap_or("?"),
                c["id"].as_str().unwrap_or("?"),
                c["detail"].as_str().unwrap_or("")
            );
            if let Some(fix) = c.get("repair").and_then(|v| v.as_str()) {
                println!("    repair: {fix}");
            }
        }
    }
    Ok(())
}

fn check(id: &str, status: &str, detail: String, repair: Option<String>) -> serde_json::Value {
    json!({
        "id": id,
        "status": status,
        "detail": detail,
        "repair": repair,
    })
}

/// How an instruction surface holds the ax text.
#[derive(Debug, Clone, Copy)]
enum Surface {
    /// A marked ax block in a file the user shares with ax.
    Block(Markers),
    /// A whole Markdown file ax owns (stamped once whole files carry stamps).
    File,
    /// A whole JSON file ax owns (never stamped).
    Json,
}

/// `agents.ides` and `agents.mode` read straight from the project `ax.json`
/// (the raw keys; no typed config API). The list is `None` when the project
/// never recorded one (created before P05); the flag is whether the mode is
/// `cli-only`.
fn recorded_integrations(root: &Path) -> (Option<Vec<String>>, bool) {
    let value: Option<serde_json::Value> =
        std::fs::read_to_string(ax_policy::config::config_path(root))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok());
    let agents = value.as_ref().and_then(|v| v.get("agents"));
    let ides: Option<Vec<String>> = agents
        .and_then(|a| a.get("ides"))
        .and_then(|v| v.as_array())
        .map(|list| {
            list.iter()
                .filter_map(|v| v.as_str())
                .map(|id| id.trim().to_ascii_lowercase())
                .filter(|id| !id.is_empty())
                .collect()
        });
    let cli_only = agents
        .and_then(|a| a.get("mode"))
        .and_then(|v| v.as_str())
        .is_some_and(|mode| mode.trim().eq_ignore_ascii_case("cli-only"));
    (ides, cli_only)
}

/// The instruction surfaces ax writes for one integration in one mode,
/// besides the `AGENTS.md` baseline. Empty for an integration that reads
/// `AGENTS.md` only (Codex, Zed, …).
fn surfaces(ide: &str, cli_only: bool) -> Vec<(&'static str, Surface)> {
    let block = Surface::Block(if cli_only { AX_CLI_MARKERS } else { AX_MARKERS });
    match (ide, cli_only) {
        ("claude", false) => vec![
            (".claude/CLAUDE.md", block),
            (".claude/rules/ax.md", Surface::File),
        ],
        ("claude", true) => vec![
            (".claude/CLAUDE.md", block),
            (".claude/rules/ax-cli.md", Surface::File),
        ],
        ("cursor", false) => vec![
            (".cursor/rules/ax.mdc", Surface::File),
            (".cursor/rules/mcp-callmcp-shape.mdc", Surface::File),
        ],
        ("cursor", true) => vec![(".cursor/rules/ax-cli.mdc", Surface::File)],
        ("continue", false) => vec![
            (".continue/rules/ax.md", Surface::File),
            (".continue/mcpServers/ax.json", Surface::Json),
        ],
        ("continue", true) => vec![(".continue/rules/ax-cli.md", Surface::File)],
        ("vscode" | "copilot", false) => vec![(".github/copilot-instructions.md", block)],
        ("vscode" | "copilot", true) => vec![
            (".github/copilot-instructions.md", block),
            (".github/skills/ax-cli/SKILL.md", Surface::File),
        ],
        ("windsurf", _) => vec![(".windsurfrules", block)],
        ("gemini", _) => vec![("GEMINI.md", block)],
        ("cline" | "antigravity", _) => vec![(".clinerules", block)],
        _ => Vec::new(),
    }
}

/// The state of one surface and a short detail: `outside` (kept, ax never
/// writes there), `folder`, `missing`, `removed` (deleted on purpose),
/// `unreadable`, `no-ax-block`, `kept-modified`, `kept-newer`, `current`,
/// `stale` (failing the current check), or `present` (unmodified; no
/// currency check in this mode).
fn surface_status(
    root: &Path,
    rel: &str,
    surface: Surface,
    verified: &[ax_policy::InstructionCheck],
) -> (&'static str, String) {
    let path = root.join(rel);
    if let Some(reason) = managed::outside_reason(root, &path) {
        return ("outside", reason);
    }
    let verdict = verified.iter().find(|check| check.label == rel);
    if path.is_dir() {
        return (
            "folder",
            "a folder of the user's own rule files; ax does not write it".into(),
        );
    }
    let content = match std::fs::read_to_string(&path) {
        Ok(content) => content,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return match verdict {
                Some(check) if check.ok => (
                    "removed",
                    "removed on purpose; ax does not re-create it".into(),
                ),
                _ => ("missing", "not there".into()),
            };
        }
        Err(e) => return ("unreadable", e.to_string()),
    };
    let stamp = match surface {
        Surface::Block(markers) => match managed::block_stamp_state(&content, &markers) {
            Some(stamp) => stamp,
            None => return ("no-ax-block", "the file has no ax block".into()),
        },
        Surface::File => managed::file_stamp_state(&content),
        Surface::Json => StampState::Unstamped,
    };
    match &stamp {
        StampState::Modified { version } => {
            return (
                "kept-modified",
                format!("edited after ax wrote it (v{version}); kept until a forced refresh"),
            );
        }
        StampState::Unmodified { version } if *version > INSTRUCTIONS_VERSION => {
            return (
                "kept-newer",
                format!("written by a newer ax (instructions v{version}); kept"),
            );
        }
        _ => {}
    }
    match verdict {
        Some(check) if check.ok => ("current", "matches this ax".into()),
        Some(check) => ("stale", check.issues.join("; ")),
        None if stamp == StampState::Unstamped => ("present", "present, no stamp".into()),
        None => ("present", "present, unmodified".into()),
    }
}

/// One doctor check for the surfaces of one integration.
fn integration_check(
    root: &Path,
    id: &str,
    name: &str,
    list: &[(&'static str, Surface)],
    verified: &[ax_policy::InstructionCheck],
    repair: &str,
) -> serde_json::Value {
    let mut degraded = false;
    let mut parts = Vec::new();
    let mut rows = Vec::new();
    for (rel, surface) in list {
        let (status, detail) = surface_status(root, rel, *surface, verified);
        degraded |= matches!(status, "missing" | "stale" | "no-ax-block" | "unreadable");
        parts.push(format!("{rel} {status}"));
        rows.push(json!({ "path": rel, "status": status, "detail": detail }));
    }
    let mut value = check(
        id,
        if degraded { "degraded" } else { "operational" },
        format!("{name}: {}", parts.join(", ")),
        degraded.then(|| repair.to_string()),
    );
    value["surfaces"] = json!(rows);
    value
}

/// The IDE / instructions bootstrap check (P05.G): for each integration
/// recorded in `ax.json` (`agents.ides`, in `agents.mode`), whether its
/// instruction surfaces exist and are current, kept because the user edited
/// them or a newer ax wrote them, or outside the project; then the vendor
/// discovery limitation (decision 6).
fn ide_bootstrap_checks(root: &Path) -> Vec<serde_json::Value> {
    let (ides, cli_only) = recorded_integrations(root);
    let verified: Vec<ax_policy::InstructionCheck> = if cli_only {
        ax_installer::cli_only::verify_cli_only(root)
            .into_iter()
            .map(|(rel, issue)| ax_policy::InstructionCheck {
                path: root.join(&rel),
                label: rel,
                ok: false,
                issues: vec![issue],
                optional: false,
            })
            .collect()
    } else {
        ax_policy::verify_ide_bootstrap(root)
    };
    let (mode, repair, markers) = if cli_only {
        ("cli-only", "ax install --mode cli-only", AX_CLI_MARKERS)
    } else {
        ("mcp", "ax policy sync --fix", AX_MARKERS)
    };
    let baseline = [("AGENTS.md", Surface::Block(markers))];
    let mut out = Vec::new();
    match ides {
        Some(ides) => {
            out.push(integration_check(
                root,
                "ide_bootstrap",
                &format!("baseline ({mode} mode, {} integration(s))", ides.len()),
                &baseline,
                &verified,
                repair,
            ));
            for ide in &ides {
                let list = surfaces(ide, cli_only);
                let id = format!("ide_bootstrap.{ide}");
                if list.is_empty() {
                    out.push(check(
                        &id,
                        "operational",
                        format!("{ide}: reads AGENTS.md (see the baseline)"),
                        None,
                    ));
                } else {
                    out.push(integration_check(root, &id, ide, &list, &verified, repair));
                }
            }
        }
        None => out.push(integration_check(
            root,
            "ide_bootstrap",
            "no integrations recorded in ax.json (agents.ides); the project keeps the \
             instruction surfaces it already has; baseline",
            &baseline,
            &verified,
            repair,
        )),
    }
    out.push(check(
        "vendor_discovery",
        "operational",
        format!(
            "limitation: {VENDOR_LIMITATION}. ax checks that its instruction files are \
             written, inside the project, valid and refreshable; that a vendor's agent loads \
             them is taken from that vendor's documentation"
        ),
        None,
    ));
    out
}

/// `ax doctor --capabilities`: what this machine can actually do, split into the
/// transport (MCP), the executable agents run, and the features exercised through
/// the CLI. Read-only and fast: no index, sync, repair or activity write.
///
/// `mode` is `full` while every feature works through the CLI, also when no MCP
/// client is configured or the daemon is down: MCP is a transport, not a feature.
/// It is `degraded` only when a feature check fails or agents cannot find `ax`.
pub async fn run_capabilities(path: Option<String>, json: bool) -> Result<(), String> {
    let root = resolve_project_root(path);
    let transport = transport_report(&root).await;
    let executable = executable_report();
    let features = feature_checks(&root).await;

    let failed: Vec<String> = features
        .iter()
        .filter(|f| f["ok"] != serde_json::Value::Bool(true))
        .filter_map(|f| f["id"].as_str().map(str::to_string))
        .collect();
    let executable_ok = executable["resolvable"] == serde_json::Value::Bool(true);
    let degraded = !failed.is_empty() || !executable_ok;
    let mode = if degraded { "degraded" } else { "full" };
    let agent_mode = if degraded {
        "DEGRADED"
    } else if transport["daemon"]["reachable"] == serde_json::Value::Bool(true) {
        "MCP"
    } else {
        "CLI"
    };

    let report = json!({
        "project": root.display().to_string(),
        "mode": mode,
        "agent_mode": agent_mode,
        "failed": failed,
        "transport": transport,
        "executable": executable,
        "features": features,
    });

    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?
        );
        return Ok(());
    }

    println!("ax doctor --capabilities");
    println!("project: {}", root.display());
    println!(
        "mode: {mode} (agents state Mode: {agent_mode}; an unreachable MCP server alone is Mode: CLI, not DEGRADED)"
    );
    println!("transport");
    let configured: Vec<&str> = report["transport"]["mcp_configured"]
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str()).collect())
        .unwrap_or_default();
    println!(
        "  - MCP configured for: {}",
        if configured.is_empty() {
            "no agent (CLI-only is fully supported)".to_string()
        } else {
            configured.join(", ")
        }
    );
    println!(
        "  - MCP daemon: {}",
        report["transport"]["daemon"]["detail"]
            .as_str()
            .unwrap_or("unknown")
    );
    println!("executable");
    let exe = &report["executable"];
    println!(
        "  - agents run: {} ({})",
        exe["path"].as_str().unwrap_or("?"),
        exe["source"].as_str().unwrap_or("?")
    );
    println!(
        "  - on PATH: {}",
        if exe["on_path"] == serde_json::Value::Bool(true) {
            exe["path_hit"].as_str().unwrap_or("yes").to_string()
        } else {
            "no".to_string()
        }
    );
    println!(
        "  - this binary: {}",
        exe["running"].as_str().unwrap_or("unknown")
    );
    if let Some(note) = exe["note"].as_str() {
        println!("  - note: {note}");
    }
    if let Some(hint) = exe["path_hint"].as_str() {
        println!("  - add to PATH: {hint}");
    }
    println!("features");
    for f in &features {
        println!(
            "  - [{}] {}: {}",
            if f["ok"] == serde_json::Value::Bool(true) {
                "ok"
            } else {
                "fail"
            },
            f["id"].as_str().unwrap_or("?"),
            f["detail"].as_str().unwrap_or("")
        );
        if let Some(fix) = f.get("repair").and_then(|v| v.as_str()) {
            println!("    repair: {fix}");
        }
    }
    Ok(())
}

async fn transport_report(root: &std::path::Path) -> serde_json::Value {
    let configured: Vec<String> = ax_installer::targets::mcp_config_status(root)
        .into_iter()
        .filter(|s| s.configured)
        .map(|s| s.id)
        .collect();
    let daemon = match ax_mcp::daemon::read_daemon_info(root) {
        None => json!({
            "running": false,
            "reachable": false,
            "detail": "not running (an MCP client starts it on demand)",
        }),
        Some(info) => {
            let alive = ax_mcp::daemon_lock::is_pid_alive(info.pid);
            let reachable = alive
                && tokio::time::timeout(
                    std::time::Duration::from_secs(2),
                    ax_mcp::daemon::connect_any(root),
                )
                .await
                .ok()
                .flatten()
                .is_some();
            let detail = match (alive, reachable) {
                (true, true) => format!("pid {} (ax {}) reachable", info.pid, info.version),
                (true, false) => format!(
                    "pid {} (ax {}) running but not answering; run ax daemon restart",
                    info.pid, info.version
                ),
                (false, _) => {
                    "stale daemon.json; not running (an MCP client starts it on demand)".to_string()
                }
            };
            json!({
                "running": alive,
                "reachable": reachable,
                "pid": info.pid,
                "version": info.version,
                "detail": detail,
            })
        }
    };
    json!({
        "mcp_configured": configured,
        "daemon": daemon,
    })
}

fn executable_report() -> serde_json::Value {
    use ax_installer::ax_command::AxCommandSource;
    let cmd = ax_installer::ax_command::current();
    let resolvable = cmd.source != AxCommandSource::Bare || cmd.on_path;
    let hint = if cmd.on_path {
        None
    } else {
        std::path::Path::new(&cmd.path)
            .parent()
            .filter(|dir| dir.is_absolute())
            .map(path_hint)
    };
    let note = cmd.note();
    json!({
        "path": cmd.path,
        "source": cmd.source,
        "on_path": cmd.on_path,
        "path_hit": cmd.path_hit,
        "running": cmd.running,
        "override_env": ax_installer::ax_command::OVERRIDE_ENV,
        "override_ignored": cmd.override_ignored,
        "resolvable": resolvable,
        "note": note,
        "path_hint": hint,
    })
}

/// The command that puts `dir` on the user's PATH for new terminals.
fn path_hint(dir: &std::path::Path) -> String {
    let dir = dir.display();
    if cfg!(windows) {
        format!(
            "[Environment]::SetEnvironmentVariable('Path', [Environment]::GetEnvironmentVariable('Path', 'User') + ';{dir}', 'User')"
        )
    } else {
        format!("export PATH=\"{dir}:$PATH\"  (add it to your shell profile)")
    }
}

async fn feature_checks(root: &std::path::Path) -> Vec<serde_json::Value> {
    let mut out = Vec::new();
    let feature = |id: &str, ok: bool, detail: String, repair: Option<&str>| json!({ "id": id, "ok": ok, "detail": detail, "repair": repair });

    if !root.join(".ax").is_dir() {
        for id in ["index_query", "memory_store", "policy"] {
            out.push(feature(
                id,
                false,
                "project not initialized".into(),
                Some("ax init"),
            ));
        }
    } else {
        match ax_core::Ax::open(root).await {
            Err(e) => {
                for id in ["index_query", "memory_store", "policy"] {
                    out.push(feature(
                        id,
                        false,
                        format!("database: {e}"),
                        Some("ax db check"),
                    ));
                }
            }
            Ok(ax) => {
                let query = ax
                    .search_nodes(
                        "main",
                        &ax_types::SearchOptions {
                            limit: Some(1),
                            ..Default::default()
                        },
                    )
                    .await;
                out.push(match (ax.get_stats().await, query) {
                    (Ok(stats), Ok(_)) if stats.node_count > 0 => feature(
                        "index_query",
                        true,
                        format!(
                            "graph query ran (nodes={} files={})",
                            stats.node_count, stats.file_count
                        ),
                        None,
                    ),
                    (Ok(_), Ok(_)) => feature(
                        "index_query",
                        false,
                        "the index is empty".into(),
                        Some("ax index"),
                    ),
                    (Err(e), _) | (_, Err(e)) => {
                        feature("index_query", false, e.to_string(), Some("ax sync"))
                    }
                });
                out.push(match ax_memory::store::list(ax.db_pool(), 1, 0).await {
                    Ok((_, total)) => {
                        feature("memory_store", true, format!("{total} memories"), None)
                    }
                    Err(e) => feature("memory_store", false, e.to_string(), Some("ax db check")),
                });
                out.push(match ax.policy_status().await {
                    Ok(s) if s.indexed => feature(
                        "policy",
                        true,
                        format!("rules={} skills={} mode={}", s.rules, s.skills, s.mode),
                        None,
                    ),
                    Ok(_) => feature(
                        "policy",
                        false,
                        "policy is not indexed".into(),
                        Some("ax policy index"),
                    ),
                    Err(e) => feature("policy", false, e.to_string(), Some("ax policy index")),
                });
            }
        }
    }

    out.push(
        match ax_usage::list_sessions(root, &ax_usage::SessionFilter::default()).await {
            Ok(sessions) => feature(
                "sessions_registry",
                true,
                format!("{} registered session(s)", sessions.len()),
                None,
            ),
            Err(e) => feature("sessions_registry", false, e, Some("ax db check")),
        },
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find<'a>(checks: &'a [serde_json::Value], id: &str) -> &'a serde_json::Value {
        checks
            .iter()
            .find(|c| c["id"] == id)
            .unwrap_or_else(|| panic!("no {id} in {checks:?}"))
    }

    fn surface<'a>(check: &'a serde_json::Value, path: &str) -> &'a str {
        check["surfaces"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["path"] == path)
            .and_then(|s| s["status"].as_str())
            .unwrap_or_else(|| panic!("no {path} in {check}"))
    }

    #[test]
    fn recorded_integrations_reads_the_raw_keys() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(recorded_integrations(dir.path()), (None, false));
        std::fs::write(
            dir.path().join("ax.json"),
            r#"{"agents":{"ides":["Claude"," cursor",""],"mode":"cli-only"}}"#,
        )
        .unwrap();
        assert_eq!(
            recorded_integrations(dir.path()),
            (Some(vec!["claude".to_string(), "cursor".to_string()]), true)
        );
    }

    #[test]
    fn the_ide_check_reports_each_integration_and_the_limitation() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join(".ax")).unwrap();
        std::fs::write(
            root.join("ax.json"),
            r#"{"agents":{"ides":["claude","cursor","codex"]}}"#,
        )
        .unwrap();
        ax_policy::seed_ide_agent_workflow(root).unwrap();
        let claude_md = root.join(".claude").join("CLAUDE.md");
        let seeded = std::fs::read_to_string(&claude_md).unwrap();
        std::fs::write(
            &claude_md,
            seeded.replacen("<!-- AX_END -->", "Our own line.\n<!-- AX_END -->", 1),
        )
        .unwrap();
        std::fs::remove_file(root.join(".cursor").join("rules").join("ax.mdc")).unwrap();

        let checks = ide_bootstrap_checks(root);
        let baseline = find(&checks, "ide_bootstrap");
        assert_eq!(surface(baseline, "AGENTS.md"), "current", "{baseline}");
        let claude = find(&checks, "ide_bootstrap.claude");
        assert_eq!(surface(claude, ".claude/CLAUDE.md"), "kept-modified");
        assert_eq!(surface(claude, ".claude/rules/ax.md"), "current");
        assert_eq!(claude["status"], "operational");
        let cursor = find(&checks, "ide_bootstrap.cursor");
        assert_eq!(surface(cursor, ".cursor/rules/ax.mdc"), "missing");
        assert_eq!(cursor["status"], "degraded");
        assert_eq!(cursor["repair"], "ax policy sync --fix");
        assert!(find(&checks, "ide_bootstrap.codex")["detail"]
            .as_str()
            .unwrap()
            .contains("AGENTS.md"));
        let limitation = find(&checks, "vendor_discovery");
        assert!(limitation["detail"]
            .as_str()
            .unwrap()
            .contains("vendor discovery is documented, not verified by ax"));
    }

    #[test]
    fn a_block_from_a_newer_ax_is_reported_as_kept_newer() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        ax_policy::seed_ide_agent_workflow(root).unwrap();
        let agents = root.join("AGENTS.md");
        let seeded = std::fs::read_to_string(&agents).unwrap();
        let newer = seeded.replacen(
            &format!("<!-- ax:instructions v={INSTRUCTIONS_VERSION} sha="),
            &format!("<!-- ax:instructions v={} sha=", INSTRUCTIONS_VERSION + 1),
            1,
        );
        assert_ne!(newer, seeded);
        std::fs::write(&agents, newer).unwrap();
        let checks = ide_bootstrap_checks(root);
        let baseline = find(&checks, "ide_bootstrap");
        assert_eq!(surface(baseline, "AGENTS.md"), "kept-newer", "{baseline}");
        assert!(baseline["detail"]
            .as_str()
            .unwrap()
            .contains("no integrations recorded"));
    }

    #[cfg(unix)]
    #[test]
    fn a_surface_outside_the_project_is_reported_as_kept() {
        let dir = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(root.join("ax.json"), r#"{"agents":{"ides":["claude"]}}"#).unwrap();
        std::os::unix::fs::symlink(elsewhere.path(), root.join(".claude")).unwrap();
        let checks = ide_bootstrap_checks(root);
        let claude = find(&checks, "ide_bootstrap.claude");
        assert_eq!(surface(claude, ".claude/CLAUDE.md"), "outside");
        assert_eq!(surface(claude, ".claude/rules/ax.md"), "outside");
        assert_eq!(claude["status"], "operational");
    }
}
