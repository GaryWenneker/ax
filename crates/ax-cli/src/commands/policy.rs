use ax_policy::{GuardOp, ImportMode, MatchInput, PolicyStorage};

use crate::ui::Paint;

use crate::commands::resolve_project_root;
use crate::ui::{dim, info_line, ok_line, warn_line};

pub async fn run_index(path: Option<String>, force: bool) -> Result<(), String> {
    let root = resolve_project_root(path);
    let trace = ax_usage::ToolTrace::begin(
        Some(&root),
        "ax_policy_index",
        &serde_json::json!({ "force": force }),
    );
    ax_usage::log_policy(
        Some(&root),
        format!("index start force={}", if force { "1" } else { "0" }),
    );
    let ax = match ax_core::Ax::open(&root).await {
        Ok(ax) => ax,
        Err(e) => {
            let msg = e.to_string();
            ax_usage::log_policy(Some(&root), "index fail");
            trace.finish_err(&msg);
            return Err(msg);
        }
    };
    let storage = ax_policy::load_policy_config(&root).storage;
    let result = match ax.index_policy(force).await {
        Ok(r) => r,
        Err(e) => {
            let msg = e.to_string();
            ax_usage::log_policy(Some(&root), "index fail");
            trace.finish_err(&msg);
            return Err(msg);
        }
    };
    ax_usage::log_policy(
        Some(&root),
        format!(
            "index ok rules={} skills={}",
            result.rules_indexed, result.skills_indexed
        ),
    );
    let agents = match ax_policy::index_agents(ax.db_pool(), &root, force).await {
        Ok(a) => a,
        Err(msg) => {
            ax_usage::log_policy(Some(&root), "index fail");
            trace.finish_err(&msg);
            return Err(msg);
        }
    };
    let agent_count = agents.agents_indexed;
    trace.finish_ok(&format!(
        "{} rules, {} skills, {agent_count} agents",
        result.rules_indexed, result.skills_indexed
    ));
    match storage {
        ax_policy::PolicyStorage::Database if !force => {
            println!(
                "Database mode: {} rules, {} skills, {agent_count} agents in ax.db (use --force to import from .ax/policy/ files)",
                result.rules_indexed, result.skills_indexed
            );
            if result.rules_indexed == 0 && ax_policy::policy_exists_filesystem(&root) {
                eprintln!(
                    "Hint: .ax/policy/ files exist but DB is empty — run `ax policy import` or `ax policy index --force`"
                );
            }
        }
        ax_policy::PolicyStorage::Database if force => {
            println!(
                "Imported {} rules, {} skills, {agent_count} agents from .ax/policy/ into database (merge)",
                result.rules_indexed, result.skills_indexed
            );
        }
        _ => {
            println!(
                "Indexed {} rules, {} skills, {agent_count} agents",
                result.rules_indexed, result.skills_indexed
            );
        }
    }
    for skip in result.skipped.iter().chain(&agents.skipped) {
        eprintln!(
            "Skipped {} ({}): {}",
            skip.path,
            skip.outcome(),
            skip.reason
        );
    }
    Ok(())
}

pub async fn run_import(path: Option<String>) -> Result<(), String> {
    let root = resolve_project_root(path);
    ax_usage::log_policy(Some(&root), "import start");
    let ax = ax_core::Ax::open(&root).await.map_err(|e| e.to_string())?;
    let result =
        match ax_policy::import_policy_from_files(ax.db_pool(), &root, ImportMode::Merge).await {
            Ok(r) => r,
            Err(e) => {
                ax_usage::log_policy(Some(&root), "import fail");
                return Err(e.to_string());
            }
        };
    ax_usage::log_policy(
        Some(&root),
        format!(
            "import ok rules={} skills={}",
            result.rules_indexed, result.skills_indexed
        ),
    );
    println!(
        "Imported {} rules, {} skills from .ax/policy/ (merge — DB-only rows kept)",
        result.rules_indexed, result.skills_indexed
    );
    Ok(())
}

pub use super::policy_pull::run_pull;

pub async fn run_export(path: Option<String>, out: String) -> Result<(), String> {
    let root = resolve_project_root(path);
    let ax = ax_core::Ax::open(&root).await.map_err(|e| e.to_string())?;
    let out_path = if std::path::Path::new(&out).is_absolute() {
        std::path::PathBuf::from(out)
    } else {
        root.join(out)
    };
    let result = ax_policy::export_policy_to_files(ax.db_pool(), &root, &out_path)
        .await
        .map_err(|e| e.to_string())?;
    println!(
        "Exported {} rules, {} skills to {}",
        result.rules_exported, result.skills_exported, result.output_dir
    );
    Ok(())
}

pub async fn run_match(
    path: Option<String>,
    prompt: String,
    files: Vec<String>,
    json: bool,
    full: bool,
) -> Result<(), String> {
    let root = resolve_project_root(path);
    let trace = ax_usage::ToolTrace::begin(
        Some(&root),
        "ax_rules",
        &serde_json::json!({
            "prompt": prompt,
            "files": files,
        }),
    );
    ax_usage::log_policy(
        Some(&root),
        format!("match start prompt_len={}", prompt.chars().count()),
    );
    let ax = match ax_core::Ax::open(&root).await {
        Ok(ax) => ax,
        Err(e) => {
            let msg = e.to_string();
            ax_usage::log_policy(Some(&root), "match fail");
            trace.finish_err(&msg);
            return Err(msg);
        }
    };
    let input = MatchInput {
        prompt,
        cwd: root.clone(),
        open_files: files.iter().map(std::path::PathBuf::from).collect(),
        changed_files: vec![],
    };
    let result = match ax.match_policy(input).await {
        Ok(r) => r,
        Err(e) => {
            let msg = e.to_string();
            ax_usage::log_policy(Some(&root), "match fail");
            trace.finish_err(&msg);
            return Err(msg);
        }
    };
    ax_usage::log_policy(
        Some(&root),
        format!(
            "match ok rules={} skills={}",
            result.rules.len(),
            result.skills.len()
        ),
    );
    trace.finish_ok(&format!(
        "{} rules, {} skills",
        result.rules.len(),
        result.skills.len()
    ));
    if json {
        let mut value = serde_json::to_value(&result).map_err(|e| e.to_string())?;
        if !full {
            strip_match_bodies(&mut value);
        }
        println!(
            "{}",
            serde_json::to_string_pretty(&value).unwrap_or_default()
        );
    } else {
        if result.rules.is_empty() && result.skills.is_empty() {
            println!("No rules or skills matched.");
        } else {
            print!("{}", result.inject);
        }
    }
    Ok(())
}

/// Bodies already travel once in `inject`; the lists keep ids, levels and reasons.
fn strip_match_bodies(value: &mut serde_json::Value) {
    for list in ["rules", "skills"] {
        if let Some(items) = value.get_mut(list).and_then(|v| v.as_array_mut()) {
            for item in items {
                if let Some(obj) = item.as_object_mut() {
                    obj.remove("body");
                }
            }
        }
    }
}

pub async fn run_dedup(path: Option<String>, dry_run: bool, json: bool) -> Result<(), String> {
    let root = resolve_project_root(path);
    let ax = ax_core::Ax::open(&root).await.map_err(|e| e.to_string())?;
    let report = ax_core::policy_dedup::run_default(Some((ax.db_pool(), &root)), dry_run).await;
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&report).unwrap_or_default()
        );
    } else if report.skipped.is_none() && report.error.is_none() && report.actions.is_empty() {
        println!("policy dedup: nothing to clean");
    } else {
        let prefix = if dry_run { "would: " } else { "" };
        for line in report.lines().iter().filter(|l| !l.starts_with("error: ")) {
            println!("{prefix}{line}");
        }
    }
    match report.error {
        Some(error) => Err(format!("policy dedup: {error}")),
        None => Ok(()),
    }
}

/// One line for the installer about a background dedup run, or `None` when
/// there is nothing to say. A dry run only reports; `ax policy dedup` applies.
pub(crate) fn dedup_note(report: &ax_core::policy_dedup::DedupReport) -> Option<String> {
    if let Some(e) = &report.error {
        return Some(format!(
            "Note: policy dedup check stopped: {e} (run `ax policy dedup` to clean up)"
        ));
    }
    let n = report.actions.len();
    if n == 0 {
        return None;
    }
    Some(if report.dry_run {
        format!("Found {n} duplicate policy row(s) in ~/.ax/global.db; run `ax policy dedup` to remove them")
    } else {
        format!("Cleaned {n} duplicate policy row(s) in ~/.ax/global.db")
    })
}

