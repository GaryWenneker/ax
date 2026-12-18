//! `ax doctor` — CLI-only health diagnostics.

use serde_json::json;

use crate::commands::resolve_project_root;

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
    checks.push(chat_import_check().await);
    checks.push(chat_coverage_check().await);
    checks.push(statusline_check());
    if let Some(home) = ax_utils::paths::home_dir() {
        checks.extend(copilot_host_checks(&home, &root));
        checks.extend(host_policy_checks(&home, &root));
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

/// Days without any chat import after which doctor reports it.
const IMPORT_SILENCE_DAYS: i64 = 2;

/// When the agents' chats were last imported (per vendor) and when the
/// automatic import last ran. Read from the import ledger; imports nothing.
async fn chat_import_check() -> serde_json::Value {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64);
    match ax_usage::chat_sources::import_runs().await {
        Some(runs) => chat_import_status(&runs, now),
        None => check(
            "chat_import",
            "skipped",
            "no home folder or usage store to read the import ledger from".into(),
            None,
        ),
    }
}

fn chat_import_status(runs: &ax_usage::chat_sources::ImportRuns, now: i64) -> serde_json::Value {
    use ax_usage::chat_sources::ago;
    let detected: Vec<_> = runs.vendors.iter().filter(|v| v.detected).collect();
    if detected.is_empty() {
        return check(
            "chat_import",
            "skipped",
            "no agent chats on this machine to import".into(),
            None,
        );
    }
    let per_vendor = detected
        .iter()
        .map(|v| match v.last_import_ms {
            Some(at) => format!("{} {}", v.label, ago(at, now)),
            None => format!("{} never", v.label),
        })
        .collect::<Vec<_>>()
        .join(", ");
    let auto = match runs.auto_last_ms {
        Some(at) => format!("last ran {}", ago(at, now)),
        None => "has not run yet".into(),
    };
    let detail = format!(
        "last import: {per_vendor}; automatic import (on history reads, at most every {} min) {auto}",
        runs.auto_every_ms / 60_000
    );
    let stale = runs
        .latest_ms()
        .is_none_or(|at| now - at > IMPORT_SILENCE_DAYS * 86_400_000);
    if stale {
        check(
            "chat_import",
            "degraded",
            detail,
            Some("ax history import --vendor all".into()),
        )
    } else {
        check("chat_import", "operational", detail, None)
    }
}

