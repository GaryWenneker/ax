use std::sync::Arc;

use crate::ui::Paint;

use ax_context::directory::is_initialized;
use ax_extraction::orchestrator::IndexOptions;
use ax_sync::git_hooks::{install_git_sync_hooks, HookInstall};

use crate::commands::{check_unsafe_root, resolve_target_dir};
use crate::installer::{run_installer, InstallOptions};
use crate::ui::install_log::tildify;
use crate::ui::{
    dim, finish_progress_bar, format_duration_ms, index_progress_bar, index_progress_callback,
    info_line, ok_line, warn_line,
};

pub async fn run(
    path: Option<String>,
    workspace: bool,
    all: bool,
    seeding: crate::commands::seeding_cmd::InitSeeding,
) -> Result<(), String> {
    if all {
        if path.is_some() {
            return Err("`ax init --all` does not take a path".into());
        }
        if workspace {
            return Err("`ax init --all` does not combine with --workspace".into());
        }
        return refresh_discovered_projects().await;
    }
    let interactive = !seeding.non_interactive;
    let target = path.clone();
    let result = run_inner(path, workspace, true, interactive, &seeding).await;
    if result.is_ok() {
        // The project joins the recent list the admin and `ax projects` show.
        let root = crate::commands::resolve_project_root(target);
        let _ = ax_agent::config::touch_recent_project(&root, true);
    }
    result
}

/// Refresh every existing ax project under the home directory.
/// `AX_SKIP_PROJECT_INIT=1` leaves projects untouched.
pub async fn refresh_discovered_projects() -> Result<(), String> {
    if std::env::var("AX_SKIP_PROJECT_INIT").ok().as_deref() == Some("1") {
        println!(
            "{}",
            info_line("Skipping project discovery (AX_SKIP_PROJECT_INIT=1).")
        );
        return Ok(());
    }
    let Some(home) = ax_utils::paths::home_dir() else {
        return Err("no home directory".into());
    };
    let projects =
        ax_context::discover_projects_for_init(&home, ax_context::INSTALL_DISCOVERY_DEPTH);
    if projects.is_empty() {
        println!(
            "{}",
            info_line("No existing ax projects found under the home directory.")
        );
        return Ok(());
    }
    println!(
        "{}",
        info_line(format!(
            "Refreshing {} existing ax project(s)…",
            projects.len()
        ))
    );
    let mut failed = 0usize;
    for project in &projects {
        let label = project.to_string_lossy().to_string();
        if let Err(err) = run_inner(
            Some(label.clone()),
            false,
            false,
            false,
            &Default::default(),
        )
        .await
        {
            failed += 1;
            eprintln!("{}", dim(format!("init failed for {label}: {err}")));
        } else {
            for action in crate::commands::doctor::self_repair(project).await {
                println!("{}", dim(format!("{label}: {action}")));
            }
        }
    }
    run_savings_setup().await;
    if failed > 0 {
        return Err(format!(
            "{failed} project(s) failed. Fix them and re-run `ax init --all`."
        ));
    }
    Ok(())
}

/// The result of one seeding step; a failure is reported, not swallowed.
fn seed_step<T, E: std::fmt::Display>(label: &str, result: Result<T, E>) -> Option<T> {
    match result {
        Ok(value) => Some(value),
        Err(error) => {
            eprintln!("{}", dim(format!("{label} skipped: {error}")));
            None
        }
    }
}

/// Print a heading for the files a step created, then the files.
fn print_files(heading: String, files: &[String], prefix: &str) {
    if files.is_empty() {
        return;
    }
    println!("{}", ok_line(heading));
    for rel in files {
        println!("  {}", dim(format!("{prefix}{rel}")));
    }
    println!();
}