/// Report (dry run) duplicate global rows and shadowed mirrors from sync code.
/// Background runs never change policy; `ax policy dedup` applies the cleanup.
pub(crate) fn dedup_global_blocking() -> Result<ax_core::policy_dedup::DedupReport, String> {
    std::thread::spawn(|| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())
            .map(|rt| rt.block_on(ax_core::policy_dedup::run_default(None, true)))
    })
    .join()
    .map_err(|_| "policy dedup thread panicked".to_string())?
}

pub async fn run_rules(path: Option<String>, json: bool) -> Result<(), String> {
    let root = resolve_project_root(path);
    let ax = ax_core::Ax::open(&root).await.map_err(|e| e.to_string())?;
    let rules = ax_policy::list_rules(ax.db_pool())
        .await
        .map_err(|e| e.to_string())?;
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&rules).unwrap_or_default()
        );
    } else {
        for r in rules {
            println!("{} [{}] priority={}", r.id, r.level, r.priority);
        }
    }
    Ok(())
}

/// `ax policy agents`: the agent definitions of the project, and the files in
/// the IDE folder that Ax does not manage.
pub async fn run_agents(path: Option<String>, json: bool) -> Result<(), String> {
    let root = resolve_project_root(path);
    let ax = ax_core::Ax::open(&root).await.map_err(|e| e.to_string())?;
    let ax_policy::AgentList {
        agents,
        unmanaged,
        found,
        problems,
    } = ax_policy::list_agents(ax.db_pool(), &root).await?;
    if json {
        let rows: Vec<serde_json::Value> = agents
            .iter()
            .map(|agent| {
                let fm = &agent.frontmatter;
                serde_json::json!({
                    "name": fm.name,
                    "description": fm.description,
                    "model": fm.model,
                    "tools": fm.tools,
                    "maxTurns": fm.max_turns,
                    "enabled": fm.enabled,
                    "status": fm.status,
                    "scope": fm.scope,
                    "export": ax_policy::agent_export_state(&root, agent),
                })
            })
            .collect();
        println!(
            "{}",
            serde_json::to_string_pretty(
                &serde_json::json!({ "agents": rows, "unmanaged": unmanaged, "found": found, "problems": problems })
            )
            .unwrap_or_default()
        );
        return Ok(());
    }
    for agent in &agents {
        let fm = &agent.frontmatter;
        let export = ax_policy::agent_export_state(&root, agent);
        let state = if fm.enabled { "" } else { " [disabled]" };
        let ide = match export.state {
            "written" => " [in .claude/agents]",
            "conflict" => " [conflict in .claude/agents]",
            _ => "",
        };
        println!(
            "{}{state}{ide} — {}",
            fm.name,
            fm.description.lines().next().unwrap_or("")
        );
    }
    // A file `found` says more about is not named twice.
    for file in unmanaged
        .iter()
        .filter(|file| !found.iter().any(|f| f.path == file.path))
    {
        println!("not managed: {}", file.path);
    }
    for file in &found {
        match file.state {
            "new" => println!("found: {} (import as {})", file.path, file.name),
            _ => println!(
                "found: {} ({})",
                file.path,
                file.reason.as_deref().unwrap_or(file.state)
            ),
        }
    }
    if found.iter().any(|file| file.state != "unreadable") {
        println!(
            "Import a found file in ax-admin (Agents, Import agents) or with ax tool ax_policy_manage --args '{{\"action\":\"import\",\"kind\":\"agent\",\"source\":\"<source>\",\"path\":\"<path>\"}}'; ax policy agents --json gives each source."
        );
    }
    for problem in &problems {
        eprintln!("not used: {} ({})", problem.path, problem.reason);
    }
    Ok(())
}

pub async fn run_skills(path: Option<String>, json: bool) -> Result<(), String> {
    let root = resolve_project_root(path);
    let trace = ax_usage::ToolTrace::begin(
        Some(&root),
        "ax_skill",
        &serde_json::json!({ "action": "list" }),
    );
    ax_usage::log_policy(Some(&root), "skills list start");
    let ax = match ax_core::Ax::open(&root).await {
        Ok(ax) => ax,
        Err(e) => {
            ax_usage::log_policy(Some(&root), "skills list fail");
            trace.finish_err(&e.to_string());
            return Err(e.to_string());
        }
    };
    let skills = match ax.list_policy_skills().await {
        Ok(s) => s,
        Err(e) => {
            ax_usage::log_policy(Some(&root), "skills list fail");
            trace.finish_err(&e.to_string());
            return Err(e.to_string());
        }
    };
    ax_usage::log_policy(
        Some(&root),
        format!("skills list ok count={}", skills.len()),
    );
    let summary = format!("{} skills", skills.len());
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&skills).unwrap_or_default()
        );
    } else {
        for s in &skills {
            println!("{} — {}", s.name, s.description);
        }
    }
    trace.finish_ok(&summary);
    Ok(())
}

pub async fn run_skill(path: Option<String>, name: String) -> Result<(), String> {
    let root = resolve_project_root(path);
    let trace = ax_usage::ToolTrace::begin(
        Some(&root),
        "ax_skill",
        &serde_json::json!({ "name": name }),
    );
    ax_usage::log_policy(Some(&root), format!("skill get name={name}"));
    let ax = match ax_core::Ax::open(&root).await {
        Ok(ax) => ax,
        Err(e) => {
            ax_usage::log_policy(Some(&root), "skill get fail");
            trace.finish_err(&e.to_string());
            return Err(e.to_string());
        }
    };
    let skill = match ax.get_policy_skill(&name).await {
        Ok(Some(s)) => s,
        Ok(None) => {
            if let Some(body) = ax_policy::seeding::core_skill_notice(&name) {
                trace.finish_ok(body);
                print!("{body}");
                return Ok(());
            }
            let err = format!("skill not found: {name}");
            ax_usage::log_policy(Some(&root), "skill get fail");
            trace.finish_err(&err);
            return Err(err);
        }
        Err(e) => {
            ax_usage::log_policy(Some(&root), "skill get fail");
            trace.finish_err(&e.to_string());
            return Err(e.to_string());
        }
    };
    ax_usage::log_policy(Some(&root), format!("skill get ok name={name}"));
    let body = format!("{}\n\n{}", skill.description, skill.body);
    println!("{body}");
    trace.finish_ok(&body);
    Ok(())
}

pub async fn run_guard(
    path: Option<String>,
    file_path: String,
    delete: bool,
    json: bool,
) -> Result<(), String> {
    let root = resolve_project_root(path);
    let operation = if delete { "delete" } else { "write" };
    let trace = ax_usage::ToolTrace::begin(
        Some(&root),
        "ax_guard",
        &serde_json::json!({
            "path": file_path,
            "operation": operation,
        }),
    );
    ax_usage::log_policy(
        Some(&root),
        format!(
            "guard start op={} path_len={}",
            operation,
            file_path.chars().count()
        ),
    );
    let ax = match ax_core::Ax::open(&root).await {
        Ok(ax) => ax,
        Err(e) => {
            let msg = e.to_string();
            ax_usage::log_policy(Some(&root), "guard fail");
            trace.finish_err(&msg);
            return Err(msg);
        }
    };
    if let Err(e) = ax.ensure_policy_ready().await {
        let msg = e.to_string();
        ax_usage::log_policy(Some(&root), "guard fail");
        trace.finish_err(&msg);
        return Err(msg);
    }
    let target = root.join(&file_path);
    let content = std::fs::read(&target).ok();
    let op = if delete {
        GuardOp::Delete
    } else {
        GuardOp::Write
    };
    let result = match ax.guard_operation(&target, op, content.as_deref()).await {
        Ok(r) => r,
        Err(e) => {
            let msg = e.to_string();
            ax_usage::log_policy(Some(&root), "guard fail");
            trace.finish_err(&msg);
            return Err(msg);
        }
    };
    ax_usage::log_policy(
        Some(&root),
        format!(
            "guard ok allowed={} violations={}",
            if result.allowed { "1" } else { "0" },
            result.violations.len()
        ),
    );
    trace.finish_ok(&format!(
        "allowed={} violations={}",
        result.allowed,
        result.violations.len()
    ));
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&result).unwrap_or_default()
        );
    } else if result.allowed {
        println!("allowed");
    } else {
        for v in &result.violations {
            eprintln!("{}: {}", v.rule_id, v.message);
        }
    }
    // The exit status does not depend on the output format.
    if !result.allowed {
        super::exit_with_status(1);
    }
    Ok(())
}

