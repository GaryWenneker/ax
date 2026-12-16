//! Optional skills and rules: the `ax init` options and picker, `ax configure`,
//! `ax skills …` and `ax rules …`. Every path goes through
//! `ax_policy::seeding` (the same service the MCP tool and ax-admin use).

use std::io::IsTerminal;
use std::path::{Path, PathBuf};

use ax_mcp::tools::ErrorCode;
use ax_policy::config::Mode;
use ax_policy::seeding::{
    self, Activation, ApplyReport, ComponentKind, ComponentState, Profile, Request, SeedScope,
    SeedingPlan, SelectionExport, Target,
};
use clap::{Args, Subcommand};

use crate::commands::init::{prompt_menu, MenuItem};
use crate::commands::resolve_project_root;
use crate::ui::Paint;
use crate::ui::{dim, info_line, ok_line, warn_line};

// ---------------------------------------------------------------------------
// Arguments

/// Skills and rules options of `ax init`.
#[derive(Args, Debug, Clone, Default)]
pub struct InitSeeding {
    /// Start with no optional skills or rules (the default for a new project)
    #[arg(long, conflicts_with_all = ["profile", "select", "import"])]
    pub clean: bool,
    /// Skills and rules profile: clean, recommended, full, custom or existing
    #[arg(long, value_name = "PROFILE")]
    pub profile: Option<String>,
    /// Enable these skills and rules (comma-separated ids); with --profile, on top of it
    #[arg(long, value_name = "IDS", value_delimiter = ',')]
    pub select: Vec<String>,
    /// Apply a selection saved with `ax configure --export`
    #[arg(long, value_name = "FILE")]
    pub import: Option<PathBuf>,
    /// Also enable every skill and rule of these groups (comma-separated)
    #[arg(
        long,
        value_name = "GROUPS",
        value_delimiter = ',',
        conflicts_with = "import"
    )]
    pub enable_group: Vec<String>,
    /// Switch every skill and rule of these groups off (comma-separated)
    #[arg(
        long,
        value_name = "GROUPS",
        value_delimiter = ',',
        conflicts_with = "import"
    )]
    pub disable_group: Vec<String>,
    /// How agents reach ax: mcp (default) or cli-only; recorded in ax.json
    #[arg(long, value_name = "MODE")]
    pub mode: Option<String>,
    /// Never prompt; a new project without other options starts clean
    #[arg(long)]
    pub non_interactive: bool,
    /// Do not add the git hooks that run `ax sync` after commit, merge and checkout
    #[arg(long)]
    pub no_hooks: bool,
    /// Register a shared policy folder or team policy git repo (see `ax policy shared add`)
    #[arg(long, value_name = "LOCATION")]
    pub shared_policy: Option<String>,
}

impl InitSeeding {
    fn given(&self) -> bool {
        self.clean
            || self.profile.is_some()
            || !self.select.is_empty()
            || self.import.is_some()
            || !self.enable_group.is_empty()
            || !self.disable_group.is_empty()
    }

    /// `--mode`, checked: an unknown value is an invalid-argument error.
    pub fn mode(&self) -> Result<Option<Mode>, String> {
        self.mode.as_deref().map(parse_mode).transpose()
    }
}