async fn run_inner(
    path: Option<String>,
    workspace: bool,
    savings: bool,
    interactive: bool,
    seeding: &crate::commands::seeding_cmd::InitSeeding,
) -> Result<(), String> {
    let root = resolve_target_dir(path);
    check_unsafe_root(&root)?;
    let mode = seeding.mode()?;

    if workspace {
        let members = ax_core::discover_members(&root);
        if members.is_empty() {
            return Err(
                "no workspace members discovered — add nested .ax/ dirs or a Cargo workspace"
                    .into(),
            );
        }
        let cfg = ax_core::WorkspaceConfig {
            members: members.clone(),
        };
        ax_core::write_workspace_config(&root, &cfg)?;
        println!(
            "{}",
            ok_line(format!(
                "Wrote {} workspace member(s) to ax.json",
                members.len()
            ))
        );
        for m in &members {
            let label = m.name.as_deref().unwrap_or("(unnamed)");
            println!("  {} — {}", dim(&m.path), label);
        }
        println!();
        // Initialize each member project (creates .ax/ + index).
        for m in &members {
            let member_root = root.join(&m.path);
            if !member_root.is_dir() {
                eprintln!("{}", dim(format!("skip missing member: {}", m.path)));
                continue;
            }
            println!(
                "{}",
                info_line(format!("Initializing member {}", tildify(&member_root)))
            );
            Box::pin(run_inner(
                Some(member_root.to_string_lossy().to_string()),
                false,
                false,
                interactive,
                seeding,
            ))
            .await?;
            println!();
        }
        run_savings_setup().await;
        return Ok(());
    }

    let already_initialized = is_initialized(&root);

    println!();
    if already_initialized {
        println!(
            "{}",
            info_line(format!("ax already initialized in {}", tildify(&root)))
        );
        println!(
            "  {}",
            dim("Running incremental sync — use `ax index` for a full re-index.")
        );
    } else {
        println!(
            "{}",
            info_line(format!("Initializing ax in {}", tildify(&root)))
        );
        println!(
            "  {}",
            dim("Large projects take several minutes — progress updates below.")
        );
    }
    println!();

    let ax_dir = root.join(".ax");
    ax_policy::ensure_ax_share_gitignore(&root).map_err(|e| format!(".ax/.gitignore: {e}"))?;
    // Optional skills and rules: ax works without any of them. The selection
    // is settled (picker, options, or clean) before anything is seeded.
    let seeding_report = crate::commands::seeding_cmd::configure_for_init(
        &root,
        seeding,
        interactive,
        already_initialized,
    )?;
    let seed = seed_step("Default policy", ax_policy::seed_default_policy(&ax_dir));
    if let Err(e) = choose_agents_dir_for_init(&root, interactive) {
        eprintln!("{}", dim(format!("Policy directory prompt skipped: {e}")));
    }
    let cursor = seed_step(
        "Cursor skills",
        ax_policy::seed_project_cursor_skills(&root),
    );
    let global_policy = seed_step("Global policy", ax_policy::seed_global_policy());
    match choose_stacks_for_init(&root, interactive) {
        Ok(selected) => match ax_policy::replace_selection(&root, &selected, false) {
            Ok(report) => {
                if selected.is_empty() {
                    println!("{}", ok_line("Core policy only (no stacks)"));
                } else if !report.stacks.is_empty() {
                    println!(
                        "{}",
                        ok_line(format!("Stacks: {}", report.stacks.join(", ")))
                    );
                }
            }
            Err(e) => eprintln!("{}", dim(format!("Stack apply skipped: {e}"))),
        },
        Err(e) => eprintln!("{}", dim(format!("Stack prompt skipped: {e}"))),
    }
    let ides = choose_ides_for_init(&root, interactive)?;
    // Record the integrations before anything is seeded: the IDE bootstrap
    // below writes surfaces only for recorded integrations and mode.
    let integrations = record_ide_choice(&root, &ides, mode)?;
    if ax_policy::read_configured_stacks(&root)
        .iter()
        .any(|id| id == "dotnet")
    {
        if let Err(e) = store_dotnet_code_review_in_global_db(&root).await {
            eprintln!("{}", dim(format!("Global skill store skipped: {e}")));
        }
    }
    let project_name = root.file_name().and_then(|n| n.to_str());
    let ship = seed_step(
        "Command Center config",
        ax_ship::seed_ship_config(&ax_dir, project_name),
    );
    let ide = seed_step("IDE bootstrap", ax_policy::seed_ide_agent_workflow(&root));
    // P05-R06-F06: in a cli-only project the seed above only withdraws the
    // MCP family; the CLI-only surfaces of the recorded integrations are
    // written or refreshed here.
    let cli = seed_step(
        "CLI-only instructions",
        crate::installer::reseed_cli_only(&root, false),
    );
    let sync = seed_step(
        "Startup protocol",
        ax_policy::sync_instructions(&ax_dir, true),
    );
    if let Some(s) = &seed {
        print_files(
            format!(
                "Seeded {} default policy file(s) in .ax/policy/",
                s.created.len()
            ),
            &s.created,
            "",
        );
    }
    if let Some(c) = &cursor {
        print_files(
            format!(
                "Seeded {} baseline Cursor skill(s) in .cursor/skills/",
                c.created.len()
            ),
            &c.created,
            "",
        );
    }
    if let Some(g) = &global_policy {
        print_files(
            format!(
                "Seeded {} global policy skill(s) in ~/.ax/global_policy/skills/",
                g.created.len()
            ),
            &g.created,
            "",
        );
    }
    if let Some(s) = &ship {
        print_files(
            format!(
                "Seeded Command Center config (.ax/{})",
                s.created.join(", .ax/")
            ),
            &s.created,
            ".ax/",
        );
    }
    if let Some(i) = &ide {
        if i.created.is_empty() {
            print_files(
                format!("Updated {} IDE bootstrap file(s)", i.updated.len()),
                &i.updated,
                "",
            );
        } else {
            print_files(
                format!("Seeded {} IDE bootstrap file(s)", i.created.len()),
                &i.created,
                "",
            );
        }
        if !i.kept.is_empty() {
            print_files(
                format!(
                    "Kept {} edited ax block(s); `ax policy sync --fix --force-ide` replaces them",
                    i.kept.len()
                ),
                &i.kept,
                "",
            );
        }
    }
    if let Some(c) = &cli {
        print_files(
            format!("Seeded {} CLI-only instruction file(s)", c.created.len()),
            &c.created,
            "",
        );
        print_files(
            format!("Updated {} CLI-only instruction file(s)", c.updated.len()),
            &c.updated,
            "",
        );
        print_files(
            format!(
                "Kept {} CLI-only instruction file(s); `ax policy sync --fix --force` replaces edited ones",
                c.kept.len()
            ),
            &c.kept,
            "",
        );
        for note in &c.notes {
            println!("{}", warn_line(note));
        }
    }
    // P05-C01-A-F06: once, when the Cline rules follow `antigravity`.
    if let Some(notice) = ax_policy::ide_seed::cline_migration_notice(&root) {
        println!("{}", warn_line(notice));
    }
    if let Some(s) = &sync {
        print_files(
            format!("Ensured {} startup protocol file(s)", s.fixed.len()),
            &s.fixed,
            "",
        );
    }

    for line in offload_init_lines(ax_reasoning::read_offload_config().url.as_deref(), |key| {
        std::env::var(key)
            .ok()
            .is_some_and(|v| !v.trim().is_empty())
    }) {
        println!("{line}");
    }
    println!();

    let mut ax = if already_initialized {
        ax_core::Ax::open(&root).await.map_err(|e| e.to_string())?
    } else {
        ax_core::Ax::init(&root).await.map_err(|e| e.to_string())?
    };

    // An ax server that is updating this index already does what the sync
    // would do. Waiting for its lock (up to 3 minutes) and then failing helps
    // nobody, so the sync is left to it.
    let indexing_elsewhere = if already_initialized {
        ax_utils::file_lock::live_holder(&ax_dir).filter(|pid| *pid != Some(std::process::id()))
    } else {
        None
    };
    if let Some(holder) = indexing_elsewhere {
        let who = match holder {
            Some(pid) => format!("PID {pid} (an ax server)"),
            None => "another ax process".to_string(),
        };
        println!(
            "{}",
            info_line(format!(
                "The index is being updated by {who}; init leaves the sync to it."
            ))
        );
    }
    let progress = if indexing_elsewhere.is_some() {
        None
    } else {
        index_progress_bar(false)
    };
    let on_progress = progress
        .as_ref()
        .map(|pb| index_progress_callback(Arc::clone(pb)));
    let indexed = if indexing_elsewhere.is_some() {
        Ok(ax_extraction::orchestrator::IndexResult {
            files_indexed: 0,
            duration_ms: 0,
        })
    } else if already_initialized {
        ax.sync(IndexOptions::default(), on_progress).await
    } else {
        ax.index_all(IndexOptions::default(), on_progress).await
    };
    // Close the progress bar before reporting an indexing error.
    finish_progress_bar(progress);
    let result = indexed.map_err(|e| e.to_string())?;
    if already_initialized && seeding_report.changed() {
        if let Err(e) = ax_policy::seeding::reindex(ax.db_pool(), &root, &seeding_report).await {
            eprintln!("{}", dim(format!("Policy re-index skipped: {e}")));
        }
    }

    if indexing_elsewhere.is_some() {
        // Reported above.
    } else if already_initialized {
        let summary = if result.files_indexed == 0 {
            ok_line("Already up to date")
        } else {
            ok_line(format!(
                "Synced {} file(s) in {}",
                result.files_indexed,
                format_duration_ms(result.duration_ms)
            ))
        };
        println!("{}", summary);
    } else {
        println!(
            "{}",
            ok_line(format!(
                "Indexed {} files in {}",
                result.files_indexed,
                format_duration_ms(result.duration_ms)
            ))
        );
    }

    match ax_policy::apply(&root, false) {
        Ok(report) => {
            println!(
                "{}",
                ok_line(format!(
                    "Architecture seed {} (+{} entities, +{} rules)",
                    report.seed_version, report.entities_created, report.rules_created
                ))
            );
        }
        Err(err) => return Err(format!("architecture seed failed: {err}")),
    }

    // Database policy mode — always merge from disk so ~/.ax/global_policy/ stays in ax.db.
    let force_policy = true;
    match ax.index_policy(force_policy).await {
        Ok(policy) => {
            if policy.rules_indexed > 0 || policy.skills_indexed > 0 {
                println!(
                    "{}",
                    ok_line(format!(
                        "Policy indexed {} rules, {} skills (startup protocol via ax_preflight)",
                        policy.rules_indexed, policy.skills_indexed
                    ))
                );
            }
        }
        Err(e) => {
            eprintln!("{}", dim(format!("Policy index skipped: {e}")));
        }
    }

    if let Some(location) = seeding.shared_policy.as_deref() {
        if let Err(e) = crate::commands::shared_policy::add(location, None) {
            eprintln!(
                "{}",
                warn_line(format!("Shared policy not registered: {e}"))
            );
        }
    }
    if seeding.no_hooks {
        println!(
            "{}",
            info_line("Git hooks skipped (--no-hooks); run `ax sync` or `ax sync --watch` to keep the index fresh.")
        );
    } else if let HookInstall::ManagedElsewhere(dir) =
        install_git_sync_hooks(&root).map_err(|e| e.to_string())?
    {
        eprintln!(
            "{}",
            warn_line(format!(
                "Git hooks are managed in {} (core.hooksPath); ax did not add its sync hooks. \
                 Add `ax sync --quiet` to that tool's post-commit, post-merge and post-checkout hooks, \
                 or run `ax sync --watch`.",
                dir.display()
            ))
        );
    }
    if let Ok(mut t) = ax_telemetry::telemetry().lock() {
        t.record_lifecycle(
            "index",
            serde_json::json!({
                "languages": [],
                "file_count_bucket": ax_telemetry::bucket_file_count(result.files_indexed),
                "duration_bucket": ax_telemetry::bucket_duration(result.duration_ms),
            }),
        );
        t.persist_sync();
    }
    ax_telemetry::flush_global(ax_telemetry::DEFAULT_FLUSH_TIMEOUT_MS).await;

    apply_ide_choice(&root, ides, &integrations)?;
    if savings {
        run_savings_setup().await;
    }
    Ok(())
}