/// The policy and IDE halves of `ax policy sync`. `force` overwrites drifted
/// `.agents` templates and forces every IDE file; `force_ide` (with `fix`)
/// replaces only the ax blocks in IDE instruction files, so customised
/// `.agents` templates stay as they are (P03-R05-F09).
fn sync_policy_and_ide(
    root: &std::path::Path,
    fix: bool,
    force: bool,
    force_ide: bool,
) -> Result<(ax_policy::SyncResult, ax_policy::SyncResult), String> {
    let ax_dir = root.join(".ax");
    let policy =
        ax_policy::sync_instructions_with_force(&ax_dir, fix, force).map_err(|e| e.to_string())?;
    // P05-R06-F06: in a cli-only project the fix writes or refreshes the
    // CLI-only surfaces first, so the verify below (which checks them in
    // that mode) sees the result. Nothing happens in MCP mode.
    let cli = if fix {
        crate::installer::reseed_cli_only(root, force)?
    } else {
        crate::installer::CliReseed::default()
    };
    let mut ide = if fix && force_ide && !force {
        ax_policy::sync_ide_bootstrap_forcing_blocks(root)
    } else {
        ax_policy::sync_ide_bootstrap_with_force(root, fix, force)
    }
    .map_err(|e| e.to_string())?;
    for rel in cli.created.into_iter().chain(cli.updated) {
        if !ide.fixed.contains(&rel) {
            ide.fixed.push(rel);
        }
    }
    ide.kept.extend(cli.kept);
    // Lines for the user, on stderr so `--json` stays one document.
    for note in &cli.notes {
        eprintln!("ax: {note}");
    }
    // P05-C01-A-F06: once, when the Cline rules follow `antigravity`.
    if let Some(notice) = ax_policy::ide_seed::cline_migration_notice(root) {
        eprintln!("ax: {notice}");
    }
    Ok((policy, ide))
}

/// The failing IDE checks whose file ax leaves alone because it lies
/// outside the project (a link, or a linked folder, that leads elsewhere,
/// or a link chain ax cannot follow safely), with the reason. Such a file
/// is kept, not a failure (P03-C03-A-F04): the seed never writes it, so a
/// fix could never make the check pass.
fn kept_outside(root: &std::path::Path, ide: &ax_policy::SyncResult) -> Vec<(String, String)> {
    ide.checks
        .iter()
        .filter(|check| !check.ok)
        .filter_map(|check| {
            ax_policy::instructions::managed::outside_reason(root, &check.path)
                .map(|reason| (check.label.clone(), reason))
        })
        .collect()
}

/// The IDE failures that count for the exit status: every failing,
/// non-optional check except those kept because they lie outside the
/// project ([`kept_outside`]).
fn ide_fail_count(ide: &ax_policy::SyncResult, outside: &[(String, String)]) -> usize {
    ide.checks
        .iter()
        .filter(|check| !check.ok && !check.optional)
        .filter(|check| !outside.iter().any(|(label, _)| *label == check.label))
        .count()
}

pub async fn run_sync(
    path: Option<String>,
    fix: bool,
    force: bool,
    force_ide: bool,
) -> Result<(), String> {
    let root = resolve_project_root(path);
    let ax_dir = root.join(".ax");
    if !ax_dir.is_dir() {
        return Err("project not initialized — run ax init first".into());
    }

    let mut fail_count = 0usize;
    let mut all_fixed: Vec<String> = Vec::new();

    let (policy, ide) = sync_policy_and_ide(&root, fix, force, force_ide)?;
    for check in &policy.checks {
        if check.optional && !check.path.exists() {
            continue;
        }
        if check.ok {
            println!("  OK   {}", check.label);
        } else {
            eprintln!("  FAIL {} — {}", check.label, check.issues.join("; "));
        }
    }
    fail_count += policy.fail_count;
    all_fixed.extend(policy.fixed);

    println!("IDE bootstrap:");
    let outside = kept_outside(&root, &ide);
    for check in &ide.checks {
        if check.optional && !check.path.exists() {
            continue;
        }
        if check.ok {
            println!("  OK   {}", check.label);
        } else if let Some((_, reason)) = outside.iter().find(|(label, _)| *label == check.label) {
            println!("  KEPT {} — {reason}", check.label);
        } else {
            eprintln!("  FAIL {} — {}", check.label, check.issues.join("; "));
        }
    }
    fail_count += ide_fail_count(&ide, &outside);
    all_fixed.extend(ide.fixed);

    if fix && !all_fixed.is_empty() {
        println!("Fixed {} file(s):", all_fixed.len());
        for rel in &all_fixed {
            println!("  {rel}");
        }
    }
    // P03-R05-F12: report the ax blocks the fix left as they are.
    for line in super::upgrade::kept_blocks_notice(&ide.kept) {
        eprintln!("{line}");
    }
    if fail_count > 0 {
        super::exit_with_status(1);
        return Ok(());
    }
    let dupes = ax_policy::check_cursor_rule_duplicates(&root);
    for w in &dupes {
        eprintln!("  WARN {w}");
    }
    if !dupes.is_empty() {
        eprintln!("Remove duplicate `.cursor/rules/` files — ax policy is MCP-only (`.ax/policy/` + ax_preflight).");
    }
    Ok(())
}

pub fn run_policy_history(path: Option<String>, json: bool) -> Result<(), String> {
    let root = resolve_project_root(path);
    let events = ax_policy::history::read_events(&ax_policy::history::project_history_path(&root))
        .map_err(|err| err.to_string())?;
    if json {
        println!(
            "{}",
            serde_json::json!({
                "entries": events,
                "count": events.len(),
            })
        );
        return Ok(());
    }
    println!("{} policy history event(s)", events.len());
    for event in &events {
        println!(
            "  {} {} {} {}",
            event.at, event.action, event.kind, event.item_id
        );
    }
    Ok(())
}

pub async fn run_policy_restore_item(
    path: Option<String>,
    id: String,
    json: bool,
) -> Result<(), String> {
    let root = resolve_project_root(path);
    let restored = ax_policy::restore_removed_item(&root, &id).map_err(|err| err.to_string())?;
    if let Ok(ax) = ax_core::Ax::open(&root).await {
        let _ = ax_policy::history::mirror_project(ax.db_pool(), &root).await;
    }
    if json {
        println!(
            "{}",
            serde_json::to_string(&restored).map_err(|err| err.to_string())?
        );
    } else {
        println!(
            "{}",
            ok_line(format!("restored {} ({})", restored.id, restored.kind))
        );
    }
    Ok(())
}

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct PolicyTestResult {
    name: String,
    ok: bool,
    detail: String,
}