/// How far the chat import reached, per vendor: chats in History, parked under
/// Unassigned (F-039). Many parked chats degrade the check. When the import
/// last ran is the separate `chat_import` check.
async fn chat_coverage_check() -> serde_json::Value {
    let Ok(report) = ax_mcp::tools::history_coverage().await else {
        return check(
            "chat_coverage",
            "skipped",
            "usage.db not readable".into(),
            None,
        );
    };
    let detail = report["text"]
        .as_str()
        .unwrap_or_default()
        .replace('\n', "; ");
    if report["warning"].is_string() {
        check(
            "chat_coverage",
            "degraded",
            detail,
            Some("ax history unassigned; ax history assign <id> --project <folder>; or ax history default-project <folder>".into()),
        )
    } else {
        check("chat_coverage", "operational", detail, None)
    }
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

/// GitHub Copilot host checks (T-008): run only when `~/.copilot` exists.
/// Each names the command that repairs it.
fn copilot_host_checks(home: &std::path::Path, root: &std::path::Path) -> Vec<serde_json::Value> {
    if !ax_policy::host_export::copilot_detected(home) {
        return Vec::new();
    }
    let copilot = ax_policy::host_export::copilot_home(home);
    let install = Some("ax install --target vscode".to_string());
    let mut out = Vec::new();
    let mcp = copilot.join("mcp-config.json");
    let has_mcp = std::fs::read_to_string(&mcp)
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .is_some_and(|v| v["mcpServers"].get("ax").is_some());
    out.push(if has_mcp {
        check(
            "copilot_mcp",
            "operational",
            format!("{} names ax", mcp.display()),
            None,
        )
    } else {
        check(
            "copilot_mcp",
            "degraded",
            format!(
                "{} does not name ax: the Copilot CLI and the Agents window have no ax tools",
                mcp.display()
            ),
            install.clone(),
        )
    });
    let hooks = copilot.join("hooks").join("ax.json");
    out.push(if hooks.is_file() {
        check(
            "copilot_hooks",
            "operational",
            format!("{} is there", hooks.display()),
            None,
        )
    } else {
        check(
            "copilot_hooks",
            "degraded",
            format!(
                "{} is missing: Copilot CLI turns are not recorded",
                hooks.display()
            ),
            install.clone(),
        )
    });
    let instructions = copilot.join("instructions").join("ax.instructions.md");
    out.push(if instructions.is_file() {
        check(
            "copilot_instructions",
            "operational",
            format!("{} is there", instructions.display()),
            None,
        )
    } else {
        check(
            "copilot_instructions",
            "degraded",
            format!(
                "{} is missing: Copilot is not told that policy and memory live in ax",
                instructions.display()
            ),
            install,
        )
    });
    let rule = home
        .join(".ax")
        .join("global_policy")
        .join("rules")
        .join("ax-only-memory.mdc");
    out.push(if rule.is_file() {
        check(
            "ax_only_memory",
            "operational",
            "the ax-only-memory rule is on".into(),
            None,
        )
    } else {
        check(
            "ax_only_memory",
            "degraded",
            "the ax-only-memory rule is off: Copilot may keep memories in its own store".into(),
            Some("ax rules enable ax-only-memory --machine".into()),
        )
    });
    if root.join(".ax").is_dir() {
        let dirs = ax_memory::host_memory::vscode_memory_dirs(home);
        if !dirs.is_empty() {
            match ax_memory::host_memory::import_vscode_memories(root, home, Some(dirs), true) {
                Ok(report) if report.added > 0 => out.push(check(
                    "vscode_memory",
                    "degraded",
                    format!(
                        "{} VS Code Copilot memories are not in ax yet",
                        report.added
                    ),
                    Some("ax intel import-host --from vscode-copilot".into()),
                )),
                Ok(_) => out.push(check(
                    "vscode_memory",
                    "operational",
                    "every VS Code Copilot memory is proposed in ax".into(),
                    None,
                )),
                Err(e) => out.push(check("vscode_memory", "degraded", e, None)),
            }
        }
    }
    out
}

/// Skills and agents in host folders that ax did not generate (T-011, T-015):
/// they are outside ax, or a hand-written copy shadows an ax item.
fn host_policy_checks(home: &std::path::Path, root: &std::path::Path) -> Vec<serde_json::Value> {
    let root = root.join(".ax").is_dir().then_some(root);
    let items = ax_policy::host_report(home, root);
    if items.is_empty() {
        return vec![check(
            "host_policy",
            "operational",
            "no hand-written skills or agents in IDE folders".into(),
            None,
        )];
    }
    let shadows: Vec<String> = items
        .iter()
        .filter(|i| i.in_ax.is_some())
        .map(|i| {
            format!(
                "{} ({}, shadows {})",
                i.path,
                i.kind.as_str(),
                i.in_ax.as_deref().unwrap_or("")
            )
        })
        .collect();
    let outside: Vec<String> = items
        .iter()
        .filter(|i| i.in_ax.is_none())
        .map(|i| format!("{} ({})", i.path, i.kind.as_str()))
        .collect();
    let mut out = Vec::new();
    if !outside.is_empty() {
        let user = items.iter().any(|i| i.in_ax.is_none() && i.level == "user");
        let host = items
            .iter()
            .find(|i| i.in_ax.is_none())
            .map(|i| i.host.clone())
            .unwrap_or_else(|| "copilot".into());
        out.push(check(
            "host_policy",
            "degraded",
            format!(
                "{} skill(s) or agent(s) live only in an IDE folder: {}",
                outside.len(),
                outside.join(", ")
            ),
            Some(format!(
                "ax policy import --from-host {host}{}",
                if user { " --user" } else { "" }
            )),
        ));
    }
    if !shadows.is_empty() {
        out.push(check(
            "host_policy_shadows",
            "degraded",
            format!("hand-written IDE copies shadow ax items: {}", shadows.join(", ")),
            Some("compare each with the ax copy, then remove the IDE file or import it (ax policy import --from-host <host> --dry-run)".into()),
        ));
    }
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
        // ax.json may hold only the read guard when the user records turns
        // with a hook of their own.
        || std::fs::read_to_string(home.join(".copilot").join("hooks").join("ax.json"))
            .is_ok_and(|t| t.contains("turn-hook"))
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
            // No tombstone: hook tests reuse their session id.
            if matches!(ax_usage::remove_session_rows(root, &id).await, Ok(true)) {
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
    use ax_usage::chat_sources::{ImportRuns, VendorImportRun};

    fn runs(claude: Option<i64>, auto: Option<i64>) -> ImportRuns {
        ImportRuns {
            vendors: vec![
                VendorImportRun {
                    vendor: "claude".into(),
                    label: "Claude Code".into(),
                    detected: true,
                    last_import_ms: claude,
                },
                VendorImportRun {
                    vendor: "codex".into(),
                    label: "Codex".into(),
                    detected: false,
                    last_import_ms: None,
                },
            ],
            auto_last_ms: auto,
            auto_every_ms: 5 * 60_000,
        }
    }

    #[test]
    fn chat_import_check_names_the_last_import_per_vendor() {
        let now = 10 * 86_400_000;
        let c = chat_import_status(&runs(Some(now - 12 * 60_000), Some(now - 60_000)), now);
        assert_eq!(c["status"], "operational", "{c}");
        let detail = c["detail"].as_str().unwrap();
        assert!(detail.contains("Claude Code 12 min ago"), "{detail}");
        assert!(
            detail.contains("at most every 5 min) last ran 1 min ago"),
            "{detail}"
        );
        assert!(!detail.contains("Codex"), "{detail}");
    }

    #[test]
    fn chat_import_check_flags_a_stale_or_missing_import() {
        let now = 10 * 86_400_000;
        let never = chat_import_status(&runs(None, None), now);
        assert_eq!(never["status"], "degraded", "{never}");
        assert_eq!(never["repair"], "ax history import --vendor all");
        let old = chat_import_status(&runs(Some(now - 3 * 86_400_000), None), now);
        assert_eq!(old["status"], "degraded", "{old}");
        let mut none = runs(None, None);
        none.vendors.iter_mut().for_each(|v| v.detected = false);
        assert_eq!(chat_import_status(&none, now)["status"], "skipped");
    }
}