/// What `ax init` says about LLM offload. Init never switches offload on: it sends explore
/// text (project source) to an outside model, so the user turns it on with
/// `ax offload set-endpoint`. An API key in the environment only produces that hint.
fn offload_init_lines(configured_url: Option<&str>, has_key: impl Fn(&str) -> bool) -> Vec<String> {
    if let Some(url) = configured_url.map(str::trim).filter(|u| !u.is_empty()) {
        return vec![ok_line(format!(
            "Offload on: {url} (turn off with: ax offload clear)"
        ))];
    }
    let mut lines = vec![dim("Offload is off: explore text stays on this machine.")];
    let found = ax_reasoning::OFFLOAD_PROVIDERS
        .iter()
        .find(|p| p.key_env.is_some_and(&has_key));
    if let Some(provider) = found {
        let key_env = provider.key_env.unwrap_or_default();
        lines.push(format!(
            "  {} found {key_env}; to send explore text to {} run: ax offload set-endpoint {} --key-env {key_env}",
            dim("·"),
            provider.name,
            provider.url,
        ));
    } else {
        lines.push(format!(
            "  {} to use an outside model run: ax offload set-endpoint <url> --key-env <VAR>",
            dim("·")
        ));
    }
    lines
}

/// Ask for the on-disk rules/skills folder when `policy.agentsDir` is unset.
/// A non-interactive run saves the default `.agents`.
fn choose_agents_dir_for_init(root: &std::path::Path, interactive: bool) -> Result<(), String> {
    if ax_policy::configured_agents_dir(root).is_some() {
        return Ok(());
    }
    let name = if interactive && std::io::IsTerminal::is_terminal(&std::io::stdin()) {
        println!(
            "{}",
            info_line("Where should ax store rule and skill files?")
        );
        println!(
            "  {}",
            dim("Press Enter for .agents, or type another folder name.")
        );
        print!("Directory [.agents]: ");
        let _ = std::io::Write::flush(&mut std::io::stdout());
        let mut line = String::new();
        std::io::stdin()
            .read_line(&mut line)
            .map_err(|e| e.to_string())?;
        ax_policy::validate_agents_dir_name(&line)?
    } else {
        ax_policy::DEFAULT_AGENTS_DIR.to_string()
    };
    let saved = ax_policy::write_project_agents_dir(root, &name)?;
    println!("{}", ok_line(format!("Policy files directory: {saved}")));
    Ok(())
}