/// `ax policy test`: health checks that hold on any initialized project.
///
/// Checks that need a particular rule or file are skipped when it is absent.
/// `self_check` (hidden `--self`) adds assertions that only hold inside the ax
/// repository, for its own CI.
pub async fn run_test(path: Option<String>, json: bool, self_check: bool) -> Result<(), String> {
    let root = resolve_project_root(path);
    let ax = ax_core::Ax::open(&root).await.map_err(|e| e.to_string())?;
    let mut results: Vec<PolicyTestResult> = Vec::new();

    let mut check = |name: &str, ok: bool, detail: &str| {
        results.push(PolicyTestResult {
            name: name.into(),
            ok,
            detail: detail.into(),
        });
    };

    let ready = ax.ensure_policy_ready().await.map_err(|e| e.to_string())?;
    // Bundled rules and skills are optional: a clean project has none and is
    // healthy. Rules are required only when the selection enables one.
    let selected = ax_policy::seeding::enabled_keys(&root);
    let rule_selected = selected.iter().any(|k| k.starts_with("rule:"));
    let startup_selected = selected.contains("skill:startup");
    let none_selected = if rule_selected {
        ""
    } else {
        " (no bundled rule selected)"
    };
    check(
        "ensure_policy_ready",
        ready.rules_indexed > 0 || !rule_selected,
        &format!(
            "{} rules, {} skills{none_selected}",
            ready.rules_indexed, ready.skills_indexed
        ),
    );

    let status = ax.policy_status().await.map_err(|e| e.to_string())?;
    check(
        "policy_status",
        (status.indexed && status.rules > 0) || !rule_selected,
        &format!(
            "mode={} rules={} skills={}{none_selected}",
            status.mode, status.rules, status.skills
        ),
    );

    let rules = ax_policy::list_rules(ax.db_pool())
        .await
        .map_err(|e| e.to_string())?;
    let always: Vec<_> = rules.iter().filter(|r| r.always_apply).collect();
    let skills = ax_policy::list_skills(ax.db_pool())
        .await
        .map_err(|e| e.to_string())?;
    let startup_skill = skills.iter().any(|s| s.name == "startup");
    if startup_selected || startup_skill {
        check("startup_skill", startup_skill, "startup skill indexed");
    } else {
        check(
            "startup_skill",
            true,
            "skipped — startup skill not selected",
        );
    }

    let baseline = MatchInput {
        prompt: "generic session".into(),
        cwd: root.clone(),
        open_files: vec![],
        changed_files: vec![],
    };
    let baseline_match = ax.match_policy(baseline).await.map_err(|e| e.to_string())?;
    let missing_always: Vec<&str> = always
        .iter()
        .filter(|r| r.enabled && r.status == "approved")
        .filter(|r| !baseline_match.rules.iter().any(|m| m.id == r.id))
        .map(|r| r.id.as_str())
        .collect();
    check(
        "match_baseline",
        missing_always.is_empty(),
        &if missing_always.is_empty() {
            format!(
                "{} rules matched, every alwaysApply rule included",
                baseline_match.rules.len()
            )
        } else {
            format!(
                "alwaysApply rules not matched: {}",
                missing_always.join(", ")
            )
        },
    );

    let meta = ax_policy::build_preflight_meta(&status, &baseline_match);
    check(
        "preflight_meta",
        meta.matched_rules == baseline_match.rules.len(),
        &format!(
            "guardRequired={} matchedRules={}",
            meta.guard_required, meta.matched_rules
        ),
    );

    if baseline_match.rules.is_empty() {
        check("inject_block", true, "skipped — no rule matched");
    } else {
        check(
            "inject_block",
            baseline_match.inject.contains("<ax_policy"),
            "inject contains team policy",
        );
    }

    let new_target = root.join(".ax/policy-test-new.rs");
    let guard_new = ax
        .guard_operation(&new_target, GuardOp::Write, Some(b"fn main() {}\n"))
        .await
        .map(|r| r.allowed)
        .unwrap_or(false);
    check("guard_utf8_new", guard_new, "new UTF-8 file allowed");

    let has_utf8_rule = rules.iter().any(|r| {
        let id = r.id.to_lowercase();
        r.enabled
            && r.level.eq_ignore_ascii_case("CRITICAL")
            && (id.contains("utf8")
                || id.contains("encoding")
                || r.tags.iter().any(|t| t.eq_ignore_ascii_case("utf8")))
    });
    if has_utf8_rule {
        let bom = [0xEFu8, 0xBB, 0xBF, b'x'];
        let guard_bom = ax
            .guard_operation(&new_target, GuardOp::Write, Some(&bom))
            .await
            .map(|r| !r.allowed)
            .unwrap_or(false);
        check(
            "guard_utf8_bom_blocked",
            guard_bom,
            "UTF-8 BOM in proposed content blocked",
        );
    } else {
        check(
            "guard_utf8_bom_blocked",
            true,
            "skipped — no CRITICAL UTF-8 rule indexed",
        );
    }

    let env_target = root.join(".env");
    let has_secrets_rule = rules
        .iter()
        .any(|r| r.id.contains("secret") || r.tags.iter().any(|t| t == "secrets"));
    if has_secrets_rule {
        let guard_env = ax
            .guard_operation(&env_target, GuardOp::Delete, None)
            .await
            .map(|r| !r.allowed)
            .unwrap_or(false);
        check(
            "guard_sensitive_delete",
            guard_env,
            ".env delete blocked by secrets rule",
        );
    } else {
        check(
            "guard_sensitive_delete",
            true,
            "skipped — no secrets rule indexed",
        );
    }

    let ax_dir = root.join(".ax");
    let sync = ax_policy::sync_instructions(&ax_dir, false).map_err(|e| e.to_string())?;
    let startup_ok = sync
        .checks
        .iter()
        .any(|c| c.label.contains("startup") && c.ok);
    if startup_selected || startup_ok {
        check("bootstrap_startup", startup_ok, "startup skill file OK");
    } else {
        check(
            "bootstrap_startup",
            true,
            "skipped — startup skill not selected",
        );
    }

    if root.join(".cursor").is_dir() {
        let ide = ax_policy::sync_ide_bootstrap(&root, false).map_err(|e| e.to_string())?;
        // The IDE checks cover only the surfaces the project selects (or,
        // without recorded integrations, the ones that exist): a `.cursor`
        // folder alone does not ask for `.cursor/rules/ax.mdc`.
        let cursor: Vec<_> = ide
            .checks
            .iter()
            .filter(|c| c.label.contains("ax.mdc"))
            .collect();
        if cursor.is_empty() {
            check(
                "bootstrap_cursor",
                true,
                "skipped — .cursor/rules/ax.mdc not selected",
            );
        } else {
            let cursor_ok = cursor.iter().any(|c| c.ok || c.optional);
            check("bootstrap_cursor", cursor_ok, ".cursor/rules/ax.mdc OK");
        }
    } else {
        check("bootstrap_cursor", true, "skipped — no .cursor folder");
    }

    if self_check {
        check(
            "self_always_apply_rules",
            always.len() >= 4,
            &format!("{} alwaysApply rules", always.len()),
        );
        check(
            "self_subagents_rule",
            rules.iter().any(|r| r.id == "subagents"),
            "subagents rule indexed",
        );
        check(
            "self_subagents_skill",
            skills.iter().any(|s| s.name == "subagents"),
            "subagents skill indexed",
        );
        check(
            "self_inject_agent_workflow",
            baseline_match.inject.contains("agent-workflow"),
            "inject contains agent-workflow",
        );

        let release = MatchInput {
            prompt: "deploy release latest.txt".into(),
            cwd: root.clone(),
            open_files: vec![root.join("site/public/releases/latest.txt")],
            changed_files: vec![],
        };
        let release_match = ax.match_policy(release).await.map_err(|e| e.to_string())?;
        let has_release = release_match
            .rules
            .iter()
            .any(|r| r.id == "release-all-platforms");
        check(
            "self_match_release_trigger",
            has_release,
            &format!(
                "release rule matched={has_release}, skills={}",
                release_match.skills.len()
            ),
        );

        if skills.iter().any(|s| s.name == "savings-gauntlet") {
            let savings = MatchInput {
                prompt: "rerun the savings gauntlet".into(),
                cwd: root.clone(),
                open_files: vec![],
                changed_files: vec![],
            };
            let savings_match = ax.match_policy(savings).await.map_err(|e| e.to_string())?;
            let matched = savings_match
                .skills
                .iter()
                .any(|s| s.name == "savings-gauntlet");
            check(
                "self_match_savings_gauntlet",
                matched,
                &format!("savings-gauntlet matched={matched}"),
            );
        }

        let guard_target = root.join("crates/ax-cli/src/main.rs");
        let guard_ok = ax
            .guard_operation(
                &guard_target,
                GuardOp::Write,
                std::fs::read(&guard_target).ok().as_deref(),
            )
            .await
            .map(|r| r.allowed)
            .unwrap_or(false);
        check(
            "self_guard_utf8_existing",
            guard_ok && guard_target.is_file(),
            "existing UTF-8 file allowed",
        );
    }

    let failed: Vec<_> = results.iter().filter(|r| !r.ok).collect();
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&results).unwrap_or_default()
        );
    } else {
        for r in &results {
            let mark = if r.ok { "OK" } else { "FAIL" };
            println!("  {mark:<4} {} — {}", r.name, r.detail);
        }
        println!();
        println!(
            "{} passed, {} failed",
            results.len() - failed.len(),
            failed.len()
        );
    }

    if !failed.is_empty() {
        return Err(format!("{} policy check(s) failed", failed.len()));
    }
    Ok(())
}

pub fn run_agents_dir(path: Option<String>, name: Option<String>) -> Result<(), String> {
    let root = resolve_project_root(path);
    let Some(raw) = name else {
        let current = ax_policy::agents_dir_name(&root);
        let defined = ax_policy::configured_agents_dir(&root).is_some();
        println!(
            "{current}{}",
            if defined {
                ""
            } else {
                " (default, not saved in ax.json)"
            }
        );
        return Ok(());
    };
    let previous = ax_policy::agents_dir_name(&root);
    let saved = ax_policy::set_agents_dir(&root, &raw)?;
    if previous != saved {
        println!("Moved {previous} → {saved}");
    }
    println!("Policy files directory: {saved}");
    Ok(())
}

