//! `ax agent` (definitions), `ax schedule`, `ax run`, `ax vendor`, `ax worker`.
//! Every command calls `ax-orchestrator`; nothing is decided here.

use crate::commands::resolve_project_root;
use ax_orchestrator::events::{self, NewEvent};
use ax_orchestrator::exec::{self, ExecOptions};
use ax_orchestrator::gate::{Identity, Operation};
use ax_orchestrator::runs::{self, NewRun};
use ax_orchestrator::schedule::{self, Schedule};
use ax_orchestrator::sync::{self, SyncOptions};
use ax_orchestrator::workflow::{self, Workflow};
use ax_orchestrator::{
    describe, templates, vendor, yaml, Access, AgentDefinition, ModuleSource, ModuleStatus, Patch,
    Registry, Scope,
};
use clap::Subcommand;
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Subcommand)]
pub enum AgentCommand {
    /// Agents this project sees: its own and the global ones
    List {
        #[arg(long, help = "Include archived agents")]
        all: bool,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Create an agent from a JSON or YAML definition file (`-` reads stdin)
    Create {
        file: String,
        #[arg(long, help = "Store in the machine store, shared by every project")]
        global: bool,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Show one agent; `--resolved` merges its parents and overrides
    Show {
        id: String,
        #[arg(long)]
        resolved: bool,
        #[arg(long, help = "Resolve for this vendor's override")]
        vendor: Option<String>,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Save a new revision from a definition file; refused when the agent changed meanwhile
    Update {
        id: String,
        file: String,
        #[arg(
            long,
            help = "The version the edit started from (default: the current one)"
        )]
        based_on: Option<i64>,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Delete an archived agent that no other agent inherits from
    Delete { id: String },
    /// Copy an agent to a new, disabled agent
    Clone {
        id: String,
        new_id: String,
        #[arg(long)]
        global: bool,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Check a definition file without storing it
    Validate {
        file: String,
        #[arg(long)]
        global: bool,
    },
    /// Import a YAML/JSON definition, or with --vendor a vendor's own agent file
    Import {
        file: String,
        #[arg(
            long,
            help = "Read the file in this vendor's format (for example claude)"
        )]
        vendor: Option<String>,
        #[arg(long)]
        global: bool,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Print an agent as YAML, or with --vendor as that vendor's file
    Export {
        id: String,
        #[arg(long)]
        vendor: Option<String>,
        #[arg(long, help = "Write to this file instead of stdout")]
        out: Option<String>,
    },
    /// Every revision of one agent
    History {
        id: String,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Write an earlier version as a new revision
    Restore {
        id: String,
        version: i64,
        #[arg(
            long,
            help = "The version the restore starts from; refused when another is stored"
        )]
        based_on: Option<i64>,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Allow the agent to run
    Enable { id: String },
    /// Stop the agent from running
    Disable { id: String },
    /// Disable the agent and hide it from the default list
    Archive { id: String },
    /// Bring an archived agent back, disabled
    Unarchive { id: String },
    /// Set this project's override of a global agent from a JSON/YAML file
    Override { id: String, file: String },
    /// Move the agents stored by the orchestrator into policy, the one
    /// definition store; with a backup that `--rollback` restores
    Migrate {
        #[arg(long, help = "Show what would happen; write nothing")]
        dry_run: bool,
        #[arg(
            long,
            conflicts_with = "dry_run",
            help = "Undo the last migration from its backup"
        )]
        rollback: bool,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Generate vendor agent files; never overwrites a file ax does not own
    Sync {
        #[arg(long, default_value = "claude")]
        vendor: String,
        #[arg(
            long = "agent",
            help = "Only this agent (repeatable); default: every enabled agent"
        )]
        agents: Vec<String>,
        #[arg(long, help = "Show what would change; write nothing")]
        dry_run: bool,
        #[arg(long, help = "Overwrite files ax does not own or that were edited")]
        force: bool,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Preview an agent, or a definition file that is not stored, as it would
    /// run: its merged fields and the layers that set them, its context for a
    /// prompt, which controls the vendor enforces, the cost bound and what
    /// keeps a run from starting
    Preview {
        #[arg(required_unless_present = "file", conflicts_with = "file")]
        id: Option<String>,
        #[arg(long, help = "A JSON or YAML definition file (`-` reads stdin)")]
        file: Option<String>,
        #[arg(long, help = "Resolve for this vendor")]
        vendor: Option<String>,
        #[arg(long, default_value = "", help = "The prompt the context is built for")]
        prompt: String,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// The rules, skills, specs, plans and memory tags an agent can select
    ContextOptions {
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// The built-in templates
    Templates {
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Install a built-in template as a new, disabled agent with no permissions
    Install {
        template: String,
        #[arg(long, help = "The id of the new agent (default: the template's id)")]
        id: Option<String>,
        #[arg(long)]
        global: bool,
        #[arg(
            long,
            help = "Also store the reference schedule (every 30 minutes), paused"
        )]
        with_schedule: bool,
    },
    /// Run an agent now and wait for the result
    Run {
        id: String,
        #[arg(long, default_value = "")]
        prompt: String,
        #[arg(long, help = "Use this runtime instead of the agent's vendor")]
        vendor: Option<String>,
        #[arg(
            long,
            help = "Accept, for this run, restrictions the runtime cannot enforce"
        )]
        accept_unenforced: bool,
        #[arg(long, help = "Queue the run and return; a scheduler picks it up")]
        no_wait: bool,
        #[arg(
            long,
            conflicts_with = "no_wait",
            help = "Run in this new or empty folder, made a Git worktree of the project; it is kept"
        )]
        workspace: Option<PathBuf>,
        #[arg(
            long,
            requires = "workspace",
            help = "The commit the workspace starts at (default: the project's head)"
        )]
        base: Option<String>,
        #[arg(
            long,
            value_parser = ["latest", "none"],
            default_value = "latest",
            help = "The ax context the run gets"
        )]
        context: String,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
}

/// What a save expects to find stored, as the admin's `create` and `basedOn`.
#[derive(clap::Args, Debug, Clone, Copy, Default)]
pub struct ExpectArgs {
    #[arg(
        long,
        help = "Refuse when the id is taken (exists)",
        conflicts_with = "based_on"
    )]
    pub create: bool,
    #[arg(
        long,
        help = "The stored version this change starts from; refused when another version is stored (conflict)"
    )]
    pub based_on: Option<i64>,
}

impl ExpectArgs {
    fn expect(self) -> Result<ax_orchestrator::Expect, String> {
        match (self.create, self.based_on) {
            (true, Some(_)) => Err("--create and --based-on cannot be used together".into()),
            (true, None) => Ok(ax_orchestrator::Expect::New),
            (false, Some(version)) if version >= 1 => Ok(ax_orchestrator::Expect::Version(version)),
            (false, Some(_)) => Err("--based-on is a stored version: 1 or more".into()),
            (false, None) => Ok(ax_orchestrator::Expect::Any),
        }
    }
}

#[derive(Subcommand)]
pub enum ScheduleCommand {
    /// Every schedule of this project
    List {
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Create a schedule from a JSON or YAML file; it starts paused
    Create {
        file: String,
        #[command(flatten)]
        expect: ExpectArgs,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Show one schedule, with its last fire attempt
    Show {
        id: String,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Copy a schedule to a new id; the copy starts paused
    Duplicate {
        id: String,
        new_id: String,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Change a schedule from a file
    Update {
        file: String,
        #[command(flatten)]
        expect: ExpectArgs,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Delete a schedule; its runs stay
    Delete { id: String },
    /// Stop a schedule from firing
    Pause { id: String },
    /// Let a schedule fire again, from now
    Resume { id: String },
    /// Fire a schedule now: its agent run or workflow run
    Trigger {
        id: String,
        #[arg(
            long,
            help = "Your own key for this request: repeating it returns the first run. Without it, triggers within 2 seconds are one run"
        )]
        request_id: Option<String>,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// The next fire times of a schedule, in UTC and on the schedule's clock
    Next {
        id: String,
        #[arg(long, default_value_t = 10, help = "How many fire times (1 to 100)")]
        count: usize,
        #[arg(long, help = "JSON output: the times in milliseconds since the epoch")]
        json: bool,
    },
    /// The fire times of every active cron, interval and once schedule, from now
    Upcoming {
        #[arg(long, default_value_t = 7, help = "How many days ahead (at most 366)")]
        days: u32,
        #[arg(long = "id", help = "Only this schedule; repeat for more")]
        ids: Vec<String>,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Check a schedule file without storing it and say when it would fire
    Preview {
        file: String,
        #[arg(long, default_value_t = 10)]
        count: usize,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// The runs a schedule created (agent runs and workflow runs), and its last fire attempt
    History {
        id: String,
        #[arg(
            long,
            default_value_t = 20,
            help = "At most this many entries, 1 to 500; a value outside is held to the nearest, as in MCP"
        )]
        limit: i64,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Run the scheduler and a local worker in the foreground
    Serve {
        #[arg(long, default_value_t = 5, help = "Seconds between ticks")]
        every: u64,
        #[arg(long, help = "Do one tick, run what is queued, and exit")]
        once: bool,
        #[arg(
            long,
            help = "Run the scheduler on a Replica too (the Primary must not run one)"
        )]
        allow_replica: bool,
    },
}

#[derive(Subcommand)]
pub enum RunCommand {
    /// Runs, newest first, filtered by the server, a page at a time
    List {
        #[arg(long)]
        agent: Option<String>,
        #[arg(long, help = "Only runs this event started")]
        event: Option<String>,
        #[arg(long, help = "Only runs with this correlation id")]
        correlation: Option<String>,
        #[arg(
            long,
            help = "Only runs in this state (failed, waiting_for_approval, ...)"
        )]
        state: Option<String>,
        #[arg(
            long,
            help = "Only runs with this trigger (manual, schedule, event, replay, workflow, ...)"
        )]
        trigger: Option<String>,
        #[arg(long, help = "Only runs of this runtime")]
        vendor: Option<String>,
        #[arg(
            long,
            help = "Only runs created at or after: milliseconds since the epoch or a UTC date YYYY-MM-DD"
        )]
        from: Option<String>,
        #[arg(
            long,
            help = "Only runs created before: milliseconds since the epoch, or a UTC date YYYY-MM-DD (to the end of that day)"
        )]
        to: Option<String>,
        #[arg(long, help = "Only runs whose id, agent or reason holds this text")]
        query: Option<String>,
        #[arg(long, help = "The next page: the cursor the previous page printed")]
        cursor: Option<String>,
        #[arg(
            long,
            default_value_t = 20,
            help = "At most this many entries, 1 to 500; a value outside is held to the nearest, as in MCP"
        )]
        limit: i64,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// One run with its state changes
    Show {
        id: String,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// The output of a run; --follow waits for more until it ends
    Logs {
        id: String,
        #[arg(long)]
        follow: bool,
        #[arg(
            long,
            default_value_t = 0,
            help = "Only the lines after this sequence number"
        )]
        after_seq: i64,
        #[arg(long, help = "At most this many lines, 1 to 500")]
        limit: Option<i64>,
    },
    /// Cancel a run
    Cancel { id: String },
    /// Queue a failed, timed-out or interrupted run again
    Retry { id: String },
    /// Approve a run that waits for approval
    Approve { id: String },
    /// Print the stored context snapshot of a run as JSON
    Snapshot {
        id: String,
        /// Accepted for symmetry with the other commands; the snapshot is
        /// always printed as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Run a finished run again without push or deployment permission
    Replay {
        id: String,
        #[arg(
            long,
            default_value = "original",
            help = "original: the agent as that run got it; latest: the agent as it is now"
        )]
        mode: String,
        #[arg(long, help = "Use this runtime instead of the first run's")]
        vendor: Option<String>,
        #[arg(
            long,
            help = "Accept, for this replay, restrictions the runtime cannot enforce; push and deployment stay off"
        )]
        accept_unenforced: bool,
        #[arg(long, help = "Queue the replay and return")]
        no_wait: bool,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Compare the output of two runs line by line
    Diff { first: String, second: String },
    /// Prune now, or set the automatic retention: by default the service
    /// prunes logs, snapshots and output after 90 days and run rows with their
    /// events after 365 days; the audit is never pruned
    Prune {
        #[arg(
            long,
            help = "Remove the logs, snapshots and output of runs that ended more than this many days ago"
        )]
        days: Option<i64>,
        #[arg(
            long,
            help = "Remove finished run rows and their events that ended more than this many days ago"
        )]
        run_days: Option<i64>,
        #[arg(
            long,
            help = "Automatic pruning of logs, snapshots and output after this many days (default 90; 0 turns it off)"
        )]
        auto_days: Option<i64>,
        #[arg(
            long,
            help = "Automatic pruning of finished run rows and their events after this many days (default 365; 0 turns it off)"
        )]
        auto_run_days: Option<i64>,
    },
    /// Stop everything: on, off or status
    KillSwitch { state: String },
    /// Show or set the orchestration limits: without --scope, this project's
    /// limits per UTC day and calendar month; with --scope, one scoped limit
    Budget {
        #[arg(long, help = "Project limit: most runs started per UTC day")]
        max_runs_per_day: Option<i64>,
        #[arg(long, help = "Project limit: most money per UTC day (USD)")]
        max_cost_per_day: Option<f64>,
        #[arg(
            long,
            alias = "max-cost-per-30-days",
            help = "Project limit: most money per calendar month in UTC (USD); \
                    --max-cost-per-30-days, its older name, still works"
        )]
        max_cost_per_month: Option<f64>,
        #[arg(
            long,
            help = "Reserve this many dollars for a run whose agent sets no budget.maxCostUsd \
                    (wins over the machine's defaultMaxCostUsd)"
        )]
        per_run_default: Option<f64>,
        #[arg(
            long,
            help = "project, agent, schedule, workflow, vendor or installation: set, remove \
                    or clear one scoped limit"
        )]
        scope: Option<String>,
        #[arg(
            long,
            help = "With --scope agent, schedule, workflow or vendor: its id"
        )]
        target: Option<String>,
        #[arg(
            long,
            help = "With --scope: day, week (ISO) or month (calendar), in UTC"
        )]
        period: Option<String>,
        #[arg(long, help = "With --scope: most runs started in the period")]
        max_runs: Option<u64>,
        #[arg(long, help = "With --scope: most money in the period (USD)")]
        max_cost: Option<f64>,
        #[arg(long, help = "With --scope and --period: remove that limit")]
        remove: bool,
        #[arg(
            long,
            help = "Remove every limit of the scope (--scope, else the project), and entries \
                    that cannot be read"
        )]
        clear: bool,
        #[arg(
            long,
            help = "Print the limits with each one's scope, period, kind, used and remaining, \
                    and the cost per agent, as JSON (MCP `limits`)"
        )]
        json: bool,
    },
}

#[derive(Subcommand)]
pub enum EventCommand {
    /// Record an event; schedules with a matching event trigger start on the next tick
    Emit {
        /// A custom type: custom.<name> (a-z, 0-9, dot, dash, underscore),
        /// for example custom.deploy. The types ax records itself (run.*,
        /// git.*, spec.*, plan.*, memory.*) are refused, and so is any other
        /// type, since no trigger can listen to it
        r#type: String,
        #[arg(
            long,
            default_value = "{}",
            help = "JSON payload; schedules can filter on its fields"
        )]
        payload: String,
        #[arg(
            long,
            default_value = "cli",
            help = "Who sends it: 1 to 64 of A-Z, a-z, 0-9 and . _ : @ / -; shown as external: <source>"
        )]
        source: String,
        #[arg(
            long,
            help = "A second event with this key is ignored (for repeated deliveries); it never matches an event ax records itself"
        )]
        key: Option<String>,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Recorded events, newest first, with what came of each per schedule
    List {
        #[arg(long = "type", help = "Only this event type")]
        r#type: Option<String>,
        #[arg(
            long,
            help = "Only events with this outcome for a schedule (started, pending, cooldown, ...)"
        )]
        outcome: Option<String>,
        #[arg(
            long,
            help = "Only events with this correlation id, or the first 8 or more characters of it"
        )]
        correlation: Option<String>,
        #[arg(
            long,
            help = "Only events caused by this run: its id, or the first 8 or more characters of it"
        )]
        from_run: Option<String>,
        #[arg(
            long,
            default_value_t = 20,
            help = "At most this many entries, 1 to 500; a value outside is held to the nearest, as in MCP"
        )]
        limit: i64,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// One event: its payload and a row per listening schedule
    Show {
        id: String,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// The event types ax records, with their source, and the custom rule
    Types {
        #[arg(long, help = "JSON output")]
        json: bool,
    },
}