const STACK_GROUPS: &[(&str, &[&str])] = &[
    ("Platforms", &["dotnet", "java", "kotlin", "scala"]),
    (
        "Web",
        &[
            "javascript",
            "typescript",
            "react",
            "nextjs",
            "angular",
            "vue",
            "svelte",
            "astro",
        ],
    ),
    ("PHP", &["php", "laravel", "drupal"]),
    ("CMS", &["sitecore", "optimizely"]),
    ("Systems", &["rust", "go", "c", "cpp", "swift", "objc"]),
    (
        "Languages",
        &["python", "ruby", "dart", "lua", "luau", "r", "pascal"],
    ),
];

fn grouped_stacks(catalog: &[ax_policy::StackInfo]) -> Vec<(String, &ax_policy::StackInfo)> {
    let mut ordered = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for (group, ids) in STACK_GROUPS {
        for id in *ids {
            if let Some(stack) = catalog.iter().find(|stack| stack.id == *id) {
                ordered.push(((*group).to_string(), stack));
                seen.insert(stack.id.as_str());
            }
        }
    }
    for stack in catalog {
        if seen.insert(stack.id.as_str()) {
            ordered.push(("Other".to_string(), stack));
        }
    }
    ordered
}

pub(crate) struct StackMenuLine {
    item: Option<usize>,
    text: String,
}

/// One selectable row in an init checklist menu.
pub(crate) struct MenuItem {
    pub(crate) group: String,
    pub(crate) id: String,
    pub(crate) note: String,
}

fn stack_items(grouped: &[(String, &ax_policy::StackInfo)]) -> Vec<MenuItem> {
    grouped
        .iter()
        .map(|(group, stack)| MenuItem {
            group: group.clone(),
            id: stack.id.clone(),
            note: stack.description.clone(),
        })
        .collect()
}

#[cfg(test)]
fn stack_menu_lines(
    grouped: &[(String, &ax_policy::StackInfo)],
    checked: &[bool],
    cursor: usize,
) -> Vec<StackMenuLine> {
    menu_lines(&stack_items(grouped), checked, cursor)
}

pub(crate) fn menu_lines(
    items: &[MenuItem],
    checked: &[bool],
    cursor: usize,
) -> Vec<StackMenuLine> {
    let mut lines = Vec::new();
    let mut last_group = "";
    for (index, item) in items.iter().enumerate() {
        if item.group != last_group {
            lines.push(StackMenuLine {
                item: None,
                text: format!("  {}", item.group.yellow().bold()),
            });
            last_group = &item.group;
        }
        let active = index == cursor;
        let pointer = if active {
            "❯".cyan().bold().to_string()
        } else {
            " ".to_string()
        };
        let mark = if checked[index] {
            "[x]".green().bold().to_string()
        } else {
            "[ ]".dimmed().to_string()
        };
        // Pad before styling: escape sequences would count toward the width.
        let padded = format!("{:<12}", item.id);
        let id = if active {
            padded.cyan().bold()
        } else {
            padded.cyan()
        };
        lines.push(StackMenuLine {
            item: Some(index),
            text: format!("{pointer} {mark} {id} {}", item.note.dimmed()),
        });
    }
    lines
}

/// The next row at or after `from` (wrapping) whose id or note contains
/// `needle`, case-insensitively.
pub(crate) fn find_menu_item(items: &[MenuItem], from: usize, needle: &str) -> Option<usize> {
    let needle = needle.to_ascii_lowercase();
    if needle.is_empty() || items.is_empty() {
        return None;
    }
    (0..items.len())
        .map(|i| (from + i) % items.len())
        .find(|&i| {
            items[i].id.to_ascii_lowercase().contains(&needle)
                || items[i].note.to_ascii_lowercase().contains(&needle)
        })
}

/// Toggle every row of the cursor's group: all on unless all are on already.
pub(crate) fn toggle_menu_group(items: &[MenuItem], checked: &mut [bool], cursor: usize) {
    let Some(group) = items.get(cursor).map(|i| i.group.clone()) else {
        return;
    };
    let rows: Vec<usize> = (0..items.len())
        .filter(|&i| items[i].group == group)
        .collect();
    let on = !rows.iter().all(|&i| checked[i]);
    for i in rows {
        checked[i] = on;
    }
}