pub async fn run_storage_status(path: Option<String>, json: bool) -> Result<(), String> {
    let root = resolve_project_root(path);
    let status = ax_policy::policy_storage_status(&root);
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&status).unwrap_or_default()
        );
    } else {
        println!("Policy storage: {}", status.effective);
        println!("  source: {}", status.source);
        println!("  project config: {}", status.config_path);
        println!("  global config: {}", status.global_config_path);
        if let Some(v) = &status.project_value {
            println!("  project value: {v}");
        } else {
            println!("  project value: (not set)");
        }
        if let Some(v) = &status.global_value {
            println!("  global value: {v}");
        } else {
            println!("  global value: (not set)");
        }
        if status.roots.is_empty() {
            println!("  roots: (none)");
        } else {
            println!("  roots:");
            for r in &status.roots {
                let state = if r.exists { "ok" } else { "missing" };
                println!(
                    "    - {} → {} [{}] scope={}{}",
                    r.id,
                    r.path.display(),
                    state,
                    r.scope,
                    r.member
                        .as_ref()
                        .map(|m| format!(" member={m}"))
                        .unwrap_or_default()
                );
            }
        }
        println!();
        println!("Set default: ax policy storage database|files --yes");
        println!("  database --yes   import all + delete .agents/.ax/policy files");
        println!("  files --yes      export ax.db → .agents/ (files become source of truth)");
        println!("  --keep-files     with database --yes, leave markdown on disk");
        println!("Set item:    ax policy storage set-item <id> files|database [--keep-file]");
    }
    Ok(())
}

pub async fn run_storage_set_item(
    path: Option<String>,
    id: String,
    storage: String,
    keep_file: bool,
    json: bool,
) -> Result<(), String> {
    let root = resolve_project_root(path);
    let target = PolicyStorage::parse(&storage)
        .ok_or_else(|| "storage must be files or database".to_string())?;
    let ax = ax_core::Ax::open(&root).await.map_err(|e| e.to_string())?;
    let store = ax_policy::PolicyStore::new(ax.db_pool().clone(), root);
    let (kind, bare_id) = ax_policy::PolicyItemKind::split_prefixed(&id);
    let result = store
        .set_item_storage(kind, bare_id, target, keep_file)
        .await
        .map_err(|e| e.to_string())?;
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&result).unwrap_or_default()
        );
    } else {
        println!(
            "Set {} storage to {}.",
            result
                .get("id")
                .or_else(|| result.get("name"))
                .and_then(|v| v.as_str())
                .unwrap_or(&id),
            target.as_str()
        );
    }
    Ok(())
}

/// Switch the policy storage mode.
///
/// Without `yes` this only previews. With `yes` (project scope) the migration
/// runs first and the config is written only after it succeeded; markdown
/// sources are removed last, after the config points at the database.
pub async fn run_storage_set(
    path: Option<String>,
    target: PolicyStorage,
    global: bool,
    yes: bool,
    keep_files: bool,
    json: bool,
) -> Result<(), String> {
    let root = resolve_project_root(path);
    let do_migrate = !global;

    // Propose migration plan without changing storage or importing.
    if do_migrate && target == PolicyStorage::Database && !yes && !global {
        let plan = ax_policy::scan_policy_candidates(&root);
        if json {
            println!(
                "{}",
                serde_json::to_string_pretty(&plan).unwrap_or_default()
            );
        } else {
            println!(
                "Migration scan: {} rules, {} skills ({} skipped)",
                plan.rules_found,
                plan.skills_found,
                plan.skipped.len()
            );
            println!();
            for c in &plan.candidates {
                println!(
                    "  [{}] {} — {} ({})",
                    c.kind, c.key, c.source_path, c.source
                );
                for q in &c.questions {
                    println!("    • {} (current: {})", q.question, q.current);
                }
                println!();
            }
            if !plan.skipped.is_empty() {
                println!("Skipped:");
                for s in &plan.skipped {
                    println!("  {} — {}", s.source_path, s.reason);
                }
                println!();
            }
            println!("{}", plan.interview_instruction);
            println!();
            println!("Apply exclusive database mode: ax policy storage database --yes");
            println!(
                "Keep markdown on disk:         ax policy storage database --yes --keep-files"
            );
        }
        return Ok(());
    }

    if do_migrate && target == PolicyStorage::Files && !yes && !global {
        if json {
            println!(
                "{}",
                serde_json::json!({
                    "ok": true,
                    "preview": true,
                    "target": "files",
                    "hint": "ax policy storage files --yes"
                })
            );
        } else {
            println!("Preview: export ax.db rules/skills into .agents/ and set default storage to files.");
            println!("Apply: ax policy storage files --yes");
        }
        return Ok(());
    }

    let current = ax_policy::load_policy_config(&root).storage;
    if current == target && !yes {
        let status = ax_policy::policy_storage_status(&root);
        if json {
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "ok": true,
                    "changed": false,
                    "effective": status.effective,
                    "source": status.source,
                }))
                .unwrap_or_default()
            );
        } else {
            println!("Policy storage already set to {}.", target.as_str());
            println!("Re-run with --yes to migrate and drop the other source.");
        }
        return Ok(());
    }

    let write_config = || {
        if global {
            ax_policy::write_global_policy_storage(target)
        } else {
            ax_policy::write_project_policy_storage(&root, target)
        }
    };

    let mut found: Option<(u32, u32, usize)> = None;
    let config_path = if yes && !global {
        let ax = ax_core::Ax::open(&root).await.map_err(|e| e.to_string())?;
        match target {
            PolicyStorage::Database => {
                let (plan, mut apply) = ax_policy::migrate_to_database(ax.db_pool(), &root).await?;
                let config_path = write_config()?;
                if !keep_files {
                    apply.files_removed =
                        ax_policy::remove_ax_policy_file_sources(&root, &plan.candidates);
                }
                if !json {
                    println!(
                        "Migrated {} rules, {} skills into database (scanned {} candidates, {} skipped)",
                        apply.rules_imported,
                        apply.skills_imported,
                        plan.candidates.len(),
                        plan.skipped.len()
                    );
                    if keep_files {
                        println!("  markdown left on disk (--keep-files)");
                    } else {
                        println!("  removed {} .agents/.ax/policy files", apply.files_removed);
                    }
                }
                found = Some((plan.rules_found, plan.skills_found, plan.candidates.len()));
                config_path
            }
            PolicyStorage::Files => {
                let out = ax_policy::agents_dir(&root);
                let result =
                    ax_policy::export_policy_to_files_filtered(ax.db_pool(), &root, &out, false)
                        .await
                        .map_err(|e| e.to_string())?;
                let config_path = write_config()?;
                ax.index_policy(true).await.map_err(|e| e.to_string())?;
                if !json {
                    println!(
                        "Exported {} rules, {} skills to {}",
                        result.rules_exported, result.skills_exported, result.output_dir
                    );
                }
                config_path
            }
        }
    } else {
        write_config()?
    };

    if json {
        let mut payload = serde_json::json!({
            "ok": true,
            "changed": true,
            "storage": target.as_str(),
            "configPath": config_path.display().to_string(),
            "scope": if global { "global" } else { "project" },
            "migrated": yes && !global,
            "keepFiles": keep_files,
        });
        if let Some((rules, skills, candidates)) = found {
            payload["rulesFound"] = serde_json::json!(rules);
            payload["skillsFound"] = serde_json::json!(skills);
            payload["candidates"] = serde_json::json!(candidates);
        }
        println!(
            "{}",
            serde_json::to_string_pretty(&payload).unwrap_or_default()
        );
    } else {
        println!("Policy storage set to {}.", target.as_str());
        println!("  updated: {}", config_path.display());
        if !yes {
            println!("  (config only; pass --yes to migrate sources)");
        }
    }
    Ok(())
}