#[derive(Subcommand)]
pub enum WorkflowCommand {
    /// Every workflow of this project
    List {
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// One stored workflow: its definition, version and problems
    Show {
        id: String,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Store a workflow from a JSON or YAML file (a change is a new version).
    /// Refused with every problem `ax workflow validate` finds
    Create {
        file: String,
        #[command(flatten)]
        expect: ExpectArgs,
    },
    /// Every revision of one workflow, oldest first
    History {
        id: String,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Write an earlier version as a new revision, checked as a save
    Restore {
        id: String,
        version: i64,
        #[arg(
            long,
            help = "The version the restore starts from; refused when another is stored"
        )]
        based_on: Option<i64>,
    },
    /// Delete a workflow; refused while one of its runs is active or a
    /// schedule starts it. Its runs stay
    Delete { id: String },
    /// Check a workflow file without storing it: every problem, on its node
    Validate {
        file: String,
        #[arg(long, help = "JSON output: {valid, order, problems}")]
        json: bool,
    },
    /// Start a run of a workflow
    Run {
        id: String,
        #[arg(
            long,
            default_value = "",
            help = "Text that replaces {{input}} in prompts"
        )]
        input: String,
        #[arg(
            long,
            help = "Values of the workflow's declared inputs, as a JSON object (checked at start)"
        )]
        inputs: Option<String>,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// The state of one workflow run and its nodes
    Status {
        run: String,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Approve an approval node of a workflow run, or an agent node whose run waits for approval
    Approve { run: String, node: String },
    /// Reject an approval node of a workflow run, or an agent node whose run waits for approval: it fails with the reason
    Reject {
        run: String,
        node: String,
        #[arg(
            long,
            default_value = "",
            help = "Why it is rejected (at most 2000 characters)"
        )]
        reason: String,
    },
    /// Retry a failed, blocked or cancelled node of a workflow run
    Retry { run: String, node: String },
    /// Cancel a workflow run
    Cancel { run: String },
    /// Workflow runs, newest first
    Runs {
        id: Option<String>,
        #[arg(
            long,
            default_value_t = 20,
            help = "At most this many entries, 1 to 500; a value outside is held to the nearest, as in MCP"
        )]
        limit: i64,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// The built-in workflow templates
    Templates {
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Install a built-in workflow template
    #[command(subcommand)]
    Template(WorkflowTemplateCommand),
}

#[derive(Subcommand)]
pub enum WorkflowTemplateCommand {
    /// Store a template as a new workflow
    Install {
        id: String,
        #[arg(long, help = "The id of the new workflow (default: the template's id)")]
        new_id: Option<String>,
    },
}

