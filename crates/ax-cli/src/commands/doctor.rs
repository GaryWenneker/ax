//! `ax doctor` — CLI-only health diagnostics.

use std::path::Path;

use ax_policy::config::Mode;
use ax_policy::instructions::managed::{
    self, Markers, StampState, AX_CLI_MARKERS, AX_MARKERS, INSTRUCTIONS_VERSION,
};
use ax_policy::instructions::reference::vendors::{self, SurfaceKind};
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

pub async fn run(
    mode: DoctorMode,
    path: Option<String>,
    json: bool,
    fix: bool,
) -> Result<(), String> {
    let root = resolve_project_root(path);
    let mut checks = Vec::new();
    if fix {
        for action in self_repair(&root).await {
            if !json {
                println!("fixed: {action}");
            }
        }
    }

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
        let transient_only = !integrity.findings.is_empty()
            && integrity
                .findings
                .iter()
                .all(|finding| ax_db::integrity::is_transient(&finding.code));
        if integrity.ok {
            checks.push(check(
                "database_integrity",
                "operational",
                "quick check passed".into(),
                None,
            ));
        } else if transient_only {
            // A write-ahead log with frames, or a server writing, is how a
            // database in use looks; it is not damage.
            checks.push(check(
                "database_integrity",
                "operational",
                "quick check passed; the write-ahead log is checkpointed when the servers are idle"
                    .into(),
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
            // A server that has exited is no longer reported.
            let _ = ax_db::builds::prune_exited(db.pool()).await;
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
                            Some(format!(
                                "Restart the MCP server in {}, or reload its window",
                                agent_name()
                            )),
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

    checks.push(last_turn_check(&root).await);
    checks.push(statusline_check());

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
            // P05-C01-A-F09: the same repair as every other instruction check.
            (!missing.is_empty()).then(|| "ax policy sync --fix".into()),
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

/// Claude Code's status line: `ax statusline` records Claude's plan limits.
/// Off by choice is fine; not set or another command is a hint, not a failure.
fn statusline_check() -> serde_json::Value {
    use ax_installer::statusline::{self, StatuslineState};
    let (Some(settings), Some(config)) = (
        statusline::claude_settings_path(),
        statusline::config_path(),
    ) else {
        return check("statusline", "skipped", "no home directory".into(), None);
    };
    let state = statusline::state(
        &settings,
        &config,
        &ax_installer::ax_command::current().path,
    );
    let detail = super::statusline::describe(&state);
    match state {
        StatuslineState::Ax { .. } => check("statusline", "operational", detail, None),
        StatuslineState::OptedOut { .. } => check("statusline", "skipped", detail, None),
        StatuslineState::Unreadable(_) => check("statusline", "degraded", detail, None),
        StatuslineState::NotSet | StatuslineState::Other(_) => check(
            "statusline",
            "restricted",
            detail,
            Some("ax statusline install".into()),
        ),
    }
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

/// The project's integrations as the seed reads them
/// (`ax_policy::config::integrations`, P05-R06-F09): the recorded ids,
/// trimmed, lower case and without duplicates (`None` when the project never
/// recorded a list, before P05), and the mode the seed acts on
/// (`ax_policy::ide_seed::project_mode`: the recorded one, else `cli-only`
/// for a CLI-only install from before the mode was recorded).
fn recorded_integrations(root: &Path) -> (Option<Vec<String>>, Mode) {
    let integrations = ax_policy::config::integrations(root);
    let mode = ax_policy::ide_seed::project_mode(root);
    if !integrations.recorded {
        return (None, mode);
    }
    let mut ides: Vec<String> = Vec::new();
    for id in integrations
        .ides
        .iter()
        .map(|id| id.trim().to_ascii_lowercase())
    {
        if !id.is_empty() && !ides.contains(&id) {
            ides.push(id);
        }
    }
    (Some(ides), mode)
}

/// How a row of the vendor table holds the ax text in `mode`.
fn surface_of(kind: SurfaceKind, mode: Mode) -> Surface {
    match kind {
        SurfaceKind::Block => Surface::Block(match mode {
            Mode::CliOnly => AX_CLI_MARKERS,
            Mode::Mcp => AX_MARKERS,
        }),
        SurfaceKind::File => Surface::File,
        SurfaceKind::Json => Surface::Json,
    }
}

/// Whether the `.clinerules` row at `rel` applies: the file row while
/// `.clinerules` is not a folder, the folder rows while it is one; every
/// other row applies.
fn cline_variant_applies(root: &Path, rel: &str) -> bool {
    let folder = root.join(".clinerules").is_dir();
    if rel == ".clinerules" {
        !folder
    } else if rel.starts_with(".clinerules/") {
        folder
    } else {
        true
    }
}

/// `rows` of the vendor table (`vendors::SURFACES`, the table the seed
/// writes from; P05-R06-F09) as doctor surfaces in `mode`, with the
/// `.clinerules` variant that matches the disk.
fn table_surfaces(
    root: &Path,
    rows: Vec<&'static vendors::VendorSurface>,
    mode: Mode,
) -> Vec<(&'static str, Surface)> {
    rows.into_iter()
        .filter(|row| cline_variant_applies(root, row.path))
        .map(|row| (row.path, surface_of(row.kind, mode)))
        .collect()
}

/// The surfaces every integration reads in `mode` (`AGENTS.md`, and the
/// shared CLI skill in cli-only mode).
fn baseline_surfaces(root: &Path, mode: Mode) -> Vec<(&'static str, Surface)> {
    let rows = vendors::SURFACES
        .iter()
        .filter(|row| row.mode == mode && row.baseline())
        .collect();
    table_surfaces(root, rows, mode)
}

/// The instruction surfaces ax writes for one integration in one mode,
/// besides the baseline (`vendors::surfaces_for`). Empty for an integration
/// that reads the baseline only (Codex, Zed, …).
fn surfaces(root: &Path, ide: &str, mode: Mode) -> Vec<(&'static str, Surface)> {
    let rows = vendors::surfaces_for(ide, mode)
        .into_iter()
        .filter(|row| !row.baseline())
        .collect();
    table_surfaces(root, rows, mode)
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
            // P05-R06-F07: advisory; ax keeps the text (removal is unchanged).
            return (
                "kept-newer",
                format!(
                    "claims a newer ax; review the text (instructions v{version}, this ax \
                     writes v{INSTRUCTIONS_VERSION})"
                ),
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

/// One doctor check for the surfaces of one integration. A surface that is
/// missing, stale or unreadable degrades it (`repair` fixes that); so does
/// one that claims a newer ax than this binary (P05-R06-F07): advisory, ax
/// keeps it as it is, and the user reviews the text.
fn integration_check(
    root: &Path,
    id: &str,
    name: &str,
    list: &[(&'static str, Surface)],
    verified: &[ax_policy::InstructionCheck],
    repair: &str,
) -> serde_json::Value {
    let mut fixable = false;
    let mut newer = false;
    let mut parts = Vec::new();
    let mut rows = Vec::new();
    for (rel, surface) in list {
        let (status, detail) = surface_status(root, rel, *surface, verified);
        fixable |= matches!(status, "missing" | "stale" | "no-ax-block" | "unreadable");
        newer |= status == "kept-newer";
        parts.push(format!("{rel} {status}"));
        rows.push(json!({ "path": rel, "status": status, "detail": detail }));
    }
    let repair = match (fixable, newer) {
        (false, false) => None,
        (true, false) => Some(repair.to_string()),
        (false, true) => Some(NEWER_REPAIR.to_string()),
        (true, true) => Some(format!("{repair}; {NEWER_REPAIR}")),
    };
    let mut value = check(
        id,
        if fixable || newer {
            "degraded"
        } else {
            "operational"
        },
        format!("{name}: {}", parts.join(", ")),
        repair,
    );
    value["surfaces"] = json!(rows);
    value
}

/// The advice for a surface a newer ax wrote (P05-R06-F07).
const NEWER_REPAIR: &str = "review the text a newer ax wrote: upgrade this ax (`ax upgrade`), \
     or replace it with this version's (`ax policy sync --fix --force-ide`)";

/// The IDE / instructions bootstrap check (P05.G): for each integration
/// recorded in `ax.json` (`agents.ides`, in the project's mode), whether its
/// instruction surfaces exist and are current, kept because the user edited
/// them or a newer ax wrote them, or outside the project; then the vendor
/// discovery limitation (decision 6). The surfaces come from the vendor
/// table the seed writes from, and the verdicts from the seed's own verify
/// in both modes (P05-R06-F09).
fn ide_bootstrap_checks(root: &Path) -> Vec<serde_json::Value> {
    let (ides, mode) = recorded_integrations(root);
    let verified = ax_policy::verify_ide_bootstrap(root);
    let repair = "ax policy sync --fix";
    let baseline = baseline_surfaces(root, mode);
    let mode_name = mode.as_str();
    let mut out = Vec::new();
    match ides {
        Some(ides) => {
            out.push(integration_check(
                root,
                "ide_bootstrap",
                &format!("baseline ({mode_name} mode, {} integration(s))", ides.len()),
                &baseline,
                &verified,
                repair,
            ));
            for ide in &ides {
                let list = surfaces(root, ide, mode);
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
            &format!(
                "no integrations recorded in ax.json (agents.ides); the project keeps the \
                 instruction surfaces it already has; baseline ({mode_name} mode)"
            ),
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

/// The agent this command runs under, for a repair text: Copilot in VS Code,
/// Cursor, Claude Code, or a generic name when it cannot be told.
fn agent_name() -> &'static str {
    match ax_usage::detect_cli_agent().as_deref() {
        Some("cursor") => "Cursor",
        Some("claude") => "Claude Code",
        Some("copilot") | Some("vscode") => "VS Code (Copilot)",
        Some("codex") => "Codex",
        _ if std::env::var_os("TERM_PROGRAM").is_some_and(|v| v == "vscode") => "VS Code (Copilot)",
        _ => "your editor or agent (Cursor, VS Code, Claude Code)",
    }
}

/// Days without a recorded turn after which hooks that are installed are
/// reported: a hook that fails silently shows up here.
const TURN_SILENCE_DAYS: i64 = 3;

/// Whether agent turns are still recorded while turn hooks are installed.
async fn last_turn_check(root: &std::path::Path) -> serde_json::Value {
    let home = ax_utils::paths::home_dir().unwrap_or_default();
    let hooked = std::fs::read_to_string(home.join(".claude").join("settings.json"))
        .is_ok_and(|t| t.contains("turn-hook start"))
        || home.join(".copilot").join("hooks").join("ax.json").exists()
        || std::fs::read_to_string(home.join(".cursor").join("hooks.json"))
            .is_ok_and(|t| t.contains("turn-hook"));
    if !hooked {
        return check(
            "turn_hooks",
            "operational",
            "no agent turn hooks are installed".into(),
            None,
        );
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64);
    // The project's log first, then the home fallback older hooks wrote to.
    let mut logs = super::turn_hook::hook_error_logs(root);
    if logs.is_empty() {
        logs.push(super::turn_hook::hook_error_log_path(Some(root)));
    }
    let errors = logs
        .iter()
        .map(|p| p.display().to_string())
        .collect::<Vec<_>>()
        .join(" and ");
    match ax_usage::last_turn_started(root).await {
        Some(at) if now - at < TURN_SILENCE_DAYS * 86_400_000 => check(
            "turn_hooks",
            "operational",
            format!("last turn recorded {} h ago", (now - at) / 3_600_000),
            None,
        ),
        None => check(
            "turn_hooks",
            "operational",
            "turn hooks are installed; this project has no recorded turn yet".into(),
            None,
        ),
        Some(at) => check(
            "turn_hooks",
            "degraded",
            format!(
                "turn hooks are installed, but no turn was recorded for {} days",
                (now - at) / 86_400_000
            ),
            Some(match super::turn_hook::last_hook_error(root) {
                Some(last) => format!(
                    "See {errors} for what the hooks could not record (latest: {last}), then run ax install for your agent"
                ),
                None => format!(
                    "See {errors} for what the hooks could not record, then run ax install for your agent"
                ),
            }),
        ),
    }
}

/// Session ids that hook tests leave behind (`copilot-hooktest`, …).
fn is_hook_test_session(id: &str) -> bool {
    id.contains("hooktest")
}

/// The repairs ax can make on its own, without stopping a server or touching
/// anything the user wrote. Run by `ax doctor --fix` and by `ax init --all`
/// (which the installers run), so an install leaves a project green. Returns
/// what was changed.
pub async fn self_repair(root: &std::path::Path) -> Vec<String> {
    let mut done = Vec::new();
    let project_db = root.join(".ax").join("ax.db");
    if project_db.is_file() {
        if let Ok(db) = ax_db::Database::open(&project_db).await {
            if let Ok(n) = ax_db::builds::prune_exited(db.pool()).await {
                if n > 0 {
                    done.push(format!(
                        "removed {n} MCP server record(s) of processes that have exited"
                    ));
                }
            }
            // Leaves the log alone while a server is writing.
            let _ = ax_db::checkpoint_truncate_nowait(db.pool()).await;
            db.close().await;
        }
    }
    if let Ok(sessions) = ax_usage::list_sessions(root, &ax_usage::SessionFilter::default()).await {
        for id in sessions
            .into_iter()
            .filter(|s| is_hook_test_session(&s.session_id) && s.stored_status == "completed")
            .map(|s| s.session_id)
        {
            if matches!(ax_usage::delete_session(root, &id).await, Ok(true)) {
                done.push(format!("deleted the hook test session {id}"));
            }
        }
    }
    if root.join(".ax").is_dir() {
        // The project belongs in the recent list the admin shows.
        let _ = ax_agent::config::touch_recent_project(root, true);
    }
    if let Ok(report) = ax_installer::targets::refresh_agent_hooks() {
        let mut paths: Vec<String> = report
            .files
            .into_iter()
            .filter(|f| {
                matches!(
                    f.action,
                    ax_installer::report::FileAction::Created
                        | ax_installer::report::FileAction::Updated
                )
            })
            .map(|f| f.path.display().to_string())
            .collect();
        paths.sort();
        paths.dedup();
        for path in paths {
            done.push(format!("agent hooks written again: {path}"));
        }
    }
    done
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
    fn recorded_integrations_read_the_typed_config() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(recorded_integrations(dir.path()), (None, Mode::Mcp));
        std::fs::write(
            dir.path().join("ax.json"),
            r#"{"agents":{"ides":["Claude"," cursor","","claude"],"mode":"cli-only"}}"#,
        )
        .unwrap();
        assert_eq!(
            recorded_integrations(dir.path()),
            (
                Some(vec!["claude".to_string(), "cursor".to_string()]),
                Mode::CliOnly
            )
        );
    }

    /// P05-R06-F09: doctor's surfaces are the vendor table's rows, the
    /// `.clinerules` variant following the disk.
    #[test]
    fn the_surfaces_come_from_the_vendor_table() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for mode in [Mode::Mcp, Mode::CliOnly] {
            for ide in ax_policy::config::KNOWN_INTEGRATIONS {
                let expected: Vec<&str> = vendors::surfaces_for(ide, mode)
                    .into_iter()
                    .filter(|row| !row.baseline() && !row.path.starts_with(".clinerules/"))
                    .map(|row| row.path)
                    .collect();
                let got: Vec<&str> = surfaces(root, ide, mode).iter().map(|s| s.0).collect();
                assert_eq!(got, expected, "{ide} in {mode:?}");
            }
        }
        let cli_baseline: Vec<&str> = baseline_surfaces(root, Mode::CliOnly)
            .iter()
            .map(|s| s.0)
            .collect();
        assert_eq!(
            cli_baseline,
            vec!["AGENTS.md", ".agents/skills/ax-cli/SKILL.md"]
        );
        assert!(surfaces(root, "antigravity", Mode::Mcp).is_empty());
        std::fs::create_dir(root.join(".clinerules")).unwrap();
        let cline: Vec<&str> = surfaces(root, "cline", Mode::CliOnly)
            .iter()
            .map(|s| s.0)
            .collect();
        assert_eq!(cline, vec![".clinerules/ax-cli.md"]);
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
        // P05-R06-F07: advisory, so the check is degraded and says why.
        assert_eq!(baseline["status"], "degraded", "{baseline}");
        let row = baseline["surfaces"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["path"] == "AGENTS.md")
            .unwrap();
        assert!(row["detail"]
            .as_str()
            .unwrap()
            .contains("claims a newer ax; review the text"));
        assert!(baseline["repair"]
            .as_str()
            .unwrap()
            .contains("review the text"));
    }

    /// P05-R06-F06/F09: in cli-only mode doctor checks the CLI-only surfaces
    /// with the seed's verify, and `ax policy sync --fix` is the repair.
    #[test]
    fn a_cli_only_project_is_checked_against_its_cli_surfaces() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(
            root.join("ax.json"),
            r#"{"agents":{"ides":["claude"],"mode":"cli-only"}}"#,
        )
        .unwrap();
        let checks = ide_bootstrap_checks(root);
        let baseline = find(&checks, "ide_bootstrap");
        assert!(baseline["detail"]
            .as_str()
            .unwrap()
            .contains("cli-only mode"));
        assert_eq!(surface(baseline, "AGENTS.md"), "missing");
        assert_eq!(
            surface(baseline, ".agents/skills/ax-cli/SKILL.md"),
            "missing"
        );
        let claude = find(&checks, "ide_bootstrap.claude");
        assert_eq!(surface(claude, ".claude/rules/ax-cli.md"), "missing");
        assert_eq!(claude["status"], "degraded");
        assert_eq!(claude["repair"], "ax policy sync --fix");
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