pub async fn run_capture(
    path: Option<String>,
    prompt: String,
    files: Vec<String>,
    yes: bool,
    json: bool,
) -> Result<(), String> {
    let root = resolve_project_root(path);
    let ax = ax_core::Ax::open(&root).await.map_err(|e| e.to_string())?;

    let mut proposal = ax_policy::propose_rule_from_prompt(&prompt, &files);
    if !proposal.detected {
        if json {
            println!(
                "{}",
                serde_json::to_string_pretty(&proposal).unwrap_or_default()
            );
        } else {
            println!("No directive detected in prompt.");
        }
        return Ok(());
    }

    let existing: Vec<String> = ax_policy::list_rules(ax.db_pool())
        .await
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|r| r.id)
        .collect();
    proposal = ax_policy::finalize_proposal(proposal, &existing, &root);

    if !yes {
        if json {
            println!(
                "{}",
                serde_json::to_string_pretty(&proposal).unwrap_or_default()
            );
        } else {
            println!("Directive detected (confidence: {})", proposal.confidence);
            println!("Suggested id: {}", proposal.suggested_id);
            println!("Path: {}", proposal.preview_path);
            println!("Triggers: {}", proposal.frontmatter.triggers.join(", "));
            println!();
            print!("{}", proposal.preview);
            println!();
            println!("Ask the user about rule options before saving:");
            for q in &proposal.questions {
                let opts = if q.options.is_empty() {
                    String::new()
                } else {
                    format!(" [{}]", q.options.join(", "))
                };
                println!("  • {} (current: {}){}", q.question, q.current, opts);
            }
            println!();
            println!("Run with --yes to save with defaults (skip interview).");
        }
        return Ok(());
    }

    let store = ax_policy::PolicyStore::new(ax.db_pool().clone(), root.clone());
    let storage = store.storage();
    let doc = store
        .save_rule(proposal.frontmatter.clone(), proposal.body.clone())
        .await
        .map_err(|e| e.error)?;

    let storage_label = match storage {
        ax_policy::PolicyStorage::Database => "database",
        ax_policy::PolicyStorage::Files => "files",
    };

    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "ok": true,
                "id": doc.frontmatter.id,
                "storage": storage_label,
                "path": proposal.preview_path,
            }))
            .unwrap_or_default()
        );
    } else {
        println!("Saved rule: {} ({storage_label})", doc.frontmatter.id);
        println!("  {}", proposal.preview_path);
    }
    Ok(())
}

pub async fn run_enable(path: Option<String>, id: String) -> Result<(), String> {
    set_enabled(path, &id, true).await
}

pub async fn run_disable(path: Option<String>, id: String) -> Result<(), String> {
    set_enabled(path, &id, false).await
}

async fn set_enabled(path: Option<String>, id: &str, enabled: bool) -> Result<(), String> {
    let root = resolve_project_root(path);
    let ax = ax_core::Ax::open(&root).await.map_err(|e| e.to_string())?;
    let store = ax_policy::PolicyStore::new(ax.db_pool().clone(), root.clone());
    let (kind, bare_id) = ax_policy::PolicyItemKind::split_prefixed(id);
    let verb = if enabled { "Enabled" } else { "Disabled" };
    let found = store
        .set_enabled(kind, bare_id, enabled)
        .await
        .map_err(|e| e.to_string())?;
    if found {
        println!("{verb}: {id}");
        return Ok(());
    }
    // No rule or skill of that name: an agent, when the id may name one.
    if kind.is_none() || kind == Some(ax_policy::PolicyItemKind::Agent) {
        // The orchestration gate (SPEC-05 X13): a run enables or disables no
        // agent, whichever command it uses. A build without the module has
        // no runs (SPEC-12 V8).
        #[cfg(feature = "orchestration")]
        if ax_policy::get_agent(ax.db_pool(), &root, bare_id)
            .await?
            .is_some()
        {
            use ax_orchestrator::gate::{self, Operation};
            let operation = if enabled {
                Operation::EnableAgent
            } else {
                Operation::DisableAgent
            };
            let identity = gate::detect_local(Some(ax.db_pool())).await;
            gate::check(Some(ax.db_pool()), &identity, operation)
                .await
                .map_err(|error| error.to_string())?;
        }
        if let Some(saved) =
            ax_policy::set_agent_enabled(ax.db_pool(), &root, bare_id, enabled).await?
        {
            println!("{verb}: agent {bare_id}");
            if saved.export.state == "conflict" {
                if let Some(reason) = &saved.export.reason {
                    println!("{reason}");
                }
            }
            return Ok(());
        }
    }
    Err(format!("rule, skill or agent not found: {id}"))
}

pub async fn run_pack_export(
    path: Option<String>,
    tag: String,
    out: Option<String>,
    quiet: bool,
) -> Result<(), String> {
    let root = resolve_project_root(path);
    let ax = ax_core::Ax::open(&root).await.map_err(|e| e.to_string())?;
    let out_path = out.as_ref().map(std::path::PathBuf::from);
    let result = ax_policy::export_pack(ax.db_pool(), &root, &tag, out_path.as_deref())
        .await
        .map_err(|e| e.to_string())?;
    if !quiet {
        println!(
            "Exported {} rules, {} skills → {}",
            result.rules_exported, result.skills_exported, result.path
        );
    }
    Ok(())
}

pub async fn run_pack_import(
    path: Option<String>,
    pack: Option<String>,
    force: bool,
    quiet: bool,
) -> Result<(), String> {
    let root = resolve_project_root(path);
    let ax = ax_core::Ax::open(&root).await.map_err(|e| e.to_string())?;
    let pack_path = pack.as_ref().map(std::path::PathBuf::from);
    let result = ax_policy::import_pack(ax.db_pool(), &root, pack_path.as_deref(), force)
        .await
        .map_err(|e| e.to_string())?;
    // Best-effort refresh of IDEs that already have ax; never connects one the user left off.
    if let Ok(statuses) = ax_installer::agent_status(&root) {
        let configured: Vec<String> = statuses
            .into_iter()
            .filter(|s| s.configured)
            .map(|s| s.id)
            .collect();
        let saved = ax_policy::read_project_ides(&root);
        let targets = ax_installer::pack_refresh_targets(&configured, saved.as_deref());
        let _ = ax_installer::install_targets(&root, &targets);
    }
    if !quiet {
        println!(
            "Pack import: +{} rules, +{} skills, ~{} rules, ~{} skills, pending {}/{}, skipped {}, conflicts {}",
            result.rules_added,
            result.skills_added,
            result.rules_updated,
            result.skills_updated,
            result.rules_pending,
            result.skills_pending,
            result.skipped,
            result.conflicts
        );
        for invalid in &result.invalid {
            eprintln!("Not imported: {invalid}");
        }
        println!("IDE bootstrap refreshed (all agents) + MCP for detected agents.");
    }
    Ok(())
}

pub async fn run_pack_status(path: Option<String>, json: bool) -> Result<(), String> {
    let root = resolve_project_root(path);
    let ax = ax_core::Ax::open(&root).await.map_err(|e| e.to_string())?;
    let status = ax_policy::pack_status(ax.db_pool(), &root)
        .await
        .map_err(|e| e.to_string())?;
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&status).unwrap_or_default()
        );
    } else {
        println!("Pack: {}", status.pack_path);
        println!(
            "  In pack: {} rules, {} skills (manifest={})",
            status.rules_in_pack, status.skills_in_pack, status.has_manifest
        );
        println!(
            "  Local shared: {} rules, {} skills",
            status.local_shared_rules, status.local_shared_skills
        );
        println!(
            "  policySync={}  requireReview={}",
            status.policy_sync, status.require_review
        );
    }
    Ok(())
}

pub async fn run_pack_install(
    path: Option<String>,
    name: Option<String>,
    force: bool,
    list: bool,
    json: bool,
) -> Result<(), String> {
    if list || name.as_ref().map(|s| s.is_empty()).unwrap_or(true) {
        let packs = ax_policy::list_builtin_packs();
        if json {
            println!(
                "{}",
                serde_json::to_string_pretty(&packs).unwrap_or_default()
            );
        } else {
            println!("Built-in packs:");
            for p in &packs {
                println!("  {} — {} ({} files)", p.name, p.description, p.files);
            }
            println!();
            println!("Install with: ax policy pack install <name>");
        }
        return Ok(());
    }

    let pack_name = name.unwrap();
    let root = resolve_project_root(path);
    let result =
        ax_policy::install_builtin_pack(&root, &pack_name, force).map_err(|e| e.to_string())?;

    // Re-index / import so MCP/preflight see the new items.
    // Database mode needs force=true — otherwise index_policy only returns counts.
    let ax = ax_core::Ax::open(&root).await.map_err(|e| e.to_string())?;
    let indexed = ax_policy::index_policy(ax.db_pool(), &root, true)
        .await
        .map_err(|e| e.to_string())?;

    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "install": result,
                "indexed": indexed,
            }))
            .unwrap_or_default()
        );
    } else {
        println!("Installed pack '{}' → {}", result.pack, result.policy_dir);
        println!(
            "  created={}  skipped={}  overwritten={}",
            result.created.len(),
            result.skipped.len(),
            result.overwritten.len()
        );
        println!(
            "  indexed: {} rules, {} skills",
            indexed.rules_indexed, indexed.skills_indexed
        );
        if !result.skipped.is_empty() && !force {
            println!("  tip: pass --force to overwrite skipped items");
        }
    }
    Ok(())
}