/// Arrow keys move the cursor. Space toggles. `a` checks all, `n` none, `g`
/// the cursor's group; `/` jumps to a row by text. Enter confirms. Esc keeps
/// the defaults that were already checked.
pub(crate) fn prompt_menu(checked: &mut [bool], items: &[MenuItem]) -> Result<(), String> {
    let term = console::Term::stderr();
    let original = checked.to_vec();
    let mut cursor = 0;
    let mut top = 0usize;
    let mut drawn = 0usize;
    let _ = term.hide_cursor();
    let result = loop {
        let lines = menu_lines(items, checked, cursor);
        let page = (term.size().0 as usize).saturating_sub(8).clamp(8, 18);
        let cursor_line = lines
            .iter()
            .position(|line| line.item == Some(cursor))
            .unwrap_or(0);
        if cursor_line < top {
            top = cursor_line;
        } else if cursor_line >= top + page {
            top = cursor_line + 1 - page;
        }
        if drawn > 0 {
            let _ = term.clear_last_lines(drawn);
        }
        let mut shown = 0usize;
        for line in lines.iter().skip(top).take(page) {
            let _ = term.write_line(&line.text);
            shown += 1;
        }
        let _ = term.write_line(&dim(
            "↑↓/jk move  space toggle  a all  n none  g group  / find  enter confirm  esc keep defaults",
        ));
        shown += 1;
        drawn = shown;
        let key = match term.read_key() {
            Ok(key) => key,
            Err(err) => break Err(err.to_string()),
        };
        match key {
            console::Key::ArrowUp | console::Key::Char('k') => {
                cursor = cursor.saturating_sub(1);
            }
            console::Key::ArrowDown | console::Key::Char('j') => {
                if cursor + 1 < items.len() {
                    cursor += 1;
                }
            }
            console::Key::PageUp | console::Key::Char('u') => {
                cursor = cursor.saturating_sub(page);
            }
            console::Key::PageDown | console::Key::Char('d') => {
                cursor = (cursor + page).min(items.len().saturating_sub(1));
            }
            console::Key::Home => cursor = 0,
            console::Key::End => cursor = items.len().saturating_sub(1),
            console::Key::Char(' ') => checked[cursor] = !checked[cursor],
            console::Key::Char('a') => checked.iter_mut().for_each(|c| *c = true),
            console::Key::Char('n') => checked.iter_mut().for_each(|c| *c = false),
            console::Key::Char('g') => toggle_menu_group(items, checked, cursor),
            console::Key::Char('/') => {
                let _ = term.show_cursor();
                let _ = term.write_str("find: ");
                let needle = term.read_line().unwrap_or_default();
                let _ = term.clear_last_lines(1);
                let _ = term.hide_cursor();
                if let Some(found) = find_menu_item(items, cursor + 1, needle.trim()) {
                    cursor = found;
                }
            }
            console::Key::Enter => break Ok(()),
            console::Key::Escape => {
                checked.copy_from_slice(&original);
                break Ok(());
            }
            _ => {}
        }
    };
    let _ = term.show_cursor();
    result
}

/// Ask which stacks to install. Runs on every `ax init`, including a second run.
/// A non-interactive stdin keeps the saved selection so CI does not block.
fn choose_stacks_for_init(
    root: &std::path::Path,
    interactive: bool,
) -> Result<Vec<String>, String> {
    let current = ax_policy::read_configured_stacks(root);
    let detected: Vec<String> = ax_policy::detect_stacks(root)
        .into_iter()
        .map(|d| d.id)
        .collect();
    if !interactive || !std::io::IsTerminal::is_terminal(&std::io::stdin()) {
        return Ok(current);
    }
    let catalog = ax_policy::stack_catalog_list();
    let grouped = grouped_stacks(&catalog);
    println!("{}", info_line("Which stacks should this project use?"));
    if !detected.is_empty() {
        let names = detected
            .iter()
            .map(|id| id.green().bold().to_string())
            .collect::<Vec<_>>()
            .join(", ");
        println!("  {} {names}", "Detected:".dimmed());
    }
    let mut checked: Vec<bool> = grouped
        .iter()
        .map(|(_, stack)| {
            current.iter().any(|id| id == &stack.id) || detected.iter().any(|id| id == &stack.id)
        })
        .collect();
    if let Err(err) = prompt_menu(&mut checked, &stack_items(&grouped)) {
        println!(
            "  {}",
            dim(format!(
                "Menu unavailable ({err}). Type ids separated by spaces, or 'none'."
            ))
        );
        print!("Stacks: ");
        let _ = std::io::Write::flush(&mut std::io::stdout());
        let mut line = String::new();
        std::io::stdin()
            .read_line(&mut line)
            .map_err(|e| e.to_string())?;
        return ax_policy::parse_stack_choice(&line, &current, &detected);
    }
    let ids: Vec<String> = grouped
        .iter()
        .zip(checked)
        .filter(|(_, on)| *on)
        .map(|((_, stack), _)| stack.id.clone())
        .collect();
    ax_policy::resolve_stacks(&ids)
}

/// The IDE answer, asked right after stacks and applied at the end of init.
struct IdeChoice {
    chosen: Vec<String>,
    /// False without a terminal: nothing is saved or removed then.
    asked: bool,
}

fn ide_items(detected: &[String]) -> Vec<MenuItem> {
    ax_installer::ide_groups()
        .into_iter()
        .map(|(group, id)| {
            let name = ax_installer::display_name(id);
            let found = detected.iter().any(|d| d == id);
            MenuItem {
                group: group.to_string(),
                id: id.to_string(),
                note: if found {
                    format!("{name} (found)")
                } else {
                    name.to_string()
                },
            }
        })
        .collect()
}

/// Answers the IDE question without a terminal (scripts, tests); treated like a typed answer.
const ANSWER_ENV: &str = "AX_INIT_IDES";