#[derive(Args, Debug, Clone, Default)]
pub struct ConfigureArgs {
    pub path: Option<String>,
    /// Profile: clean, recommended, full, custom or existing
    #[arg(long, value_name = "PROFILE")]
    pub profile: Option<String>,
    /// Enable exactly these ids (comma-separated); everything else is switched off
    #[arg(long, value_name = "IDS", value_delimiter = ',')]
    pub select: Vec<String>,
    /// Also enable these ids (comma-separated)
    #[arg(long, value_name = "IDS", value_delimiter = ',')]
    pub enable: Vec<String>,
    /// Switch these ids off (comma-separated)
    #[arg(long, value_name = "IDS", value_delimiter = ',')]
    pub disable: Vec<String>,
    /// Also enable every item of these groups, and what they need (comma-separated)
    #[arg(long, value_name = "GROUPS", value_delimiter = ',')]
    pub enable_group: Vec<String>,
    /// Switch every item of these groups off (comma-separated)
    #[arg(long, value_name = "GROUPS", value_delimiter = ',')]
    pub disable_group: Vec<String>,
    /// Record the selected integrations (comma-separated ids, or `none`)
    #[arg(long, value_name = "IDS", conflicts_with = "machine")]
    pub integrations: Option<String>,
    /// Record how agents reach ax: mcp or cli-only
    #[arg(long, value_name = "MODE", conflicts_with = "machine")]
    pub mode: Option<String>,
    /// Enable what newly enabled items need
    #[arg(long)]
    pub with_deps: bool,
    /// Switch off what needs an item that is switched off
    #[arg(long)]
    pub cascade: bool,
    /// Show the plan; change nothing
    #[arg(long)]
    pub dry_run: bool,
    /// Apply without asking
    #[arg(long, short = 'y')]
    pub yes: bool,
    /// Machine-readable output
    #[arg(long)]
    pub json: bool,
    /// This machine's skills and rules (~/.ax) instead of a project's
    #[arg(long)]
    pub machine: bool,
    /// Never prompt
    #[arg(long)]
    pub non_interactive: bool,
    /// Write the selection as JSON to FILE (`-` for stdout)
    #[arg(
        long,
        value_name = "FILE",
        conflicts_with_all = ["import", "integrations", "mode"]
    )]
    pub export: Option<String>,
    /// Apply a selection written by --export
    #[arg(long, value_name = "FILE")]
    pub import: Option<PathBuf>,
    /// Remove the unchanged copies ax wrote of internal items this target no
    /// longer receives (a changed file is kept); with --dry-run, only show them
    #[arg(long, conflicts_with_all = ["export", "import", "profile", "select", "enable", "disable"])]
    pub remove_internal: bool,
}

#[derive(Subcommand, Debug, Clone)]
pub enum ItemCommands {
    /// List bundled items and their state
    List {
        /// Only enabled items
        #[arg(long, conflicts_with_all = ["disabled", "available"])]
        enabled: bool,
        /// Only items switched off
        #[arg(long, conflicts_with = "available")]
        disabled: bool,
        /// Only items never selected
        #[arg(long)]
        available: bool,
        #[arg(long)]
        json: bool,
        /// This machine's items (~/.ax)
        #[arg(long)]
        machine: bool,
        /// Project directory (default: the current project)
        #[arg(long)]
        path: Option<String>,
    },
    /// Enable items (writes their files)
    Enable {
        ids: Vec<String>,
        /// Every bundled item of this kind
        #[arg(long)]
        all: bool,
        /// Also enable what they need
        #[arg(long)]
        with_deps: bool,
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        machine: bool,
        #[arg(long)]
        path: Option<String>,
    },
    /// Switch items off (an edited file is kept, never deleted)
    Disable {
        ids: Vec<String>,
        /// Every bundled item of this kind
        #[arg(long)]
        all: bool,
        /// Also switch off what needs them
        #[arg(long)]
        cascade: bool,
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        machine: bool,
        #[arg(long)]
        path: Option<String>,
    },
}

// ---------------------------------------------------------------------------
// ax init

/// Settle the project's skills and rules during `ax init`. A new project
/// without options starts clean (or asks, on a terminal); an existing one
/// keeps its selection unless options say otherwise.
pub fn configure_for_init(
    root: &Path,
    options: &InitSeeding,
    interactive: bool,
    already_initialized: bool,
) -> Result<ApplyReport, String> {
    let target = Target::project(root);
    let request = if options.given() {
        Some(init_request(options, &target, already_initialized)?)
    } else if already_initialized {
        None
    } else if interactive && !options.non_interactive && is_terminal() {
        pick(&target, false)?
    } else {
        Some(Request {
            profile: Some(Profile::Clean.as_str().into()),
            ..Default::default()
        })
    };
    let Some(request) = request else {
        // Existing project, or a cancelled picker: keep (or migrate) what is there.
        let report = seeding::reconcile(&target)?;
        print_summary(&target);
        return Ok(report);
    };
    let plan = seeding::plan_request(&target, &request, None)?;
    if plan.is_blocked() {
        print_plan(&plan);
        return Err("skills and rules: the selection has unmet dependencies".into());
    }
    let report = seeding::apply(&target, &plan)?;
    print_report(&report);
    print_summary(&target);
    Ok(report)
}

fn init_request(
    options: &InitSeeding,
    target: &Target,
    already_initialized: bool,
) -> Result<Request, String> {
    if let Some(file) = &options.import {
        return import_request(file, target);
    }
    let profile = if options.clean {
        Some(Profile::Clean.as_str().to_string())
    } else {
        options.profile.clone()
    };
    let groups_only = profile.is_none() && options.select.is_empty();
    let base = if profile.is_some() {
        Request {
            profile,
            enable: options.select.clone(),
            ..Default::default()
        }
    } else if groups_only && already_initialized {
        // Only group toggles on an existing project: on top of what it has.
        Request::default()
    } else if groups_only {
        // A new project starts clean, then the groups.
        Request {
            profile: Some(Profile::Clean.as_str().into()),
            ..Default::default()
        }
    } else {
        Request {
            select: Some(options.select.clone()),
            ..Default::default()
        }
    };
    Ok(Request {
        enable_groups: options.enable_group.clone(),
        disable_groups: options.disable_group.clone(),
        with_deps: true,
        ..base
    })
}

