//! Optional skills and rules: the `ax init` options and picker, `ax configure`,
//! `ax skills …` and `ax rules …`. Every path goes through
//! `ax_policy::seeding` (the same service the MCP tool and ax-admin use).

use std::io::IsTerminal;
use std::path::{Path, PathBuf};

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

/// What `ax init` can add beside what MCP or CLI needs. Nothing by default.
#[derive(clap::ValueEnum, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Extra {
    /// Optional rules and skills (the seeding profile picker)
    #[value(alias = "rules", alias = "skills")]
    Policy,
    /// Stack rules and skills for the languages and frameworks found
    Stacks,
    /// The Cursor savings hook and the import of the Claude and Cursor savings logs
    Savings,
    /// Claude Code's status line runs `ax statusline` (plan limits)
    Statusline,
}

impl Extra {
    pub const ALL: [Extra; 4] = [
        Extra::Policy,
        Extra::Stacks,
        Extra::Savings,
        Extra::Statusline,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Extra::Policy => "Rules and skills (choose a profile next)",
            Extra::Stacks => "Stack rules and skills for the languages found",
            Extra::Savings => "Cursor savings hook and savings log import (outside this folder)",
            Extra::Statusline => "Claude Code status line (ax statusline, plan limits)",
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Extra::Policy => "policy",
            Extra::Stacks => "stacks",
            Extra::Savings => "savings",
            Extra::Statusline => "statusline",
        }
    }
}

/// The extras `ax init` adds. `None`: an existing project, asked nothing, keeps
/// what it has.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Extras {
    pub chosen: Option<Vec<Extra>>,
}

impl Extras {
    pub fn has(&self, extra: Extra) -> bool {
        self.chosen.as_ref().is_some_and(|c| c.contains(&extra))
    }

    pub fn decided(&self) -> bool {
        self.chosen.is_some()
    }
}

/// How agents reach ax in this project: the hard choice `ax init` asks first.
#[derive(clap::ValueEnum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentMode {
    /// The ax MCP server (the default)
    Mcp,
    /// The `ax` command only: instruction files and hooks, no MCP server
    #[value(alias = "cli-only", alias = "cli_only")]
    Cli,
}

impl AgentMode {
    pub fn as_str(self) -> &'static str {
        match self {
            AgentMode::Mcp => "mcp",
            AgentMode::Cli => "cli",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "mcp" => Some(AgentMode::Mcp),
            "cli" | "cli-only" | "cli_only" => Some(AgentMode::Cli),
            _ => None,
        }
    }
}

/// Skills and rules options of `ax init`.
#[derive(Args, Debug, Clone, Default)]
pub struct InitSeeding {
    /// How agents use ax: mcp (the MCP server, default) or cli (the ax command only, no MCP server)
    #[arg(long, value_enum, value_name = "MODE")]
    pub mode: Option<AgentMode>,
    /// Extras beside what MCP or CLI needs (comma-separated): policy (rules and skills),
    /// stacks, savings (the Cursor savings hook and log import), statusline (Claude Code
    /// status line). Off by default; asked on a terminal
    #[arg(
        long = "with",
        value_enum,
        value_name = "EXTRAS",
        value_delimiter = ','
    )]
    pub with: Vec<Extra>,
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
        self.clean || self.profile.is_some() || !self.select.is_empty() || self.import.is_some()
    }

    /// The options themselves ask for rules or skills (`--clean` does not).
    fn asks_for_policy(&self) -> bool {
        self.with.contains(&Extra::Policy)
            || self.profile.as_deref().is_some_and(|p| {
                !p.eq_ignore_ascii_case(Profile::Clean.as_str())
                    && !p.eq_ignore_ascii_case(Profile::Existing.as_str())
            })
            || !self.select.is_empty()
            || self.import.is_some()
    }
}

/// What `ax init` adds beside what MCP or CLI needs. Options decide first; an
/// existing project without options is asked nothing and keeps what it has; a
/// new project on a terminal is asked one question that defaults to no, and
/// gets nothing without a terminal.
pub fn extras_for_init(
    options: &InitSeeding,
    interactive: bool,
    already_initialized: bool,
) -> Result<Extras, String> {
    let mut chosen: Vec<Extra> = options.with.clone();
    if options.asks_for_policy() && !chosen.contains(&Extra::Policy) {
        chosen.push(Extra::Policy);
    }
    if !chosen.is_empty() || options.clean {
        return Ok(Extras {
            chosen: Some(chosen),
        });
    }
    if already_initialized && options.profile.is_none() {
        return Ok(Extras { chosen: None });
    }
    if interactive && !options.non_interactive && is_terminal() {
        println!(
            "{}",
            info_line("ax now has what MCP or CLI needs. Add extras: rules, skills, stacks, savings hook or status line?")
        );
        let yes = dialoguer::Confirm::new()
            .with_prompt("Add extras")
            .default(false)
            .interact_opt()
            .map_err(|e| e.to_string())?
            .unwrap_or(false);
        if !yes {
            return Ok(Extras {
                chosen: Some(Vec::new()),
            });
        }
        let items: Vec<MenuItem> = Extra::ALL
            .iter()
            .map(|e| MenuItem {
                group: "Extras".into(),
                id: e.id().into(),
                note: e.label().into(),
            })
            .collect();
        let mut checked = vec![false; items.len()];
        prompt_menu(&mut checked, &items)?;
        return Ok(Extras {
            chosen: Some(
                Extra::ALL
                    .iter()
                    .zip(checked)
                    .filter(|(_, on)| *on)
                    .map(|(e, _)| *e)
                    .collect(),
            ),
        });
    }
    Ok(Extras {
        chosen: Some(Vec::new()),
    })
}