/// Ask which IDEs to connect. Without a terminal, keep the saved list (or the found IDEs).
fn choose_ides_for_init(root: &std::path::Path, interactive: bool) -> Result<IdeChoice, String> {
    let raw = ax_policy::read_project_ides(root);
    let saved = raw.as_deref().map(|list| {
        let (known, unknown) = ax_installer::known_ides(list);
        if !unknown.is_empty() {
            eprintln!(
                "{}",
                dim(format!(
                    "Ignoring unknown saved IDE(s): {}",
                    unknown.join(", ")
                ))
            );
        }
        known
    });
    let detected: Vec<String> = ax_installer::TARGETS
        .iter()
        .filter(|id| ax_installer::is_detected(id))
        .map(|id| id.to_string())
        .collect();
    let defaults = ax_installer::ide_defaults(saved.as_deref(), &detected);
    if let Ok(answer) = std::env::var(ANSWER_ENV) {
        let chosen = ax_installer::parse_ide_choice(&answer, &defaults)?;
        return Ok(IdeChoice {
            chosen,
            asked: true,
        });
    }
    if !interactive || !std::io::IsTerminal::is_terminal(&std::io::stdin()) {
        return Ok(IdeChoice {
            chosen: defaults,
            asked: false,
        });
    }
    let items = ide_items(&detected);
    println!("{}", info_line("Which IDEs and agents should ax connect?"));
    let mut checked: Vec<bool> = items.iter().map(|i| defaults.contains(&i.id)).collect();
    let chosen = match prompt_menu(&mut checked, &items) {
        Ok(()) => items
            .iter()
            .zip(checked)
            .filter(|(_, on)| *on)
            .map(|(i, _)| i.id.clone())
            .collect(),
        Err(err) => {
            println!(
                "  {}",
                dim(format!(
                    "Menu unavailable ({err}). Type ids separated by spaces, or 'none'."
                ))
            );
            print!("IDEs: ");
            let _ = std::io::Write::flush(&mut std::io::stdout());
            let mut line = String::new();
            std::io::stdin()
                .read_line(&mut line)
                .map_err(|e| e.to_string())?;
            ax_installer::parse_ide_choice(&line, &defaults)?
        }
    };
    Ok(IdeChoice {
        chosen,
        asked: true,
    })
}

/// Save the answer as the project's integrations (`agents.ides`,
/// `agents.mode`, P05) and return them.
///
/// A run that asked nothing (no terminal answer and no `AX_INIT_IDES`)
/// records only a mode given with `--mode`. Without `--mode` the project's
/// mode stays (P05-R06-F03): the recorded one, or `cli-only` for an
/// `ax install --mode cli-only` from before the mode was recorded
/// (`ax_policy::ide_seed::project_mode`); only `--mode mcp` switches a
/// cli-only project to MCP. This runs before the IDE bootstrap is seeded, so
/// the first `ax init` writes the surfaces of the chosen IDEs.
fn record_ide_choice(
    root: &std::path::Path,
    choice: &IdeChoice,
    mode: Option<ax_policy::config::Mode>,
) -> Result<ax_policy::config::Integrations, String> {
    let mut integrations = ax_policy::config::integrations(root);
    if choice.asked {
        integrations.ides = choice.chosen.clone();
        integrations.recorded = true;
    }
    integrations.mode = mode.unwrap_or_else(|| ax_policy::ide_seed::project_mode(root));
    if choice.asked || mode.is_some() {
        ax_policy::config::record_integrations(root, &integrations)?;
    }
    Ok(integrations)
}

/// Remove ax from IDEs that were dropped and connect the chosen ones, in the
/// mode [`record_ide_choice`] recorded.
fn apply_ide_choice(
    root: &std::path::Path,
    choice: IdeChoice,
    integrations: &ax_policy::config::Integrations,
) -> Result<(), String> {
    if choice.asked {
        let configured: Vec<String> = ax_installer::agent_status(root)?
            .into_iter()
            .filter(|s| s.configured)
            .map(|s| s.id)
            .collect();
        let dropped = ax_installer::ides_to_remove(&configured, &choice.chosen);
        if !dropped.is_empty() {
            for report in ax_installer::uninstall_targets(root, &dropped)? {
                let mut seen = std::collections::HashSet::new();
                let files: Vec<String> = report
                    .files
                    .iter()
                    .map(|f| tildify(&f.path))
                    .filter(|p| seen.insert(p.clone()))
                    .collect();
                let what = if files.is_empty() {
                    "nothing to remove".to_string()
                } else {
                    files.join(", ")
                };
                println!(
                    "{}",
                    ok_line(format!("Removed ax from {}: {what}", report.display_name))
                );
            }
        }
    }
    if choice.chosen.is_empty() {
        ax_installer::ensure_global_config();
        println!(
            "{}",
            ok_line("No IDEs chosen; ax is not connected to any IDE")
        );
        return Ok(());
    }
    run_installer(
        root,
        InstallOptions {
            yes: true,
            install_all: false,
            targets: choice.chosen,
            cli_only: integrations.mode == ax_policy::config::Mode::CliOnly,
            // P05-C01-A-F04: `record_ide_choice` recorded the mode when it
            // was answered or given; nothing else is recorded here.
            record_mode: false,
        },
    )
}

async fn store_dotnet_code_review_in_global_db(
    project_root: &std::path::Path,
) -> Result<(), String> {
    let path = ax_policy::agents_dir(project_root)
        .join("skills")
        .join("dotnet-code-review")
        .join("SKILL.md");
    let raw = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    let doc = ax_policy::parse_skill_file(&path, &raw).map_err(|e| format!("{e:?}"))?;
    ax_global_db::policy::upsert_machine_skill(&doc.frontmatter.name, &global_skill_payload(&doc))
        .await
        .map_err(|e| e.to_string())?;
    println!(
        "{}",
        ok_line("Stored dotnet-code-review in ~/.ax/global.db")
    );
    Ok(())
}

fn global_skill_payload(doc: &ax_policy::PolicySkillDoc) -> serde_json::Value {
    let fm = &doc.frontmatter;
    serde_json::json!({
        "name": fm.name,
        "description": fm.description,
        "alwaysApply": fm.always_apply,
        "triggers": fm.triggers,
        "tags": fm.tags,
        "priority": fm.priority,
        "body": doc.body,
        "sourcePath": "global.db",
        "enabled": fm.enabled,
        "status": fm.status,
        "scope": "company",
    })
}