fn import_request(file: &Path, target: &Target) -> Result<Request, String> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let export: SelectionExport =
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))?;
    let (desired, unknown) = seeding::desired_from_export(target, &export)?;
    if !unknown.is_empty() {
        eprintln!(
            "{}",
            warn_line(format!(
                "Skipped {} id(s) this ax does not bundle: {}",
                unknown.len(),
                unknown.join(", ")
            ))
        );
    }
    Ok(Request {
        select: Some(desired.into_iter().collect()),
        with_deps: true,
        ..Default::default()
    })
}

// ---------------------------------------------------------------------------
// ax configure

pub async fn run_configure(args: ConfigureArgs) -> Result<(), String> {
    let target = target_of(args.path.clone(), args.machine)?;
    // P05-R06-F11: `--integrations` / `--mode` are checked here and recorded
    // only once the rest of the command passed its checks too.
    let change = IntegrationsChange::parse(&target, &args)?;
    if args.remove_internal {
        return remove_internal(&target, args.dry_run, args.json, change.as_ref()).await;
    }
    if let Some(dest) = &args.export {
        let export = seeding::export(&target)?;
        let text = serde_json::to_string_pretty(&export).map_err(|e| e.to_string())? + "\n";
        if dest == "-" {
            print!("{text}");
        } else {
            ax_utils::atomic_write(Path::new(dest), text.as_bytes())
                .map_err(|e| format!("{dest}: {e}"))?;
            if !args.json {
                println!("{}", ok_line(format!("Saved the selection to {dest}")));
            }
        }
        return Ok(());
    }
    let asked = args.profile.is_some()
        || !args.select.is_empty()
        || !args.enable.is_empty()
        || !args.disable.is_empty()
        || !args.enable_group.is_empty()
        || !args.disable_group.is_empty()
        || args.import.is_some();
    if let (Some(change), false) = (&change, asked) {
        // Only the integrations change; the skills and rules stay as they are.
        return change.apply_alone(args.dry_run, args.json);
    }
    let request = if let Some(file) = &args.import {
        let mut r = import_request(file, &target)?;
        r.with_deps |= args.with_deps;
        r.cascade = args.cascade;
        r
    } else if asked {
        Request {
            profile: args.profile.clone(),
            select: (!args.select.is_empty()).then(|| args.select.clone()),
            enable: args.enable.clone(),
            disable: args.disable.clone(),
            enable_groups: args.enable_group.clone(),
            disable_groups: args.disable_group.clone(),
            with_deps: args.with_deps,
            cascade: args.cascade,
            ..Default::default()
        }
    } else if !args.json && !args.non_interactive && is_terminal() {
        match pick(&target, true)? {
            Some(r) => r,
            None => {
                println!("{}", dim("Nothing changed."));
                return Ok(());
            }
        }
    } else {
        // Nothing asked and nobody to ask: show where things stand.
        return print_list(&target, None, Filter::All, args.json);
    };
    let plan = seeding::plan_request(&target, &request, None).map_err(|e| {
        if e.starts_with("unknown group") {
            crate::coded_error(ErrorCode::Invalid, e)
        } else {
            e
        }
    })?;
    run_plan(
        &target,
        plan,
        args.dry_run,
        args.json,
        args.yes || !asked,
        change.as_ref(),
    )
    .await
}

/// `--mode`: `mcp` or `cli-only`; anything else is an invalid argument (exit 9).
fn parse_mode(raw: &str) -> Result<Mode, String> {
    Mode::parse(raw).ok_or_else(|| {
        crate::coded_error(
            ErrorCode::Invalid,
            format!("unknown mode '{}': use mcp or cli-only", raw.trim()),
        )
    })
}

/// Typed integration ids checked against every integration ax knows
/// (installer targets and instruction-only ones such as Cline, P05-R06-F04);
/// an unknown id is an invalid argument (exit 9).
pub fn parse_integrations(raw: &str) -> Result<Vec<String>, String> {
    ax_policy::config::validate_integrations(
        &[raw.to_string()],
        ax_policy::config::KNOWN_INTEGRATIONS,
    )
    .map_err(|e| crate::coded_error(ErrorCode::Invalid, e))
}