pub async fn run_review_list(path: Option<String>, json: bool) -> Result<(), String> {
    let root = resolve_project_root(path);
    let queue = ax_policy::list_pending_report(&root).map_err(|e| e.to_string())?;
    let items = &queue.items;
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(items).unwrap_or_default()
        );
    } else if items.is_empty() && queue.invalid.is_empty() {
        println!("No pending policy items.");
    } else {
        for item in items {
            println!(
                "[{}] {} — {} ({})",
                item.kind, item.id, item.level_or_description, item.status
            );
        }
    }
    for bad in &queue.invalid {
        eprintln!(
            "[{}] {} — cannot be read: {}: {}",
            bad.kind, bad.id, bad.path, bad.error
        );
    }
    Ok(())
}

pub async fn run_review_show(path: Option<String>, id: String, json: bool) -> Result<(), String> {
    let root = resolve_project_root(path);
    let ax = ax_core::Ax::open(&root).await.map_err(|e| e.to_string())?;
    let store = ax_policy::PolicyStore::new(ax.db_pool().clone(), root.clone());
    let (kind, bare_id) = ax_policy::PolicyItemKind::split_prefixed(&id);
    let diff = ax_policy::pending_diff(&store, bare_id, kind.map(|k| k.as_str()))
        .await
        .map_err(|e| e.to_string())?;
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&diff).unwrap_or_default()
        );
    } else {
        println!("=== pending {} {} ===", diff.kind, diff.id);
        println!("{}", diff.pending_raw);
        if let Some(local) = &diff.local_raw {
            println!("=== local ===");
            println!("{local}");
        } else {
            println!("(no local counterpart)");
        }
    }
    Ok(())
}

pub async fn run_review_approve(path: Option<String>, id: String) -> Result<(), String> {
    let root = resolve_project_root(path);
    let ax = ax_core::Ax::open(&root).await.map_err(|e| e.to_string())?;
    let result = ax_policy::approve_pending(ax.db_pool(), &root, &id)
        .await
        .map_err(|e| e.to_string())?;
    println!("Approved {} {}", result.kind, result.id);
    Ok(())
}

pub async fn run_review_reject(path: Option<String>, id: String) -> Result<(), String> {
    let root = resolve_project_root(path);
    let ax = ax_core::Ax::open(&root).await.map_err(|e| e.to_string())?;
    let result = ax_policy::reject_pending(ax.db_pool(), &root, &id)
        .await
        .map_err(|e| e.to_string())?;
    println!("Rejected {} {}", result.kind, result.id);
    Ok(())
}

fn split_csv(s: Option<String>) -> Vec<String> {
    s.unwrap_or_default()
        .split(',')
        .map(|x| x.trim().to_string())
        .filter(|x| !x.is_empty())
        .collect()
}

pub async fn run_pack_zip(
    path: Option<String>,
    out: String,
    name: String,
    description: Option<String>,
    rules: Option<String>,
    skills: Option<String>,
) -> Result<(), String> {
    let root = resolve_project_root(path);
    let spec = ax_policy::PackSpec {
        name,
        description: description.unwrap_or_default(),
        rule_ids: split_csv(rules),
        skill_names: split_csv(skills),
        ax_version: env!("CARGO_PKG_VERSION").into(),
        package_version: None,
        author: None,
    };
    let bytes = ax_policy::build_policy_zip(&root, &spec).map_err(|e| e.to_string())?;
    if let Some(parent) = std::path::Path::new(&out).parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
    }
    std::fs::write(&out, bytes).map_err(|e| e.to_string())?;
    println!("Wrote {}", out);
    Ok(())
}

pub async fn run_policy_restore(
    path: Option<String>,
    zip: String,
    preview: bool,
    decisions: Option<String>,
) -> Result<(), String> {
    let root = resolve_project_root(path);
    let bytes = std::fs::read(&zip).map_err(|e| format!("{zip}: {e}"))?;
    if preview {
        let p = ax_policy::preview_policy_zip(&root, &bytes).map_err(|e| e.to_string())?;
        println!(
            "{}",
            serde_json::to_string_pretty(&p).map_err(|e| e.to_string())?
        );
        return Ok(());
    }
    let decisions: std::collections::HashMap<String, ax_policy::RestoreAction> = match decisions {
        Some(p) => {
            let raw = std::fs::read_to_string(&p).map_err(|e| format!("{p}: {e}"))?;
            serde_json::from_str(&raw).map_err(|e| format!("decisions: {e}"))?
        }
        None => std::collections::HashMap::new(),
    };
    let result =
        ax_policy::restore_policy_zip(&root, &bytes, &decisions).map_err(|e| e.to_string())?;
    let ax = ax_core::Ax::open(&root).await.map_err(|e| e.to_string())?;
    ax_policy::index_policy(ax.db_pool(), &root, true)
        .await
        .map_err(|e| e.to_string())?;
    ax_policy::record_restore_writes(ax.db_pool(), &root, &result.written)
        .await
        .map_err(|e| e.to_string())?;
    println!(
        "Restored: written {}, skipped {}, errors {}",
        result.written.len(),
        result.skipped.len(),
        result.errors.len()
    );
    Ok(())
}

async fn reindex_policy(root: &std::path::Path) -> Result<(), String> {
    let ax = ax_core::Ax::open(root).await.map_err(|e| e.to_string())?;
    ax_policy::index_policy(ax.db_pool(), root, true)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn run_stack_list(json: bool) -> Result<(), String> {
    let stacks = ax_policy::stack_catalog_list();
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&stacks).unwrap_or_default()
        );
    } else {
        println!("{}", info_line("Stacks"));
        for s in &stacks {
            let deps = if s.depends_on.is_empty() {
                String::new()
            } else {
                format!(" depends on {}", s.depends_on.join(", "))
            };
            println!(
                "  {} {} {}{}",
                s.id.cyan().bold(),
                dim(&s.version),
                dim(&s.description),
                dim(&deps)
            );
        }
    }
    Ok(())
}

pub fn run_stack_detect(path: Option<String>, json: bool) -> Result<(), String> {
    let root = resolve_project_root(path);
    let found = ax_policy::detect_stacks(&root);
    if json {
        let rows: Vec<_> = found
            .iter()
            .map(|d| serde_json::json!({"id": d.id, "reason": d.reason}))
            .collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&rows).unwrap_or_default()
        );
    } else if found.is_empty() {
        println!("{}", warn_line("No stacks detected."));
    } else {
        println!("{}", info_line("Detected stacks (not installed)"));
        for d in &found {
            println!("  {} {}", d.id.cyan().bold(), dim(&d.reason));
        }
        let ids = found
            .iter()
            .map(|d| d.id.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        println!(
            "  {}",
            dim(format!("Install with: ax policy stack apply {ids}"))
        );
    }
    Ok(())
}

pub async fn run_stack_apply(
    path: Option<String>,
    ids: Vec<String>,
    force: bool,
    yes: bool,
    json: bool,
) -> Result<(), String> {
    let root = resolve_project_root(path);
    let chosen = if ids.is_empty() {
        let configured = ax_policy::read_configured_stacks(&root);
        if !configured.is_empty() {
            configured
        } else {
            let detected = ax_policy::detect_stacks(&root);
            if detected.is_empty() {
                return Err("no stacks configured or detected".into());
            }
            let tty = std::io::IsTerminal::is_terminal(&std::io::stdin());
            if !yes {
                if !tty {
                    return Err("detected stacks require --yes when stdin is not a terminal".into());
                }
                let list = detected
                    .iter()
                    .map(|d| d.id.as_str())
                    .collect::<Vec<_>>()
                    .join(" ");
                println!(
                    "{}",
                    info_line(format!("Apply detected stacks: {list}? [y/N]"))
                );
                let mut line = String::new();
                std::io::stdin()
                    .read_line(&mut line)
                    .map_err(|e| e.to_string())?;
                if !matches!(line.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
                    return Err("aborted".into());
                }
            }
            detected.into_iter().map(|d| d.id).collect()
        }
    } else {
        ids
    };
    let report = ax_policy::apply_stacks(&root, &chosen, force)?;
    reindex_policy(&root).await?;
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&report).unwrap_or_default()
        );
    } else {
        println!(
            "{}",
            ok_line(format!("Stacks: {}", report.stacks.join(", ")))
        );
        println!(
            "  {}",
            dim(format!(
                "created={}  updated={}  unchanged={}  skipped_user_edit={}",
                report.created.len(),
                report.updated.len(),
                report.unchanged.len(),
                report.skipped_user_edit.len()
            ))
        );
    }
    Ok(())
}