#[derive(Subcommand)]
pub enum VendorCommand {
    /// Every vendor in the capability matrix
    List {
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Vendors found on this machine and in this project
    Detect {
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Per vendor: installed, whether ax has a runtime for it here, runnable,
    /// the matrix state; authentication is not checked
    Readiness {
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// The capability matrix, or one vendor's entry
    Capabilities { vendor: Option<String> },
    /// Check a vendor agent file
    Validate { vendor: String, file: String },
}

#[derive(Subcommand)]
pub enum WorkerCommand {
    /// The workers of this installation (the local one)
    List {
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// What the local worker can run
    Status {
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Whether runs can execute here: the module, the service lease and its
    /// heartbeats, runtimes, database and run counts (MCP `health`)
    Health {
        #[arg(long, help = "JSON output: the health model as MCP `health` gives it")]
        json: bool,
    },
}

fn err(error: impl std::fmt::Display) -> String {
    error.to_string()
}

/// The most entries one list read returns, as MCP `ax_orchestration` holds `limit`.
const MAX_LIST_LIMIT: i64 = 500;

/// "1 problem", "2 problems": the count a refused workflow save names.
fn problem_count(count: usize) -> String {
    if count == 1 {
        "1 problem".to_string()
    } else {
        format!("{count} problems")
    }
}

/// A time given on the command line: milliseconds since the epoch, or a
/// UTC date `YYYY-MM-DD`. A date is its midnight, or with `end_of_day` the
/// next midnight, so `--to` takes in the whole day it names, as the admin's
/// To date does.
fn when_ms(flag: &str, at: &str, end_of_day: bool) -> Result<i64, String> {
    if let Ok(ms) = at.parse::<i64>() {
        return Ok(ms);
    }
    let parts: Vec<&str> = at.split('-').collect();
    let date = match parts.as_slice() {
        [y, m, d] if y.len() == 4 && m.len() == 2 && d.len() == 2 => {
            match (y.parse::<i64>(), m.parse::<i64>(), d.parse::<i64>()) {
                (Ok(y), Ok(m @ 1..=12), Ok(d @ 1..=31)) => Some((y, m, d)),
                _ => None,
            }
        }
        _ => None,
    };
    let Some((y, m, d)) = date else {
        return Err(format!(
            "{flag} {at}: give milliseconds since the epoch or a UTC date YYYY-MM-DD"
        ));
    };
    // Days from 1970-01-01 to the civil date (Howard Hinnant's algorithm).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468 + i64::from(end_of_day);
    Ok(days * 86_400_000)
}

/// A `--limit` held to 1 to 500, as MCP clamps `limit` (review 10 round 9 S1,
/// `cli-mcp-parity`): 0 lists one entry, not none, and a negative value lists
/// one, not every entry (SQLite reads `LIMIT -1` as no limit).
fn list_limit(limit: i64) -> i64 {
    limit.clamp(1, MAX_LIST_LIMIT)
}

fn actor() -> String {
    std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .unwrap_or_else(|_| "cli".into())
}

/// `ax agent preview` as text: the fields that matter for a run.
fn print_preview(preview: &serde_json::Value) {
    let resolved = &preview["resolved"];
    let shown = |value: &serde_json::Value| match value {
        serde_json::Value::Null => "-".to_string(),
        serde_json::Value::String(text) => text.clone(),
        other => other.to_string(),
    };
    println!("agent:   {}", shown(&resolved["id"]));
    println!("vendor:  {}", shown(&preview["readiness"]["vendor"]));
    println!("model:   {}", shown(&resolved["model"]));
    let cost = &preview["cost"];
    match cost["boundUsd"].as_f64() {
        Some(bound) => println!("cost:    at most ${bound} a run ({})", shown(&cost["from"])),
        None => println!("cost:    no bound"),
    }
    // The per-run cap is checked after the run (SPEC-11 U4).
    if cost["cap"].as_str() == Some("post-hoc") {
        println!(
            "         {}: {}",
            ax_orchestrator::exec::POST_HOC_COST_CAP,
            ax_orchestrator::exec::POST_HOC_COST_CAP_NOTE
        );
    }
    let unenforced: Vec<&str> = preview["unenforced"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|label| label.as_str())
        .collect();
    if !unenforced.is_empty() {
        println!("unenforced: {}", unenforced.join(", "));
    }
    println!("controls:");
    for control in preview["controls"].as_array().into_iter().flatten() {
        if control["restricted"] != serde_json::json!(true) {
            continue;
        }
        let state = if control["enforced"] == serde_json::json!(true) {
            match control["claim"].as_str() {
                Some(claim) => format!("enforced ({claim})"),
                None => "enforced".to_string(),
            }
        } else {
            "NOT enforced: an instruction only".to_string()
        };
        println!("  {:<11} {state}", shown(&control["key"]));
    }
    let context = &preview["context"];
    if context["built"] == serde_json::json!(true) {
        println!("rules:   {}", shown(&context["matchedRules"]));
        println!("skills:  {}", shown(&context["matchedSkills"]));
    } else {
        println!("context: cannot be built: {}", shown(&context["error"]));
    }
    let blockers: Vec<String> = preview["readiness"]["blockers"]
        .as_array()
        .into_iter()
        .flatten()
        .map(shown)
        .collect();
    if blockers.is_empty() {
        println!("ready:   yes");
    } else {
        println!("ready:   no: {}", blockers.join("; "));
    }
}

fn print_json(value: &impl Serialize) -> Result<(), String> {
    println!("{}", serde_json::to_string_pretty(value).map_err(err)?);
    Ok(())
}

fn read_input(file: &str) -> Result<String, String> {
    if file == "-" {
        let mut text = String::new();
        std::io::Read::read_to_string(&mut std::io::stdin(), &mut text).map_err(err)?;
        Ok(text)
    } else {
        std::fs::read_to_string(file).map_err(|error| format!("{file}: {error}"))
    }
}

/// JSON when the text starts with `{`, YAML otherwise.
fn parse<T: serde::de::DeserializeOwned>(file: &str) -> Result<T, String> {
    let text = read_input(file)?;
    if text.trim_start().starts_with('{') {
        serde_json::from_str(&text).map_err(|error| format!("{file}: {error}"))
    } else {
        serde_yaml::from_str(&text).map_err(|error| format!("{file}: {error}"))
    }
}

/// An agent definition from a JSON or YAML file. An unknown key is named
/// with the section it is in (`permissions.colour`), as a save names it.
fn parse_agent(file: &str) -> Result<AgentDefinition, String> {
    parse_agent_text(read_input(file)?, file)
}

/// [`parse_agent`] on text already read: stdin (`-`) can be read only once
/// (review 08-4).
fn parse_agent_text(text: String, file: &str) -> Result<AgentDefinition, String> {
    let json = if text.trim_start().starts_with('{') {
        text
    } else {
        let value: serde_json::Value =
            serde_yaml::from_str(&text).map_err(|error| format!("{file}: {error}"))?;
        value.to_string()
    };
    ax_orchestrator::parse_definition(&json).map_err(|error| format!("{file}: {error}"))
}

/// A file `ax agent preview` and `ax agent validate` read: a definition
/// (JSON or YAML), or a policy agent file (`---` frontmatter, then the body),
/// the `item` the remote actions take (SPEC-08 U4, U9).
enum AgentFile {
    Definition(Box<AgentDefinition>),
    // Boxed: both are large, and a file holds one of them.
    Policy(Box<ax_policy::AgentFrontmatter>, String),
}

impl AgentFile {
    fn read(file: &str) -> Result<Self, String> {
        let text = read_input(file)?;
        if text.trim_start().starts_with("---") {
            let (frontmatter, body) =
                ax_policy::parse_agent(&text).map_err(|error| format!("{file}: {error}"))?;
            return Ok(AgentFile::Policy(Box::new(frontmatter), body));
        }
        parse_agent_text(text, file).map(|definition| AgentFile::Definition(Box::new(definition)))
    }

    /// The definition a save of this file would store.
    fn definition(&self) -> Result<AgentDefinition, String> {
        match self {
            AgentFile::Definition(definition) => Ok(AgentDefinition::clone(definition)),
            AgentFile::Policy(frontmatter, body) => {
                ax_mcp::orchestration_host::definition_of(frontmatter, body).map_err(err)
            }
        }
    }
}

fn scope(global: bool) -> Scope {
    if global {
        Scope::Global
    } else {
        Scope::Project
    }
}

struct Session {
    root: PathBuf,
    registry: Registry,
}

/// Whether `ax <command>` may write specs, plans, approvals or memory, so
/// that a run calling it has those writes attributed (SPEC-09 C5).
pub fn writes_attributable(command: &str) -> bool {
    matches!(command, "remember" | "memory" | "specs" | "capture-git")
        || command.starts_with("spec")
}

/// The run this process works for, with the project store and what its
/// attributable tables hold now; `None` outside a run. Only a process that
/// carries a run's variables is asked; the gate confirms the run.
pub async fn run_write_window() -> Option<(
    sqlx::SqlitePool,
    String,
    ax_orchestrator::sources::WriteWindow,
)> {
    if std::env::var_os(ax_orchestrator::gate::TOKEN_VAR).is_none()
        && std::env::var_os("AX_RUN_ID").is_none()
    {
        return None;
    }
    let database = resolve_project_root(None).join(".ax").join("ax.db");
    if !database.is_file() {
        return None;
    }
    let pool = ax_db::Database::open(&database).await.ok()?.pool().clone();
    let identity = ax_orchestrator::gate::detect_local(Some(&pool)).await;
    let run = identity.run_id()?.to_string();
    let window = ax_orchestrator::sources::WriteWindow::open(&pool)
        .await
        .ok()?;
    Some((pool, run, window))
}

/// Open the stores for a command that does `access`. While the module is off
/// a read takes the stored data as it is (AOO-02-04, review 12 RD-1): a store
/// this build's schema reads is held, and one an older ax wrote is read
/// through a private copy ([`ax_orchestrator::stored_view`]), so nothing in
/// it is created or upgraded. Stopping work changes the store, as it did
/// before the module could be turned off.
async fn open(access: Option<Access>) -> Result<Session, String> {
    let root = resolve_project_root(None);
    let global_path = ax_global_db::global_db_path().map_err(err)?;
    let global = ax_global_db::open_and_init(&global_path)
        .await
        .map_err(err)?;
    let database = root.join(".ax").join("ax.db");
    let project = if database.is_file() {
        let opened = ax_db::Database::open(&database).await.map_err(err)?;
        Some(opened.pool().clone())
    } else {
        None
    };
    let module = module_source(&root);
    let (global, stores) = if module.status().enabled || access == Some(Access::Shutdown) {
        (global, project.clone())
    } else {
        let global = ax_orchestrator::stored_view(&global).await.map_err(err)?;
        let stores = match &project {
            Some(pool) => Some(ax_orchestrator::stored_view(pool).await.map_err(err)?),
            None => None,
        };
        (global, stores)
    };
    let mut registry = Registry::new(global, stores).with_module(module);
    if let Some(pool) = &project {
        // Project agents are policy agents (SPEC-04): files changed by hand
        // are read in first.
        if let Some(warning) = ax_mcp::orchestration_host::refresh_policy_agents(pool, &root).await
        {
            eprintln!("warning: {warning}");
        }
        registry =
            registry.with_definitions(ax_mcp::orchestration_host::policy_definitions(pool, &root));
    }
    Ok(Session { root, registry })
}

/// `ax agent sync --vendor claude`: policy export writes `.claude/agents`,
/// the one writer of those files (agent-orchestration-overhaul SPEC-04 R9).
async fn sync_claude(
    session: &Session,
    agents: &[String],
    force: bool,
    dry_run: bool,
    json: bool,
) -> Result<(), String> {
    let pool = session
        .registry
        .project()
        .ok_or("no ax database in this project; run `ax init` first")?;
    let items =
        ax_mcp::orchestration_host::sync_claude_agents(pool, &session.root, agents, force, dry_run)
            .await?;
    if json {
        let rows: Vec<serde_json::Value> = items
            .iter()
            .map(|item| {
                let mut row = serde_json::to_value(item).unwrap_or_default();
                row["vendor"] = "claude".into();
                row
            })
            .collect();
        return print_json(&rows);
    }
    for item in &items {
        println!(
            "{:<10} {} {}",
            item.status,
            item.path,
            if item.written { "(written)" } else { "" }
        );
        for line in &item.diff {
            println!("    {line}");
        }
        if let Some(reason) = &item.reason {
            println!("    {reason}");
        }
    }
    if items
        .iter()
        .any(|item| item.status == "conflict" && !item.written)
    {
        return Err("some files are not owned by ax or were edited; nothing was written to them. Use --force to overwrite a regular file, or `ax agent import --vendor claude` to take it in.".into());
    }
    Ok(())
}

/// The machine config and this project's `ax.json`, read again for every check.
fn module_source(root: &Path) -> std::sync::Arc<dyn ModuleSource> {
    ax_mcp::orchestration_host::module_source(root)
}

/// Stops the version commands detection is running and says so.
async fn interrupted_detection(
    detecting: tokio::task::JoinHandle<ax_orchestrator::Result<Vec<vendor::Detection>>>,
) -> String {
    let stopped = vendor::stop_version_checks();
    // The detection thread refuses or kills what it starts after the stop;
    // ax waits for it, so nothing it started outlives ax.
    let finished = tokio::time::timeout(std::time::Duration::from_secs(3), detecting)
        .await
        .is_ok();
    let killed = match stopped {
        0 => "no version command was killed".to_string(),
        stopped => format!("{stopped} version command(s) still running were killed"),
    };
    if finished {
        format!("interrupted; {killed}")
    } else {
        format!("interrupted; {killed}; detection did not end within 3 seconds")
    }
}

/// Runs a detection (which starts version commands) off the async thread.
/// Version commands run in their own process groups, out of reach of Ctrl-C:
/// on Ctrl-C or SIGTERM they are stopped here, and the error says so.
async fn interruptible(
    detect: impl FnOnce() -> ax_orchestrator::Result<Vec<vendor::Detection>> + Send + 'static,
) -> Result<Vec<vendor::Detection>, String> {
    let mut detecting = tokio::task::spawn_blocking(detect);
    tokio::select! {
        joined = &mut detecting => joined.map_err(|error| error.to_string())?.map_err(err),
        _ = tokio::signal::ctrl_c() => Err(interrupted_detection(detecting).await),
        _ = terminate() => Err(interrupted_detection(detecting).await),
    }
}

/// SIGTERM on Unix (service managers stop with it); never on other systems.
async fn terminate() {
    #[cfg(unix)]
    {
        if let Ok(mut signal) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            signal.recv().await;
            return;
        }
    }
    std::future::pending::<()>().await;
}

/// What a command may do once the gate has looked at the module.
enum Gate {
    Go,
    /// The module is off and this project stores no orchestration data.
    Nothing,
}

/// One gate for every orchestration command. On, everything proceeds. Off,
/// only reading and stopping proceed, and only on data that is stored
/// already: no table is created for a look.
async fn gate(session: &Session, access: Option<Access>) -> Result<Gate, String> {
    let Some(access) = access else {
        return Ok(Gate::Go);
    };
    let status = session.registry.module();
    if status.enabled {
        return Ok(Gate::Go);
    }
    status.require(access).map_err(err)?;
    let stored = match session.registry.project() {
        Some(pool) => ax_orchestrator::has_tables(pool).await.map_err(err)?,
        None => false,
    };
    let reason = status
        .reason
        .as_deref()
        .unwrap_or("agent orchestration is off");
    if stored {
        // SPEC-07 C1, as `ax_orchestration` marks such a read: the data is
        // what is stored, and the module is off.
        eprintln!("{reason}. Only reading and stopping what is stored work while it is off.");
        return Ok(Gate::Go);
    }
    eprintln!("{reason}. Nothing is stored for it in this project.");
    Ok(Gate::Nothing)
}

/// Who this command runs as, checked against every operation it does
/// (SPEC-05 X13). A process inside an agent run may read and report its own
/// events, and stop work; nothing more. A refusal is audited.
async fn guard(session: &Session, operations: &[Operation]) -> Result<Identity, String> {
    let pool = session.registry.project();
    let identity = ax_orchestrator::gate::detect_local(pool).await;
    for operation in operations {
        ax_orchestrator::gate::check(pool, &identity, *operation)
            .await
            .map_err(err)?;
    }
    Ok(identity)
}

/// One row of the CLI's call-site table (SPEC-12 V9): a command, one of its
/// cases, the module access and the identity gate operations of that case,
/// and the one service function it calls.
// The gates themselves are exhaustive matches; a test holds them to this
// table, which a build without tests does not read.
#[cfg_attr(not(test), allow(dead_code))]
#[derive(Debug, Clone, Copy)]
pub struct CliCallSite {
    /// The command after `ax`, as `agent create`.
    pub command: &'static str,
    /// A command line of this case after `ax`; a test parses it and checks
    /// its gate against this row.
    pub example: &'static [&'static str],
    /// The access the module gate asks; `None`: the command reads no store
    /// and passes no module gate.
    pub access: Option<Access>,
    /// The operations the identity gate checks; none: no identity gate.
    pub operations: &'static [Operation],
    /// The one service function the command calls, as `module::function`;
    /// `a | b` where the command takes one of several paths. Pure parsing,
    /// checks and formatting are not counted (`evidence/12/call-sites.md`).
    pub service: &'static str,
}

/// Every orchestration command of the CLI with its gate and service
/// function (SPEC-12 V9), the twin of MCP's `CALL_SITES`.
#[cfg_attr(not(test), allow(dead_code))]
pub const CLI_CALL_SITES: &[CliCallSite] = &[
    CliCallSite {
        command: "agent list",
        example: &["agent", "list"],
        access: Some(Access::Read),
        operations: &[Operation::Read],
        service: "Registry::list",
    },
    CliCallSite {
        command: "agent create",
        example: &["agent", "create", "a.yaml"],
        access: Some(Access::Author),
        operations: &[Operation::ChangeAgent],
        service: "Registry::create",
    },
    CliCallSite {
        command: "agent show",
        example: &["agent", "show", "a"],
        access: Some(Access::Read),
        operations: &[Operation::Read],
        service: "Registry::resolve | Registry::get",
    },
    CliCallSite {
        command: "agent update",
        example: &["agent", "update", "a", "a.yaml"],
        access: Some(Access::Author),
        operations: &[Operation::ChangeAgent],
        service: "Registry::update",
    },
    CliCallSite {
        command: "agent delete",
        example: &["agent", "delete", "a"],
        access: Some(Access::Author),
        operations: &[Operation::ChangeAgent],
        service: "Registry::delete",
    },
    CliCallSite {
        command: "agent clone",
        example: &["agent", "clone", "a", "b"],
        access: Some(Access::Author),
        operations: &[Operation::ChangeAgent],
        service: "Registry::clone_agent",
    },
    CliCallSite {
        command: "agent validate",
        example: &["agent", "validate", "a.yaml"],
        access: None,
        operations: &[Operation::Read],
        service: "validate_definition | orchestration_host::check_policy_item | Registry::check_definition",
    },
    CliCallSite {
        command: "agent import",
        example: &["agent", "import", "a.yaml"],
        access: Some(Access::Author),
        operations: &[Operation::ChangeAgent],
        service: "sync::import_file | Registry::create_with_source",
    },
    CliCallSite {
        command: "agent export",
        example: &["agent", "export", "a"],
        access: Some(Access::Read),
        operations: &[Operation::Read],
        service: "Registry::resolve | Registry::get",
    },
    CliCallSite {
        command: "agent history",
        example: &["agent", "history", "a"],
        access: Some(Access::Read),
        operations: &[Operation::Read],
        service: "Registry::history",
    },
    CliCallSite {
        command: "agent restore",
        example: &["agent", "restore", "a", "1"],
        access: Some(Access::Author),
        operations: &[Operation::ChangeAgent],
        service: "Registry::restore_based_on",
    },
    CliCallSite {
        command: "agent enable",
        example: &["agent", "enable", "a"],
        access: Some(Access::Author),
        operations: &[Operation::EnableAgent],
        service: "Registry::set_enabled",
    },
    CliCallSite {
        command: "agent disable",
        example: &["agent", "disable", "a"],
        access: Some(Access::Shutdown),
        operations: &[Operation::DisableAgent],
        service: "Registry::set_enabled",
    },
    CliCallSite {
        command: "agent archive",
        example: &["agent", "archive", "a"],
        access: Some(Access::Shutdown),
        operations: &[Operation::ChangeAgent],
        service: "Registry::archive",
    },
    CliCallSite {
        command: "agent unarchive",
        example: &["agent", "unarchive", "a"],
        access: Some(Access::Author),
        operations: &[Operation::ChangeAgent],
        service: "Registry::unarchive",
    },
    CliCallSite {
        command: "agent override",
        example: &["agent", "override", "a", "p.yaml"],
        access: Some(Access::Author),
        operations: &[Operation::ChangeAgent],
        service: "Registry::set_project_override",
    },
    CliCallSite {
        command: "agent migrate",
        example: &["agent", "migrate", "--dry-run"],
        access: Some(Access::Read),
        operations: &[Operation::ChangeAgent],
        service: "agent_migration::migrate",
    },
    CliCallSite {
        command: "agent migrate",
        example: &["agent", "migrate"],
        access: Some(Access::Author),
        operations: &[Operation::ChangeAgent],
        service: "agent_migration::migrate",
    },
    CliCallSite {
        command: "agent migrate",
        example: &["agent", "migrate", "--rollback"],
        access: Some(Access::Author),
        operations: &[Operation::ChangeAgent],
        service: "agent_migration::rollback",
    },
    CliCallSite {
        command: "agent sync",
        example: &["agent", "sync"],
        access: Some(Access::Author),
        operations: &[Operation::ChangeAgent],
        service: "orchestration_host::sync_claude_agents | sync::sync",
    },
    CliCallSite {
        command: "agent preview",
        example: &["agent", "preview", "a"],
        access: Some(Access::Read),
        operations: &[Operation::Read],
        service: "agent_editor::preview",
    },
    CliCallSite {
        command: "agent context-options",
        example: &["agent", "context-options"],
        access: Some(Access::Read),
        operations: &[Operation::Read],
        service: "agent_editor::context_options",
    },
    CliCallSite {
        command: "agent templates",
        example: &["agent", "templates"],
        access: None,
        operations: &[Operation::Read],
        service: "templates::templates",
    },
    CliCallSite {
        command: "agent install",
        example: &["agent", "install", "website-maintainer"],
        access: Some(Access::Author),
        operations: &[Operation::ChangeAgent],
        service: "templates::install_with_schedule",
    },
    CliCallSite {
        command: "agent run",
        example: &["agent", "run", "a"],
        access: Some(Access::Execute),
        operations: &[Operation::StartRun],
        service: "exec::start",
    },
    CliCallSite {
        command: "agent run",
        example: &["agent", "run", "a", "--accept-unenforced"],
        access: Some(Access::Execute),
        operations: &[Operation::StartRun, Operation::AcceptUnenforced],
        service: "exec::start",
    },
    CliCallSite {
        command: "schedule list",
        example: &["schedule", "list"],
        access: Some(Access::Read),
        operations: &[Operation::Read],
        service: "schedule::list",
    },
    CliCallSite {
        command: "schedule create",
        example: &["schedule", "create", "s.yaml"],
        access: Some(Access::Author),
        operations: &[Operation::ChangeSchedule],
        service: "schedule::save_as",
    },
    CliCallSite {
        command: "schedule show",
        example: &["schedule", "show", "s"],
        access: Some(Access::Read),
        operations: &[Operation::Read],
        service: "schedule::get",
    },
    CliCallSite {
        command: "schedule duplicate",
        example: &["schedule", "duplicate", "s", "t"],
        access: Some(Access::Author),
        operations: &[Operation::ChangeSchedule],
        service: "schedule::duplicate",
    },
    CliCallSite {
        command: "schedule update",
        example: &["schedule", "update", "s.yaml"],
        access: Some(Access::Author),
        operations: &[Operation::ChangeSchedule],
        service: "schedule::save_as",
    },
    CliCallSite {
        command: "schedule delete",
        example: &["schedule", "delete", "s"],
        access: Some(Access::Author),
        operations: &[Operation::ChangeSchedule],
        service: "schedule::delete",
    },
    CliCallSite {
        command: "schedule pause",
        example: &["schedule", "pause", "s"],
        access: Some(Access::Shutdown),
        operations: &[Operation::ChangeSchedule],
        service: "schedule::set_enabled",
    },
    CliCallSite {
        command: "schedule resume",
        example: &["schedule", "resume", "s"],
        access: Some(Access::Author),
        operations: &[Operation::ChangeSchedule],
        service: "schedule::set_enabled",
    },
    CliCallSite {
        command: "schedule trigger",
        example: &["schedule", "trigger", "s"],
        access: Some(Access::Execute),
        operations: &[Operation::StartRun],
        service: "schedule::trigger_fired",
    },
    CliCallSite {
        command: "schedule next",
        example: &["schedule", "next", "s"],
        access: Some(Access::Read),
        operations: &[Operation::Read],
        service: "schedule::get",
    },
    CliCallSite {
        command: "schedule upcoming",
        example: &["schedule", "upcoming"],
        access: Some(Access::Read),
        operations: &[Operation::Read],
        service: "schedule::list",
    },
    CliCallSite {
        command: "schedule preview",
        example: &["schedule", "preview", "s.yaml"],
        access: Some(Access::Read),
        operations: &[Operation::Read],
        service: "schedule::check_preview",
    },
    CliCallSite {
        command: "schedule history",
        example: &["schedule", "history", "s"],
        access: Some(Access::Read),
        operations: &[Operation::Read],
        service: "schedule::history",
    },
    CliCallSite {
        command: "schedule serve",
        example: &["schedule", "serve", "--once"],
        access: Some(Access::Execute),
        operations: &[Operation::StartRun],
        service: "service::run_once | service::Supervisor::start",
    },
    CliCallSite {
        command: "run list",
        example: &["run", "list"],
        access: Some(Access::Read),
        operations: &[Operation::Read],
        service: "runs::list_runs_page",
    },
    CliCallSite {
        command: "run show",
        example: &["run", "show", "r"],
        access: Some(Access::Read),
        operations: &[Operation::Read],
        service: "runs::run_detail",
    },
    CliCallSite {
        command: "run logs",
        example: &["run", "logs", "r"],
        access: Some(Access::Read),
        operations: &[Operation::Read],
        service: "runs::log_tail",
    },
    CliCallSite {
        command: "run cancel",
        example: &["run", "cancel", "r"],
        access: Some(Access::Shutdown),
        operations: &[Operation::Cancel],
        service: "runs::cancel",
    },
    CliCallSite {
        command: "run retry",
        example: &["run", "retry", "r"],
        access: Some(Access::Execute),
        operations: &[Operation::StartRun],
        service: "runs::retry_run",
    },
    CliCallSite {
        command: "run approve",
        example: &["run", "approve", "r"],
        access: Some(Access::Execute),
        operations: &[Operation::Approve],
        service: "runs::approve_run",
    },
    CliCallSite {
        command: "run snapshot",
        example: &["run", "snapshot", "r"],
        access: Some(Access::Read),
        operations: &[Operation::Read],
        service: "runs::sealed_body",
    },
    CliCallSite {
        command: "run replay",
        example: &["run", "replay", "r"],
        access: Some(Access::Execute),
        operations: &[Operation::StartRun],
        service: "exec::start",
    },
    CliCallSite {
        command: "run replay",
        example: &["run", "replay", "r", "--accept-unenforced"],
        access: Some(Access::Execute),
        operations: &[Operation::StartRun, Operation::AcceptUnenforced],
        service: "exec::start",
    },
    CliCallSite {
        command: "run diff",
        example: &["run", "diff", "r", "q"],
        access: Some(Access::Read),
        operations: &[Operation::Read],
        service: "runs::run_pair",
    },
    CliCallSite {
        command: "run prune",
        example: &["run", "prune"],
        access: Some(Access::Author),
        operations: &[Operation::Read],
        service: "runs::prune_with",
    },
    CliCallSite {
        command: "run prune",
        example: &["run", "prune", "--days", "30"],
        access: Some(Access::Author),
        operations: &[Operation::Prune],
        service: "runs::prune_with",
    },
    CliCallSite {
        command: "run kill-switch",
        example: &["run", "kill-switch", "on"],
        access: Some(Access::Shutdown),
        operations: &[Operation::KillSwitchOn],
        service: "runs::set_kill_switch",
    },
    CliCallSite {
        command: "run kill-switch",
        example: &["run", "kill-switch", "off"],
        access: Some(Access::Author),
        operations: &[Operation::KillSwitchOff],
        service: "runs::set_kill_switch",
    },
    CliCallSite {
        command: "run kill-switch",
        example: &["run", "kill-switch", "status"],
        access: Some(Access::Read),
        operations: &[Operation::Read],
        service: "runs::kill_switch",
    },
    CliCallSite {
        command: "run budget",
        example: &["run", "budget"],
        access: Some(Access::Read),
        operations: &[Operation::Read],
        service: "runs::limits_report",
    },
    CliCallSite {
        command: "run budget",
        example: &["run", "budget", "--max-runs-per-day", "3"],
        access: Some(Access::Author),
        operations: &[Operation::SetBudget],
        service: "runs::limits_report",
    },
    CliCallSite {
        command: "event emit",
        example: &["event", "emit", "custom.deploy"],
        access: Some(Access::Execute),
        operations: &[Operation::EmitEvent],
        service: "events::emit_external",
    },
    CliCallSite {
        command: "event list",
        example: &["event", "list"],
        access: Some(Access::Read),
        operations: &[Operation::Read],
        service: "events::query",
    },
    CliCallSite {
        command: "event show",
        example: &["event", "show", "e"],
        access: Some(Access::Read),
        operations: &[Operation::Read],
        service: "events::detail",
    },
    CliCallSite {
        command: "event types",
        example: &["event", "types"],
        access: Some(Access::Read),
        operations: &[Operation::Read],
        service: "events::types",
    },
    CliCallSite {
        command: "workflow list",
        example: &["workflow", "list"],
        access: Some(Access::Read),
        operations: &[Operation::Read],
        service: "workflow::list",
    },
    CliCallSite {
        command: "workflow show",
        example: &["workflow", "show", "w"],
        access: Some(Access::Read),
        operations: &[Operation::Read],
        service: "workflow::show",
    },
    CliCallSite {
        command: "workflow create",
        example: &["workflow", "create", "w.yaml"],
        access: Some(Access::Author),
        operations: &[Operation::ChangeWorkflow],
        service: "workflow::save_value",
    },
    CliCallSite {
        command: "workflow history",
        example: &["workflow", "history", "w"],
        access: Some(Access::Read),
        operations: &[Operation::Read],
        service: "workflow::revisions",
    },
    CliCallSite {
        command: "workflow restore",
        example: &["workflow", "restore", "w", "1"],
        access: Some(Access::Author),
        operations: &[Operation::ChangeWorkflow],
        service: "workflow::restore",
    },
    CliCallSite {
        command: "workflow delete",
        example: &["workflow", "delete", "w"],
        access: Some(Access::Author),
        operations: &[Operation::ChangeWorkflow],
        service: "workflow::delete",
    },
    CliCallSite {
        command: "workflow validate",
        example: &["workflow", "validate", "w.yaml"],
        access: None,
        operations: &[Operation::Read],
        service: "workflow::check",
    },
    CliCallSite {
        command: "workflow run",
        example: &["workflow", "run", "w"],
        access: Some(Access::Execute),
        operations: &[Operation::StartRun],
        service: "workflow::start_with",
    },
    CliCallSite {
        command: "workflow status",
        example: &["workflow", "status", "r"],
        access: Some(Access::Read),
        operations: &[Operation::Read],
        service: "workflow::status",
    },
    CliCallSite {
        command: "workflow approve",
        example: &["workflow", "approve", "r", "n"],
        access: Some(Access::Execute),
        operations: &[Operation::Approve],
        service: "workflow::approve_node",
    },
    CliCallSite {
        command: "workflow reject",
        example: &["workflow", "reject", "r", "n"],
        access: Some(Access::Execute),
        operations: &[Operation::Approve],
        service: "workflow::reject_node",
    },
    CliCallSite {
        command: "workflow retry",
        example: &["workflow", "retry", "r", "n"],
        access: Some(Access::Execute),
        operations: &[Operation::StartRun],
        service: "workflow::retry_node",
    },
    CliCallSite {
        command: "workflow cancel",
        example: &["workflow", "cancel", "r"],
        access: Some(Access::Shutdown),
        operations: &[Operation::Cancel],
        service: "workflow::cancel",
    },
    CliCallSite {
        command: "workflow runs",
        example: &["workflow", "runs"],
        access: Some(Access::Read),
        operations: &[Operation::Read],
        service: "workflow::history",
    },
    CliCallSite {
        command: "workflow templates",
        example: &["workflow", "templates"],
        access: None,
        operations: &[Operation::Read],
        service: "workflow::templates",
    },
    CliCallSite {
        command: "workflow template install",
        example: &["workflow", "template", "install", "t"],
        access: Some(Access::Author),
        operations: &[Operation::ChangeWorkflow],
        service: "workflow::install_template",
    },
    CliCallSite {
        command: "vendor list",
        example: &["vendor", "list"],
        access: None,
        operations: &[],
        service: "vendor::matrix",
    },
    CliCallSite {
        command: "vendor detect",
        example: &["vendor", "detect"],
        access: None,
        operations: &[],
        service: "vendor::detect_all",
    },
    CliCallSite {
        command: "vendor readiness",
        example: &["vendor", "readiness"],
        access: None,
        operations: &[],
        service: "agent_editor::vendor_readiness",
    },
    CliCallSite {
        command: "vendor capabilities",
        example: &["vendor", "capabilities"],
        access: None,
        operations: &[],
        service: "vendor::matrix | vendor::matrix_entry",
    },
    CliCallSite {
        command: "vendor validate",
        example: &["vendor", "validate", "claude", "a.md"],
        access: None,
        operations: &[],
        service: "VendorAdapter::validate",
    },
    CliCallSite {
        command: "worker list",
        example: &["worker", "list"],
        access: None,
        operations: &[],
        service: "service::lease_holder",
    },
    CliCallSite {
        command: "worker status",
        example: &["worker", "status"],
        access: None,
        operations: &[],
        service: "service::lease_holder",
    },
    CliCallSite {
        command: "worker health",
        example: &["worker", "health"],
        access: None,
        operations: &[],
        service: "health::read",
    },
    CliCallSite {
        command: "audit",
        example: &["audit"],
        access: Some(Access::Read),
        operations: &[Operation::Read],
        service: "runs::audit_trail",
    },
];

fn agent_operations(command: &AgentCommand) -> Vec<Operation> {
    use AgentCommand as C;
    match command {
        C::List { .. }
        | C::Show { .. }
        | C::Export { .. }
        | C::History { .. }
        | C::Validate { .. }
        | C::Preview { .. }
        | C::ContextOptions { .. }
        | C::Templates { .. } => vec![Operation::Read],
        C::Enable { .. } => vec![Operation::EnableAgent],
        C::Disable { .. } => vec![Operation::DisableAgent],
        C::Run {
            accept_unenforced, ..
        } => {
            let mut operations = vec![Operation::StartRun];
            if *accept_unenforced {
                operations.push(Operation::AcceptUnenforced);
            }
            operations
        }
        // Every command maps explicitly: a new one does not compile until
        // it is given its operation (SPEC-12 V9).
        C::Create { .. }
        | C::Update { .. }
        | C::Delete { .. }
        | C::Clone { .. }
        | C::Import { .. }
        | C::Restore { .. }
        | C::Archive { .. }
        | C::Unarchive { .. }
        | C::Override { .. }
        | C::Migrate { .. }
        | C::Sync { .. }
        | C::Install { .. } => vec![Operation::ChangeAgent],
    }
}

fn schedule_operations(command: &ScheduleCommand) -> Vec<Operation> {
    use ScheduleCommand as C;
    match command {
        C::List { .. }
        | C::Show { .. }
        | C::Next { .. }
        | C::History { .. }
        | C::Upcoming { .. }
        | C::Preview { .. } => vec![Operation::Read],
        C::Trigger { .. } | C::Serve { .. } => vec![Operation::StartRun],
        C::Create { .. }
        | C::Update { .. }
        | C::Duplicate { .. }
        | C::Delete { .. }
        | C::Pause { .. }
        | C::Resume { .. } => vec![Operation::ChangeSchedule],
    }
}

fn run_operations(command: &RunCommand) -> Vec<Operation> {
    use RunCommand as C;
    if let C::Replay {
        accept_unenforced: true,
        ..
    } = command
    {
        return vec![Operation::StartRun, Operation::AcceptUnenforced];
    }
    vec![match command {
        C::List { .. } | C::Show { .. } | C::Logs { .. } | C::Snapshot { .. } | C::Diff { .. } => {
            Operation::Read
        }
        C::Cancel { .. } => Operation::Cancel,
        C::Retry { .. } | C::Replay { .. } => Operation::StartRun,
        C::Approve { .. } => Operation::Approve,
        C::Prune {
            days: None,
            run_days: None,
            auto_days: None,
            auto_run_days: None,
        } => Operation::Read,
        C::Prune { .. } => Operation::Prune,
        C::KillSwitch { state } if state == "on" => Operation::KillSwitchOn,
        C::KillSwitch { state } if state == "off" => Operation::KillSwitchOff,
        C::KillSwitch { .. } => Operation::Read,
        C::Budget {
            max_runs_per_day: None,
            max_cost_per_day: None,
            max_cost_per_month: None,
            max_runs: None,
            max_cost: None,
            remove: false,
            per_run_default: None,
            clear: false,
            ..
        } => Operation::Read,
        C::Budget { .. } => Operation::SetBudget,
    }]
}

fn workflow_operations(command: &WorkflowCommand) -> Vec<Operation> {
    use WorkflowCommand as C;
    vec![match command {
        C::List { .. }
        | C::Show { .. }
        | C::Status { .. }
        | C::History { .. }
        | C::Runs { .. }
        | C::Templates { .. }
        | C::Validate { .. } => Operation::Read,
        C::Create { .. } | C::Delete { .. } | C::Restore { .. } | C::Template(_) => {
            Operation::ChangeWorkflow
        }
        C::Run { .. } | C::Retry { .. } => Operation::StartRun,
        C::Approve { .. } | C::Reject { .. } => Operation::Approve,
        C::Cancel { .. } => Operation::Cancel,
    }]
}

fn event_operations(command: &EventCommand) -> Vec<Operation> {
    vec![match command {
        EventCommand::Emit { .. } => Operation::EmitEvent,
        EventCommand::List { .. } | EventCommand::Show { .. } | EventCommand::Types { .. } => {
            Operation::Read
        }
    }]
}

fn agent_access(command: &AgentCommand) -> Option<Access> {
    use AgentCommand as C;
    Some(match command {
        // These read no store.
        C::Templates { .. } | C::Validate { .. } => return None,
        C::List { .. }
        | C::Show { .. }
        | C::Export { .. }
        | C::History { .. }
        | C::Preview { .. }
        | C::ContextOptions { .. } => Access::Read,
        C::Migrate {
            dry_run: true,
            rollback: false,
            ..
        } => Access::Read,
        // Disabling an agent stops it from running.
        C::Disable { .. } | C::Archive { .. } => Access::Shutdown,
        C::Run { .. } => Access::Execute,
        C::Create { .. }
        | C::Update { .. }
        | C::Delete { .. }
        | C::Clone { .. }
        | C::Import { .. }
        | C::Restore { .. }
        | C::Enable { .. }
        | C::Unarchive { .. }
        | C::Override { .. }
        | C::Migrate { .. }
        | C::Sync { .. }
        | C::Install { .. } => Access::Author,
    })
}

fn schedule_access(command: &ScheduleCommand) -> Access {
    use ScheduleCommand as C;
    match command {
        C::List { .. }
        | C::Show { .. }
        | C::Next { .. }
        | C::History { .. }
        | C::Upcoming { .. }
        | C::Preview { .. } => Access::Read,
        C::Pause { .. } => Access::Shutdown,
        C::Trigger { .. } | C::Serve { .. } => Access::Execute,
        C::Create { .. }
        | C::Update { .. }
        | C::Duplicate { .. }
        | C::Delete { .. }
        | C::Resume { .. } => Access::Author,
    }
}

fn run_access(command: &RunCommand) -> Access {
    use RunCommand as C;
    match command {
        C::List { .. } | C::Show { .. } | C::Logs { .. } | C::Snapshot { .. } | C::Diff { .. } => {
            Access::Read
        }
        C::Cancel { .. } => Access::Shutdown,
        C::KillSwitch { state } if state == "on" => Access::Shutdown,
        C::KillSwitch { state } if state == "status" => Access::Read,
        C::Budget {
            max_runs_per_day: None,
            max_cost_per_day: None,
            max_cost_per_month: None,
            max_runs: None,
            max_cost: None,
            remove: false,
            per_run_default: None,
            clear: false,
            ..
        } => Access::Read,
        C::Retry { .. } | C::Approve { .. } | C::Replay { .. } => Access::Execute,
        // Turning the kill switch off (or a state it refuses), changing
        // limits and pruning data.
        C::KillSwitch { .. } | C::Budget { .. } | C::Prune { .. } => Access::Author,
    }
}

fn workflow_access(command: &WorkflowCommand) -> Option<Access> {
    use WorkflowCommand as C;
    Some(match command {
        // These read no store.
        C::Validate { .. } | C::Templates { .. } => return None,
        C::List { .. } | C::Show { .. } | C::Status { .. } | C::History { .. } | C::Runs { .. } => {
            Access::Read
        }
        C::Cancel { .. } => Access::Shutdown,
        C::Run { .. } | C::Approve { .. } | C::Reject { .. } | C::Retry { .. } => Access::Execute,
        C::Create { .. } | C::Delete { .. } | C::Restore { .. } | C::Template(_) => Access::Author,
    })
}

fn event_access(command: &EventCommand) -> Access {
    match command {
        EventCommand::List { .. } | EventCommand::Show { .. } | EventCommand::Types { .. } => {
            Access::Read
        }
        EventCommand::Emit { .. } => Access::Execute,
    }
}

fn project(session: &Session) -> Result<&sqlx::SqlitePool, String> {
    session
        .registry
        .project()
        .ok_or_else(|| "this folder is not an ax project (run `ax init`)".to_string())
}

/// A local worker with the machine's defaults. `enabled` stays true here: the
/// registry's module gate decides, and it is read again for every run.
fn local_options(root: &Path, module: &ModuleStatus) -> ExecOptions {
    ExecOptions {
        context: Some(std::sync::Arc::new(ax_mcp::orchestration_host::AxContext {
            root: root.to_path_buf(),
        })),
        default_timeout: std::time::Duration::from_secs(module.machine.default_timeout_secs),
        ..ExecOptions::local(root, true)
    }
}

/// Starts a run (SPEC-12 V9: one service call), and with `wait` executes a
/// queued one here to its end; at capacity it stays queued for the service.
async fn start_here(
    session: &Session,
    start: exec::Start,
    who: &str,
    wait: bool,
) -> Result<runs::Run, String> {
    start_here_with(session, start, who, wait, None, true).await
}

/// [`start_here`] with a workspace the caller names and with or without the
/// ax context. Both only apply to a run executed here.
async fn start_here_with(
    session: &Session,
    start: exec::Start,
    who: &str,
    wait: bool,
    workspace: Option<exec::Workspace>,
    with_context: bool,
) -> Result<runs::Run, String> {
    let here = if wait {
        let module = session.registry.require(Access::Execute).map_err(err)?;
        let mut options = local_options(&session.root, &module);
        options.workspace = workspace;
        if !with_context {
            options.context = None;
        }
        Some(exec::Here {
            options,
            max_concurrency: Some(i64::from(module.max_concurrency)),
            no_runtime_hint: "Name a vendor in the agent, pass --vendor, or set a default \
                              runtime under Settings > Optional modules.",
        })
    } else {
        None
    };
    match Box::pin(exec::start(&session.registry, start, who, here))
        .await
        .map_err(err)?
    {
        exec::Started::Run(run) => Ok(run),
        exec::Started::Queued { run, why } => {
            println!("{why}: this run stays queued for the orchestration service.");
            Ok(run)
        }
    }
}

pub async fn run_agent(command: AgentCommand) -> Result<(), String> {
    // Agent definitions are policy agents: reading them goes on whatever the
    // module state, and creates no orchestration table (SPEC-04 R8).
    let reads_policy = matches!(
        command,
        AgentCommand::List { .. }
            | AgentCommand::Show { .. }
            | AgentCommand::History { .. }
            | AgentCommand::Export { .. }
            | AgentCommand::Preview { .. }
            | AgentCommand::ContextOptions { .. }
    );
    let session = open(if reads_policy {
        Some(Access::Read)
    } else {
        agent_access(&command)
    })
    .await?;
    if reads_policy {
        session
            .registry
            .module()
            .require(Access::Read)
            .map_err(err)?;
    } else if let Gate::Nothing = gate(&session, agent_access(&command)).await? {
        return Ok(());
    }
    guard(&session, &agent_operations(&command)).await?;
    let registry = &session.registry;
    let who = actor();
    match command {
        AgentCommand::List { all, json } => {
            let agents = registry.list(all).await.map_err(err)?;
            if json {
                return print_json(&agents);
            }
            for agent in agents {
                let definition = &agent.definition;
                println!(
                    "{:<28} {:<8} v{:<4} {:<9} {:<10} {}",
                    definition.id,
                    agent.scope,
                    agent.version,
                    if agent.archived {
                        "archived"
                    } else if agent.enabled {
                        "enabled"
                    } else {
                        "disabled"
                    },
                    definition.vendor.as_deref().unwrap_or("-"),
                    definition.name
                );
            }
            Ok(())
        }
        AgentCommand::Create { file, global, json } => {
            let definition = parse_agent(&file)?;
            let created = registry
                .create(scope(global), definition, &who)
                .await
                .map_err(err)?;
            if json {
                return print_json(&created);
            }
            println!(
                "Created {} v{} ({}, disabled).",
                created.definition.id, created.version, created.scope
            );
            Ok(())
        }
        AgentCommand::Show {
            id,
            resolved,
            vendor,
            json,
        } => {
            if resolved || vendor.is_some() {
                let agent = registry
                    .resolve(&id, vendor.as_deref())
                    .await
                    .map_err(err)?;
                return if json {
                    print_json(&agent)
                } else {
                    print!("{}", serde_yaml::to_string(&agent).map_err(err)?);
                    Ok(())
                };
            }
            let agent = registry.get(&id).await.map_err(err)?;
            if json {
                return print_json(&agent);
            }
            println!(
                "# {} v{} ({}, {}) hash {}",
                agent.definition.id,
                agent.version,
                agent.scope,
                if agent.enabled { "enabled" } else { "disabled" },
                &agent.content_hash[..12]
            );
            print!("{}", yaml::to_yaml(&agent.definition).map_err(err)?);
            Ok(())
        }
        AgentCommand::Update {
            id,
            file,
            based_on,
            json,
        } => {
            let definition = parse_agent(&file)?;
            let saved = registry
                .update(&id, definition, based_on, &who)
                .await
                .map_err(err)?;
            if json {
                return print_json(&saved);
            }
            println!("{} is at v{}.", saved.definition.id, saved.version);
            Ok(())
        }
        AgentCommand::Delete { id } => {
            registry.delete(&id).await.map_err(err)?;
            println!("Deleted {id}.");
            Ok(())
        }
        AgentCommand::Clone {
            id,
            new_id,
            global,
            json,
        } => {
            let copy = registry
                .clone_agent(&id, &new_id, scope(global), &who)
                .await
                .map_err(err)?;
            if json {
                return print_json(&copy);
            }
            println!(
                "Created {} from {}.",
                copy.definition.id,
                copy.cloned_from.unwrap_or_default()
            );
            Ok(())
        }
        AgentCommand::Validate { file, global } => {
            let read = AgentFile::read(&file)?;
            let definition = read.definition()?;
            if registry.project().is_none() && !global {
                ax_orchestrator::validate_definition(&definition, scope(global)).map_err(err)?;
                println!(
                    "{} is a valid definition. Its references are checked inside an ax project.",
                    definition.id
                );
                return Ok(());
            }
            // The checks of a save: references, the parent chain and narrowing.
            match &read {
                AgentFile::Policy(frontmatter, body) if !global => {
                    ax_mcp::orchestration_host::check_policy_item(registry, frontmatter, body)
                        .await
                        .map_err(err)?
                }
                _ => registry
                    .check_definition(scope(global), &definition)
                    .await
                    .map_err(err)?,
            }
            println!("{} is valid; nothing was stored.", definition.id);
            Ok(())
        }
        AgentCommand::Preview {
            id,
            file,
            vendor,
            prompt,
            json,
        } => {
            let file = file.as_deref().map(AgentFile::read).transpose()?;
            let subject = match (&file, &id) {
                (Some(AgentFile::Definition(definition)), _) => {
                    ax_mcp::agent_editor::Subject::Draft(definition)
                }
                // As its save maps it, an override of a global agent included
                // (review 08-2).
                (Some(AgentFile::Policy(frontmatter, body)), _) => {
                    ax_mcp::agent_editor::Subject::Policy(frontmatter, body)
                }
                (None, Some(id)) => ax_mcp::agent_editor::Subject::Stored(id),
                (None, None) => return Err("name an agent or pass --file".into()),
            };
            let preview = ax_mcp::agent_editor::preview(
                registry,
                &session.root,
                subject,
                vendor.as_deref(),
                &prompt,
            )
            .await?;
            if json {
                return print_json(&preview);
            }
            print_preview(&preview);
            Ok(())
        }
        AgentCommand::ContextOptions { json } => {
            let pool = project(&session)?;
            let options = ax_mcp::agent_editor::context_options(pool, &session.root).await?;
            if json {
                return print_json(&options);
            }
            for (key, name) in [
                ("rules", "id"),
                ("skills", "name"),
                ("specs", "id"),
                ("plans", "id"),
                ("memoryTags", "tag"),
            ] {
                let items: Vec<&str> = options[key]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|item| item[name].as_str())
                    .collect();
                println!(
                    "{key}: {}",
                    if items.is_empty() {
                        "-".to_string()
                    } else {
                        items.join(", ")
                    }
                );
            }
            Ok(())
        }
        AgentCommand::Import {
            file,
            vendor,
            global,
            json,
        } => {
            let created = match vendor {
                Some(vendor) => {
                    sync::import_file(registry, &vendor, Path::new(&file), scope(global), &who)
                        .await
                        .map_err(err)?
                }
                None => {
                    let definition = parse_agent(&file)?;
                    registry
                        .create_with_source(scope(global), definition, &who, "import")
                        .await
                        .map_err(err)?
                }
            };
            if json {
                return print_json(&created);
            }
            println!(
                "Imported {} v{} (disabled).",
                created.definition.id, created.version
            );
            Ok(())
        }
        AgentCommand::Export { id, vendor, out } => {
            let text = match vendor {
                Some(vendor) => {
                    let resolved = registry.resolve(&id, Some(&vendor)).await.map_err(err)?;
                    let file = vendor::adapter(&vendor)
                        .map_err(err)?
                        .export(&resolved)
                        .map_err(err)?;
                    for dropped in &file.report.dropped {
                        eprintln!(
                            "not in the {vendor} file: {} ({})",
                            dropped.field, dropped.reason
                        );
                    }
                    file.content
                }
                None => {
                    yaml::to_yaml(&registry.get(&id).await.map_err(err)?.definition).map_err(err)?
                }
            };
            match out {
                Some(path) => {
                    std::fs::write(&path, text).map_err(|error| format!("{path}: {error}"))
                }
                None => {
                    print!("{text}");
                    Ok(())
                }
            }
        }
        AgentCommand::History { id, json } => {
            let history = registry.history(&id).await.map_err(err)?;
            if json {
                return print_json(&history);
            }
            for revision in history {
                println!(
                    "v{:<4} {:<8} {:<16} {} {}",
                    revision.version,
                    revision.source,
                    revision.actor,
                    revision.created_at,
                    &revision.content_hash[..12]
                );
            }
            Ok(())
        }
        AgentCommand::Restore {
            id,
            version,
            based_on,
            json,
        } => {
            let restored = registry
                .restore_based_on(&id, version, based_on, &who)
                .await
                .map_err(err)?;
            if json {
                return print_json(&restored);
            }
            println!(
                "{id} is at v{} with the body of v{version}.",
                restored.version
            );
            Ok(())
        }
        AgentCommand::Enable { id } => {
            registry.set_enabled(&id, true).await.map_err(err)?;
            println!("{id} is enabled.");
            Ok(())
        }
        AgentCommand::Disable { id } => {
            registry.set_enabled(&id, false).await.map_err(err)?;
            println!("{id} is disabled.");
            Ok(())
        }
        AgentCommand::Archive { id } => {
            registry.archive(&id).await.map_err(err)?;
            println!("{id} is archived.");
            Ok(())
        }
        AgentCommand::Unarchive { id } => {
            registry.unarchive(&id).await.map_err(err)?;
            println!("{id} is back, disabled.");
            Ok(())
        }
        AgentCommand::Override { id, file } => {
            let patch: Patch = parse(&file)?;
            let version = registry
                .set_project_override(&id, patch, &who)
                .await
                .map_err(err)?;
            println!("This project's override of {id} is at v{version}.");
            Ok(())
        }
        AgentCommand::Migrate {
            dry_run,
            rollback,
            json,
        } => {
            let pool = registry
                .project()
                .ok_or("no ax database in this project; run `ax init` first")?
                .clone();
            if rollback {
                let report = ax_mcp::agent_migration::rollback(&pool, &session.root, None).await?;
                if json {
                    return print_json(&report);
                }
                println!("Rolled back: {} agents.", report.restored.len());
                for line in &report.left {
                    println!("not restored: {line}");
                }
                return Ok(());
            }
            let report =
                ax_mcp::agent_migration::migrate(registry, &pool, &session.root, dry_run).await?;
            if json {
                return print_json(&report);
            }
            for item in &report.items {
                println!(
                    "{:<9} {:<8} {} v{}{}",
                    item.outcome,
                    item.kind,
                    item.agent,
                    item.version,
                    item.reason
                        .as_deref()
                        .map(|r| format!(" ({r})"))
                        .unwrap_or_default()
                );
            }
            if report.items.is_empty() {
                println!("Nothing to migrate: every agent is a policy agent.");
            }
            if let Some(backup) = &report.backup {
                println!("Backup: {backup} (undo with `ax agent migrate --rollback`)");
            } else if dry_run {
                println!("Dry run: nothing was written.");
            }
            Ok(())
        }
        AgentCommand::Sync {
            vendor,
            agents,
            dry_run,
            force,
            json,
        } => {
            if vendor == "claude" {
                return sync_claude(&session, &agents, force, dry_run, json).await;
            }
            let options = SyncOptions {
                dry_run,
                force,
                agents,
            };
            let items = sync::sync(registry, &session.root, &vendor, &options)
                .await
                .map_err(err)?;
            if json {
                return print_json(&items);
            }
            for item in &items {
                println!(
                    "{:<10} {} {}",
                    format!("{:?}", item.status).to_lowercase(),
                    item.path.display(),
                    if item.written { "(written)" } else { "" }
                );
                for line in &item.diff {
                    println!("    {line}");
                }
                for dropped in &item.report.dropped {
                    println!(
                        "    not in the file: {} ({})",
                        dropped.field, dropped.reason
                    );
                }
            }
            if items
                .iter()
                .any(|item| item.status == sync::SyncStatus::Conflict && !item.written)
            {
                return Err("some files are not owned by ax or were edited; nothing was written to them. Use --force to overwrite, or `ax agent import --vendor` to take them in.".into());
            }
            Ok(())
        }
        AgentCommand::Templates { json } => {
            let all = templates::templates();
            if json {
                return print_json(&all);
            }
            for template in all {
                println!("{:<24} {}", template.id, template.description);
            }
            Ok(())
        }
        AgentCommand::Install {
            template,
            id,
            global,
            with_schedule,
        } => {
            let (installed, schedule) = templates::install_with_schedule(
                registry,
                &template,
                id.as_deref(),
                scope(global),
                &who,
                with_schedule,
            )
            .await
            .map_err(err)?;
            let vendor = match &installed.definition.vendor {
                Some(vendor) => format!("vendor {vendor} (the machine's default runtime)"),
                None => "no vendor".to_string(),
            };
            let agent = installed.definition.id;
            println!("Installed {agent}: disabled, {vendor}, no permissions, no budget. Edit it with `ax agent update`.");
            if let Some(schedule) = schedule {
                let saved = schedule.map_err(err)?;
                println!("Stored schedule {} (paused).", saved.schedule.id);
            }
            Ok(())
        }
        AgentCommand::Run {
            id,
            prompt,
            vendor,
            accept_unenforced,
            no_wait,
            workspace,
            base,
            context,
            json,
        } => {
            project(&session)?;
            let workspace = match workspace {
                Some(path) => Some(exec::Workspace {
                    path: if path.is_absolute() {
                        path
                    } else {
                        std::env::current_dir()
                            .map_err(|e| e.to_string())?
                            .join(path)
                    },
                    base,
                }),
                None => None,
            };
            let start = exec::Start::Manual(Box::new(NewRun {
                agent_id: id,
                prompt,
                trigger_kind: "manual".into(),
                trigger_ref: Some(who.clone()),
                vendor,
                accept_unenforced,
                ..NewRun::default()
            }));
            let run = start_here_with(
                &session,
                start,
                &who,
                !no_wait,
                workspace,
                context != "none",
            )
            .await?;
            if json {
                return print_json(&run);
            }
            println!("run {} is {}", run.id, run.state.as_str());
            if let Some(error) = &run.error {
                println!("{error}");
            }
            if let Some(output) = &run.output {
                print!("{output}");
            }
            Ok(())
        }
    }
}

/// The last fire attempt of a schedule, in words (SPEC-09 C7), and for a
/// refused one the `Not firing: …` sentence the admin and `scheduleShow`
/// show (U7).
fn print_last_fire(record: &schedule::ScheduleRecord) {
    match &record.last_fire {
        None => println!("Last fire: none yet"),
        Some(fire) => {
            println!(
                "Last fire: {} at {}{}{}",
                fire.outcome,
                describe::wall_time(fire.at, &record.schedule.timezone),
                if fire.reason.is_empty() { "" } else { ": " },
                fire.reason
            );
            if let Some(sentence) = &fire.not_firing {
                println!("{sentence}");
            }
        }
    }
}

pub async fn run_schedule(command: ScheduleCommand) -> Result<(), String> {
    let session = open(Some(schedule_access(&command))).await?;
    if let Gate::Nothing = gate(&session, Some(schedule_access(&command))).await? {
        return Ok(());
    }
    guard(&session, &schedule_operations(&command)).await?;
    let registry = &session.registry;
    let pool = project(&session)?;
    let who = actor();
    // The planned next fire, as `schedules` and `scheduleShow` answer it
    // (`nextFire`, review 09 round 12): an enabled time-based schedule with
    // none left is finished; one whose next fire cannot be worked out says
    // so and is not finished (`nextFireError`, round 13).
    let show = |record: &schedule::ScheduleRecord| {
        let described = describe::described(record, runs::now_ms());
        println!(
            "{:<24} {:<8} {:<30} {}",
            record.schedule.id,
            if described.finished() {
                "finished"
            } else if record.enabled {
                "active"
            } else {
                "paused"
            },
            // `agent X`, or `workflow X` for a schedule that starts one.
            record.schedule.target(),
            if described.next_fire_error.is_some() {
                format!("next fire {}", described.next_fire_line())
            } else {
                format!("next {}", described.next_fire_line())
            }
        );
        println!("  {}", describe::trigger(&record.schedule));
    };
    // A fire time in UTC and on the schedule's clock (SPEC-09 U3).
    let both = |at: i64, zone: &str| {
        format!(
            "{}  {}",
            describe::utc_iso(at),
            describe::wall_time(at, zone)
        )
    };
    match command {
        ScheduleCommand::List { json } => {
            let schedules = schedule::list(pool).await.map_err(err)?;
            if json {
                let now = runs::now_ms();
                let described: Vec<_> = schedules
                    .iter()
                    .map(|record| describe::described(record, now))
                    .collect();
                return print_json(&described);
            }
            schedules.iter().for_each(show);
            Ok(())
        }
        ScheduleCommand::Create { file, expect, json }
        | ScheduleCommand::Update { file, expect, json } => {
            let schedule: Schedule = parse(&file)?;
            let saved = schedule::save_as(registry, schedule, &who, expect.expect()?)
                .await
                .map_err(err)?;
            if json {
                return print_json(&saved);
            }
            show(&saved);
            if !saved.enabled {
                println!(
                    "It is paused. Start it with `ax schedule resume {}`.",
                    saved.schedule.id
                );
            }
            Ok(())
        }
        ScheduleCommand::Show { id, json } => {
            let record = schedule::get(pool, &id).await.map_err(err)?;
            if json {
                return print_json(&describe::described(&record, runs::now_ms()));
            }
            show(&record);
            let words = describe::schedule(&record.schedule);
            if let Some(line) = &words.target {
                println!("  {line}");
            }
            println!("  {}", words.overlap);
            println!("  {}", words.missed);
            for line in words.clock_changes.iter().chain(&words.window) {
                println!("  {line}");
            }
            print_last_fire(&record);
            print!("{}", serde_yaml::to_string(&record.schedule).map_err(err)?);
            Ok(())
        }
        ScheduleCommand::Duplicate { id, new_id, json } => {
            let copy = schedule::duplicate(registry, &id, &new_id, &who)
                .await
                .map_err(err)?;
            if json {
                return print_json(&copy);
            }
            show(&copy);
            println!(
                "It is paused. Start it with `ax schedule resume {}`.",
                copy.schedule.id
            );
            Ok(())
        }
        ScheduleCommand::Delete { id } => {
            schedule::delete(registry, &id, &who).await.map_err(err)?;
            println!("Deleted {id}.");
            Ok(())
        }
        ScheduleCommand::Pause { id } => {
            schedule::set_enabled(registry, &id, false, &who)
                .await
                .map_err(err)?;
            println!("{id} is paused.");
            Ok(())
        }
        ScheduleCommand::Resume { id } => {
            let record = schedule::set_enabled(registry, &id, true, &who)
                .await
                .map_err(err)?;
            show(&record);
            Ok(())
        }
        ScheduleCommand::Trigger {
            id,
            request_id,
            json,
        } => {
            // An agent run, or a workflow run of a schedule that starts a
            // workflow (SPEC-10 U2).
            match schedule::trigger_fired(registry, &id, &who, request_id.as_deref())
                .await
                .map_err(err)?
            {
                schedule::Fired::Run(run) => {
                    if json {
                        return print_json(&run);
                    }
                    println!("run {} is {}", run.id, run.state.as_str());
                }
                schedule::Fired::Workflow(run) => {
                    if json {
                        return print_json(&run);
                    }
                    println!(
                        "workflow run {} of {} is {}",
                        run.id, run.workflow_id, run.state
                    );
                }
            }
            Ok(())
        }
        ScheduleCommand::Next { id, count, json } => {
            // The same bound as `scheduleNext {count}`.
            if !(1..=100).contains(&count) {
                return Err(format!("--count is 1 to 100, not {count}"));
            }
            // From the stored next fire time, as the scheduler fires; one
            // that passed is marked overdue (the twin of `scheduleNext`).
            let record = schedule::get(pool, &id).await.map_err(err)?;
            let fires = schedule::next_fires(&record, runs::now_ms(), count).map_err(err)?;
            if json {
                // Still the list of milliseconds: an overdue time is the one
                // before now.
                let times: Vec<i64> = fires.iter().map(|fire| fire.at).collect();
                return print_json(&times);
            }
            let zone = &record.schedule.timezone;
            // Paused: it fires when resumed, not on a pass (review 09 round 14).
            let note = schedule::overdue_note(record.enabled);
            for fire in &fires {
                if fire.overdue {
                    println!("{}  ({note})", both(fire.at, zone));
                } else {
                    println!("{}", both(fire.at, zone));
                }
            }
            Ok(())
        }
        ScheduleCommand::Upcoming { days, ids, json } => {
            if !(1..=366).contains(&days) {
                return Err(format!("--days is 1 to 366, not {days}"));
            }
            let from = runs::now_ms();
            let to = from + i64::from(days) * 86_400_000;
            let schedules = schedule::list(pool).await.map_err(err)?;
            let ids = (!ids.is_empty()).then_some(ids);
            let upcoming =
                schedule::upcoming(&schedules, from, from, to, ids.as_deref()).map_err(err)?;
            if json {
                return print_json(&upcoming);
            }
            for entry in &upcoming.entries {
                println!(
                    "{}  {:<24} {}{}",
                    both(entry.at, &entry.timezone),
                    entry.schedule_id,
                    // `agent X`, or `workflow X` for a schedule that starts one.
                    entry.target(),
                    if entry.dst_shift {
                        "  (clock change)"
                    } else {
                        ""
                    }
                );
            }
            if upcoming.entries.is_empty() {
                println!(
                    "No active cron, interval or once schedule fires in the next {days} days."
                );
            }
            // Named, while the others are listed (the twin of
            // `scheduleUpcoming`'s `unplanned`, review 09 round 14).
            for unplanned in &upcoming.unplanned {
                println!("Not planned: {}", schedule::unplanned_text(unplanned));
            }
            if upcoming.capped {
                println!(
                    "More fire times fall in the window; the first {} are listed.",
                    upcoming.cap
                );
            }
            Ok(())
        }
        ScheduleCommand::Preview { file, count, json } => {
            // The twin of `schedulePreview`: the checks of a save, nothing
            // stored. The same bound as `next` and `scheduleNext {count}`.
            if !(1..=100).contains(&count) {
                return Err(format!("--count is 1 to 100, not {count}"));
            }
            let draft: Schedule = parse(&file)?;
            schedule::validate(&draft).map_err(err)?;
            // The checks of a save too: the workflow or agent exists
            // (10-R11 S2), and a stored id keeps its kind (10-R13 S1).
            schedule::check_preview(registry, &draft)
                .await
                .map_err(err)?;
            let times = schedule::next_times(&draft, runs::now_ms(), count).map_err(err)?;
            let words = describe::schedule(&draft);
            if json {
                let entries: Vec<serde_json::Value> = times
                    .iter()
                    .map(|at| {
                        serde_json::json!({ "at": at, "atUtc": describe::utc_iso(*at),
                            "local": describe::wall_time(*at, &draft.timezone) })
                    })
                    .collect();
                return print_json(&serde_json::json!({
                    "valid": true, "times": times, "entries": entries, "description": words,
                }));
            }
            println!("valid; {} fire times ahead", times.len());
            println!("  {}", words.text);
            times
                .iter()
                .for_each(|time| println!("{}", both(*time, &draft.timezone)));
            Ok(())
        }
        ScheduleCommand::History { id, limit, json } => {
            // The workflow runs it started, read by its id (review round 8 F1).
            let schedule::History {
                record,
                runs: found,
                workflow_runs: started,
            } = schedule::history(pool, &id, list_limit(limit))
                .await
                .map_err(err)?;
            if json {
                // The shape of `scheduleHistory`.
                return print_json(&serde_json::json!({
                    "id": id, "runs": found, "workflowRuns": started,
                    "lastFire": record.last_fire,
                }));
            }
            print_last_fire(&record);
            for run in found {
                println!(
                    "{} {:<18} {}",
                    run.id,
                    run.state.as_str(),
                    describe::utc_iso(run.created_at)
                );
            }
            for run in started {
                println!(
                    "workflow run {} {:<10} {}",
                    run.id,
                    run.state,
                    describe::utc_iso(run.created_at)
                );
            }
            Ok(())
        }
        ScheduleCommand::Serve {
            every,
            once,
            allow_replica,
        } => {
            // The diagnostic foreground mode of the orchestration service. In
            // normal operation the service runs inside `ax mcp remote serve` or
            // `ax server run`; this takes over only when none holds the lease.
            if allow_replica {
                eprintln!("--allow-replica is ignored: a Replica never runs the orchestration service; the Primary schedules and executes.");
            }
            let mut options = ax_mcp::orchestration_host::service_options(&session.root, "cli");
            options.component_every = std::time::Duration::from_secs(every.max(1));
            if once {
                let report = ax_orchestrator::service::run_once(registry.clone(), options)
                    .await
                    .map_err(err)?;
                for id in &report.recovered {
                    println!("recovered: run {id}");
                }
                for id in &report.requeued {
                    println!("requeued: run {id}");
                }
                for id in &report.scheduled {
                    println!("scheduled: run {id}");
                }
                for id in &report.from_events {
                    println!("event: run {id}");
                }
                for (id, state) in &report.finished {
                    println!("finished: run {id} is {state}");
                }
                return Ok(());
            }
            let supervisor = ax_orchestrator::service::Supervisor::start(registry.clone(), options);
            let mut last = String::new();
            // One listener for the whole run, so no signal falls between two waits.
            let signal = async {
                tokio::select! {
                    _ = tokio::signal::ctrl_c() => {}
                    _ = terminate() => {}
                }
            };
            tokio::pin!(signal);
            loop {
                let state = format!("{:?}", supervisor.health().service);
                if state != last {
                    println!("service: {state}");
                    last = state;
                }
                tokio::select! {
                    _ = &mut signal => break,
                    _ = tokio::time::sleep(std::time::Duration::from_millis(500)) => {}
                }
            }
            println!("stopping: running runs get their grace period");
            supervisor.stop().await;
            Ok(())
        }
    }
}

pub async fn run_run(command: RunCommand) -> Result<(), String> {
    let session = open(Some(run_access(&command))).await?;
    if let Gate::Nothing = gate(&session, Some(run_access(&command))).await? {
        return Ok(());
    }
    guard(&session, &run_operations(&command)).await?;
    let pool = project(&session)?;
    let who = actor();
    match command {
        RunCommand::List {
            agent,
            event,
            correlation,
            state,
            trigger,
            vendor,
            from,
            to,
            query,
            cursor,
            limit,
            json,
        } => {
            // The filters and page of MCP `runs` (SPEC-11 U6).
            let filter = runs::RunFilter {
                agent,
                event,
                correlation,
                state,
                trigger,
                vendor,
                from: from
                    .as_deref()
                    .map(|at| when_ms("--from", at, false))
                    .transpose()?,
                to: to
                    .as_deref()
                    .map(|at| when_ms("--to", at, true))
                    .transpose()?,
                text: query,
                cursor,
                ..runs::RunFilter::default()
            };
            let page = runs::list_runs_page(pool, &filter, list_limit(limit))
                .await
                .map_err(err)?;
            let next = page
                .next_cursor
                .as_ref()
                .map(|cursor| format!("next page: --cursor {cursor}"));
            if json {
                // The list stays an array; the next page is said beside it.
                if let Some(next) = &next {
                    eprintln!("{next}");
                }
                return print_json(&page.runs);
            }
            for run in page.runs {
                println!(
                    "{} {:<20} {:<24} {:<8} {}",
                    run.id,
                    run.state.as_str(),
                    run.agent_id,
                    run.trigger_kind,
                    match run.cost_usd {
                        Some(cost) => format!("${cost:.4} ({})", run.cost_kind),
                        None => "cost unknown".into(),
                    }
                );
            }
            if let Some(next) = next {
                println!("{next}");
            }
            Ok(())
        }
        RunCommand::Show { id, json } => {
            // The detail of MCP `run` (SPEC-11 U6).
            let detail = runs::run_detail(pool, &id).await.map_err(err)?;
            if json {
                return print_json(&detail);
            }
            let run = &detail.run;
            println!(
                "run {} of {} is {}",
                run.id,
                run.agent_id,
                run.state.as_str()
            );
            println!(
                "  agent revision: {}",
                run.agent_version
                    .map_or("unknown".to_string(), |version| format!("v{version}"))
            );
            println!(
                "  runtime: {}; model: {}",
                run.vendor.as_deref().unwrap_or("unknown"),
                run.model.as_deref().unwrap_or("the runtime's default")
            );
            println!(
                "  trigger: {}{}",
                run.trigger_kind,
                run.trigger_ref
                    .as_deref()
                    .map(|reference| format!(" ({reference})"))
                    .unwrap_or_default()
            );
            println!(
                "  cost: {}",
                match run.cost_usd {
                    Some(cost) => format!("${cost:.4} ({})", run.cost_kind),
                    None => "unknown".into(),
                }
            );
            if let Some(reason) = &detail.blocking_reason {
                println!("  blocked: {reason}");
            }
            match &detail.snapshot {
                Some(snapshot) => println!(
                    "  snapshot: {}{}",
                    snapshot.hash,
                    snapshot
                        .manifest_id
                        .as_deref()
                        .map(|manifest| format!(" (manifest {manifest})"))
                        .unwrap_or_default()
                ),
                None => println!("  snapshot: none"),
            }
            let events = detail.events.clone();
            // What the vendor reported in its output (SPEC-06 V5).
            if let Some(turns) = run.turns {
                println!("  turns: {turns}");
            }
            if let Some(session) = &run.vendor_session {
                println!("  vendor session: {session}");
            }
            for event in events {
                println!("  {} {:<20} {}", event.at, event.to, event.message);
            }
            Ok(())
        }
        RunCommand::Logs {
            id,
            follow,
            after_seq,
            limit,
        } => {
            if after_seq < 0 {
                return Err("--after-seq is a log sequence number: 0 or more".into());
            }
            let mut after = after_seq;
            loop {
                // A page as MCP `run` gives it with afterSeq and limit; when
                // following, whether the run has finished.
                let runs::LogTail { page, finished } =
                    runs::log_tail(pool, &id, after, limit.map(list_limit), follow)
                        .await
                        .map_err(err)?;
                for line in &page.lines {
                    after = line.seq;
                    println!("{}", line.text);
                }
                if page.more && !follow {
                    eprintln!("more output: --after-seq {after}");
                    return Ok(());
                }
                if page.more {
                    continue;
                }
                if !follow || finished == Some(true) {
                    return Ok(());
                }
                tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            }
        }
        RunCommand::Cancel { id } => {
            let run = runs::cancel(pool, &id, &who).await.map_err(err)?;
            println!("run {} is {}", run.id, run.state.as_str());
            Ok(())
        }
        RunCommand::Retry { id } => {
            let run = runs::retry_run(&session.registry, &id, &who)
                .await
                .map_err(err)?;
            println!(
                "run {} is {} (attempt {})",
                run.id,
                run.state.as_str(),
                run.attempt
            );
            Ok(())
        }
        RunCommand::Approve { id } => {
            let run = runs::approve_run(&session.registry, &id, &who)
                .await
                .map_err(err)?;
            println!("run {} is {}", run.id, run.state.as_str());
            Ok(())
        }
        RunCommand::Snapshot { id, json: _ } => {
            // The sealed context manifest (SPEC-05 X20); a run from before
            // manifests prints its snapshot. Only a missing one is "no
            // snapshot"; any other failure is shown as it is.
            let body = runs::sealed_body(pool, &id)
                .await
                .map_err(|error| match error {
                    ax_orchestrator::Error::NotFound { .. } => format!("run {id} has no snapshot"),
                    other => other.to_string(),
                })?;
            println!(
                "{}",
                serde_json::to_string_pretty(&body).map_err(|e| e.to_string())?
            );
            Ok(())
        }
        RunCommand::Budget {
            max_runs_per_day,
            max_cost_per_day,
            max_cost_per_month,
            per_run_default,
            scope,
            target,
            period,
            max_runs,
            max_cost,
            remove,
            clear,
            json,
        } => {
            // The same changes as MCP `limitsSet` (SPEC-11 U3): limits that
            // cannot be parsed are shown, not an error, and a clear or a new
            // set replaces them (U2).
            let files = ax_orchestrator::ConfigFiles::new(
                ax_utils::paths::home_dir().as_deref(),
                Some(&session.root),
            );
            // The limits of before 11-B move into the budget settings once.
            let module = session.registry.module();
            let legacy = runs::ProjectLimitsPatch {
                max_runs_per_day,
                max_cost_per_day_usd: max_cost_per_day,
                max_cost_per_month_usd: max_cost_per_month,
                per_run_default_usd: per_run_default,
            };
            let change = match scope {
                Some(scope) => {
                    if legacy.max_runs_per_day.is_some()
                        || legacy.max_cost_per_day_usd.is_some()
                        || legacy.max_cost_per_month_usd.is_some()
                    {
                        return Err("with --scope, set the limit with --period, --max-runs, \
                                    --max-cost and --per-run-default"
                            .into());
                    }
                    let mut body = serde_json::json!({ "scope": scope });
                    if let Some(target) = target {
                        body["target"] = target.into();
                    }
                    if let Some(period) = period {
                        body["period"] = period.into();
                    }
                    if clear {
                        body["clear"] = true.into();
                    } else if remove {
                        body["remove"] = true.into();
                    } else {
                        if let Some(runs) = max_runs {
                            body["maxRuns"] = runs.into();
                        }
                        if let Some(cost) = max_cost {
                            body["maxCostUsd"] = cost.into();
                        }
                        if let Some(cost) = per_run_default {
                            body["perRunDefaultUsd"] = cost.into();
                        }
                    }
                    runs::LimitsChange::Body(body)
                }
                None => {
                    if target.is_some()
                        || period.is_some()
                        || max_runs.is_some()
                        || max_cost.is_some()
                        || remove
                    {
                        return Err("--target, --period, --max-runs, --max-cost and --remove \
                                    go with --scope"
                            .into());
                    }
                    if clear || !legacy.is_empty() {
                        runs::LimitsChange::Project {
                            clear,
                            patch: legacy,
                        }
                    } else {
                        runs::LimitsChange::None
                    }
                }
            };
            // The change, then the report read again from the settings files.
            let report = Box::pin(runs::limits_report(
                &session.registry,
                pool,
                &files,
                module.enabled,
                change,
                &who,
            ))
            .await
            .map_err(err)?;
            if json {
                return print_json(&report);
            }
            println!("{}", report.text());
            Ok(())
        }
        RunCommand::Replay {
            id,
            mode,
            vendor,
            accept_unenforced,
            no_wait,
            json,
        } => {
            let start = exec::Start::Replay {
                id: id.clone(),
                mode,
                vendor,
                accept_unenforced,
            };
            let replay = start_here(&session, start, &who, !no_wait).await?;
            if json {
                return print_json(&replay);
            }
            println!(
                "replay {} of {id} is {} (context reproducible; the output may differ)",
                replay.id,
                replay.state.as_str()
            );
            if let Some(error) = &replay.error {
                println!("{error}");
            }
            if let Some(output) = &replay.output {
                print!("{output}");
            }
            println!("The context is the same; a model may still answer differently.");
            Ok(())
        }
        RunCommand::Diff { first, second } => {
            let (a, b) = runs::run_pair(pool, &first, &second).await.map_err(err)?;
            println!(
                "{first}: {} ({})   {second}: {} ({})",
                a.state.as_str(),
                a.snapshot_hash
                    .as_deref()
                    .map(|h| &h[..12])
                    .unwrap_or("no snapshot"),
                b.state.as_str(),
                b.snapshot_hash
                    .as_deref()
                    .map(|h| &h[..12])
                    .unwrap_or("no snapshot"),
            );
            let lines = sync::line_diff(
                a.output.as_deref().unwrap_or_default(),
                b.output.as_deref().unwrap_or_default(),
            );
            if lines.is_empty() {
                println!("The outputs have the same lines.");
            }
            lines.iter().for_each(|line| println!("{line}"));
            Ok(())
        }
        RunCommand::Prune {
            days,
            run_days,
            auto_days,
            auto_run_days,
        } => {
            let request = runs::PruneRequest {
                auto_days,
                auto_run_days,
                days,
                run_days,
            };
            let runs::PruneReport {
                retention,
                pruned,
                pruned_runs,
            } = runs::prune_with(pool, request, &who).await.map_err(err)?;
            let mut report = serde_json::json!({
                "automaticAfterDays": retention.log_days,
                "automaticRunsAfterDays": retention.run_days,
                "retention": retention,
                "audit": "never pruned automatically",
            });
            if let Some(pruned) = pruned {
                report["pruned"] = serde_json::to_value(pruned).map_err(err)?;
            }
            if let Some(pruned) = pruned_runs {
                report["prunedRuns"] = serde_json::to_value(pruned).map_err(err)?;
            }
            print_json(&report)
        }
        RunCommand::KillSwitch { state } => {
            match state.as_str() {
                "on" => {
                    let stopped = runs::set_kill_switch(pool, true, &who).await.map_err(err)?;
                    println!(
                        "The kill switch is on. {} running runs were asked to stop.",
                        stopped.len()
                    );
                }
                "off" => {
                    runs::set_kill_switch(pool, false, &who)
                        .await
                        .map_err(err)?;
                    println!("The kill switch is off.");
                }
                "status" => println!(
                    "The kill switch is {}.",
                    if runs::kill_switch(pool).await.map_err(err)? {
                        "on"
                    } else {
                        "off"
                    }
                ),
                other => return Err(format!("{other}: use on, off or status")),
            }
            Ok(())
        }
    }
}

pub async fn run_vendor(command: VendorCommand) -> Result<(), String> {
    let root = resolve_project_root(None);
    match command {
        VendorCommand::List { json } => {
            let matrix = vendor::matrix().map_err(err)?;
            if json {
                return print_json(&matrix["vendors"]);
            }
            for entry in matrix["vendors"].as_array().into_iter().flatten() {
                println!(
                    "{:<12} {:<20} configuration {:<14} runtime {:<14} {}",
                    entry["id"].as_str().unwrap_or_default(),
                    entry["name"].as_str().unwrap_or_default(),
                    entry["configuration"].as_str().unwrap_or_default(),
                    entry["runtime"].as_str().unwrap_or_default(),
                    if entry["adapter"] == true {
                        "adapter"
                    } else {
                        "no adapter"
                    }
                );
            }
            Ok(())
        }
        VendorCommand::Detect { json } => {
            let found = interruptible(move || vendor::detect_all(&root)).await?;
            if json {
                return print_json(&found);
            }
            for detection in found {
                let executable = match (&detection.executable, &detection.note) {
                    (Some(path), _) => path.display().to_string(),
                    (None, Some(note)) if !detection.in_catalog => note.clone(),
                    (None, _) => "not found".into(),
                };
                let version = match (&detection.version_error, &detection.version) {
                    (Some(error), _) => format!("version unknown: {error}"),
                    (None, Some(version)) => version.clone(),
                    (None, None) if detection.executable.is_some() => {
                        detection.note.clone().unwrap_or_default()
                    }
                    (None, None) => String::new(),
                };
                println!(
                    "{:<12} project folder: {:<4} executable: {} {}",
                    detection.vendor,
                    if detection.configured { "yes" } else { "no" },
                    executable,
                    version
                );
            }
            println!(
                "CLIs are found through the ax-installer catalog. The project folder is checked only for vendors with an adapter."
            );
            Ok(())
        }
        VendorCommand::Readiness { json } => {
            let folder = root.clone();
            let found = interruptible(move || vendor::detect_all(&folder)).await?;
            let registry = Registry::new(
                ax_global_db::open_and_init(&ax_global_db::global_db_path().map_err(err)?)
                    .await
                    .map_err(err)?,
                None,
            );
            let rows = ax_mcp::agent_editor::vendor_readiness(&registry, &found)?;
            if json {
                return print_json(&rows);
            }
            for row in rows.as_array().into_iter().flatten() {
                let yes = |key: &str| if row[key] == true { "yes" } else { "no" };
                println!(
                    "{:<12} installed {:<3} runtime {:<3} runnable {:<3} matrix {:<13} authentication not checked",
                    row["vendor"].as_str().unwrap_or_default(),
                    yes("installed"),
                    yes("runtime"),
                    yes("runnable"),
                    row["matrixRuntime"].as_str().unwrap_or_default(),
                );
            }
            Ok(())
        }
        VendorCommand::Capabilities { vendor: None } => print_json(&vendor::matrix().map_err(err)?),
        VendorCommand::Capabilities { vendor: Some(id) } => {
            print_json(&vendor::matrix_entry(&id).map_err(err)?)
        }
        VendorCommand::Validate { vendor: id, file } => {
            vendor::adapter(&id)
                .map_err(err)?
                .validate(&read_input(&file)?)
                .map_err(err)?;
            println!("{file} is a valid {id} agent file.");
            Ok(())
        }
    }
}

pub async fn run_worker(command: WorkerCommand) -> Result<(), String> {
    let root = resolve_project_root(None);
    let json = match command {
        WorkerCommand::Health { json } => return run_health(&root, json).await,
        WorkerCommand::List { json } | WorkerCommand::Status { json } => json,
    };
    // A status read: no database is opened.
    let module = module_source(&root).status();
    let folder = root.clone();
    let runtimes = interruptible(move || vendor::detect_runtimes(&folder)).await?;
    // The service that holds this project's lease, read without creating tables.
    let database = root.join(".ax").join("ax.db");
    let service = if database.is_file() {
        let opened = ax_db::Database::open(&database).await.map_err(err)?;
        ax_orchestrator::service::lease_holder(opened.pool())
            .await
            .map_err(err)?
    } else {
        None
    };
    let worker = serde_json::json!({
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "orchestrationEnabled": module.enabled,
        "module": module,
        "runtimes": runtimes,
        "project": root,
        "service": service,
    });
    if json {
        return print_json(&worker);
    }
    println!(
        "orchestration {} on {} {}; runtimes: {}",
        if module.enabled { "on" } else { "off" },
        std::env::consts::OS,
        std::env::consts::ARCH,
        runtimes
            .iter()
            .map(|d| d.vendor.clone())
            .collect::<Vec<_>>()
            .join(", ")
    );
    match &service {
        Some(holder) if holder.live => println!(
            "service: running in {} ({}), heartbeat {} ms ago",
            holder.owner,
            holder.host,
            runs::now_ms() - holder.heartbeat_at
        ),
        Some(holder) => println!("service: not running (last held by {})", holder.owner),
        None => println!("service: not running"),
    }
    Ok(())
}

/// `ax worker health`: the one health model (SPEC-11 U5), as MCP `health`
/// reads it. With the module off only the module is read: no database is
/// opened and no runtime is detected.
async fn run_health(root: &Path, json: bool) -> Result<(), String> {
    let module = module_source(root).status();
    let database = root.join(".ax").join("ax.db");
    let opened = if module.enabled && database.is_file() {
        Some(ax_db::Database::open(&database).await.map_err(err)?)
    } else {
        None
    };
    let health = Box::pin(ax_orchestrator::health::read(
        root,
        &module,
        opened.as_ref().map(|db| db.pool()),
    ))
    .await
    .map_err(err)?;
    if json {
        return print_json(&health);
    }
    if health.ready {
        println!("ready: runs can execute here");
    } else {
        println!("not ready:");
        for blocker in &health.blockers {
            println!("  - {blocker}");
        }
    }
    println!(
        "module:   {}",
        if health.module.enabled { "on" } else { "off" }
    );
    let service = &health.service;
    match service.state.as_str() {
        "running" | "expired" => println!(
            "service:  {} in {} ({}), heartbeat {} ms ago",
            service.state,
            service.owner.as_deref().unwrap_or("-"),
            service.host.as_deref().unwrap_or("-"),
            service.heartbeat_age_ms.unwrap_or_default()
        ),
        other => println!("service:  {other}"),
    }
    for (name, component) in &health.components {
        println!(
            "  {name:<12} last ok {} ago, {} failures in a row",
            component
                .age_ms
                .map(|age| format!("{age} ms"))
                .unwrap_or_else(|| "never".into()),
            component.consecutive_failures
        );
    }
    if let Some(runtimes) = &health.runtimes {
        let names: Vec<_> = runtimes.found.iter().map(|d| d.vendor.as_str()).collect();
        println!(
            "runtimes: {}",
            if names.is_empty() {
                "none found".to_string()
            } else {
                names.join(", ")
            }
        );
    }
    if let Some(database) = &health.database {
        println!(
            "database: schema step {} of {}, {} busy errors since start, WAL {}, {}",
            database.schema_version,
            database.expected_version,
            database.busy_errors,
            database
                .wal_bytes
                .map(|bytes| format!("{bytes} bytes"))
                .unwrap_or_else(|| "none".into()),
            if database.incident.is_some() {
                "an integrity incident is recorded"
            } else {
                "no integrity incident"
            }
        );
    }
    if let Some(runs) = &health.runs {
        println!(
            "runs:     {} in the queue ({} queued, {} retrying, {} pending), {} active, \
             {} waiting for approval, {} blocked",
            runs.queue_depth,
            runs.queued,
            runs.retrying,
            runs.pending,
            runs.active,
            runs.waiting_for_approval,
            runs.blocked
        );
    }
    if let Some(on) = health.kill_switch {
        println!("kill switch: {}", if on { "on" } else { "off" });
    }
    Ok(())
}

/// `ax audit`: the orchestration audit trail, newest first. The same read as
/// the admin's `audit` action; details were redacted when they were written.
pub async fn run_audit(limit: i64, json: bool) -> Result<(), String> {
    let session = open(Some(Access::Read)).await?;
    if let Gate::Nothing = gate(&session, Some(Access::Read)).await? {
        return Ok(());
    }
    guard(&session, &[Operation::Read]).await?;
    let pool = project(&session)?;
    let entries = runs::audit_trail(pool, list_limit(limit))
        .await
        .map_err(err)?;
    if json {
        return print_json(&entries);
    }
    if entries.is_empty() {
        println!("The audit trail is empty.");
    }
    for entry in &entries {
        println!(
            "{:<14} {:<16} {:<24} {:<24} {}",
            entry.at, entry.actor, entry.action, entry.subject, entry.detail
        );
    }
    Ok(())
}

/// Each problem of a workflow on its own line, on its node or edge.
fn print_problems(title: &str, problems: &[workflow::Problem]) {
    if problems.is_empty() {
        return;
    }
    eprintln!("{title}:");
    for problem in problems {
        match &problem.edge {
            Some(edge) => eprintln!("  edge {} -> {}: {}", edge.from, edge.to, problem.message),
            None => eprintln!("  {problem}"),
        }
    }
}

pub async fn run_workflow(command: WorkflowCommand) -> Result<(), String> {
    let session = open(workflow_access(&command)).await?;
    if let Gate::Nothing = gate(&session, workflow_access(&command)).await? {
        return Ok(());
    }
    guard(&session, &workflow_operations(&command)).await?;
    let registry = &session.registry;
    let pool = project(&session)?;
    let who = actor();
    let show = |run: &workflow::WorkflowRun| {
        println!(
            "workflow run {} of {} v{} is {}",
            run.id, run.workflow_id, run.workflow_version, run.state
        );
        for node in &run.nodes {
            println!("  {:<24} {:<22} {}", node.node, node.state, node.message);
        }
    };
    match command {
        WorkflowCommand::List { json } => {
            let all = workflow::list(pool).await.map_err(err)?;
            if json {
                let rows: Vec<_> = all
                    .iter()
                    .map(|(flow, version)| serde_json::json!({ "workflow": flow, "version": version }))
                    .collect();
                return print_json(&rows);
            }
            for (flow, version) in all {
                println!(
                    "{:<24} v{:<4} {} nodes  {}",
                    flow.id,
                    version,
                    flow.nodes.len(),
                    flow.name
                );
            }
            Ok(())
        }
        WorkflowCommand::Show { id, json } => {
            let shown = workflow::show(registry, &id).await.map_err(err)?;
            if json {
                return print_json(&shown);
            }
            let flow = &shown.workflow;
            println!(
                "{} v{}: {} nodes  {}",
                flow.id,
                shown.version,
                flow.nodes.len(),
                flow.name
            );
            for node in &flow.nodes {
                let kind = serde_json::to_value(&node.kind)
                    .ok()
                    .and_then(|kind| kind["kind"].as_str().map(str::to_string))
                    .unwrap_or_default();
                let needs = if node.needs.is_empty() {
                    String::new()
                } else {
                    format!("needs {}", node.needs.join(", "))
                };
                println!("  {:<24} {:<10} {needs}", node.id, kind);
            }
            print_problems("Problems now", &shown.problems);
            print_problems(
                "Keys the stored body has that ax does not know (left out; a save refuses them)",
                &shown.unknown_keys,
            );
            Ok(())
        }
        WorkflowCommand::Create { file, expect } => {
            // The body as written: an unknown key is refused with its path.
            let body: serde_json::Value = parse(&file)?;
            let id = body
                .get("id")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .to_string();
            let version = workflow::save_value(registry, &body, &who, expect.expect()?)
                .await
                .map_err(|error| match error {
                    ax_orchestrator::Error::Problems(problems) => {
                        print_problems("Problems", &problems);
                        format!("{id} was not stored: {}", problem_count(problems.len()))
                    }
                    other => err(other),
                })?;
            println!("{id} is at v{version}.");
            Ok(())
        }
        WorkflowCommand::History { id, json } => {
            let revisions = workflow::revisions(pool, &id).await.map_err(err)?;
            if json {
                return print_json(&revisions);
            }
            for revision in revisions {
                println!(
                    "v{:<4} {:<16} {}",
                    revision.version, revision.actor, revision.created_at
                );
            }
            Ok(())
        }
        WorkflowCommand::Restore {
            id,
            version,
            based_on,
        } => {
            let written = workflow::restore(registry, &id, version, based_on, &who)
                .await
                .map_err(|error| match error {
                    ax_orchestrator::Error::Problems(problems) => {
                        print_problems("Problems", &problems);
                        format!(
                            "v{version} of {id} was not restored: {}",
                            problem_count(problems.len())
                        )
                    }
                    other => err(other),
                })?;
            println!("{id} is at v{written} with the body of v{version}.");
            Ok(())
        }
        WorkflowCommand::Delete { id } => {
            workflow::delete(pool, &id, &who).await.map_err(err)?;
            println!("Deleted {id}; its runs stay.");
            Ok(())
        }
        WorkflowCommand::Validate { file, json } => {
            // Every problem at once, the agents' included (SPEC-10 U4), as
            // MCP `workflowValidate`.
            let body: serde_json::Value = parse(&file)?;
            let problems = workflow::check(registry, &body).await.map_err(err)?;
            if problems.is_empty() {
                let flow: Workflow = serde_json::from_value(body).map_err(err)?;
                let order = workflow::validate(&flow).map_err(err)?;
                if json {
                    return print_json(
                        &serde_json::json!({ "valid": true, "order": order, "problems": [] }),
                    );
                }
                println!("{} is valid. Order: {}", flow.id, order.join(", "));
                return Ok(());
            }
            if json {
                print_json(&serde_json::json!({ "valid": false, "problems": problems }))?;
            } else {
                print_problems("Problems", &problems);
            }
            Err(format!(
                "{file} is not valid: {}",
                problem_count(problems.len())
            ))
        }
        WorkflowCommand::Run {
            id,
            input,
            inputs,
            json,
        } => {
            let inputs = match inputs.as_deref() {
                None => serde_json::Map::new(),
                Some(text) => match serde_json::from_str(text) {
                    Ok(serde_json::Value::Object(values)) => values,
                    _ => return Err("--inputs is a JSON object of input values".to_string()),
                },
            };
            let run = workflow::start_with(registry, &id, &input, &inputs, &who)
                .await
                .map_err(err)?;
            if json {
                return print_json(&run);
            }
            show(&run);
            println!("`ax schedule serve` runs its agents and moves it on.");
            Ok(())
        }
        WorkflowCommand::Status { run, json } => {
            // A read (gated `Read`), as MCP `workflowRun`: moving the run on
            // could start a node, which is the service's work (SPEC-10 G15).
            let run = workflow::status(pool, &run).await.map_err(err)?;
            if json {
                return print_json(&run);
            }
            show(&run);
            Ok(())
        }
        WorkflowCommand::Approve { run, node } => {
            let run = workflow::approve_node(registry, &run, &node, &who)
                .await
                .map_err(err)?;
            show(&run);
            Ok(())
        }
        WorkflowCommand::Reject { run, node, reason } => {
            let run = workflow::reject_node(registry, &run, &node, &who, &reason)
                .await
                .map_err(err)?;
            show(&run);
            Ok(())
        }
        WorkflowCommand::Retry { run, node } => {
            let run = workflow::retry_node(registry, &run, &node, &who)
                .await
                .map_err(err)?;
            show(&run);
            Ok(())
        }
        WorkflowCommand::Templates { json } => {
            let all = workflow::templates();
            if json {
                return print_json(&all);
            }
            for template in all {
                println!("{:<24} {}", template.id, template.description);
            }
            Ok(())
        }
        WorkflowCommand::Template(WorkflowTemplateCommand::Install { id, new_id }) => {
            let installed = workflow::install_template(registry, &id, new_id.as_deref(), &who)
                .await
                .map_err(err)?;
            println!(
                "Installed workflow {} from template {id} at v{}.",
                installed.id, installed.version
            );
            for schedule in &installed.schedules {
                println!("Stored schedule {schedule} (paused).");
            }
            Ok(())
        }
        WorkflowCommand::Cancel { run } => {
            let run = workflow::cancel(registry, &run, &who).await.map_err(err)?;
            show(&run);
            Ok(())
        }
        WorkflowCommand::Runs { id, limit, json } => {
            let runs = workflow::history(pool, id.as_deref(), list_limit(limit))
                .await
                .map_err(err)?;
            if json {
                return print_json(&runs);
            }
            runs.iter().for_each(show);
            Ok(())
        }
    }
}

pub async fn run_event(command: EventCommand) -> Result<(), String> {
    let session = open(Some(event_access(&command))).await?;
    if let Gate::Nothing = gate(&session, Some(event_access(&command))).await? {
        return Ok(());
    }
    // The cause of an event is the run this process is part of, found from
    // its token, its run id or its process group (SPEC-05 X14).
    let identity = guard(&session, &event_operations(&command)).await?;
    let pool = project(&session)?;
    match command {
        EventCommand::Emit {
            r#type,
            payload,
            source,
            key,
            json,
        } => {
            let payload: serde_json::Value =
                serde_json::from_str(&payload).map_err(|error| format!("--payload: {error}"))?;
            // From outside ax: a reserved type is refused and the source is
            // marked external (SPEC-09 U6).
            let event = events::emit_external(
                pool,
                NewEvent {
                    r#type,
                    source,
                    payload,
                    dedupe_key: key,
                    causation_run: identity.run_id().map(str::to_string),
                },
            )
            .await
            .map_err(err)?;
            if json {
                return print_json(&event);
            }
            println!("event {} ({}) recorded", event.id, event.r#type);
            Ok(())
        }
        EventCommand::List {
            r#type,
            outcome,
            correlation,
            from_run,
            limit,
            json,
        } => {
            let query = events::EventQuery {
                r#type,
                outcome,
                correlation,
                from_run,
                limit: list_limit(limit),
            };
            let found = events::query(pool, &query).await.map_err(err)?;
            if json {
                return print_json(&found);
            }
            for summary in found {
                let event = &summary.event;
                println!(
                    "{} {} {:<20} {:<10} depth {} correlation {}: {}",
                    event.id,
                    describe::utc_iso(event.at),
                    event.r#type,
                    summary.source_label,
                    event.depth,
                    event.correlation_id,
                    summary.outcome_summary
                );
            }
            Ok(())
        }
        EventCommand::Show { id, json } => {
            let detail = events::detail(pool, &id).await.map_err(err)?;
            if json {
                return print_json(&detail);
            }
            let event = &detail.event;
            println!(
                "event {} ({}) from {} at {}",
                event.id,
                event.r#type,
                detail.source_label,
                describe::utc_iso(event.at)
            );
            println!(
                "  correlation {}, depth {}{}",
                event.correlation_id,
                event.depth,
                match (&event.causation_run, &event.origin_agent) {
                    (Some(run), Some(agent)) => format!(", caused by run {run} of {agent}"),
                    (Some(run), None) => format!(", caused by run {run}"),
                    _ => String::new(),
                }
            );
            println!("  payload: {}", event.payload);
            if detail.rows.is_empty() {
                println!("  No schedule listens for {}.", event.r#type);
            }
            for row in &detail.rows {
                println!(
                    "  {:<24} {:<12} {}{}",
                    row.schedule_id,
                    row.outcome,
                    row.reason,
                    // A workflow schedule's run is a workflow run (10-R11 S3),
                    // named once: not again after a reason that names it (10-R16 S1).
                    row.run_note()
                        .map(|run| format!(" ({run})"))
                        .unwrap_or_default()
                );
            }
            Ok(())
        }
        EventCommand::Types { json } => {
            let types = events::types();
            if json {
                return print_json(&types);
            }
            for known in &types.types {
                println!("{:<16} {}", known.r#type, known.description);
            }
            println!("{:<16} {}", "custom.*", types.custom);
            Ok(())
        }
    }
}

#[cfg(test)]
mod call_sites {
    use super::*;
    use clap::{CommandFactory, Parser};

    /// The orchestration commands as `ax` mounts them.
    #[derive(Parser)]
    #[command(name = "ax")]
    struct Cli {
        #[command(subcommand)]
        command: Top,
    }

    #[derive(clap::Subcommand)]
    enum Top {
        #[command(subcommand)]
        Agent(AgentCommand),
        #[command(subcommand)]
        Schedule(ScheduleCommand),
        #[command(subcommand)]
        Run(RunCommand),
        #[command(subcommand)]
        Event(EventCommand),
        #[command(subcommand)]
        Workflow(WorkflowCommand),
        #[command(subcommand)]
        Vendor(VendorCommand),
        #[command(subcommand)]
        Worker(WorkerCommand),
        Audit {
            #[arg(long, default_value_t = 50)]
            limit: i64,
            #[arg(long)]
            json: bool,
        },
    }

    /// The gate each command asks, as its `run_*` function asks it.
    fn gate(top: &Top) -> (Option<Access>, Vec<Operation>) {
        match top {
            Top::Agent(command) => (agent_access(command), agent_operations(command)),
            Top::Schedule(command) => {
                (Some(schedule_access(command)), schedule_operations(command))
            }
            Top::Run(command) => (Some(run_access(command)), run_operations(command)),
            Top::Event(command) => (Some(event_access(command)), event_operations(command)),
            Top::Workflow(command) => (workflow_access(command), workflow_operations(command)),
            // These open no orchestration store and pass no gate.
            Top::Vendor(_) | Top::Worker(_) => (None, Vec::new()),
            Top::Audit { .. } => (Some(Access::Read), vec![Operation::Read]),
        }
    }

    /// The leaf commands under `command`, as `agent create`.
    fn leaves(command: &clap::Command, prefix: &str, found: &mut Vec<String>) {
        let mut any = false;
        for sub in command.get_subcommands() {
            if sub.get_name() == "help" {
                continue;
            }
            any = true;
            let path = if prefix.is_empty() {
                sub.get_name().to_string()
            } else {
                format!("{prefix} {}", sub.get_name())
            };
            leaves(sub, &path, found);
        }
        if !any && !prefix.is_empty() {
            found.push(prefix.to_string());
        }
    }

    /// The leaf command a parsed line names.
    fn named(matches: &clap::ArgMatches) -> String {
        let mut path = Vec::new();
        let mut at = matches;
        while let Some((name, sub)) = at.subcommand() {
            path.push(name.to_string());
            at = sub;
        }
        path.join(" ")
    }

    /// SPEC-12 V9: every command the CLI accepts has a row in the
    /// call-site table, and every row names a command.
    #[test]
    fn every_command_has_a_call_site() {
        let mut commands = Vec::new();
        leaves(&Cli::command(), "", &mut commands);
        let missing: Vec<&String> = commands
            .iter()
            .filter(|command| !CLI_CALL_SITES.iter().any(|site| site.command == *command))
            .collect();
        let unknown: Vec<&str> = CLI_CALL_SITES
            .iter()
            .map(|site| site.command)
            .filter(|command| !commands.iter().any(|known| known == command))
            .collect();
        let unnamed: Vec<&str> = CLI_CALL_SITES
            .iter()
            .filter(|site| site.service.trim().is_empty())
            .map(|site| site.command)
            .collect();
        assert!(
            unnamed.is_empty(),
            "rows without a service function: {unnamed:?}"
        );
        assert!(
            missing.is_empty() && unknown.is_empty(),
            "commands without a call-site row: {missing:?}; rows of no command: {unknown:?}"
        );
    }

    /// SPEC-12 V9: each row's example parses to its command, and the gate
    /// the command asks is the row's.
    #[test]
    fn each_row_is_the_gate_its_command_asks() {
        for site in CLI_CALL_SITES {
            let line: Vec<&str> = std::iter::once("ax")
                .chain(site.example.iter().copied())
                .collect();
            let matches = Cli::command()
                .try_get_matches_from(&line)
                .unwrap_or_else(|error| panic!("{line:?}: {error}"));
            assert_eq!(named(&matches), site.command, "{line:?}");
            let parsed = Cli::try_parse_from(&line).expect("parsed above");
            let (access, operations) = gate(&parsed.command);
            assert_eq!(access, site.access, "{line:?}: access");
            assert_eq!(operations, site.operations, "{line:?}: operations");
        }
    }

    /// SPEC-12 V9: the CLI runs no SQL of its own.
    #[test]
    fn the_cli_holds_no_sql() {
        let source = include_str!("orch.rs");
        let code = source.split("#[cfg(test)]").next().unwrap_or_default();
        const MARKS: &[&str] = &[
            "sqlx::query",
            "query_as(",
            "query_scalar(",
            ".execute(",
            ".fetch_one(",
            ".fetch_all(",
            ".fetch_optional(",
            "\"SELECT ",
            "\"INSERT ",
            "\"UPDATE ",
            "\"DELETE ",
            "\"WITH ",
            "\"PRAGMA ",
        ];
        let found: Vec<&str> = code
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .filter(|line| MARKS.iter().any(|mark| line.contains(mark)))
            .collect();
        assert!(found.is_empty(), "SQL in the CLI: {found:?}");
    }

    /// 11-P3: user help names no slice of the plan (such as `11-B`).
    #[test]
    fn orchestration_help_names_no_slice() {
        let mut found = Vec::new();
        fn walk(command: &mut clap::Command, path: &str, found: &mut Vec<String>) {
            let help = command.render_long_help().to_string();
            let bytes = help.as_bytes();
            for (at, window) in bytes.windows(4).enumerate() {
                let slice = window[0].is_ascii_digit()
                    && window[1].is_ascii_digit()
                    && window[2] == b'-'
                    && window[3].is_ascii_uppercase()
                    && bytes
                        .get(at + 4)
                        .is_none_or(|next| !next.is_ascii_alphanumeric())
                    && (at == 0 || !bytes[at - 1].is_ascii_alphanumeric());
                if slice {
                    found.push(format!("{path}: {}", String::from_utf8_lossy(window)));
                }
            }
            let names: Vec<String> = command
                .get_subcommands()
                .map(|sub| sub.get_name().to_string())
                .collect();
            for name in names {
                if let Some(sub) = command.find_subcommand_mut(&name) {
                    walk(sub, &format!("{path} {name}"), found);
                }
            }
        }
        let mut command = Cli::command();
        command.build();
        walk(&mut command, "ax", &mut found);
        assert!(found.is_empty(), "help that names a slice: {found:?}");
    }
}