/// `ax configure --integrations/--mode`, parsed and checked but not yet
/// recorded (P05-R06-F11): `ax.json` changes only after every other check
/// of the command passed. Only the record changes; the instruction surfaces
/// follow on the next seed (`ax policy sync --fix`).
struct IntegrationsChange {
    root: PathBuf,
    integrations: ax_policy::config::Integrations,
}

impl IntegrationsChange {
    /// `None` when neither flag was given; an unknown id or mode, or
    /// `--machine`, is an invalid argument (exit 9).
    fn parse(target: &Target, args: &ConfigureArgs) -> Result<Option<Self>, String> {
        if args.integrations.is_none() && args.mode.is_none() {
            return Ok(None);
        }
        let Target::Project(root) = target else {
            return Err(crate::coded_error(
                ErrorCode::Invalid,
                "--integrations and --mode apply to a project, not --machine",
            ));
        };
        let mut integrations = ax_policy::config::integrations(root);
        if let Some(raw) = &args.integrations {
            integrations.ides = parse_integrations(raw)?;
            integrations.recorded = true;
        }
        if let Some(raw) = &args.mode {
            integrations.mode = parse_mode(raw)?;
        }
        Ok(Some(Self {
            root: root.clone(),
            integrations,
        }))
    }

    fn record(&self) -> Result<(), String> {
        ax_policy::config::record_integrations(&self.root, &self.integrations)
    }

    fn line(&self) -> String {
        ok_line(format!(
            "Integrations: {} (mode {})",
            if self.integrations.ides.is_empty() {
                "none".to_string()
            } else {
                self.integrations.ides.join(", ")
            },
            self.integrations.mode.as_str()
        ))
    }

    /// Add the change to a command's one JSON document.
    fn merge_into(&self, doc: &mut serde_json::Value, recorded: bool) {
        if let Some(map) = doc.as_object_mut() {
            map.insert("integrations".into(), serde_json::json!(self.integrations));
            map.insert("integrationsApplied".into(), serde_json::json!(recorded));
        }
    }

    /// The command changes only the integrations.
    fn apply_alone(&self, dry_run: bool, json: bool) -> Result<(), String> {
        if !dry_run {
            self.record()?;
        }
        if json {
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "integrations": self.integrations,
                    "applied": !dry_run,
                }))
                .unwrap_or_default()
            );
        } else {
            if dry_run {
                println!("{}", dim("Dry run: the integrations were not changed."));
            }
            println!("{}", self.line());
        }
        Ok(())
    }
}

/// `ax configure --remove-internal`: remove the unchanged, ax-written copies
/// of internal items this target no longer receives (P03-R05-F06). A
/// `change` of the integrations is recorded after the removal (not on a
/// dry run) and joins the one JSON document.
async fn remove_internal(
    target: &Target,
    dry_run: bool,
    json: bool,
    change: Option<&IntegrationsChange>,
) -> Result<(), String> {
    let out = seeding::remove_internal(target, dry_run)?;
    // P03-C01-F01: the policy index follows the files, as after an apply and
    // as the MCP `remove_internal` action does. Without an index there is
    // nothing to update; `ax init` / `ax index` reads the files.
    // P03-C02-A-F06: the files are already gone, so the report is printed
    // before a reindex error is returned.
    let mut reindexed: Result<(), String> = Ok(());
    if !dry_run && !out.released.is_empty() {
        if let Target::Project(root) = target {
            if let Ok(ax) = ax_core::Ax::open(root).await {
                let report = ApplyReport {
                    removed: out.released.clone(),
                    ..Default::default()
                };
                reindexed = seeding::reindex(ax.db_pool(), root, &report).await;
            }
        }
    }
    let recorded: Result<bool, String> = match change {
        Some(change) if !dry_run => change.record().map(|()| true),
        _ => Ok(false),
    };
    if json {
        let mut doc = serde_json::to_value(&out).map_err(|e| e.to_string())?;
        if let Some(change) = change {
            change.merge_into(&mut doc, matches!(recorded, Ok(true)));
        }
        println!(
            "{}",
            serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())?
        );
    } else {
        print_internal_removal(&out, dry_run);
        if let (Some(change), Ok(true)) = (change, &recorded) {
            println!("{}", change.line());
        }
    }
    reindexed?;
    recorded?;
    Ok(())
}