/// Store the seeded machine skills (`ax_policy::global_db_seed_skills`) in `db_path`
/// under the `machine_root` project. Returns the stored skill names. Only the
/// tests use it; `ax install` goes through the blocking wrapper.
#[cfg(test)]
pub(crate) async fn store_seeded_skills_in_global_db(
    db_path: &std::path::Path,
    machine_root: &std::path::Path,
) -> Result<Vec<String>, String> {
    store_global_db_skills(
        db_path,
        machine_root,
        &ax_policy::global_db_seed_skills(),
        &[],
    )
    .await
}

/// Store the machine skills the selection enables in `~/.ax/global.db` (never
/// over an existing row) and remove the rows of those it switched off.
pub(crate) async fn store_global_db_skills(
    db_path: &std::path::Path,
    machine_root: &std::path::Path,
    enabled: &[(&'static str, &'static str)],
    disabled: &[&'static str],
) -> Result<Vec<String>, String> {
    let pool = ax_global_db::open_and_init(db_path)
        .await
        .map_err(|e| format!("{e:#}"))?;
    let result = async {
        let project_id = ax_global_db::policy::ensure_project(&pool, machine_root)
            .await
            .map_err(|e| format!("{e:#}"))?;
        for name in disabled {
            // The delete records a revision, so the last body can come back.
            ax_global_db::policy::delete_policy_item_from(
                &pool,
                project_id,
                ax_global_db::policy::PolicyKind::Skills,
                name,
                "seeding",
            )
            .await
            .map_err(|e| format!("{e:#}"))?;
        }
        let mut stored = Vec::new();
        for (name, raw) in enabled.iter().copied() {
            if ax_global_db::policy::global_policy_item_exists(
                &pool,
                ax_global_db::policy::PolicyKind::Skills,
                name,
            )
            .await
            .map_err(|e| format!("{e:#}"))?
            {
                continue;
            }
            let path = std::path::Path::new(name).join("SKILL.md");
            let doc =
                ax_policy::parse_skill_file(&path, raw).map_err(|e| format!("{name}: {e:?}"))?;
            ax_global_db::policy::upsert_policy_item(
                &pool,
                project_id,
                ax_global_db::policy::PolicyKind::Skills,
                name,
                &global_skill_payload(&doc),
            )
            .await
            .map_err(|e| format!("{e:#}"))?;
            stored.push(name.to_string());
        }
        Ok(stored)
    }
    .await;
    pool.close().await;
    result
}

/// Blocking wrapper for sync callers (`ax install`). Runs on its own thread and
/// runtime, so it works inside or outside an async context.
pub(crate) fn store_seeded_skills_in_global_db_blocking() -> Result<Vec<String>, String> {
    let db = ax_global_db::global_db_path().map_err(|e| e.to_string())?;
    let machine = ax_utils::paths::home_dir()
        .ok_or("no home dir")?
        .join(".ax");
    store_seeded_skills_blocking_at(
        db,
        machine,
        ax_policy::global_db_seed_skills_enabled(),
        ax_policy::global_db_seed_skills_disabled(),
    )
}

fn store_seeded_skills_blocking_at(
    db: std::path::PathBuf,
    machine: std::path::PathBuf,
    enabled: Vec<(&'static str, &'static str)>,
    disabled: Vec<&'static str>,
) -> Result<Vec<String>, String> {
    std::thread::spawn(move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?
            .block_on(store_global_db_skills(&db, &machine, &enabled, &disabled))
    })
    .join()
    .map_err(|_| "global.db store thread panicked".to_string())?
}