pub async fn run_stack_remove(path: Option<String>, id: String, json: bool) -> Result<(), String> {
    let root = resolve_project_root(path);
    let removed = ax_policy::remove_stack(&root, &id)?;
    reindex_policy(&root).await?;
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&removed).unwrap_or_default()
        );
    } else {
        println!(
            "{}",
            ok_line(format!("Removed {} file(s) for stack {id}", removed.len()))
        );
    }
    Ok(())
}

pub fn run_stack_status(path: Option<String>, json: bool) -> Result<(), String> {
    let root = resolve_project_root(path);
    let rows = ax_policy::stack_status(&root);
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&rows).unwrap_or_default()
        );
    } else if rows.is_empty() {
        println!("{}", warn_line("No stacks installed."));
    } else {
        for row in &rows {
            let upgrade = if row.upgrade_available {
                "upgrade available".yellow().bold().to_string()
            } else {
                "current".green().to_string()
            };
            println!(
                "  {} {} {}",
                row.id.cyan().bold(),
                dim(format!(
                    "installed={} catalog={}",
                    row.installed_version.as_deref().unwrap_or("-"),
                    row.catalog_version
                )),
                upgrade
            );
            for f in &row.drifted_files {
                println!("    {}", warn_line(format!("drifted {f}")));
            }
        }
    }
    Ok(())
}

pub async fn run_stack_upgrade(path: Option<String>, json: bool) -> Result<(), String> {
    let root = resolve_project_root(path);
    let report = ax_policy::upgrade_stacks(&root)?;
    reindex_policy(&root).await?;
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&report).unwrap_or_default()
        );
    } else {
        println!(
            "{}",
            ok_line(format!(
                "Upgrade created={} updated={} unchanged={} skipped_user_edit={}",
                report.created.len(),
                report.updated.len(),
                report.unchanged.len(),
                report.skipped_user_edit.len()
            ))
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{dedup_note, strip_match_bodies};
    use ax_core::policy_dedup::{Action, DedupAction, DedupReport};
    use serde_json::json;

    fn report(dry_run: bool, n: usize) -> DedupReport {
        DedupReport {
            dry_run,
            actions: (0..n)
                .map(|i| DedupAction {
                    kind: "rule",
                    name: format!("r{i}"),
                    action: Action::RemovedGlobalDuplicate { project_id: 1 },
                    reason: "duplicate".into(),
                })
                .collect(),
            ..DedupReport::default()
        }
    }

    /// P03-R05-F09: `--force-ide` replaces an edited ax block in the IDE files
    /// and leaves a customised `.agents` template alone; `--fix` alone keeps
    /// and reports the edited block.
    #[test]
    fn force_ide_replaces_ide_blocks_and_keeps_agents_templates() {
        use ax_policy::seeding::{select_profile, Profile, Target};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let ax = root.join(".ax");
        std::fs::create_dir_all(&ax).unwrap();
        select_profile(&Target::project(root), Profile::Full).unwrap();
        ax_policy::seed_default_policy(&ax).unwrap();
        super::sync_policy_and_ide(root, true, false, false).unwrap();

        let startup = root.join(".agents/skills/startup/SKILL.md");
        let custom = format!(
            "{}\n<!-- our team's own step -->\n",
            std::fs::read_to_string(&startup).unwrap()
        );
        std::fs::write(&startup, &custom).unwrap();
        let agents = root.join("AGENTS.md");
        let seeded = std::fs::read_to_string(&agents).unwrap();
        let edited = format!(
            "# Team\n\n{}",
            seeded.replacen("<!-- AX_END -->", "Our own line.\n<!-- AX_END -->", 1)
        );
        std::fs::write(&agents, &edited).unwrap();

        let (_, ide) = super::sync_policy_and_ide(root, true, false, false).unwrap();
        assert!(
            ide.kept.iter().any(|entry| entry.starts_with("AGENTS.md")),
            "{:?}",
            ide.kept
        );
        assert_eq!(std::fs::read_to_string(&agents).unwrap(), edited);

        let (_, ide) = super::sync_policy_and_ide(root, true, false, true).unwrap();
        assert!(ide.kept.is_empty(), "{:?}", ide.kept);
        let replaced = std::fs::read_to_string(&agents).unwrap();
        assert!(replaced.starts_with("# Team\n\n"), "{replaced}");
        assert!(!replaced.contains("Our own line."), "{replaced}");
        assert_eq!(
            std::fs::read_to_string(&startup).unwrap(),
            custom,
            "--force-ide must not touch the .agents templates"
        );
    }

    /// P03-C03-A-F04: a file kept because its folder links outside the
    /// project is reported as kept, and does not fail `ax policy sync --fix`.
    #[cfg(unix)]
    #[test]
    fn sync_fix_keeps_files_outside_the_project_without_failing() {
        let dir = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join(".ax")).unwrap();
        std::os::unix::fs::symlink(elsewhere.path(), root.join(".claude")).unwrap();
        // P05: only selected integrations are seeded and checked.
        std::fs::write(root.join("ax.json"), r#"{"agents":{"ides":["claude"]}}"#).unwrap();

        let (_, ide) = super::sync_policy_and_ide(root, true, false, false).unwrap();
        let outside = super::kept_outside(root, &ide);
        assert!(
            outside
                .iter()
                .any(|(label, reason)| label == ".claude/CLAUDE.md"
                    && reason.contains("outside the project")),
            "{outside:?}"
        );
        // P05-R03: the seed marks a check outside the project optional, so
        // it no longer counts as a failure even before `kept_outside`.
        assert_eq!(ide.fail_count, 0, "{:?}", ide.checks);
        assert_eq!(
            super::ide_fail_count(&ide, &outside),
            0,
            "{:?}",
            ide.checks
                .iter()
                .filter(|c| !c.ok)
                .map(|c| (&c.label, &c.issues))
                .collect::<Vec<_>>()
        );
        assert_eq!(std::fs::read_dir(elsewhere.path()).unwrap().count(), 0);
    }

    #[test]
    fn dedup_note_does_not_claim_a_dry_run_cleaned_anything() {
        let note = dedup_note(&report(true, 3)).unwrap();
        assert!(!note.contains("Cleaned"), "{note}");
        assert!(note.contains("Found 3 duplicate"), "{note}");
        assert!(note.contains("ax policy dedup"), "{note}");
    }

    #[test]
    fn dedup_note_reports_a_real_run_as_cleaned() {
        let note = dedup_note(&report(false, 2)).unwrap();
        assert!(note.starts_with("Cleaned 2 duplicate"), "{note}");
    }

    #[test]
    fn dedup_note_is_silent_when_nothing_was_found() {
        assert_eq!(dedup_note(&report(true, 0)), None);
    }

    #[test]
    fn dedup_note_points_a_stopped_check_at_the_real_command() {
        let mut r = report(true, 0);
        r.error = Some("global.db has an older schema; a real run upgrades it first".into());
        let note = dedup_note(&r).unwrap();
        assert!(note.contains("ax policy dedup"), "{note}");
    }

    #[test]
    fn match_json_keeps_bodies_only_in_inject() {
        let mut value = json!({
            "rules": [{"id": "english-only", "level": "CRITICAL", "body": "RULE-BODY"}],
            "skills": [{"name": "tdd", "body": "SKILL-BODY"}],
            "inject": "RULE-BODY SKILL-BODY",
        });
        strip_match_bodies(&mut value);
        let text = value.to_string();
        assert_eq!(text.matches("RULE-BODY").count(), 1);
        assert_eq!(text.matches("SKILL-BODY").count(), 1);
        assert_eq!(value["rules"][0]["id"], "english-only");
        assert_eq!(value["rules"][0]["level"], "CRITICAL");
        assert_eq!(value["skills"][0]["name"], "tdd");
    }
}