/// The text report of `ax configure --remove-internal`.
fn print_internal_removal(out: &seeding::OrphanRemoval, dry_run: bool) {
    if out.removed.is_empty() && out.kept.is_empty() && out.released.is_empty() {
        println!("{}", dim("No internal items to remove."));
        return;
    }
    let verb = if dry_run { "Would remove" } else { "Removed" };
    for path in &out.removed {
        println!("{}", ok_line(format!("{verb} {path}")));
    }
    for path in &out.kept {
        println!(
            "{}",
            warn_line(format!(
                "Kept {path}: it differs from what ax wrote (or ax has no record of writing it)"
            ))
        );
    }
    for w in &out.warnings {
        println!("{}", warn_line(w));
    }
    if dry_run {
        println!("{}", dim("Dry run: nothing was changed."));
    }
}

/// The one JSON document of a plan run: the plan, whether it was applied
/// (with the report), and a `change` of the integrations with whether it
/// was recorded.
fn plan_doc(
    plan: &SeedingPlan,
    report: Option<&ApplyReport>,
    change: Option<&IntegrationsChange>,
    recorded: bool,
) -> String {
    let mut doc = serde_json::json!({ "plan": plan, "applied": report.is_some() });
    if let (Some(report), Some(map)) = (report, doc.as_object_mut()) {
        map.insert("report".into(), serde_json::json!(report));
    }
    if let Some(change) = change {
        change.merge_into(&mut doc, recorded);
    }
    serde_json::to_string_pretty(&doc).unwrap_or_default()
}

/// Print a plan, then apply it unless it is a dry run, blocked or declined.
/// `confirmed` skips the question (the picker already asked). A `change` of
/// the integrations is recorded only when the plan is applied (P05-R06-F11).
async fn run_plan(
    target: &Target,
    plan: SeedingPlan,
    dry_run: bool,
    json: bool,
    confirmed: bool,
    change: Option<&IntegrationsChange>,
) -> Result<(), String> {
    if !json {
        print_plan(&plan);
    }
    if plan.is_blocked() {
        if json {
            println!("{}", plan_doc(&plan, None, change, false));
        }
        return Err("nothing was changed: resolve the blocked items first".into());
    }
    if dry_run {
        if json {
            println!("{}", plan_doc(&plan, None, change, false));
        } else {
            println!("{}", dim("Dry run: nothing was changed."));
        }
        return Ok(());
    }
    if !plan.is_noop() && !confirmed && !json && is_terminal() {
        let go = dialoguer::Confirm::new()
            .with_prompt("Apply these changes?")
            .default(true)
            .interact()
            .unwrap_or(false);
        if !go {
            println!("{}", dim("Nothing changed."));
            return Ok(());
        }
    }
    if let Some(change) = change {
        change.record()?;
        if !json {
            println!("{}", change.line());
        }
    }
    // A no-op plan still reconciles: an interrupted earlier apply finishes here.
    let report = apply_plan(target, &plan).await?;
    if plan.is_noop() {
        if json {
            println!("{}", plan_doc(&plan, None, change, true));
        } else if report.changed() {
            print_report(&report);
        }
        return Ok(());
    }
    if json {
        println!("{}", plan_doc(&plan, Some(&report), change, true));
    } else {
        print_report(&report);
        print_summary(target);
    }
    Ok(())
}

/// Apply through the shared service, then bring the index (project) or
/// `~/.ax/global.db` (machine) in line.
async fn apply_plan(target: &Target, plan: &SeedingPlan) -> Result<ApplyReport, String> {
    match target {
        Target::Project(root) => match ax_core::Ax::open(root).await {
            Ok(ax) => seeding::apply_and_index(ax.db_pool(), root, plan).await,
            // No index yet: the files change; `ax init` / `ax index` reads them.
            Err(_) => seeding::apply(target, plan),
        },
        Target::Machine { home } => {
            let report = seeding::apply(target, plan)?;
            if let Ok(db) = ax_global_db::global_db_path() {
                if let Err(e) = crate::commands::init::store_global_db_skills(
                    &db,
                    &home.join(".ax"),
                    &ax_policy::global_db_seed_skills_enabled(),
                    &ax_policy::global_db_seed_skills_disabled(),
                )
                .await
                {
                    eprintln!("{}", dim(format!("~/.ax/global.db not updated: {e}")));
                }
            }
            Ok(report)
        }
    }
}

// ---------------------------------------------------------------------------
// ax skills / ax rules