/// The hard choice: MCP server or CLI only. An option wins, then the saved
/// mode of an existing project; a new project on a terminal is asked, and
/// without a terminal it gets MCP.
pub fn agent_mode_for_init(
    root: &Path,
    options: &InitSeeding,
    interactive: bool,
) -> Result<AgentMode, String> {
    if let Some(mode) = options.mode {
        return Ok(mode);
    }
    if let Some(saved) = ax_policy::read_project_agent_mode(root).and_then(|m| AgentMode::parse(&m))
    {
        return Ok(saved);
    }
    if interactive && !options.non_interactive && is_terminal() {
        println!("{}", info_line("How will your agents use ax?"));
        println!(
            "  {}",
            dim("Only what that needs is installed. Rules and skills are a separate question.")
        );
        let items = [
            "MCP       the ax MCP server (recommended)",
            "CLI only  the ax command, instruction files and hooks; no MCP server",
        ];
        let choice = dialoguer::Select::new()
            .items(items)
            .default(0)
            .interact_opt()
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "ax init cancelled".to_string())?;
        return Ok(if choice == 1 {
            AgentMode::Cli
        } else {
            AgentMode::Mcp
        });
    }
    Ok(AgentMode::Mcp)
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
    #[arg(long, value_name = "FILE", conflicts_with = "import")]
    pub export: Option<String>,
    /// Apply a selection written by --export
    #[arg(long, value_name = "FILE")]
    pub import: Option<PathBuf>,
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
    extras: &Extras,
) -> Result<ApplyReport, String> {
    let opted_in = extras.chosen.as_ref().map(|c| c.contains(&Extra::Policy));
    let target = Target::project(root);
    let request = if options.given() {
        Some(init_request(options, target.scope())?)
    } else if opted_in.is_none() {
        None
    } else if opted_in == Some(true) && interactive && !options.non_interactive && is_terminal() {
        pick(&target, already_initialized)?
    } else if opted_in == Some(true) {
        Some(Request {
            profile: Some(Profile::Recommended.as_str().into()),
            ..Default::default()
        })
    } else if already_initialized {
        None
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

fn init_request(options: &InitSeeding, scope: SeedScope) -> Result<Request, String> {
    if let Some(file) = &options.import {
        return import_request(file, scope);
    }
    let profile = if options.clean {
        Some(Profile::Clean.as_str().to_string())
    } else {
        options.profile.clone()
    };
    Ok(if profile.is_some() {
        Request {
            profile,
            enable: options.select.clone(),
            with_deps: true,
            ..Default::default()
        }
    } else {
        Request {
            select: Some(options.select.clone()),
            with_deps: true,
            ..Default::default()
        }
    })
}

fn import_request(file: &Path, scope: SeedScope) -> Result<Request, String> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let export: SelectionExport =
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))?;
    let (desired, unknown) = seeding::desired_from_export(scope, &export)?;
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
        || args.import.is_some();
    let request = if let Some(file) = &args.import {
        let mut r = import_request(file, target.scope())?;
        r.with_deps |= args.with_deps;
        r.cascade = args.cascade;
        r
    } else if asked {
        Request {
            profile: args.profile.clone(),
            select: (!args.select.is_empty()).then(|| args.select.clone()),
            enable: args.enable.clone(),
            disable: args.disable.clone(),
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
    let plan = seeding::plan_request(&target, &request, None)?;
    run_plan(&target, plan, args.dry_run, args.json, args.yes || !asked).await
}

/// Print a plan, then apply it unless it is a dry run, blocked or declined.
/// `confirmed` skips the question (the picker already asked).
async fn run_plan(
    target: &Target,
    plan: SeedingPlan,
    dry_run: bool,
    json: bool,
    confirmed: bool,
) -> Result<(), String> {
    if json && (dry_run || plan.is_blocked() || plan.is_noop()) {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({ "plan": plan, "applied": false }))
                .unwrap_or_default()
        );
    } else if !json {
        print_plan(&plan);
    }
    if plan.is_blocked() {
        return Err("nothing was changed: resolve the blocked items first".into());
    }
    if dry_run {
        if !json {
            println!("{}", dim("Dry run: nothing was changed."));
        }
        return Ok(());
    }
    if plan.is_noop() {
        // Still reconcile: an interrupted earlier apply finishes here.
        let report = apply_plan(target, &plan).await?;
        if !json && report.changed() {
            print_report(&report);
        }
        return Ok(());
    }
    if !confirmed && !json && is_terminal() {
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
    let report = apply_plan(target, &plan).await?;
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(
                &serde_json::json!({ "plan": plan, "applied": true, "report": report })
            )
            .unwrap_or_default()
        );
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
            run_plan(&target, plan, dry_run, json, true).await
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
            run_plan(&target, plan, dry_run, json, true).await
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
    let has_selection = !current.enabled_keys().is_empty() || existing;
    let profiles: Vec<Profile> = Profile::ALL
        .into_iter()
        .filter(|p| has_selection || *p != Profile::Existing)
        .collect();
    let labels: Vec<String> = profiles
        .iter()
        .map(|p| {
            let n = seeding::profile_keys(*p, target.scope(), &current).len();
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
        let catalog = seeding::catalog(target.scope());
        let start = if current.enabled_keys().is_empty() {
            seeding::profile_keys(Profile::Recommended, target.scope(), &current)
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
    for b in &plan.blocked {
        println!("  {} {} {}", "✗".red().bold(), b.key.bold(), dim(&b.reason));
    }
    if (!plan.deactivate.is_empty() || !plan.cascaded.is_empty()) && !plan.is_blocked() {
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