/// Cursor savings hook plus a full log import. Failures stay visible and do not undo init.
async fn run_savings_setup() {
    if let Err(e) = crate::commands::savings::run_hook_install() {
        eprintln!("{}", dim(format!("Savings hook install skipped: {e}")));
    }
    if let Err(e) = crate::commands::savings::run_import(false, false, true).await {
        eprintln!("{}", dim(format!("Savings import skipped: {e}")));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strip_ansi(text: &str) -> String {
        let mut out = String::new();
        let mut chars = text.chars();
        while let Some(c) = chars.next() {
            if c == '\u{1b}' {
                for c in chars.by_ref() {
                    if c == 'm' {
                        break;
                    }
                }
            } else {
                out.push(c);
            }
        }
        out
    }

    fn menu(rows: &[(&str, &str, &str)]) -> Vec<MenuItem> {
        rows.iter()
            .map(|(group, id, note)| MenuItem {
                group: group.to_string(),
                id: id.to_string(),
                note: note.to_string(),
            })
            .collect()
    }

    #[test]
    fn menu_find_wraps_and_matches_id_or_note() {
        let items = menu(&[
            ("rules", "utf8-no-bom", "No byte order mark"),
            ("skills", "tdd", "Test-driven development"),
            ("skills", "startup", "Session start"),
        ]);
        assert_eq!(find_menu_item(&items, 0, "TDD"), Some(1));
        assert_eq!(find_menu_item(&items, 2, "byte order"), Some(0), "wraps");
        assert_eq!(find_menu_item(&items, 0, "nothing"), None);
        assert_eq!(find_menu_item(&items, 0, ""), None);
    }

    #[test]
    fn menu_group_toggle_turns_all_on_then_all_off() {
        let items = menu(&[("rules", "a", ""), ("skills", "b", ""), ("skills", "c", "")]);
        let mut checked = vec![false, true, false];
        toggle_menu_group(&items, &mut checked, 2);
        assert_eq!(checked, [false, true, true], "partly on: all on");
        toggle_menu_group(&items, &mut checked, 1);
        assert_eq!(checked, [false, false, false], "all on: all off");
        toggle_menu_group(&items, &mut checked, 9);
        assert_eq!(
            checked,
            [false, false, false],
            "cursor past the end: no change"
        );
    }

    #[test]
    fn stack_menu_text_is_stable() {
        let stack = |id: &str, description: &str| ax_policy::StackInfo {
            id: id.into(),
            version: "1".into(),
            description: description.into(),
            depends_on: Vec::new(),
            files: 0,
        };
        let (rust, go, ts) = (
            stack("rust", "Rust rules"),
            stack("go", "Go rules"),
            stack("typescript", "TS rules"),
        );
        let grouped = vec![
            ("Systems".to_string(), &rust),
            ("Systems".to_string(), &go),
            ("Web".to_string(), &ts),
        ];
        let text: Vec<(Option<usize>, String)> =
            stack_menu_lines(&grouped, &[true, false, false], 1)
                .into_iter()
                .map(|l| (l.item, strip_ansi(&l.text)))
                .collect();
        assert_eq!(
            text,
            vec![
                (None, "  Systems".to_string()),
                (Some(0), "  [x] rust         Rust rules".to_string()),
                (Some(1), "❯ [ ] go           Go rules".to_string()),
                (None, "  Web".to_string()),
                (Some(2), "  [ ] typescript   TS rules".to_string()),
            ]
        );
    }

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("ax-init-{name}-{}", std::process::id()));
        cleanup(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn cleanup(dir: &std::path::Path) {
        // A leftover temp dir only costs disk space; it must not fail the test.
        let _ = std::fs::remove_dir_all(dir);
    }

    async fn skill_rows(db: &std::path::Path, item_id: &str) -> Vec<(String, String)> {
        let pool = ax_global_db::open_and_init(db).await.unwrap();
        let rows: Vec<(String, String)> =
            sqlx::query_as("SELECT item_id, payload FROM global_policy_skills WHERE item_id = ?")
                .bind(item_id)
                .fetch_all(&pool)
                .await
                .unwrap();
        pool.close().await;
        rows
    }

    #[tokio::test]
    async fn seeded_skills_are_stored_once_as_company_skills() {
        let dir = temp_dir("global-db");
        let db = dir.join("global.db");
        let machine = dir.join(".ax");
        let stored = store_seeded_skills_in_global_db(&db, &machine)
            .await
            .unwrap();
        assert_eq!(
            stored,
            vec!["review-loop".to_string(), "pr-review-comments".to_string()]
        );
        // Customize the stored body, then re-run seed — must not overwrite.
        {
            let pool = ax_global_db::open_and_init(&db).await.unwrap();
            let project_id = ax_global_db::policy::ensure_project(&pool, &machine)
                .await
                .unwrap();
            let mut payload: serde_json::Value =
                serde_json::from_str(&skill_rows(&db, "review-loop").await[0].1).unwrap();
            payload["body"] = serde_json::json!("CUSTOM REVIEW LOOP BODY");
            ax_global_db::policy::upsert_policy_item(
                &pool,
                project_id,
                ax_global_db::policy::PolicyKind::Skills,
                "review-loop",
                &payload,
            )
            .await
            .unwrap();
            pool.close().await;
        }
        let second = store_seeded_skills_in_global_db(&db, &machine)
            .await
            .unwrap();
        assert!(
            second.is_empty(),
            "existing company skills must not be re-seeded: {second:?}"
        );
        let rows = skill_rows(&db, "review-loop").await;
        assert_eq!(rows.len(), 1, "must not duplicate the row");
        let payload: serde_json::Value = serde_json::from_str(&rows[0].1).unwrap();
        assert_eq!(payload["name"], "review-loop");
        assert_eq!(payload["scope"], "company");
        assert_eq!(payload["body"], "CUSTOM REVIEW LOOP BODY");
        assert_eq!(skill_rows(&db, "pr-review-comments").await.len(), 1);
        cleanup(&dir);
    }

    #[tokio::test]
    async fn seeded_skills_skip_when_global_exists_under_another_machine_project() {
        let dir = temp_dir("global-db-machine");
        let db = dir.join("global.db");
        let machine_a = dir.join(".ax");
        let machine_b = dir.join("proj").join(".ax");
        std::fs::create_dir_all(&machine_b).unwrap();
        let first = store_seeded_skills_in_global_db(&db, &machine_a)
            .await
            .unwrap();
        assert_eq!(first.len(), 2, "{first:?}");
        let second = store_seeded_skills_in_global_db(&db, &machine_b)
            .await
            .unwrap();
        assert!(
            second.is_empty(),
            "must not duplicate company skills under another machine project id: {second:?}"
        );
        assert_eq!(skill_rows(&db, "review-loop").await.len(), 1);
        assert_eq!(skill_rows(&db, "pr-review-comments").await.len(), 1);
        cleanup(&dir);
    }

    #[tokio::test]
    async fn unusable_global_db_is_an_error_not_a_panic() {
        let dir = temp_dir("global-db-bad");
        let result = store_seeded_skills_in_global_db(&dir, &dir.join(".ax")).await;
        let err = result.expect_err("a directory is not a database");
        assert!(
            err.contains(&dir.display().to_string()),
            "error names the path: {err}"
        );
        cleanup(&dir);
    }

    #[test]
    fn blocking_store_works_from_inside_a_runtime() {
        let dir = temp_dir("global-db-blocking");
        let db = dir.join("global.db");
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        let result = rt.block_on(async {
            store_seeded_skills_blocking_at(
                db.clone(),
                dir.join(".ax"),
                ax_policy::global_db_seed_skills(),
                Vec::new(),
            )
        });
        assert_eq!(
            result.unwrap(),
            vec!["review-loop".to_string(), "pr-review-comments".to_string()]
        );
        assert!(db.is_file());
        cleanup(&dir);
    }
}