pub async fn run_items(kind: ComponentKind, command: ItemCommands) -> Result<(), String> {
    match command {
        ItemCommands::List {
            enabled,
            disabled,
            available,
            json,
            machine,
            path,
        } => {
            let target = target_of(path, machine)?;
            let filter = if enabled {
                Filter::Enabled
            } else if disabled {
                Filter::Disabled
            } else if available {
                Filter::Available
            } else {
                Filter::All
            };
            print_list(&target, Some(kind), filter, json)
        }
        ItemCommands::Enable {
            ids,
            all,
            with_deps,
            dry_run,
            json,
            machine,
            path,
        } => {
            let target = target_of(path, machine)?;
            if ids.is_empty() && !all {
                return Err(format!(
                    "name the {}s to enable, or pass --all",
                    kind.as_str()
                ));
            }
            let request = Request {
                enable: ids,
                enable_all: all.then(|| kind.as_str().to_string()),
                with_deps,
                ..Default::default()
            };
            let plan = seeding::plan_request(&target, &request, Some(kind))?;
            run_plan(&target, plan, dry_run, json, true, None).await
        }
        ItemCommands::Disable {
            ids,
            all,
            cascade,
            dry_run,
            json,
            machine,
            path,
        } => {
            let target = target_of(path, machine)?;
            if ids.is_empty() && !all {
                return Err(format!(
                    "name the {}s to disable, or pass --all",
                    kind.as_str()
                ));
            }
            let request = Request {
                disable: ids,
                disable_all: all.then(|| kind.as_str().to_string()),
                cascade,
                ..Default::default()
            };
            let plan = seeding::plan_request(&target, &request, Some(kind))?;
            run_plan(&target, plan, dry_run, json, true, None).await
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Filter {
    All,
    Enabled,
    Disabled,
    Available,
}

fn print_list(
    target: &Target,
    kind: Option<ComponentKind>,
    filter: Filter,
    json: bool,
) -> Result<(), String> {
    let status = seeding::status(target)?;
    let rows: Vec<&ComponentState> = status
        .components
        .iter()
        .filter(|c| kind.is_none_or(|k| k == c.component.kind))
        .filter(|c| match filter {
            Filter::All => true,
            Filter::Enabled => c.state == Activation::Enabled,
            Filter::Disabled => c.state == Activation::Disabled,
            Filter::Available => c.state == Activation::Available,
        })
        .collect();
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "scope": status.scope,
                "profile": status.profile,
                "counts": status.counts,
                "items": rows,
                "orphaned": status.orphaned,
                "groups": status.groups,
            }))
            .unwrap_or_default()
        );
        return Ok(());
    }
    println!(
        "{}",
        info_line(format!(
            "{} skills and rules — profile {} ({} of {} rules, {} of {} skills enabled)",
            status.scope.as_str(),
            status.profile.bold(),
            status.counts.rules_enabled,
            status.counts.rules_total,
            status.counts.skills_enabled,
            status.counts.skills_total
        ))
    );
    if kind.is_none() && !status.groups.is_empty() {
        let groups: Vec<String> = status
            .groups
            .iter()
            .map(|g| format!("{} {}/{}", g.name, g.enabled, g.total))
            .collect();
        println!(
            "  {}",
            dim(format!(
                "Groups (--enable-group / --disable-group): {}",
                groups.join(", ")
            ))
        );
    }
    let mut last = String::new();
    for row in rows {
        let group = format!(
            "{}s · {}",
            row.component.kind.as_str(),
            row.component.category
        );
        if group != last {
            println!("  {}", group.yellow().bold());
            last = group;
        }
        println!("    {} {}", mark(row), line_of(row));
    }
    let orphans: Vec<_> = status
        .orphaned
        .iter()
        .filter(|o| kind.is_none_or(|k| k == o.kind))
        .collect();
    if !orphans.is_empty() {
        println!("  {}", "not managed here".yellow().bold());
        for o in &orphans {
            let mut tags = vec![seeding::ORPHAN_NOTE.to_string()];
            if o.modified {
                tags.push("modified".into());
            }
            if o.inactive {
                tags.push("kept copy in the inactive folder".into());
            }
            println!(
                "    {} {} {}",
                "[?]".dimmed(),
                o.id.cyan(),
                dim(format!("({})", tags.join("; ")))
            );
        }
        println!(
            "  {}",
            dim("Switch one off with `ax rules disable <id>` (or `ax skills disable <id>`); `ax configure --remove-internal` removes the unchanged copies ax wrote.")
        );
    }
    println!(
        "  {}",
        dim("Change with `ax configure`, `ax skills enable <id>` or `ax rules disable <id>`.")
    );
    Ok(())
}

fn mark(row: &ComponentState) -> String {
    match row.state {
        Activation::Enabled if row.missing => "[!]".yellow().bold().to_string(),
        Activation::Enabled => "[x]".green().bold().to_string(),
        Activation::Disabled => "[-]".dimmed().to_string(),
        Activation::Available => "[ ]".dimmed().to_string(),
    }
}

fn line_of(row: &ComponentState) -> String {
    let c = &row.component;
    let mut tags = Vec::new();
    if c.recommended {
        tags.push("recommended".to_string());
    }
    if row.modified {
        tags.push("modified".into());
    }
    if row.missing {
        tags.push("missing".into());
    }
    if row.conflict {
        tags.push("conflict".into());
    }
    if row.new {
        tags.push("new".into());
    }
    if !c.requires.is_empty() {
        tags.push(format!("needs {}", c.requires.join(", ")));
    }
    if !row.required_by.is_empty() {
        tags.push(format!("needed by {}", row.required_by.join(", ")));
    }
    let tags = if tags.is_empty() {
        String::new()
    } else {
        format!(" ({})", tags.join("; "))
    };
    format!("{} {}{}", c.id.cyan(), dim(&c.description), dim(tags))
}

// ---------------------------------------------------------------------------
// The interactive picker

/// Profile, then (for Custom) a checklist, then a review. `None` when the
/// user cancels.
fn pick(target: &Target, existing: bool) -> Result<Option<Request>, String> {
    let current = seeding::ensure_selection(target)?;
    let audiences = seeding::audiences(target);
    let has_selection = !current.enabled_keys().is_empty() || existing;
    let profiles: Vec<Profile> = Profile::ALL
        .into_iter()
        .filter(|p| has_selection || *p != Profile::Existing)
        .collect();
    let labels: Vec<String> = profiles
        .iter()
        .map(|p| {
            let n = seeding::profile_keys_for(*p, target.scope(), audiences, &current).len();
            match p {
                Profile::Custom => format!("{:<12} {}", p.as_str(), p.description()),
                _ => format!("{:<12} {} ({n})", p.as_str(), p.description()),
            }
        })
        .collect();
    let default = if has_selection {
        profiles
            .iter()
            .position(|p| *p == Profile::Existing)
            .unwrap_or(0)
    } else {
        0
    };
    println!(
        "{}",
        info_line(format!(
            "Optional skills and rules for this {}",
            if target.scope() == SeedScope::Machine {
                "machine"
            } else {
                "project"
            }
        ))
    );
    println!(
        "  {}",
        dim("ax works without any of them. Pick a profile, or Custom to choose one by one.")
    );
    let Some(choice) = dialoguer::Select::new()
        .items(&labels)
        .default(default)
        .interact_opt()
        .map_err(|e| e.to_string())?
    else {
        return Ok(None);
    };
    let profile = profiles[choice];
    let request = if profile == Profile::Custom {
        let catalog = seeding::catalog_for(target.scope(), audiences);
        let start = if current.enabled_keys().is_empty() {
            seeding::profile_keys_for(Profile::Recommended, target.scope(), audiences, &current)
        } else {
            current.enabled_keys()
        };
        let status = seeding::status(target)?;
        let mut order: Vec<usize> = (0..catalog.len()).collect();
        order.sort_by(|&a, &b| {
            let (x, y) = (&catalog[a], &catalog[b]);
            (x.kind.as_str(), &x.category, &x.id).cmp(&(y.kind.as_str(), &y.category, &y.id))
        });
        let items: Vec<MenuItem> = order
            .iter()
            .map(|&i| {
                let c = &catalog[i];
                let row = status.components.iter().find(|r| r.component.key == c.key);
                let mut note = c.description.clone();
                if let Some(row) = row {
                    if row.modified {
                        note.push_str(" [modified]");
                    }
                    if row.state == Activation::Disabled {
                        note.push_str(" [off]");
                    }
                }
                if !c.requires.is_empty() {
                    note.push_str(&format!(" [needs {}]", c.requires.join(", ")));
                }
                MenuItem {
                    group: format!("{}s · {}", c.kind.as_str(), c.category),
                    id: c.id.clone(),
                    note,
                }
            })
            .collect();
        let mut checked: Vec<bool> = order
            .iter()
            .map(|&i| start.contains(&catalog[i].key))
            .collect();
        prompt_menu(&mut checked, &items)?;
        let select: Vec<String> = order
            .iter()
            .zip(&checked)
            .filter(|(_, on)| **on)
            .map(|(&i, _)| catalog[i].key.clone())
            .collect();
        Request {
            select: Some(select),
            with_deps: true,
            ..Default::default()
        }
    } else {
        Request {
            profile: Some(profile.as_str().into()),
            with_deps: true,
            ..Default::default()
        }
    };
    // Review before anything is written.
    let plan = seeding::plan_request(target, &request, None)?;
    print_plan(&plan);
    if plan.is_blocked() {
        return Err("the selection has unmet dependencies".into());
    }
    if plan.is_noop() {
        return Ok(Some(request));
    }
    let go = dialoguer::Confirm::new()
        .with_prompt("Apply this selection?")
        .default(true)
        .interact_opt()
        .map_err(|e| e.to_string())?;
    Ok(go.unwrap_or(false).then_some(request))
}

// ---------------------------------------------------------------------------
// Output

fn print_plan(plan: &SeedingPlan) {
    if plan.is_noop() && !plan.is_blocked() {
        println!("{}", dim("Skills and rules: nothing to change."));
        return;
    }
    println!(
        "{}",
        info_line(format!("Skills and rules plan ({})", plan.scope.as_str()))
    );
    let section = |title: &str, keys: &[String], paint: fn(&str) -> String| {
        if keys.is_empty() {
            return;
        }
        println!("  {title}");
        for key in keys {
            println!("    {}", paint(key));
        }
    };
    section("Enable", &plan.activate, |k| format!("+ {}", k.green()));
    section("Switch off", &plan.deactivate, |k| {
        format!("- {}", k.yellow())
    });
    section(
        "Needed by your choice (added)",
        &plan.added_dependencies,
        |k| format!("+ {}", k.green()),
    );
    section("Switched off with it (--cascade)", &plan.cascaded, |k| {
        format!("- {}", k.yellow())
    });
    section(
        "Switch off (internal, no longer managed for this audience)",
        &plan.retire_internal,
        |k| format!("- {}", k.yellow()),
    );
    for b in &plan.blocked {
        println!("  {} {} {}", "✗".red().bold(), b.key.bold(), dim(&b.reason));
    }
    if (!plan.deactivate.is_empty()
        || !plan.cascaded.is_empty()
        || !plan.retire_internal.is_empty())
        && !plan.is_blocked()
    {
        let kept = if plan.scope == SeedScope::Machine {
            "~/.ax/global_policy-inactive/"
        } else {
            ".ax/policy-inactive/"
        };
        println!(
            "  {}",
            dim(format!(
                "Unchanged files are removed and written again when switched on; a file you changed is kept in {kept}."
            ))
        );
    }
}

fn print_report(report: &ApplyReport) {
    let line = |label: &str, keys: &[String]| {
        if !keys.is_empty() {
            println!("{}", ok_line(format!("{label}: {}", keys.join(", "))));
        }
    };
    line("Enabled", &report.written);
    line("Brought back your version of", &report.restored);
    line("Updated to the bundled version", &report.upgraded);
    line("Switched off", &report.removed);
    line("Switched off (your changes kept)", &report.kept_inactive);
    for key in &report.missing {
        println!(
            "{}",
            warn_line(format!(
                "{key} is enabled but you deleted its file; `ax configure --enable {key}` writes it again"
            ))
        );
    }
    for w in &report.warnings {
        println!("{}", warn_line(w));
    }
}

fn print_summary(target: &Target) {
    if let Ok(status) = seeding::status(target) {
        println!(
            "{}",
            ok_line(format!(
                "Skills and rules: {} ({} rules, {} skills enabled) — change with `ax configure{}`",
                status.profile,
                status.counts.rules_enabled,
                status.counts.skills_enabled,
                if target.scope() == SeedScope::Machine {
                    " --machine"
                } else {
                    ""
                }
            ))
        );
    }
}

// ---------------------------------------------------------------------------
// Helpers

fn is_terminal() -> bool {
    std::io::stdin().is_terminal() && std::io::stderr().is_terminal()
}

fn target_of(path: Option<String>, machine: bool) -> Result<Target, String> {
    if machine {
        if path.is_some() {
            return Err("--machine does not take a project path".into());
        }
        return Target::machine().ok_or_else(|| "no home directory".into());
    }
    let root = resolve_project_root(path);
    if !root.join(".ax").is_dir() {
        return Err(format!(
            "{} is not an ax project; run `ax init` first",
            root.display()
        ));
    }
    Ok(Target::project(&root))
}
