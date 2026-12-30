//! ax CLI entry point.

const _AX_SHIP_MARKER: &str = "ax-ship-marker-v1";

/// What `ax version` adds after the number. Installers and the build rules
/// read `(headless)` to tell this build from the full ax.
#[cfg(not(feature = "web"))]
const BUILD_SUFFIX: &str = " (headless)";
#[cfg(feature = "web")]
const BUILD_SUFFIX: &str = "";

mod commands;
mod help_text;
mod installer;
#[cfg(feature = "replication")]
use ax_replication_setup::server_config;
#[cfg(feature = "replication")]
mod server_apply;
#[cfg(feature = "replication")]
mod server_cli;
#[cfg(feature = "replication")]
mod server_data;
#[cfg(feature = "replication")]
mod server_exchange;
#[cfg(feature = "replication")]
mod server_http;
#[cfg(feature = "replication")]
mod server_replica;
#[cfg(feature = "replication")]
mod server_snapshot;
#[cfg(feature = "replication")]
use ax_replication_setup::server_discovery;
#[cfg(feature = "replication")]
mod server_push;
#[cfg(test)]
mod test_env;
mod ui;
mod version_check;

#[cfg(feature = "mimalloc")]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

use ax_policy::PolicyStorage;
use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};
use tracing_subscriber::EnvFilter;

#[derive(Parser)]
#[command(
    name = "ax",
    version,
    about = "ax code intelligence tool",
    long_about = help_text::ROOT_LONG,
    after_help = help_text::ROOT_AFTER,
    styles = help_text::styles(),
    color = clap::ColorChoice::Auto,
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
    /// Set by the Git hooks ax writes: return at once while a rebase,
    /// cherry-pick, revert, merge or bisect is in progress, and never exit
    /// non-zero, because Git makes a failing post-checkout fail the checkout.
    #[arg(long = "git-hook", global = true, hide = true)]
    git_hook: bool,
}

#[derive(Subcommand)]
enum Commands {
    /// Interactive installer
    #[command(long_about = help_text::INSTALL_LONG)]
    Install {
        #[arg(long, action = clap::ArgAction::SetTrue, help = "Non-interactive: skip prompts, install detected agents")]
        yes: bool,
        #[arg(long, action = clap::ArgAction::SetTrue, help = "Install all agent targets, not only detected ones")]
        all: bool,
        #[arg(
            long = "target",
            value_name = "ID",
            num_args = 1,
            action = clap::ArgAction::Append,
            help = "Wire a specific agent target (repeatable), e.g. vscode, cursor"
        )]
        target: Vec<String>,
        #[arg(
            long,
            value_name = "MODE",
            value_enum,
            ignore_case = true,
            help = "Install mode: full (default) or cli-only (instruction files and agent hooks, no MCP server)"
        )]
        mode: Option<commands::install::InstallMode>,
        #[arg(
            long,
            value_name = "DIR",
            help = "Project root for workspace MCP files (default: current directory)."
        )]
        path: Option<String>,
        #[arg(
            long,
            help = "Do not set Claude Code's status line to `ax statusline` (stays off on upgrade)"
        )]
        no_statusline: bool,
        #[arg(
            long,
            value_name = "LOCATION",
            help = "Register a shared policy folder or team policy git repo (see `ax policy shared add`)"
        )]
        shared_policy: Option<String>,
    },
    /// Remove ax from agent configs
    #[command(long_about = help_text::UNINSTALL_LONG)]
    Uninstall,
    /// Initialize project and index
    #[command(long_about = help_text::INIT_LONG)]
    Init {
        path: Option<String>,
        #[arg(long, help = "Discover monorepo members and write ax.json members[]")]
        workspace: bool,
        #[arg(
            long,
            help = "Find projects under the home directory and initialize each one, without prompts"
        )]
        all: bool,
        #[command(flatten)]
        seeding: commands::seeding_cmd::InitSeeding,
        #[arg(
            long,
            help = "Do not set Claude Code's status line to `ax statusline` (stays off on upgrade)"
        )]
        no_statusline: bool,
    },
    /// Claude Code status line: records Claude's plan limits (week, 5h) and prints them
    #[command(long_about = help_text::STATUSLINE_LONG)]
    Statusline {
        #[command(subcommand)]
        action: Option<commands::statusline::StatuslineAction>,
    },
    /// Choose which optional skills and rules a project (or --machine) uses
    Configure(commands::seeding_cmd::ConfigureArgs),
    /// Optional bundled skills: list, enable, disable
    Skills {
        #[command(subcommand)]
        action: commands::seeding_cmd::ItemCommands,
    },
    /// Optional bundled rules: list, enable, disable
    Rules {
        #[command(subcommand)]
        action: commands::seeding_cmd::ItemCommands,
    },
    /// Remove .ax directory
    #[command(long_about = help_text::UNINIT_LONG)]
    Uninit {
        path: Option<String>,
        /// Delete without asking (required when there is no terminal)
        #[arg(long, short = 'y')]
        yes: bool,
    },
    /// Full re-index
    #[command(long_about = help_text::INDEX_LONG)]
    Index {
        path: Option<String>,
        #[arg(long)]
        force: bool,
        #[arg(long)]
        quiet: bool,
        #[arg(long = "all", help = "Index every workspace member from ax.json")]
        all_members: bool,
    },
    /// Incremental sync
    #[command(long_about = help_text::SYNC_LONG)]
    Sync {
        path: Option<String>,
        #[arg(long)]
        quiet: bool,
        #[arg(long, help = "Watch for changes and auto-sync (debounced)")]
        watch: bool,
        #[arg(long = "all", help = "Sync every workspace member from ax.json")]
        all_members: bool,
    },
    /// Watch for file changes and auto-sync (alias for sync --watch)
    #[command(long_about = help_text::WATCH_LONG)]
    Watch {
        path: Option<String>,
        #[arg(long)]
        quiet: bool,
    },
    /// Index statistics
    #[command(long_about = help_text::STATUS_LONG)]
    Status {
        path: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// FTS symbol search
    #[command(long_about = help_text::QUERY_LONG)]
    Query {
        text: String,
        #[arg(long)]
        kind: Option<String>,
        #[arg(long)]
        limit: Option<u32>,
        /// Also find symbols by meaning with the active search-by-meaning model
        #[arg(long)]
        meaning: bool,
        #[arg(long)]
        json: bool,
    },
    /// Explore (same as ax_explore MCP tool)
    #[command(long_about = help_text::EXPLORE_LONG)]
    Explore {
        query: Vec<String>,
        #[arg(long)]
        json: bool,
    },
    /// Store a durable project memory (decision, fix, convention)
    Remember {
        /// The memory content — what to remember and why
        text: Option<String>,
        #[arg(long, help = "Short title (defaults to first line)")]
        title: Option<String>,
        #[arg(long, help = "decision | bug_fix | architecture | convention | note")]
        kind: Option<String>,
        #[arg(long = "tag", help = "Tag (repeatable)")]
        tags: Vec<String>,
        #[arg(long = "file", help = "Related file path (repeatable)")]
        files: Vec<String>,
        #[arg(
            long = "trigger",
            help = "Exact cue name (repeatable). Same as ax_remember triggers."
        )]
        triggers: Vec<String>,
        #[arg(
            long,
            help = "Confirm a candidate memory by id. Same as ax_remember action=confirm."
        )]
        confirm: Option<String>,
        #[arg(
            long,
            help = "Purge a memory by id (row, cues, links, vectors, tombstone). Same as ax_remember action=purge."
        )]
        purge: Option<String>,
        #[arg(
            long = "when",
            help = "Prospective trigger (file:glob | symbol:name | error:pat | command:pat). Stored as a when: tag."
        )]
        when: Option<String>,
        #[arg(
            long = "operation-id",
            help = "Idempotency key, also the memory id. A retry with the same id stores nothing new; an offline event with this event_id is recognised as already imported. Same as ax_remember operationId."
        )]
        operation_id: Option<String>,
        #[arg(long)]
        json: bool,
        #[arg(
            long,
            help = "Also add the title as a dated line to this project memory note (.ax/memory/<topic>.md). Same as ax_remember topic."
        )]
        topic: Option<String>,
        #[arg(
            long,
            help = "Project folder (default: the project of the current folder)"
        )]
        path: Option<String>,
    },
    /// Project memory: the index and topic notes every preflight reads (.ax/memory)
    Notes {
        #[command(subcommand)]
        command: Option<NotesCommands>,
        #[arg(long, global = true)]
        json: bool,
    },
    /// Artifacts: versioned plans, reports and overviews in .ax/artifacts
    Artifact {
        #[command(subcommand)]
        command: Option<ArtifactCommands>,
        #[arg(long, global = true)]
        json: bool,
    },
    /// Work tracker: cached pull request and work item state and its history (as ax_track)
    Track {
        #[command(subcommand)]
        command: Option<TrackCommands>,
        #[arg(long, global = true)]
        json: bool,
        #[arg(
            long,
            global = true,
            help = "The chat the write belongs to (default: AX_SESSION)"
        )]
        session: Option<String>,
    },
    /// Project intelligence: kept turns, earlier work per topic and memory proposals (.ax/intel)
    Intel {
        #[command(subcommand)]
        command: Option<IntelCommands>,
        #[arg(long, global = true)]
        json: bool,
    },
    /// Search project memories by cue, id, or free text
    Recall {
        query: Option<String>,
        #[arg(long, help = "Exact cue. Same as ax_recall cue.")]
        cue: Option<String>,
        #[arg(
            long,
            help = "Memory id, including an archived turn. Same as ax_recall id."
        )]
        id: Option<String>,
        #[arg(
            long,
            default_value = "hot",
            value_parser = ["hot", "archive", "backup"],
            help = "hot, archive or backup. Same as ax_recall depth."
        )]
        depth: String,
        #[arg(long)]
        limit: Option<u32>,
        #[arg(long, help = "Same as ax_recall session.")]
        session: Option<String>,
        #[arg(long, help = "Same as ax_recall turn.")]
        turn: Option<String>,
        #[arg(long, help = "Same as ax_recall keyword.")]
        keyword: Option<String>,
        #[arg(long, help = "Same as ax_recall trigger.")]
        trigger: Option<String>,
        #[arg(long, help = "Same as ax_recall file.")]
        file: Option<String>,
        #[arg(long, help = "Same as ax_recall symbol.")]
        symbol: Option<String>,
        #[arg(long, help = "Same as ax_recall kind.")]
        kind: Option<String>,
        #[arg(
            long,
            requires = "kind",
            help = "With --kind: every memory of that kind, unranked and uncapped. Same as ax_recall all."
        )]
        all: bool,
        #[arg(
            long,
            help = "Only memories from this date (YYYY-MM-DD), period (\"last week\", \"gisteren\") or Unix ms. Same as ax_recall since."
        )]
        since: Option<String>,
        #[arg(
            long,
            help = "Only memories up to this date, period or Unix ms. Same as ax_recall until."
        )]
        until: Option<String>,
        #[arg(
            long = "as-of",
            help = "Only memories created at or before this epoch ms. Same as ax_recall as_of."
        )]
        as_of: Option<i64>,
        #[arg(long)]
        json: bool,
    },
    /// When did I change X: dated agent turns and git commits for a file, symbol, or topic.
    /// `ax history import --vendor all` imports the chats of every agent on this machine;
    /// `ax history import <export.zip|conversations.json>` imports a claude.ai data export.
    /// `ax history unassigned` lists the chats that name no project;
    /// `ax history assign <id> [--project <root>] [--dry-run]` writes one into a project.
    /// `ax history default-project [<folder>|--clear]` sets where chats without a project go;
    /// `ax history coverage` shows per vendor the chats in History, parked, and the last import.
    History {
        query: Option<String>,
        /// With `import`: the claude.ai export (zip or conversations.json). With `assign`: the chat id.
        /// With `default-project`: the project folder
        #[arg(value_name = "EXPORT")]
        export: Option<std::path::PathBuf>,
        #[arg(
            long,
            help = "With default-project: unset it, so chats without a project are parked again"
        )]
        clear: bool,
        #[arg(
            long,
            help = "With import: put every conversation of the export into this project"
        )]
        project: Option<std::path::PathBuf>,
        #[arg(
            long = "dry-run",
            help = "With import: show the counts per project, write nothing"
        )]
        dry_run: bool,
        #[arg(
            long,
            help = "Only entries from this date (YYYY-MM-DD) or period (\"last week\", \"gisteren\", \"a month ago\", \"in oktober\", \"27 november\", \"last 3 days\")"
        )]
        since: Option<String>,
        #[arg(long, help = "Only entries up to this date (YYYY-MM-DD) or period")]
        until: Option<String>,
        #[arg(
            long,
            help = "Search the requests and answers of every session instead of turns and commits"
        )]
        conversations: bool,
        #[arg(long, help = "Every project and folder, not only this one")]
        all: bool,
        #[arg(
            long,
            help = "Import the chats of every agent on this machine first (same as `ax history import --vendor all`); with --since only those since then"
        )]
        import_chats: bool,
        #[arg(
            long,
            help = "With import: the agent chats of this vendor instead of a claude.ai export: all, claude, codex, cursor-cli, copilot-cli, cursor-ide, vscode-copilot, gemini, opencode, antigravity, kiro, continue, zed, hermes, jetbrains (or a comma list)"
        )]
        vendor: Option<String>,
        #[arg(
            long,
            help = "With import: per vendor, the chats found, new and already indexed; writes nothing"
        )]
        sources: bool,
        #[arg(long, help = "With import --vendor: no output")]
        quiet: bool,
        #[arg(
            long,
            requires = "conversations",
            help = "With --conversations: only this session"
        )]
        session: Option<String>,
        #[arg(
            long = "from-session",
            help = "Only this session or chat (an id from ax sessions). Same as ax_history fromSession."
        )]
        from_session: Option<String>,
        #[arg(long, help = "Only this agent's chats: claude, copilot, cursor, codex")]
        agent: Option<String>,
        #[arg(
            long,
            help = "Only chats and commits of folders whose path holds this text"
        )]
        folder: Option<String>,
        #[arg(
            long,
            help = "Only commits whose hash starts with, or whose subject holds, this text, and the turns that made them"
        )]
        commit: Option<String>,
        #[arg(
            long,
            help = "The page before this one: the cursor the previous page ended with"
        )]
        cursor: Option<String>,
        #[arg(
            long,
            requires = "conversations",
            value_parser = ["user", "assistant", "tool"],
            help = "With --conversations: only requests (user), answers (assistant) or tool entries"
        )]
        kind: Option<String>,
        #[arg(long, help = "Max entries (default 20)")]
        limit: Option<u32>,
        #[arg(long, help = "Show one turn memory with its full outcome")]
        id: Option<String>,
        #[arg(
            long,
            default_value = "hot",
            value_parser = ["hot", "archive", "backup"],
            help = "hot, archive or backup (backup searches like hot). Same as ax_history depth."
        )]
        depth: String,
        #[arg(long)]
        json: bool,
    },
    /// Mine recent git commits into memories (the "why" behind changes)
    CaptureGit {
        #[arg(long, help = "Number of commits to scan (default 100)")]
        limit: Option<u32>,
        #[arg(long, help = "No output (for git hooks)")]
        quiet: bool,
        #[arg(long)]
        json: bool,
    },
    /// Shared memory vault export/import for team git sync
    Memory {
        #[command(subcommand)]
        action: MemoryCommands,
    },
    /// Node details (same as ax_node MCP tool)
    #[command(long_about = help_text::NODE_LONG)]
    Node { name: Option<String> },
    /// How a tool was run in this project: each kept command line with its runs and exit status (needs history.actions)
    How {
        #[arg(help = "The program: cargo, npm, git, pytest ...")]
        tool: String,
        #[arg(long, help = "How many command lines (default 12, at most 50)")]
        limit: Option<u64>,
        #[arg(long)]
        json: bool,
    },
    /// The command that passed after the same failure, from the kept commands (needs history.actions)
    Fix {
        #[arg(required = true, help = "The text of the error")]
        error: Vec<String>,
        #[arg(long, help = "How many failures (default 5, at most 20)")]
        limit: Option<u64>,
        #[arg(long)]
        json: bool,
    },
    /// Show what agents replaced in a file in the last 30 days; prints only, never writes (needs history.actions=edits)
    Restore {
        #[arg(help = "A file of the project")]
        path: String,
        #[arg(long, help = "Most characters to print (default 12000)")]
        limit: Option<u64>,
        #[arg(long)]
        json: bool,
    },
    /// Print a stored spec or plan body (`id` or `id@version`)
    Spec { spec: String },
    /// Create a specification and its first plan. The argument is the JSON body of POST /api/specs/with-plan.
    #[command(name = "spec-create")]
    SpecCreate { body: String },
    /// Add another plan under an existing specification. JSON body of POST /api/specs/alternative-plan.
    #[command(name = "spec-plan")]
    SpecPlan { body: String },
    /// Import a specification that has no plan yet; it is stored as a draft that needs a plan. JSON body of POST /api/specs/import.
    #[command(name = "spec-import")]
    SpecImport { body: String },
    /// Record an owner decision that documents are specs or plans, by ids or allPlanMode. JSON body of POST /api/specs/classify.
    #[command(name = "spec-classify")]
    SpecClassify { body: String },
    /// Append a plan revision. JSON body of POST /api/specs/plan-revision.
    #[command(name = "spec-revise")]
    SpecRevise { body: String },
    /// Append a spec revision. The previous body stays. JSON body of POST /api/specs/spec-revision.
    #[command(name = "spec-amend")]
    SpecAmend { body: String },
    /// Link a session to a specification. JSON body of POST /api/specs/session-link.
    #[command(name = "spec-link")]
    SpecLink { body: String },
    /// Select a plan version for a workstream. JSON body of POST /api/specs/plan-selection.
    #[command(name = "spec-select")]
    SpecSelect { body: String },
    /// Compare two plan revisions. JSON body of POST /api/specs/plan-compare.
    #[command(name = "spec-compare")]
    SpecCompare { body: String },
    /// List specifications and their plans. JSON body of POST /api/specs/tree.
    #[command(name = "spec-tree")]
    SpecTree { body: String },
    /// Read the origin of one plan revision. JSON body of POST /api/specs/provenance.
    #[command(name = "spec-provenance")]
    SpecProvenance { body: String },
    /// Approve a spec or plan revision as the project owner. Needs an interactive terminal and a typed confirmation. The role is read from membership, not from this JSON. Body of POST /api/specs/member-approval.
    #[command(name = "spec-approve")]
    SpecApprove { body: String },
    /// Read or set hierarchy_v2. Pass on, off, or {"enabled":true}. Omit the value to print the current flag. POST /api/specs/flag.
    #[command(name = "spec-flag")]
    SpecFlag { value: Option<String> },
    /// List finished plans waiting for a parent spec. GET /api/specs/review.
    #[command(name = "spec-review")]
    SpecReview,
    /// Link a spec or plan to one policy revision. The policy body is not copied. JSON body of POST /api/specs/policy-link.
    #[command(name = "spec-policy")]
    SpecPolicy { body: String },
    /// Record that a plan selection was checked after its spec changed. JSON body of POST /api/specs/compatibility.
    #[command(name = "spec-compatibility")]
    SpecCompatibility { body: String },
    /// Parse a replay reference JSON without inventing provider chat ids.
    #[command(name = "replay-reference")]
    ReplayReference { body: String },
    /// Start a replay run from a sealed context manifest id. Score stays not_tested until Plan C measures it.
    #[command(name = "replay-run")]
    ReplayRun { manifest_id: String },
    /// Show a stored replay run receipt by id.
    #[command(name = "replay-status")]
    ReplayStatus { run_id: String },
    /// Prepare Plan C pilot arm dirs and frozen-task.json. Does not claim a release gate.
    #[command(name = "replay-pilot-prepare")]
    ReplayPilotPrepare { dir: String },
    /// Score a Plan C pilot bundle with the fixture adapter. Does not claim a release gate.
    #[command(name = "replay-pilot-score")]
    ReplayPilotScore { dir: String },
    /// List project files
    #[command(long_about = help_text::FILES_LONG)]
    Files {
        #[arg(long)]
        json: bool,
    },
    /// Build task context
    #[command(long_about = help_text::CONTEXT_LONG)]
    Context { task: String },
    /// Shared preflight context (same engine as ax_preflight MCP)
    Preflight {
        #[arg(long, value_name = "DIR")]
        path: Option<String>,
        #[arg(long, help = "Prompt text (prefer --prompt-stdin for secrets)")]
        prompt: Option<String>,
        #[arg(long = "prompt-stdin", action = clap::ArgAction::SetTrue)]
        prompt_stdin: bool,
        #[arg(long = "file", help = "Open/changed file (repeatable)")]
        files: Vec<String>,
        #[arg(long)]
        session: Option<String>,
        #[arg(long = "context-mode")]
        context_mode: Option<String>,
        #[arg(long = "known-context")]
        known_context: Option<String>,
        #[arg(long = "context-reset", action = clap::ArgAction::SetTrue)]
        context_reset: bool,
        /// The git branch you work on, when that is not the one checked out here (a worktree)
        #[arg(long, value_name = "BRANCH")]
        branch: Option<String>,
        #[arg(long)]
        json: bool,
        /// Follow up an <ax_model_pending> reply: the job id it named.
        #[arg(long = "model-job", value_name = "JOB")]
        model_job: Option<String>,
        /// With --model-job: wait for ax's answer model (up to 7 s per call).
        #[arg(long, conflicts_with = "skip")]
        wait: bool,
        /// With --model-job: go on without the model (the standard preflight now).
        #[arg(long)]
        skip: bool,
        /// How long preflight waits for ax's answer model, 0-7000 ms (default 250).
        #[arg(long = "model-wait-ms", value_name = "MS")]
        model_wait_ms: Option<u64>,
        /// The <ax_ctx id=…> your last preflight in this context window returned:
        /// bodies you already hold come back as references. Leave it out in a
        /// subagent or after a compaction.
        #[arg(long, value_name = "ID")]
        ctx: Option<String>,
        /// Blocks of the last preflight you used, comma-separated (rule:<id>, skill:<name>, project_memory, …).
        #[arg(long, value_name = "BLOCKS")]
        used: Option<String>,
        /// Run the preflight regression set in this JSON file against this
        /// project: expected and forbidden blocks per prompt and a noise ceiling.
        #[arg(long, value_name = "FIXTURES")]
        eval: Option<String>,
    },
    /// Runs one preflight model step (started by `ax preflight`; not for direct use).
    #[command(hide = true, name = "model-job")]
    ModelJob {
        /// Run this one step and exit.
        job: Option<String>,
        /// Stay loaded and run the CLI's preflight steps until 15 minutes without one.
        #[arg(long)]
        serve: bool,
    },
    /// Call any ax MCP tool through the MCP server's own pipeline (`ax tool --list`)
    Tool(commands::tool_cmd::ToolCli),
    /// Working context session (same engine as ax_session MCP)
    Session {
        #[command(subcommand)]
        action: commands::session_cmd::SessionCliAction,
    },
    /// All agent sessions of this project (same engine as ax_sessions MCP)
    Sessions {
        #[command(subcommand)]
        action: SessionsCommands,
    },
    /// What a finished turn delivered: its manifest, the original artifacts, a rebuilt tree (same engine as ax_delivery MCP)
    Delivery {
        #[command(subcommand)]
        action: DeliveryCommands,
    },
    /// Specs and plans of this project: list, read, save a draft, approve (same engine as ax_specs MCP)
    Specs {
        #[command(subcommand)]
        action: SpecsCommands,
    },
    /// Project and machine settings, optional modules included (same engine as ax_settings MCP)
    Settings {
        #[command(subcommand)]
        action: SettingsCommands,
    },
    /// Durable transcript and tasks (same engine as ax_durable MCP)
    Durable {
        #[command(subcommand)]
        action: commands::durable_cmd::DurableCliAction,
    },
    /// Explicit agent turn lifecycle (no IDE hooks required)
    Turn {
        #[command(subcommand)]
        action: commands::turn_cmd::TurnCliAction,
    },
    /// Context cache stash / expand / status
    Cache {
        #[command(subcommand)]
        action: commands::cache_cmd::CacheCliAction,
    },
    /// Diagnostics for CLI-only and full installs
    Doctor {
        #[arg(long, value_name = "MODE", value_enum, default_value_t = commands::doctor::DoctorMode::Cli)]
        mode: commands::doctor::DoctorMode,
        #[arg(long)]
        path: Option<String>,
        #[arg(long)]
        json: bool,
        /// Report transport (MCP), executable and feature availability separately;
        /// read-only. Mode is `full` when the CLI works, also with MCP down.
        #[arg(long)]
        capabilities: bool,
        /// First make the repairs ax can make on its own: drop records of
        /// exited MCP servers, checkpoint the database log, remove hook test
        /// sessions, add the project to the recent list, rewrite agent hooks.
        #[arg(long)]
        fix: bool,
    },
    /// Check or repair a SQLite database
    Db {
        #[command(subcommand)]
        action: DbCommands,
    },
    /// Find callers
    #[command(long_about = help_text::CALLERS_LONG)]
    Callers { symbol: String },
    /// Find callees
    #[command(long_about = help_text::CALLEES_LONG)]
    Callees { symbol: String },
    /// Impact radius
    #[command(long_about = help_text::IMPACT_LONG)]
    Impact { symbol: String },
    /// List call-graph cycles (non-trivial SCCs)
    Cycles {
        #[arg(long, default_value_t = 50, help = "Max cycles to report")]
        limit: usize,
        #[arg(long)]
        json: bool,
    },
    /// Shortest Calls/References path between two symbols
    Path {
        from: String,
        to: String,
        #[arg(long)]
        json: bool,
    },
    /// Public API surface for a module / path prefix
    Api {
        module: String,
        #[arg(long, default_value_t = 200, help = "Max exported symbols")]
        limit: usize,
        #[arg(long)]
        json: bool,
    },
    /// Graph insights: communities, god nodes, surprising connections
    Insights {
        path: Option<String>,
        #[arg(
            long,
            default_value_t = 1.0,
            help = "Cluster granularity (higher = more communities)"
        )]
        resolution: f64,
        #[arg(long, default_value_t = 20, help = "Max god nodes to show")]
        god_limit: usize,
        #[arg(
            long,
            default_value_t = 20,
            help = "Max surprising connections to show"
        )]
        surprising_limit: usize,
        #[arg(long)]
        json: bool,
    },
    /// Architecture report (AX_REPORT.md) from graph insights
    Report {
        path: Option<String>,
        #[arg(long, help = "Output file (default: AX_REPORT.md at project root)")]
        out: Option<String>,
        #[arg(
            long,
            default_value_t = 1.0,
            help = "Cluster granularity (higher = more communities)"
        )]
        resolution: f64,
        #[arg(long, help = "Print the report to stdout instead of writing a file")]
        stdout: bool,
    },
    /// Export the graph to a portable format
    Export {
        #[command(subcommand)]
        action: ExportCommands,
    },
    /// Graph hygiene: isolated symbols, dangling edges, orphan docs
    Validate {
        path: Option<String>,
        #[arg(
            long,
            help = "Exit non-zero when dangling edges or isolated symbols exist"
        )]
        ci: bool,
        #[arg(long)]
        json: bool,
    },
    /// Git diff symbol-level blast radius vs base branch
    Diff {
        #[arg(long, default_value = "main")]
        base: String,
        #[arg(long)]
        json: bool,
    },
    /// Test impact analysis (git diff + TIA)
    TestImpact {
        #[arg(long, default_value = "main")]
        base: String,
        #[arg(long)]
        json: bool,
    },
    /// Git Command Center — watch, evaluate, draft PR
    Ship {
        path: Option<String>,
        #[arg(long, help = "Watch git events and open dashboard")]
        watch: bool,
        #[arg(long, help = "Run one quality gate evaluation")]
        evaluate: bool,
        #[arg(
            long,
            help = "Headless CI mode: evaluate, print JSON, exit 1 if gate failed"
        )]
        ci: bool,
        #[arg(long, help = "Create draft PR after quality gate")]
        draft: bool,
        #[arg(long, help = "PR title")]
        title: Option<String>,
        #[arg(long, default_value = "7070")]
        port: u16,
        #[arg(long, help = "Open browser")]
        open: bool,
        #[arg(
            long,
            help = "Auto-commit uncommitted changes before the gate runs (this run only; see [auto_commit] in ship.toml to persist)"
        )]
        auto_commit: bool,
        #[arg(
            long,
            help = "With --auto-commit: undo the checkpoint commit (git reset --mixed, never --hard) if the gate fails (this run only)"
        )]
        revert_on_fail: bool,
        #[arg(
            long,
            help = "With --evaluate: print nothing when the gate passes, one line on stderr when it fails"
        )]
        quiet: bool,
    },
    /// Affected tests
    #[command(long_about = help_text::AFFECTED_LONG)]
    Affected {
        files: Vec<String>,
        #[arg(long, help = "Read changed file paths from stdin")]
        stdin: bool,
        #[arg(
            long,
            default_value = "main",
            help = "Base branch for git diff when no files given"
        )]
        base: String,
        #[arg(
            short,
            long,
            default_value = "5",
            help = "Max dependency traversal depth"
        )]
        depth: u32,
        #[arg(short, long, help = "Glob filter for test files")]
        filter: Option<String>,
        #[arg(short, long, help = "Output as JSON")]
        json: bool,
        #[arg(short, long, help = "Output file paths only")]
        quiet: bool,
    },
    /// Remove stale ax.lock
    #[command(long_about = help_text::UNLOCK_LONG)]
    Unlock { path: Option<String> },
    /// MCP daemon status/stop
    #[command(long_about = help_text::DAEMON_LONG)]
    Daemon {
        path: Option<String>,
        #[command(subcommand)]
        action: Option<DaemonCommands>,
    },
    /// Print version
    #[command(long_about = help_text::VERSION_LONG)]
    Version,
    /// Self-update from GitHub Releases (getax fallback)
    #[command(long_about = help_text::UPGRADE_LONG)]
    Upgrade {
        #[arg(help = "Optional release tag (e.g. v0.1.0)")]
        version: Option<String>,
        #[arg(long, action = clap::ArgAction::SetTrue, help = "Check for updates without installing")]
        check: bool,
        #[arg(long, value_name = "ARCHIVE", num_args = 0..=1, default_missing_value = "", help = "Install from local dist/ archive (dev); optional path to zip/tar.gz")]
        local: Option<String>,
        #[arg(long, action = clap::ArgAction::SetTrue, requires = "check", help = "With --check: print the answer as JSON")]
        json: bool,
    },
    /// Anonymous usage telemetry (on|off|status)
    #[command(long_about = help_text::TELEMETRY_LONG)]
    Telemetry {
        #[arg(help = "on, off, or status")]
        action: Option<String>,
    },
    /// Estimated context-token savings from MCP graph queries
    #[command(long_about = help_text::SAVINGS_LONG)]
    Savings {
        #[command(subcommand)]
        action: Option<SavingsAction>,
        #[arg(
            long,
            value_name = "PERIOD",
            help = "week | month_to_date | month | year | custom"
        )]
        period: Option<String>,
        #[arg(
            long,
            value_name = "YYYY-MM-DD",
            help = "Start date (required for custom)"
        )]
        from: Option<String>,
        #[arg(
            long,
            value_name = "YYYY-MM-DD",
            help = "End date (optional for custom)"
        )]
        to: Option<String>,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Daily model price sync (OpenRouter + Artificial Analysis)
    #[command(long_about = help_text::PRICING_LONG)]
    Pricing {
        #[command(subcommand)]
        action: PricingAction,
    },
    /// Estimated agent spend from imported turns
    Costs {
        #[command(subcommand)]
        action: Option<CostsAction>,
        #[arg(
            long,
            value_name = "PERIOD",
            help = "week | month_to_date | month | year | custom"
        )]
        period: Option<String>,
        #[arg(long, value_name = "YYYY-MM-DD")]
        from: Option<String>,
        #[arg(long, value_name = "YYYY-MM-DD")]
        to: Option<String>,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Messages and tasks between agents (ax.bridge v2, as ax_bridge): send, inbox, read, ack, thread, tasks, findings, export, import, push, pull
    Bridge {
        #[command(subcommand)]
        command: commands::bridge::BridgeCommand,
        #[arg(long, global = true, help = "JSON output")]
        json: bool,
        #[arg(
            long,
            global = true,
            help = "The agent you are on the bridge (default: AX_AGENT)"
        )]
        agent: Option<String>,
        #[arg(
            long,
            global = true,
            help = "The ax session you write from (default: AX_SESSION); task steps then follow a durable task"
        )]
        session: Option<String>,
    },
    /// Offline event spool: status, list, inspect, validate, sync, retry, doctor, conflicts, resolve, prune
    Offline {
        #[command(subcommand)]
        action: commands::offline::OfflineCommand,
    },
    /// Local monthly budget plan, simulation, and thresholds
    Budget {
        #[command(subcommand)]
        action: Option<BudgetAction>,
    },
    /// Agent definitions, sync and runs; Pi agent economics and optimization advice
    #[cfg_attr(
        not(feature = "orchestration"),
        command(about = "Pi agent economics and optimization advice")
    )]
    Agent {
        #[command(subcommand)]
        action: AgentAction,
    },
    /// Schedules: when an agent or a workflow runs
    #[cfg(feature = "orchestration")]
    Schedule {
        #[command(subcommand)]
        action: commands::orch::ScheduleCommand,
    },
    /// Events that can start schedules: record one, or list them
    #[cfg(feature = "orchestration")]
    Event {
        #[command(subcommand)]
        action: commands::orch::EventCommand,
    },
    /// Workflows: several agents in a validated graph
    #[cfg(feature = "orchestration")]
    Workflow {
        #[command(subcommand)]
        action: commands::orch::WorkflowCommand,
    },
    /// The orchestration audit trail, newest first: who changed, started or stopped what
    #[cfg(feature = "orchestration")]
    Audit {
        #[arg(
            long,
            default_value_t = 50,
            help = "The most entries to show (1 to 500)"
        )]
        limit: i64,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Runs of agents: list, inspect, logs, cancel, retry, kill switch
    #[cfg(feature = "orchestration")]
    #[command(name = "run")]
    AgentRuns {
        #[command(subcommand)]
        action: commands::orch::RunCommand,
    },
    /// Vendors and what ax can do with each
    #[cfg(feature = "orchestration")]
    Vendor {
        #[command(subcommand)]
        action: commands::orch::VendorCommand,
    },
    /// Workers that execute runs
    #[cfg(feature = "orchestration")]
    Worker {
        #[command(subcommand)]
        action: commands::orch::WorkerCommand,
    },
    /// Apply the versioned Ax and Pi architecture seed
    Bootstrap {
        path: Option<String>,
        #[arg(long, help = "Print the seed plan without writing")]
        dry_run: bool,
        #[arg(
            long,
            help = "Check required seed facts and exit non-zero when any are missing"
        )]
        verify: bool,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// MCP quality audit (verbose log ↔ Cursor transcript)
    #[command(long_about = help_text::MCP_LONG)]
    Mcp {
        #[command(subcommand)]
        action: McpAction,
    },
    /// Explore reasoning offload configuration
    #[command(long_about = help_text::OFFLOAD_LONG)]
    Offload {
        #[command(subcommand)]
        action: Option<OffloadCommands>,
    },
    /// A short written answer from ax's local answer model over your history and memories.
    Answer {
        /// The question, in Dutch or English.
        question: Vec<String>,
        #[arg(long, help = "Project root. Defaults to the current directory")]
        path: Option<String>,
        #[arg(long, help = "Print JSON at the end instead of streaming text")]
        json: bool,
    },
    /// The local models: search by meaning (embedding) and answers: list, check, pull, use, remove, status.
    Model {
        #[arg(long, global = true, help = "Print JSON")]
        json: bool,
        #[command(subcommand)]
        action: Option<commands::model::ModelCommands>,
    },
    /// Neural Intelligence. Required. ax.json cannot turn it off.
    Neural {
        #[arg(long, help = "Project root. Defaults to the current directory")]
        path: Option<String>,
        #[command(subcommand)]
        action: Option<NeuralCommands>,
    },
    /// Browse the local ax code graph in a web UI
    #[command(long_about = help_text::WEB_LONG)]
    Web {
        path: Option<String>,
        #[arg(long, default_value = "7070", help = "Port to listen on")]
        port: u16,
        #[arg(long, help = "Open the browser automatically after starting")]
        open: bool,
    },
    /// The ax-admin interface for a remote Ax, served by this program
    #[cfg(feature = "admin")]
    #[command(long_about = help_text::ADMIN_LONG)]
    Admin {
        #[command(flatten)]
        options: ax_admin::cli::Options,
    },
    /// Native wgpu Command Center (embeds ax-web in-process)
    #[command(long_about = help_text::DESKTOP_LONG)]
    Desktop {
        path: Option<String>,
        #[arg(
            long,
            default_value = "7070",
            help = "Port for the embedded ax-web server"
        )]
        port: u16,
        #[arg(
            long,
            default_value = "127.0.0.1",
            help = "Bind address for the embedded server"
        )]
        bind: String,
        #[arg(
            long,
            help = "Serve a non-loopback bind without sign-in (anyone who can reach it can change the project)"
        )]
        allow_anonymous_lan: bool,
    },
    /// Share Command Center on the LAN with a token (read-only)
    Share {
        path: Option<String>,
        #[arg(long, default_value = "7070", help = "Port to listen on")]
        port: u16,
        #[arg(long, default_value = "0.0.0.0", help = "Bind address")]
        bind: String,
        #[arg(long, help = "Open the browser automatically after starting")]
        open: bool,
        #[arg(long, help = "Share token (default: random)")]
        token: Option<String>,
    },
    /// Language Server bridge — enrich unresolved refs with Exact edges
    Lsp {
        #[command(subcommand)]
        action: LspCommands,
    },
    /// Sync an optional git wiki + workspace docs into ax.db (documentation-catalog)
    #[command(name = "docs-catalog", long_about = help_text::DOCS_CATALOG_LONG)]
    DocsCatalog {
        #[command(subcommand)]
        action: DocsCatalogAction,
    },
    /// List project extractor plugins (.ax/plugins) and trust them to run
    Plugins {
        #[command(subcommand)]
        action: PluginsAction,
    },
    /// Configure and inspect a standalone Ax node
    #[cfg(feature = "replication")]
    Server {
        #[command(subcommand)]
        action: ServerAction,
    },
    /// Aggregate this project's ax.db into ~/.ax/global.db
    #[command(long_about = help_text::GLOBAL_LONG)]
    Global {
        #[command(subcommand)]
        action: GlobalAction,
    },
    /// Policy rules and skills
    Policy {
        #[command(subcommand)]
        action: PolicyCommands,
    },
    /// Search, install, and publish Agent Skills
    Skill {
        #[command(subcommand)]
        action: commands::skill_catalog::SkillCommands,
    },
    /// Authentication for remote share providers
    Auth {
        #[command(subcommand)]
        action: AuthCommands,
    },
    /// Cursor IDE auth profiles (subscription switching)
    #[command(long_about = help_text::CURSOR_LONG)]
    Cursor {
        #[command(subcommand)]
        action: CursorCommands,
    },
    /// Claude UserPromptSubmit hook (hidden; reads {prompt,cwd} JSON on stdin)
    #[command(hide = true, name = "prompt-hook")]
    PromptHook,
    /// Cursor sessionStart hook (hidden; reads hook JSON on stdin)
    #[command(hide = true, name = "session-hook")]
    SessionHook,
    /// Claude Stop/SubagentStop hook (hidden; reads hook JSON on stdin, may block via decision JSON)
    #[command(hide = true, name = "stop-hook")]
    StopHook,
    /// PreCompact/SessionStart hook (hidden): a compacted or cleared context gets policy bodies again, and a compacted chat its task
    #[command(hide = true, name = "context-hook")]
    ContextHook {
        /// The event, for an agent whose payload does not name it (Copilot CLI: preCompact)
        event: Option<String>,
    },
    /// Agent turn start/end hook for per-turn memories (hidden; reads hook JSON on stdin, prints nothing)
    #[command(hide = true, name = "turn-hook")]
    TurnHook {
        #[arg(value_enum)]
        phase: commands::turn_hook::TurnPhase,
    },
    /// Pre-tool read/search guard for agent IDEs (hidden; reads hook JSON on stdin)
    #[command(hide = true, name = "read-guard")]
    ReadGuard {
        /// Hook dialect: cursor, claude (also VS Code), gemini, windsurf, codex, copilot-cli
        #[arg(long)]
        ide: String,
    },
    /// Hidden liveness watchdog child (spawned by ax MCP/daemon)
    #[command(hide = true, name = "watchdog-child")]
    WatchdogChild { parent_pid: u32, timeout_ms: u64 },
    /// Hidden Windows upgrade helper (spawned by ax upgrade; no PowerShell required)
    #[command(hide = true, name = "upgrade-apply")]
    UpgradeApply {
        #[arg(long)]
        parent_pid: u32,
        #[arg(long)]
        staging: std::path::PathBuf,
        #[arg(long)]
        dest: std::path::PathBuf,
    },
    /// Start MCP server (hidden)
    Serve {
        #[arg(long, hide = true)]
        mcp: bool,
        #[arg(long, hide = true)]
        daemon: bool,
        #[arg(long, hide = true)]
        path: Option<String>,
    },
}

#[derive(Subcommand)]
enum PluginsAction {
    /// Show each plugin, what it runs, and whether it is trusted
    List {
        path: Option<String>,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Allow plugins to run during indexing (all, or the named ones)
    Trust {
        #[arg(long)]
        path: Option<String>,
        names: Vec<String>,
    },
    /// Stop plugins from running (all, or the named ones)
    Untrust {
        #[arg(long)]
        path: Option<String>,
        names: Vec<String>,
    },
}

#[derive(Subcommand)]
enum DocsCatalogAction {
    /// Pull wiki, scan workspace, import memories, sync graph
    Sync {
        #[arg(long, help = "Skip git pull/clone of the configured wiki")]
        skip_wiki_pull: bool,
        #[arg(long, help = "Build JSONL only; skip import and graph sync")]
        dry_run: bool,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
}

#[cfg(feature = "replication")]
#[derive(Subcommand)]
enum ServerAction {
    /// Create a standalone node configuration (will never overwrite)
    Init {
        #[arg(long)]
        config: std::path::PathBuf,
        #[arg(long, value_enum)]
        role: server_config::NodeRole,
        #[arg(long)]
        cluster: String,
        #[arg(long)]
        project: String,
        #[arg(long)]
        path: std::path::PathBuf,
        #[arg(long)]
        primary: Option<String>,
    },
    /// Start the authenticated standalone server
    Run {
        #[arg(long)]
        config: std::path::PathBuf,
        #[arg(long, default_value = "127.0.0.1:9070")]
        bind: std::net::SocketAddr,
        #[arg(long)]
        allow_private_http: bool,
        #[arg(long, help = "Opt in to UDP LAN announcement on this port")]
        discovery_port: Option<u16>,
        #[arg(long, help = "Publicly advertised HTTP(S) origin, without credentials")]
        advertise: Option<String>,
        #[arg(
            long,
            help = "On a replica, continuously pull updates every N seconds (5-86400)"
        )]
        sync_interval_seconds: Option<u64>,
        #[arg(
            long,
            default_value_t = 9072,
            help = "Authenticated UDP registration/change notification port; 0 disables push"
        )]
        push_port: u16,
        #[arg(
            long,
            help = "Apply verified graph, source, logs, conversation history and memories under separate node identities"
        )]
        auto_apply_memories: bool,
        #[arg(long, hide = true)]
        managed: bool,
    },
    /// List nearby cluster nodes without automatically trusting them
    Discover {
        #[arg(long)]
        config: std::path::PathBuf,
        #[arg(long, default_value_t = 9071)]
        port: u16,
        #[arg(long, default_value_t = 5)]
        seconds: u64,
    },
    /// Pair a replica with its primary and store this node's own credential
    Enroll {
        #[arg(long)]
        config: std::path::PathBuf,
    },
    /// Exchange local knowledge and stage a verified cluster snapshot
    Sync {
        #[arg(long)]
        config: std::path::PathBuf,
    },
    /// Pull and project replica memories once; policies remain staged for review
    Apply {
        #[arg(long)]
        config: std::path::PathBuf,
    },
    /// Inspect registered projects without printing secret token values
    Status {
        #[arg(long)]
        config: std::path::PathBuf,
    },
}

#[derive(Subcommand)]
enum GlobalAction {
    /// Create ~/.ax/global.db (or AX_GLOBAL_DB) and apply schema
    Init,
    /// Copy this project's .ax/ax.db into the global database
    Sync { path: Option<String> },
    /// Show project / node / shared-knowledge counts
    Status,
}

#[derive(Subcommand)]
enum PricingAction {
    /// Fetch today's prices into ~/.ax/usage.db
    Sync {
        #[arg(long, help = "Re-fetch even if already synced today")]
        force: bool,
    },
    /// Show last sync status per source
    Status {
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// List latest synced model rates
    List {
        #[arg(
            long,
            value_name = "SOURCE",
            help = "Filter by source (default: openrouter)"
        )]
        source: Option<String>,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Daily rate history for a model id/substring
    History {
        model: String,
        #[arg(
            long,
            value_name = "SOURCE",
            help = "Filter by source (default: all, UI uses openrouter)"
        )]
        source: Option<String>,
        #[arg(long, default_value = "30", help = "Max days of history")]
        days: i64,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
}

#[derive(Subcommand)]
enum CostsAction {
    /// Spend since local midnight
    Today,
    /// Month to date
    Month,
    /// Group known spend by session
    Session,
    /// Group known spend by model
    Model,
    /// Group known spend by project
    Project,
    /// Plan limits according to Claude (week, 5h) over time, recorded by `ax statusline`
    Limits {
        #[arg(
            long,
            value_name = "RANGE",
            help = "24h | 7d | 30d | 90d | all (default 30d)"
        )]
        range: Option<String>,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
}

#[derive(Subcommand)]
enum BudgetAction {
    /// Monthly, daily, and hourly plan
    Plan {
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Project spend from recorded cycle costs
    Simulate {
        #[arg(long)]
        cycles: u32,
        #[arg(long)]
        days: Option<u32>,
        #[arg(long)]
        model: Option<String>,
        #[arg(long, help = "cheap | balanced | quality")]
        strategy: Option<String>,
        #[arg(long)]
        cost_per_cycle: Option<f64>,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Store budget fields in ~/.ax/config.json (or the project's ax.json with --project)
    Set {
        #[arg(
            long,
            help = "Write to this project's ax.json instead of ~/.ax/config.json"
        )]
        project: bool,
        #[arg(
            long,
            help = "true | false: check spend against the budget (saving switches it on)"
        )]
        enabled: Option<bool>,
        #[arg(long)]
        monthly: Option<f64>,
        #[arg(long)]
        currency: Option<String>,
        #[arg(long)]
        usd_per_eur: Option<f64>,
        #[arg(long)]
        working_days: Option<u32>,
        #[arg(long)]
        hours: Option<f64>,
        #[arg(long)]
        warning: Option<f64>,
        #[arg(long)]
        critical: Option<f64>,
        #[arg(long)]
        hard: Option<f64>,
        #[arg(long, help = "cheap | balanced | quality")]
        mode: Option<String>,
        #[arg(long, help = "Optional context token budget")]
        context_tokens: Option<u32>,
    },
    /// Restart budget counting from now; earlier spend this month is no longer compared with the budget
    Reset {
        #[arg(
            long,
            help = "Write to this project's ax.json instead of ~/.ax/config.json"
        )]
        project: bool,
        #[arg(long, help = "Remove the reset, so the whole month counts again")]
        undo: bool,
    },
}

#[derive(Subcommand)]
enum AgentAction {
    #[cfg(feature = "orchestration")]
    #[command(flatten)]
    Registry(commands::orch::AgentCommand),
    /// Session, turn, model, and tool token economics
    Economics {
        path: Option<String>,
        #[arg(long)]
        session: Option<String>,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Estimated avoidable context from recorded tool calls
    Optimize {
        path: Option<String>,
        /// Accepted for older scripts; the report always prints.
        #[arg(long, hide = true)]
        report: bool,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
}

#[derive(Subcommand)]
enum SavingsAction {
    /// Import tool-call stats from local Cursor / Claude Code session logs
    Import {
        #[arg(long, help = "Import ~/.claude/projects/*.jsonl")]
        claude: bool,
        #[arg(long, help = "Import ~/.cursor/projects/*/agent-transcripts/*.jsonl")]
        cursor: bool,
        #[arg(long, help = "Import both Claude and Cursor logs")]
        all: bool,
    },
    /// Record the model name for an agent session (debug / manual tagging)
    TagSession {
        #[arg(
            long,
            default_value = "cursor",
            help = "Agent source (cursor or claude)"
        )]
        agent: String,
        #[arg(long, help = "Session / conversation id")]
        session_id: String,
        #[arg(long, help = "Model label (e.g. composer-2.5-fast)")]
        model: String,
    },
    /// Install or manage Cursor hooks for savings tracking
    Hook {
        #[command(subcommand)]
        action: SavingsHookAction,
    },
}

#[derive(Subcommand)]
enum McpAction {
    /// Authenticated HTTP MCP server and browser login for remote context
    Remote {
        #[command(subcommand)]
        action: RemoteMcpAction,
    },
    /// Correlate .ax/mcp-verbose.log with a Cursor transcript and score quality
    Audit {
        path: Option<String>,
        #[arg(
            long,
            value_name = "UUID|PATH",
            help = "Cursor session id or transcript .jsonl path"
        )]
        session: Option<String>,
        #[arg(
            long,
            value_name = "MIN",
            help = "Rolling window minutes when no --session (default 30)"
        )]
        window_minutes: Option<u64>,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
}

#[derive(Subcommand)]
enum RemoteMcpAction {
    /// Write a new configuration for a project, with the built-in sign-in and an API key (printed once)
    Init {
        #[arg(
            long,
            help = "Configuration file to create (default: <path>/.ax/remote-mcp.json); an existing file is never replaced"
        )]
        config: Option<std::path::PathBuf>,
        #[arg(
            long,
            default_value = ".",
            help = "Project folder; it needs `ax init` first"
        )]
        path: std::path::PathBuf,
        #[arg(
            long,
            value_name = "ID",
            help = "Project ID in the MCP address (default: made from the folder name)"
        )]
        project: Option<String>,
        #[arg(
            long,
            value_name = "URL",
            help = "HTTPS origin of a tunnel or proxy in front of the server (default: https://localhost, for this computer)"
        )]
        public_url: Option<String>,
        #[arg(
            long = "key-id",
            default_value = "admin",
            help = "Name of the API key in the configuration"
        )]
        key_id: String,
        #[arg(
            long,
            default_value = "admin",
            value_parser = ["read", "write", "admin"],
            help = "read: context; write: also memory and policy; admin: also the admin tools ax-admin uses"
        )]
        grant: String,
        #[arg(
            long,
            default_value = "7081",
            help = "Port to suggest for `ax mcp remote serve` in the output"
        )]
        port: u16,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Register public project export metadata without starting a server or signing in
    Register {
        #[arg(long)]
        config: std::path::PathBuf,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        native_client_id: Option<String>,
        #[arg(long)]
        cursor_client_id: Option<String>,
        #[arg(long)]
        vscode_client_id: Option<String>,
    },
    /// Serve registered projects behind an existing HTTPS tunnel
    Serve {
        #[arg(
            long,
            help = "Configuration file (default: the nearest .ax/remote-mcp.json, else ~/.ax/remote-mcp.json)"
        )]
        config: Option<std::path::PathBuf>,
        #[arg(
            long,
            default_value = "7081",
            help = "Local TCP port; 0 selects a free port"
        )]
        port: u16,
        #[arg(
            long,
            default_value = "127.0.0.1",
            help = "Listen address; use 0.0.0.0 only behind an HTTPS ingress or proxy (containers)"
        )]
        bind: std::net::IpAddr,
        #[arg(long, help = "Optional stable Unix socket upstream for Cloudflare")]
        socket: Option<std::path::PathBuf>,
    },
    /// Create an API key: print the token once and its SHA-256, and add the hash to a configuration
    Key {
        #[arg(
            long,
            help = "Remote MCP configuration to add the key to; without it the key is only printed"
        )]
        config: Option<std::path::PathBuf>,
        #[arg(
            long,
            default_value = "admin",
            help = "Name of the key in the configuration"
        )]
        id: String,
        #[arg(
            long,
            default_value = "admin",
            value_parser = ["read", "write", "admin"],
            help = "read: context; write: also memory and policy; admin: also the admin tools ax-admin uses"
        )]
        grant: String,
        #[arg(
            long = "project",
            value_name = "ID",
            help = "Project the key may use; repeat for more (default: every project in the configuration)"
        )]
        projects: Vec<String>,
        #[arg(long, help = "JSON output")]
        json: bool,
    },
    /// Connect using the system browser (Authorization Code + PKCE)
    Login {
        #[arg(long)]
        url: String,
        #[arg(long)]
        client_id: String,
        #[arg(long, help = "Request memory/policy writes in addition to context")]
        write: bool,
    },
    /// Show stored connections without exposing credentials
    Status,
    /// Remove local credentials and attempt provider token revocation
    Logout {
        #[arg(long)]
        url: String,
    },
    /// Bridge authenticated remote MCP to an IDE's local stdio transport
    Proxy {
        #[arg(long)]
        url: String,
    },
}

#[derive(Subcommand)]
enum SavingsHookAction {
    /// Copy sessionStart hook into ~/.cursor/hooks/
    Install,
}

#[derive(Subcommand)]
enum DbCommands {
    /// Report integrity problems. Exits non-zero when something is wrong.
    Check {
        #[arg(long, value_name = "DIR")]
        path: Option<String>,
        #[arg(
            long,
            value_name = "WHICH",
            default_value = "project",
            help = "project | usage | global | all"
        )]
        db: String,
        #[arg(long, help = "Use PRAGMA quick_check instead of integrity_check")]
        quick: bool,
        #[arg(long)]
        json: bool,
    },
    /// Back up the database, then rebuild indexes, search, and broken links.
    Repair {
        #[arg(long, value_name = "DIR")]
        path: Option<String>,
        #[arg(
            long,
            value_name = "WHICH",
            default_value = "project",
            help = "project | usage | global | all"
        )]
        db: String,
        #[arg(long, help = "Show the plan and write nothing")]
        dry_run: bool,
        #[arg(
            long,
            help = "With an unreadable file, keep the original and record that page recovery is unavailable"
        )]
        salvage: bool,
        #[arg(long, help = "Stop the project daemon, then retry the lock")]
        stop_writers: bool,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum MemoryCommands {
    /// Export memories tagged for team sync (default tag: shared)
    Export {
        #[arg(
            long,
            default_value = "shared",
            help = "Only export memories with this tag"
        )]
        tag: String,
        #[arg(long, help = "Output path (default: .ax/memory/shared.jsonl)")]
        out: Option<String>,
        #[arg(long)]
        quiet: bool,
    },
    /// Import shared memories from JSONL (default: .ax/memory/shared.jsonl)
    Import {
        #[arg(long, help = "Input path (default: .ax/memory/shared.jsonl)")]
        path: Option<String>,
        #[arg(long)]
        quiet: bool,
    },
    /// Backfill empty search_text and rebuild memories_fts
    Reindex {
        #[arg(long)]
        json: bool,
    },
    /// Remove automatic `changed <path>` memories for paths the index excludes (dry run unless --apply)
    PruneFileChanges {
        #[arg(
            long,
            help = "Delete the matched memories. Without it, only report what would go."
        )]
        apply: bool,
        #[arg(long)]
        json: bool,
    },
    /// List memories, newest first (same as ax_memory_manage list)
    List {
        #[arg(long, help = "Only this kind, e.g. decision, fix, convention, note")]
        kind: Option<String>,
        #[arg(long, help = "Only memories whose title, text or tags contain this")]
        text: Option<String>,
        #[arg(long = "from-session", help = "Only memories stored by this session")]
        from_session: Option<String>,
        #[arg(
            long,
            conflicts_with = "off",
            help = "Only memories that are switched on"
        )]
        on: bool,
        #[arg(long, help = "Only memories that are switched off")]
        off: bool,
        #[arg(
            long,
            value_parser = ["kept", "automatic", "all"],
            help = "kept: memories kept on purpose; automatic: records ax writes by itself (turns, graph changes); all: both (default)"
        )]
        scope: Option<String>,
        #[arg(long, help = "At most this many (default 50, at most 100)")]
        limit: Option<u32>,
        #[arg(long, help = "Skip this many (paging)")]
        offset: Option<u32>,
        #[arg(long)]
        json: bool,
    },
    /// Show one memory with its full text (same as ax_memory_manage get)
    Get {
        id: String,
        #[arg(long)]
        json: bool,
    },
    /// Change a memory's title, text, kind or tags (same as ax_memory_manage update)
    Edit {
        id: String,
        #[arg(long)]
        title: Option<String>,
        #[arg(long, conflicts_with = "body_stdin")]
        body: Option<String>,
        #[arg(long = "body-stdin", help = "Read the new text from standard input")]
        body_stdin: bool,
        #[arg(long)]
        kind: Option<String>,
        #[arg(long, help = "Comma-separated; replaces the tags")]
        tags: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Switch a memory on again, so agents recall it
    Enable {
        id: String,
        #[arg(long)]
        json: bool,
    },
    /// Switch a memory off: kept, but agents no longer recall it
    Disable {
        id: String,
        #[arg(long)]
        json: bool,
    },
    /// Remove a memory for every agent; cannot be undone (needs --yes)
    Forget {
        id: String,
        #[arg(long)]
        yes: bool,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum DeliveryCommands {
    /// The immutable manifest of a turn: base and final commit, final tree, and every artifact with its sha256
    Manifest {
        #[arg(long, help = "The session of the turn")]
        session: String,
        #[arg(long, help = "The turn; its manifest covers the session up to it")]
        turn: String,
        #[arg(long)]
        json: bool,
    },
    /// The original bytes of one artifact, written unchanged to standard output or --out
    Artifact {
        #[arg(long, help = "The session of the turn")]
        session: String,
        #[arg(long)]
        turn: String,
        #[arg(long, help = "user_request, assistant_output, patch, changes or file")]
        role: String,
        #[arg(long, default_value_t = 0, help = "Position within the role, from 0")]
        index: u32,
        #[arg(long, help = "Refuse when the artifact has another sha256")]
        sha256: Option<String>,
        #[arg(long, help = "Write the bytes to this file")]
        out: Option<std::path::PathBuf>,
        #[arg(long, help = "The manifest entry and the bytes as base64 (content)")]
        json: bool,
    },
    /// Rebuild the delivered tree in a new or empty directory and verify its tree id
    Replay {
        #[arg(long, help = "The session of the turn")]
        session: String,
        #[arg(long)]
        turn: String,
        #[arg(long, help = "Refuse when the delivery started from another commit")]
        base: Option<String>,
        #[arg(
            long = "final",
            help = "Refuse when the delivery ended with another commit"
        )]
        last: Option<String>,
        #[arg(long, help = "A new or empty directory")]
        destination: std::path::PathBuf,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum SessionsCommands {
    /// Agent sessions of this project, newest first, completed ones included (same as ax_sessions list)
    List {
        #[arg(long, help = "At most this many (default 50, at most 100)")]
        limit: Option<u32>,
        #[arg(long, help = "Skip this many (paging)")]
        offset: Option<u32>,
        #[arg(
            long,
            help = "Only sessions in this state: active, completed, interrupted or abandoned"
        )]
        status: Option<String>,
        #[arg(long, help = "Only sessions of this agent")]
        agent: Option<String>,
        #[arg(
            long,
            help = "Only sessions registered from cli, mcp, api, hook or recovered"
        )]
        source: Option<String>,
        #[arg(long, help = "Only sessions linked to this spec id")]
        spec: Option<String>,
        #[arg(long, help = "Only sessions linked to this plan id")]
        plan: Option<String>,
        #[arg(
            long,
            help = "Only sessions active at or after this time: YYYY-MM-DD or Unix milliseconds"
        )]
        since: Option<String>,
        #[arg(
            long,
            help = "Only sessions created at or before this time: YYYY-MM-DD or Unix milliseconds"
        )]
        until: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// One session: status, turns, memories, notes and warnings (same as ax_sessions get)
    Get {
        id: String,
        #[arg(
            long,
            help = "Turns on one page, newest first (default 50, maximum 500)"
        )]
        limit: Option<u32>,
        #[arg(long, help = "Turns to skip, counted from the newest")]
        offset: Option<u32>,
        #[arg(long)]
        json: bool,
    },
    /// Find sessions and turns that older records hold but the session registry does not. Read only
    Doctor {
        #[arg(long)]
        json: bool,
    },
    /// Register what doctor finds, after a backup. Running it again changes nothing
    Repair {
        #[arg(long = "dry-run", help = "Show what would change without writing")]
        dry_run: bool,
        #[arg(
            long = "close-stale",
            help = "Also fail CLI turns left open for more than 6 hours (interrupted-turn)"
        )]
        close_stale: bool,
        #[arg(
            long = "drop-dangling",
            help = "Also clear finished turns' references to memories that are gone (turn-memory-missing)"
        )]
        drop_dangling: bool,
        #[arg(long)]
        json: bool,
    },
    /// Remove a session and its turns from this project (test or stray sessions).
    /// The call log and memories it wrote stay. A tombstone keeps it deleted:
    /// activity, doctor, imports and the chat's next call do not bring it back.
    Delete {
        id: String,
        #[arg(long)]
        path: Option<String>,
    },
    /// Remove the tombstone of a deleted session, so it can be registered and
    /// repaired again
    Undelete {
        id: String,
        #[arg(long)]
        path: Option<String>,
    },
}

#[derive(Subcommand)]
enum SettingsCommands {
    /// Every setting with its value; machine settings are marked
    Get {
        #[arg(long)]
        json: bool,
    },
    /// Change settings: KEY=VALUE pairs, e.g. orchestration.enabled=true. Nothing is saved when one value is refused
    Set {
        #[arg(required = true)]
        values: Vec<String>,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum SpecsCommands {
    /// Registered specs, newest first (same as ax_specs list)
    List {
        #[arg(long)]
        json: bool,
    },
    /// Every revision of one spec (same as ax_specs get)
    Get {
        id: String,
        #[arg(long)]
        json: bool,
    },
    /// Every revision of one plan (same as ax_specs plan)
    Plan {
        id: String,
        #[arg(long)]
        json: bool,
    },
    /// Save a Markdown file as a new draft revision (same as ax_specs save)
    Save {
        id: String,
        #[arg(long, help = "The version the edit starts from")]
        based_on: i64,
        #[arg(long, help = "Markdown file with the full new text")]
        file: std::path::PathBuf,
        #[arg(long)]
        json: bool,
    },
    /// Register the finished plans in this project's agent plan folders (same as ax_specs import)
    Import {
        #[arg(long)]
        json: bool,
    },
    /// Approve one revision as a person (same as ax_specs approve)
    Approve {
        id: String,
        #[arg(long)]
        version: i64,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum LspCommands {
    /// Show which language servers are available on PATH
    Status {
        #[arg(long)]
        json: bool,
    },
    /// Resolve unresolved refs via LSP definition → Exact edges
    Enrich {
        path: Option<String>,
        #[arg(long, default_value_t = 200, help = "Max unresolved refs to examine")]
        limit: usize,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum ExportCommands {
    /// Export an Open Knowledge Format (OKF) Markdown bundle
    #[command(long_about = help_text::EXPORT_OKF_LONG)]
    Okf {
        path: Option<String>,
        #[arg(
            long,
            help = "Output directory (default: ax.json okf.outDir or .ax/knowledge)"
        )]
        out: Option<String>,
        #[arg(long, default_value_t = 0, help = "Max concepts (0 = all)")]
        limit: usize,
        #[arg(long, help = "Validate the OKF bundle (index + relative links)")]
        check: bool,
        #[arg(long, help = "With --check: fail non-zero on OKF validation issues")]
        ci: bool,
        #[arg(
            long,
            help = "Publish OKF bundle to okf.azdoWiki git remote (Azure DevOps Wiki or any wiki)"
        )]
        publish_wiki: bool,
        #[arg(
            long,
            help = "With --publish-wiki: preview only (no clone/commit/push)"
        )]
        dry_run: bool,
        #[arg(long, help = "With --publish-wiki: commit locally but do not push")]
        no_push: bool,
        #[arg(long)]
        json: bool,
    },
    /// Alias for `ax export okf` (Open Knowledge Format)
    Concepts {
        path: Option<String>,
        #[arg(
            long,
            help = "Output directory (default: ax.json okf.outDir or .ax/knowledge)"
        )]
        out: Option<String>,
        #[arg(long, default_value_t = 0, help = "Max concepts (0 = all)")]
        limit: usize,
    },
    /// Self-contained interactive HTML graph (portable, no server needed)
    GraphHtml {
        path: Option<String>,
        #[arg(long, help = "Output file (default: graph.html at project root)")]
        out: Option<String>,
        #[arg(
            long,
            default_value_t = 1.0,
            help = "Cluster granularity (higher = more communities)"
        )]
        resolution: f64,
        #[arg(
            long,
            default_value_t = 3000,
            help = "Max nodes to include (top by degree)"
        )]
        limit: usize,
    },
    /// Export the knowledge graph (html|json|dot|graphml|gexf|cypher|mermaid|plantuml)
    Graph {
        path: Option<String>,
        #[arg(
            long,
            default_value = "json",
            help = "html|json|dot|graphml|gexf|cypher|mermaid|plantuml"
        )]
        format: String,
        #[arg(long, help = "Output file (default depends on format)")]
        out: Option<String>,
        #[arg(
            long,
            default_value_t = 1.0,
            help = "Cluster granularity (higher = more communities)"
        )]
        resolution: f64,
        #[arg(
            long,
            default_value_t = 3000,
            help = "Max nodes to include (top by degree)"
        )]
        limit: usize,
    },
}

#[derive(Subcommand)]
enum OffloadCommands {
    /// Show offload configuration
    Status,
    /// Save BYO endpoint URL
    SetEndpoint {
        url: String,
        #[arg(long, help = "Env var name holding the API key")]
        key_env: Option<String>,
    },
    /// Remove offload configuration
    Clear,
}

#[derive(Subcommand)]
enum NeuralCommands {
    /// Required Neural status with measured metrics. Same JSON as ax_neural_status.
    Status,
    /// Semantic search. Empty until a bake-off admits a model.
    Search { query: String },
    /// Rank context blocks as preflight does. Hard-required blocks stay first.
    Rank {
        query: String,
        #[arg(
            long,
            help = "JSON array of {id, class, text}; class is hard_required, high_value, or optional"
        )]
        blocks: Option<String>,
    },
    /// Predict skills, rules, memories, and files. Labeled predicted.
    Predict { task: String },
    /// Explain the locked fusion weights and the zero semantic blend.
    Explain,
    /// Store one execution feedback row. Collection must be enabled.
    Feedback {
        execution_id: String,
        task_category: String,
        outcome: String,
        #[arg(
            long = "context-id",
            help = "Context id; repeat for more. memory:<id> for a memory"
        )]
        context_ids: Vec<String>,
        #[arg(long = "skill-id", help = "Skill id; repeat for more")]
        skill_ids: Vec<String>,
        #[arg(long = "rule-id", help = "Rule id; repeat for more")]
        rule_ids: Vec<String>,
        #[arg(long, default_value_t = 0)]
        retry_count: i64,
        #[arg(long, default_value_t = 0)]
        input_tokens: i64,
        #[arg(long, default_value_t = 0)]
        output_tokens: i64,
    },
    /// Suggest links from this project's edges and feedback. Never writes graph edges.
    Graph {
        #[arg(
            long,
            help = "JSON array of {source, target}. A preview that stores nothing"
        )]
        edges: Option<String>,
    },
    /// List registered models. JSON includes bake-off challenger or admission note; stderr prints status.
    Models,
    /// Show the promoted checksum for a model id.
    ModelStatus { model_id: String },
    /// Bake-off of the fused hash-v1 pipeline on the built-in coding fixture, in a temporary database.
    Benchmark,
    /// Phase 2 A/B/C retrieval metrics on the built-in coding fixture (benchmark adapters only).
    #[command(name = "benchmark-abc")]
    BenchmarkAbc,
    /// Phase 3 embedding-runtime bake-off (hash/lexical vs ONNX/Candle status). Temporary fixture only.
    #[command(name = "embed-bakeoff")]
    EmbedBakeoff,
    /// Validation-only ONNX production-path probe + arms A–D (does not change production defaults).
    #[command(name = "path-validate")]
    PathValidate,
    /// Phase 6 fixture agent-eval harness (context P/R across arms; live LLM not_measured).
    #[command(name = "agent-eval")]
    AgentEval,
    /// Offline ranking-prior learning from feedback export (train/validation split). Never auto-promotes.
    Learn {
        #[arg(long, default_value_t = 1)]
        seed: u64,
        #[arg(long = "validation-ratio", default_value_t = 0.25)]
        validation_ratio: f64,
        #[arg(long = "dataset-version", default_value = "feedback-export")]
        dataset_version: String,
        #[arg(long = "model-version", default_value = "rank-prior-1")]
        model_version: String,
    },
    /// Leave-one-out evaluation of predictions on the built-in coding fixture. Stored for status.
    Evaluate,
    /// Share packet for neural.mode and the distribution keys. Never sent.
    Share,
    /// Write feedback rows for an offline trainer. CLI only. Leaves out secret-shaped rows and the project path.
    Export {
        #[arg(long, help = "File to write")]
        out: std::path::PathBuf,
    },
    /// Promote a registered model. Requires --explicit. Only the installed ONNX
    /// model (onnx-minilm-l6-v2) can be promoted: ax runs it through the bake-off
    /// and its file must have the registered checksum. Any other model is refused.
    Promote {
        model_id: String,
        version: String,
        #[arg(long)]
        explicit: bool,
    },
    /// Select the previous promoted checksum.
    Rollback { model_id: String },
    /// Register a model checksum. Does not promote it.
    Register {
        model_id: String,
        version: String,
        checksum: String,
        #[arg(long, default_value = "embedding")]
        model_type: String,
        #[arg(long, default_value = "unspecified")]
        dataset_version: String,
        #[arg(long, default_value = "untested")]
        platforms: String,
        #[arg(long, help = "JSON object of measured metrics")]
        metrics: Option<String>,
    },
}

/// The dispatch command and MCP-shaped arguments for one `ax neural` subcommand.
fn neural_request(
    action: Option<NeuralCommands>,
) -> Result<(&'static str, serde_json::Value), String> {
    use commands::neural::{FeedbackFlags, RegisterFlags};
    use serde_json::json;
    match action {
        Some(NeuralCommands::Status) | None => Ok(("status", json!({}))),
        Some(NeuralCommands::Search { query }) => Ok(("search", json!({ "query": query }))),
        Some(NeuralCommands::Rank { query, blocks }) => {
            commands::neural::rank_args(query, blocks).map(|args| ("rank", args))
        }
        Some(NeuralCommands::Predict { task }) => Ok(("predict", json!({ "task": task }))),
        Some(NeuralCommands::Explain) => Ok(("explain", json!({}))),
        Some(NeuralCommands::Feedback {
            execution_id,
            task_category,
            outcome,
            context_ids,
            skill_ids,
            rule_ids,
            retry_count,
            input_tokens,
            output_tokens,
        }) => Ok((
            "feedback",
            commands::neural::feedback_args(FeedbackFlags {
                execution_id,
                task_category,
                outcome,
                context_ids,
                skill_ids,
                rule_ids,
                retry_count,
                input_tokens,
                output_tokens,
            }),
        )),
        Some(NeuralCommands::Graph { edges }) => {
            commands::neural::graph_args(edges).map(|args| ("graph", args))
        }
        Some(NeuralCommands::Models) => Ok(("models", json!({}))),
        Some(NeuralCommands::ModelStatus { model_id }) => {
            Ok(("model_status", json!({ "modelId": model_id })))
        }
        Some(NeuralCommands::Benchmark) => Ok(("benchmark", json!({}))),
        Some(NeuralCommands::BenchmarkAbc) => Ok(("benchmark-abc", json!({}))),
        Some(NeuralCommands::EmbedBakeoff) => Ok(("embed-bakeoff", json!({}))),
        Some(NeuralCommands::PathValidate) => Ok(("path-validate", json!({}))),
        Some(NeuralCommands::AgentEval) => Ok(("agent-eval", json!({}))),
        Some(NeuralCommands::Learn {
            seed,
            validation_ratio,
            dataset_version,
            model_version,
        }) => Ok((
            "learn",
            json!({
                "seed": seed,
                "validationRatio": validation_ratio,
                "datasetVersion": dataset_version,
                "modelVersion": model_version
            }),
        )),
        Some(NeuralCommands::Evaluate) => Ok(("evaluate", json!({}))),
        Some(NeuralCommands::Share) => Ok(("share", json!({}))),
        Some(NeuralCommands::Export { .. }) => {
            Err("export writes a file and has no MCP command".into())
        }
        Some(NeuralCommands::Promote {
            model_id,
            version,
            explicit,
        }) => Ok((
            "promote",
            json!({
                "modelId": model_id,
                "version": version,
                "explicit": explicit
            }),
        )),
        Some(NeuralCommands::Rollback { model_id }) => {
            Ok(("rollback", json!({ "modelId": model_id })))
        }
        Some(NeuralCommands::Register {
            model_id,
            version,
            checksum,
            model_type,
            dataset_version,
            platforms,
            metrics,
        }) => commands::neural::register_args(RegisterFlags {
            model_id,
            version,
            checksum,
            model_type,
            dataset_version,
            platforms,
            metrics,
        })
        .map(|args| ("register", args)),
    }
}

#[derive(Subcommand)]
enum CursorCommands {
    /// Cursor auth session management
    Auth {
        #[command(subcommand)]
        action: CursorAuthCommands,
    },
}

#[derive(Subcommand)]
enum CursorAuthCommands {
    /// Show live Cursor auth (plan, email, token age)
    Status {
        #[arg(long)]
        json: bool,
    },
    /// List saved auth profiles
    List {
        #[arg(long)]
        json: bool,
    },
    /// Save current Cursor auth as a named profile
    Save {
        name: String,
        #[arg(long, help = "Human-readable label")]
        label: Option<String>,
        #[arg(
            long,
            help = "Save from auth.json only (for bootstrapping a stale personal session)"
        )]
        from_auth_json: bool,
        #[arg(long)]
        email: Option<String>,
        #[arg(long)]
        membership: Option<String>,
        #[arg(long)]
        subscription_status: Option<String>,
        #[arg(long)]
        sign_up_type: Option<String>,
    },
    /// Apply a saved profile to live Cursor data (restart Cursor after)
    Use {
        name: String,
        #[arg(long, help = "Apply even when Cursor is running")]
        force: bool,
        #[arg(long)]
        json: bool,
    },
    /// Show a saved profile without applying
    Show {
        name: String,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum SharedPolicyCommands {
    /// Register a shared folder or a team policy git repo (cloned under ~/.ax/shared)
    Add {
        /// A folder (a synced drive) or a git address, without credentials
        location: String,
        #[arg(long)]
        name: Option<String>,
    },
    /// List the shared locations with when they were last synced
    List {
        #[arg(long)]
        json: bool,
    },
    /// Forget a shared location; its files stay on disk
    Remove { id: String },
    /// Pull the shared git locations now (one, or all)
    Sync { id: Option<String> },
}

#[derive(Subcommand)]
enum PolicyCommands {
    /// Shared global locations: a synced folder or a team policy repo for every project
    Shared {
        #[command(subcommand)]
        action: SharedPolicyCommands,
    },
    /// Index .ax/policy files into SQLite (files mode) or show DB counts (database mode)
    Index {
        path: Option<String>,
        #[arg(long)]
        force: bool,
    },
    /// Import .mdc / SKILL.md from disk into database (merge; keeps DB-only rows).
    /// With --from-host: move a host's own skills and agents into ax.
    Import {
        path: Option<String>,
        /// Move the skills and agents of this host (copilot or claude) into
        /// ax, keep their names, and write the host files again as copies
        /// ax generates. The originals are backed up.
        #[arg(long = "from-host", value_name = "HOST")]
        from_host: Option<String>,
        /// With --from-host: the personal folders (~/.copilot, ~/.agents/skills,
        /// ~/.claude) into your private ax policy, not the project's folders.
        #[arg(long, requires = "from_host")]
        user: bool,
        /// With --from-host: report what would move without writing.
        #[arg(long, requires = "from_host")]
        dry_run: bool,
        #[arg(long, requires = "from_host")]
        json: bool,
    },
    /// Remove project copies of rules/skills that global.db already holds (files stay on disk)
    Dedup {
        path: Option<String>,
        #[arg(long, help = "Report what would change without writing")]
        dry_run: bool,
        #[arg(long)]
        json: bool,
    },
    /// Pull shared policy rules/skills from a git repository URL
    Pull {
        /// Git URL (https or ssh) of a policy registry repo
        url: String,
        path: Option<String>,
        #[arg(long, help = "Vendor subdirectory name under .ax/policy/vendored/")]
        name: Option<String>,
        #[arg(
            long,
            help = "Replace local rules and skills that differ from the remote copy"
        )]
        force: bool,
    },
    /// Export database policy to .mdc / SKILL.md files
    Export {
        path: Option<String>,
        #[arg(long, default_value = ".ax/policy/export")]
        out: String,
    },
    /// Match rules/skills for a prompt
    Match {
        prompt: String,
        path: Option<String>,
        #[arg(long)]
        file: Vec<String>,
        /// JSON with ids and reasons; bodies appear once, inside `inject`
        #[arg(long)]
        json: bool,
        /// With --json: also repeat every body inside `rules[]` / `skills[]`
        #[arg(long, requires = "json")]
        full: bool,
    },
    /// List indexed rules
    Rules {
        path: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// List indexed skills
    Skills {
        path: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// List agent definitions (policy, next to rules and skills)
    Agents {
        path: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Show one skill body
    Skill { name: String, path: Option<String> },
    /// Per rule and skill: how often preflight sent it (body or name), and how often turns used, opened or missed it
    Stats {
        #[arg(long, default_value_t = 30, help = "The last this many days")]
        days: i64,
        #[arg(long, help = "One agent only (claude, copilot-cli, cursor, ...)")]
        agent: Option<String>,
        #[arg(long, help = "rule or skill")]
        kind: Option<String>,
        #[arg(long)]
        json: bool,
        path: Option<String>,
    },
    /// Audit one rule and store the report. The rule stays enabled.
    Quality {
        id: String,
        /// JSON verdict file from an agent
        #[arg(long)]
        verdict: Option<String>,
        #[arg(long)]
        json: bool,
        path: Option<String>,
    },
    /// Pre-write guard check
    Guard {
        #[arg(help = "File path relative to project root")]
        file: String,
        #[arg(short, long, help = "Project root (defaults to cwd)")]
        path: Option<String>,
        #[arg(long, help = "Delete guard check (default is write)")]
        delete: bool,
        #[arg(long)]
        json: bool,
    },
    /// Run policy health checks (index, match, inject, guard, bootstrap)
    Test {
        path: Option<String>,
        #[arg(long)]
        json: bool,
        /// Also run the checks that only hold inside the ax repository
        #[arg(long = "self", hide = true)]
        self_check: bool,
    },
    /// Verify ax preflight instruction and IDE bootstrap files (Recall instruction-sync parity)
    Sync {
        path: Option<String>,
        #[arg(
            long,
            help = "Create a bundled file the history has never seen. A removed file stays removed"
        )]
        fix: bool,
        #[arg(
            long,
            help = "Also overwrite drifted/customized managed files with embedded templates (destructive)"
        )]
        force: bool,
    },
    /// Propose or save a policy rule from directive language in a prompt
    Capture {
        prompt: String,
        path: Option<String>,
        #[arg(long)]
        file: Vec<String>,
        #[arg(long, help = "Save the proposed rule without further confirmation")]
        yes: bool,
        #[arg(long)]
        json: bool,
    },
    /// Folder that holds on-disk rules and skills (default `.agents`)
    AgentsDir {
        /// New folder name. Omit to print the current name.
        name: Option<String>,
        path: Option<String>,
    },
    /// Show or set policy storage mode (files vs database)
    Storage {
        #[command(subcommand)]
        action: PolicyStorageCommands,
    },
    /// Language and CMS policy stacks (opt-in skills and rules)
    Stack {
        #[command(subcommand)]
        action: PolicyStackCommands,
    },
    /// Per-project shared pack export/import (git team sync)
    Pack {
        #[command(subcommand)]
        action: PolicyPackCommands,
    },
    /// Review pending rules/skills: received ones in the queue and ones marked `status: pending` in place
    Review {
        #[command(subcommand)]
        action: PolicyReviewCommands,
    },
    /// Remote policy share sync (GitHub / OneDrive Graph)
    Share {
        #[command(subcommand)]
        action: PolicyShareCommands,
    },
    /// Who besides the owners may change global rules and skills (owner only)
    Managers {
        #[command(subcommand)]
        action: PolicyManagersCommands,
    },
    /// Enable a rule, skill or agent (matcher/preflight include a rule or skill; an agent is written to the IDE folder)
    Enable {
        /// Rule id, skill name or agent name (`agent:<name>` when a rule or skill shares it)
        id: String,
        path: Option<String>,
    },
    /// Disable a rule, skill or agent (kept on disk/DB; a rule or skill is skipped by the matcher, an agent's IDE file is removed)
    Disable {
        /// Rule id, skill name or agent name (`agent:<name>` when a rule or skill shares it)
        id: String,
        path: Option<String>,
    },
    /// List the removal history for bundled rules, skills, and IDE files
    History {
        path: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Write one removed bundled rule or skill back
    #[command(name = "restore-item")]
    RestoreItem {
        /// Rule id, skill name, or template path such as `rules/explore-before-grep.mdc`;
        /// use `rule:<id>` or `skill:<name>` when a rule and a skill share the name
        id: String,
        path: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Restore a portable `.ax-policy.zip` into `.agents/`
    Restore {
        /// Zip path
        zip: String,
        path: Option<String>,
        #[arg(long, help = "Print preview JSON and do not write")]
        preview: bool,
        #[arg(long, help = "JSON file of rule:<id>|skill:<name> → overwrite|skip")]
        decisions: Option<String>,
    },
}

#[derive(Subcommand)]
enum PolicyStackCommands {
    /// List stack ids shipped with ax
    List {
        #[arg(long)]
        json: bool,
    },
    /// Print detected stacks without writing
    Detect {
        path: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Install stacks into project policy and record them in ax.json
    Apply {
        /// Stack ids. When omitted, use ax.json or detection.
        ids: Vec<String>,
        path: Option<String>,
        #[arg(long, help = "Overwrite files the user edited")]
        force: bool,
        #[arg(long, help = "Apply detected stacks without a prompt")]
        yes: bool,
        #[arg(long)]
        json: bool,
    },
    /// Remove one stack's managed files when they still match the lock
    Remove {
        id: String,
        path: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Installed stacks versus the embedded catalog
    Status {
        path: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Refresh lock-matching files from the current catalog
    Upgrade {
        path: Option<String>,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum PolicyPackCommands {
    /// Export shareable rules/skills (tag `shared`) to `.ax/policy/shared/`
    Export {
        path: Option<String>,
        #[arg(long, default_value = "shared")]
        tag: String,
        #[arg(long, help = "Output pack directory (default: .ax/policy/shared)")]
        out: Option<String>,
        #[arg(long)]
        quiet: bool,
    },
    /// Import pack into local policy (respects policy.requireReview)
    Import {
        path: Option<String>,
        #[arg(long, help = "Pack directory (default: .ax/policy/shared)")]
        pack: Option<String>,
        #[arg(
            long,
            help = "Overwrite conflicting local items without staging pending"
        )]
        force: bool,
        #[arg(long)]
        quiet: bool,
    },
    /// Show local vs pack status
    Status {
        path: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Install a built-in pack (e.g. azdo-fullstack) into project policy
    Install {
        /// Pack name (see `ax policy pack install --list`)
        name: Option<String>,
        path: Option<String>,
        #[arg(long, help = "Overwrite existing rules/skills with the same id/name")]
        force: bool,
        #[arg(long, help = "List available built-in packs")]
        list: bool,
        #[arg(long)]
        json: bool,
    },
    /// Build a portable zip of selected rules and skills
    Zip {
        path: Option<String>,
        #[arg(long, help = "Output .ax-policy.zip path")]
        out: String,
        #[arg(long, help = "Package display name")]
        name: String,
        #[arg(long)]
        description: Option<String>,
        #[arg(long, help = "Comma-separated rule ids")]
        rules: Option<String>,
        #[arg(long, help = "Comma-separated skill names")]
        skills: Option<String>,
    },
}

#[derive(Subcommand)]
enum PolicyManagersCommands {
    /// List the owners, the appointed global policy managers and who could be appointed
    List {
        #[arg(long)]
        json: bool,
        /// global.db to use (default ~/.ax/global.db or AX_GLOBAL_DB)
        #[arg(long, hide = true)]
        db: Option<std::path::PathBuf>,
    },
    /// Appoint a team member as global policy manager
    Grant {
        /// Team member id
        member: String,
        #[arg(long)]
        json: bool,
        #[arg(long, hide = true)]
        db: Option<std::path::PathBuf>,
    },
    /// Revoke a global policy manager
    Revoke {
        /// Team member id
        member: String,
        #[arg(long)]
        json: bool,
        #[arg(long, hide = true)]
        db: Option<std::path::PathBuf>,
    },
}

#[derive(Subcommand)]
enum PolicyShareCommands {
    /// Show merged share config (~/.ax/config.json + project override)
    Config {
        path: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Pull (or push) rules/skills/memory from configured remote
    Sync {
        path: Option<String>,
        #[arg(long, help = "Pull from remote (default)")]
        pull: bool,
        #[arg(long, help = "Push local pack to remote (OneDrive only)")]
        push: bool,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum AuthCommands {
    /// Microsoft / OneDrive device-code sign-in
    Microsoft {
        #[command(subcommand)]
        action: MicrosoftAuthCommands,
    },
}

#[derive(Subcommand)]
enum MicrosoftAuthCommands {
    /// Start device code sign-in (interactive)
    Login,
    /// Clear stored Microsoft tokens
    Logout,
    /// Show Microsoft auth status
    Status {
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum PolicyReviewCommands {
    /// List pending rules/skills: the review queue and items with `status: pending` in their own frontmatter
    List {
        path: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Show pending item + local diff
    Show {
        id: String,
        path: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Approve a pending item into active policy (`rule:<id>` / `skill:<name>` when both exist)
    Approve { id: String, path: Option<String> },
    /// Reject a pending item: a queue file is dropped, an item pending in place is kept as `rejected`
    Reject { id: String, path: Option<String> },
}

#[derive(Subcommand)]
enum PolicyStorageCommands {
    /// Show effective policy storage mode (project + global)
    Status {
        path: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Store policy in ax.db (database source of truth)
    Database {
        path: Option<String>,
        #[arg(long, help = "Write to ~/.ax/config.json instead of project ax.json")]
        global: bool,
        /// No effect: the scan preview runs without --yes, the import with --yes
        #[arg(long, hide = true)]
        migrate: bool,
        #[arg(
            long,
            help = "Apply exclusive switch: import/export and drop the other source"
        )]
        yes: bool,
        #[arg(long, help = "With --yes, import into ax.db but keep markdown on disk")]
        keep_files: bool,
        #[arg(long)]
        json: bool,
    },
    /// Store policy on disk in .agents/ (files source of truth)
    Files {
        path: Option<String>,
        #[arg(long, help = "Write to ~/.ax/config.json instead of project ax.json")]
        global: bool,
        /// No effect: the preview runs without --yes, the export with --yes
        #[arg(long, hide = true)]
        migrate: bool,
        #[arg(long, help = "Apply exclusive switch: export ax.db to .agents/")]
        yes: bool,
        #[arg(long)]
        json: bool,
    },
    /// Set per-item storage override for one rule or skill
    #[command(name = "set-item")]
    SetItem {
        /// Rule id or skill name
        id: String,
        /// Target storage: files | database
        storage: String,
        path: Option<String>,
        #[arg(
            long,
            help = "When switching to database, keep the markdown file on disk"
        )]
        keep_file: bool,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum DaemonCommands {
    /// Show daemon status
    Status,
    /// Stop running daemon
    Stop,
    /// Restart shared MCP daemon (clears stale locks)
    Restart,
}

/// Ends the process quietly when stdout is closed under it (`ax … | head -1`).
///
/// `println!` panics with "failed printing to stdout: Broken pipe" once the
/// reader is gone. That is not a fault of `ax`, so this hook exits with the
/// status a SIGPIPE death has (128 + 13) and prints nothing. SIGPIPE itself
/// stays ignored: the daemon and servers in this binary must get an error, not
/// a signal, when a socket or child pipe closes. Every other panic goes to the
/// default hook unchanged.
fn exit_quietly_on_closed_stdout() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let message = info.payload_as_str().unwrap_or_default();
        if message.starts_with("failed printing to stdout") && message.contains("Broken pipe") {
            std::process::exit(141);
        }
        default_hook(info);
    }));
}

/// `ax costs limits`: plan limits according to Claude, and the same week in ax's tokens.
async fn return_on_limits(range: Option<&str>, json: bool) -> Result<(), String> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let report = ax_usage::plan_limits::limits_report(range.unwrap_or("30d"), now).await?;
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?
        );
    } else {
        print!("{}", report["text"].as_str().unwrap_or(""));
    }
    Ok(())
}

fn main() {
    exit_quietly_on_closed_stdout();

    // Claude Code runs `ax statusline` after every response: read stdin, print
    // one line, nothing else (no logging, session binding or update check).
    {
        let mut args = std::env::args().skip(1);
        if args.next().as_deref() == Some("statusline") && args.next().is_none() {
            commands::statusline::run_fast();
            return;
        }
    }

    // `ax desktop` must run on the OS main thread — winit panics on Windows if
    // EventLoop is created from the ax-main worker (see EventLoopBuilderExtWindows).
    #[cfg(feature = "desktop")]
    if std::env::args().nth(1).as_deref() == Some("desktop") {
        run_desktop_on_os_main_thread();
        return;
    }

    // Windows main threads get 1 MB of stack; the combined command future is
    // large enough to overflow it in unoptimized builds. Run everything on a
    // worker thread with a roomier stack instead.
    let child = std::thread::Builder::new()
        .name("ax-main".into())
        .stack_size(16 * 1024 * 1024)
        .spawn(|| {
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .thread_stack_size(16 * 1024 * 1024)
                .build()
                .expect("failed to build tokio runtime");
            runtime.block_on(async_main());
        })
        .expect("failed to spawn main thread");
    if child.join().is_err() {
        std::process::exit(1);
    }
}

#[cfg(feature = "desktop")]
fn run_desktop_on_os_main_thread() {
    ui::init_terminal();
    commands::upgrade::apply_pending_upgrade();

    let args: Vec<String> = std::env::args().collect();
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::from_default_env().add_directive(log_directive(&args).parse().unwrap()),
        )
        .with_writer(std::io::stderr)
        .try_init();

    let mut cmd = Cli::command();
    ui::configure_clap(&mut cmd);
    let matches = cmd.get_matches();
    let cli = Cli::from_arg_matches(&matches).unwrap_or_else(|e| e.exit());
    if should_refresh_ide_files(&cli.command) {
        commands::upgrade::refresh_cwd_ide_files();
    }

    let result = match cli.command {
        Some(Commands::Desktop {
            path,
            port,
            bind,
            allow_anonymous_lan,
        }) => {
            if allow_anonymous_lan {
                std::env::set_var("AX_WEB_ALLOW_ANONYMOUS_LAN", "1");
            }
            if let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                rt.block_on(version_check::maybe_notify_update_with(true));
            }
            commands::desktop::run(path, port, bind)
        }
        _ => Err("internal: expected `ax desktop`".into()),
    };

    if let Err(e) = result {
        if !e.is_empty() {
            eprintln!("{}", ui::err_line(&e));
        }
        std::process::exit(1);
    }
}

async fn async_main() {
    ui::init_terminal();

    commands::upgrade::apply_pending_upgrade();

    let args: Vec<String> = std::env::args().collect();
    // `ax admin` starts ax-admin's own diagnostics (WARN, `--verbose`, AX_ADMIN_LOG).
    if !names_admin(&args) {
        tracing_subscriber::fmt()
            .with_env_filter(
                EnvFilter::from_default_env().add_directive(log_directive(&args).parse().unwrap()),
            )
            .with_writer(std::io::stderr)
            .init();
    }

    let mut cmd = Cli::command();
    ui::configure_clap(&mut cmd);
    let matches = cmd.get_matches();
    let cli = Cli::from_arg_matches(&matches).unwrap_or_else(|e| e.exit());
    let git_hook = cli.git_hook;
    if git_hook && skip_in_git_hook() {
        return;
    }
    if should_refresh_ide_files(&cli.command) {
        commands::upgrade::refresh_cwd_ide_files();
    }
    let cmd_name = cli_command_name(&cli.command);
    let should_check_update = should_notify_update(&cli.command);
    let says_init_due_itself = matches!(
        cli.command,
        None | Some(Commands::Init { .. }) | Some(Commands::Status { .. })
    );
    let started = std::time::Instant::now();
    let busy_notice = spawn_busy_notice(&cli.command);
    // Bind agent-facing commands to a registered session before they run, so the
    // verbose log, activity, call log and session events all carry the same chat
    // as an MCP call would. `ax session` and `ax turn` bind themselves.
    if cmd_name.as_deref().is_some_and(binds_cli_session) {
        let root = commands::resolve_project_root(None);
        if root.join(".ax").is_dir() {
            let explicit = session_flag_from_argv(std::env::args());
            // `ax preflight` may open the chat it names; every other command works
            // in a session this project holds, so a mistyped id is reported
            // instead of becoming a session.
            if cmd_name.as_deref() != Some("preflight") {
                if let Err(error) =
                    ax_usage::cli_session::require_known(&root, explicit.as_deref()).await
                {
                    eprintln!("{}", ui::err_line(&error));
                    std::process::exit(1);
                }
            }
            // On `ax recall` and `ax history`, `--session` names the chat whose
            // memories are asked for, not the chat that asks: the call is never
            // recorded as a turn of the session it reads.
            let explicit = explicit.filter(|_| !session_flag_is_a_filter(cmd_name.as_deref()));
            if cmd_name
                .as_deref()
                .is_some_and(|n| matches!(n, "index" | "sync" | "status"))
            {
                ax_usage::cli_session::resolve_existing(&root, explicit.as_deref()).await;
            } else {
                ax_usage::cli_session::resolve(&root, explicit.as_deref()).await;
            }
        }
    }
    // A command an agent run calls that writes specs, plans, approvals or
    // memory: what it writes is the run's (SPEC-09 C5).
    #[cfg(feature = "orchestration")]
    let attribution = match cmd_name.as_deref() {
        Some(name) if commands::orch::writes_attributable(name) => {
            commands::orch::run_write_window().await
        }
        _ => None,
    };
    // A command with an MCP twin logs what it printed as its reply, as the MCP
    // call would (only when an agent reads it through a pipe).
    let twin = cmd_name.as_deref().and_then(cli_twin_tool);
    let tap = twin
        .as_ref()
        .and_then(|_| ax_utils::stdout_tap::StdoutTap::start());
    let result = match cli.command {
        None => commands::welcome::run().await,
        Some(Commands::Install {
            yes,
            all,
            target,
            mode,
            path,
            no_statusline,
            shared_policy,
        }) => {
            if no_statusline {
                commands::statusline::opt_out();
            }
            if let Some(location) = shared_policy.as_deref() {
                if let Err(e) = commands::shared_policy::add(location, None) {
                    eprintln!("{}", ui::warn_line(format!("Shared policy not registered: {e}")));
                }
            }
            commands::install::run(yes, all, target, mode, path)
        }
        Some(Commands::Uninstall) => commands::uninstall::run(),
        Some(Commands::Init {
            path,
            workspace,
            all,
            seeding,
            no_statusline,
        }) => {
            if no_statusline {
                commands::statusline::opt_out();
            }
            commands::init::run(path, workspace, all, seeding).await
        }
        Some(Commands::Statusline { action }) => commands::statusline::run(action),
        Some(Commands::Configure(args)) => commands::seeding_cmd::run_configure(args).await,
        Some(Commands::Skills { action }) => {
            commands::seeding_cmd::run_items(ax_policy::seeding::ComponentKind::Skill, action).await
        }
        Some(Commands::Rules { action }) => {
            commands::seeding_cmd::run_items(ax_policy::seeding::ComponentKind::Rule, action).await
        }
        Some(Commands::Uninit { path, yes }) => commands::uninit::run(path, yes).await,
        Some(Commands::Index {
            path,
            force,
            quiet,
            all_members,
        }) => commands::index::run(path, force, quiet, all_members).await,
        Some(Commands::Sync {
            path,
            quiet,
            watch,
            all_members,
        }) => commands::sync::run(path, quiet, watch, all_members).await,
        Some(Commands::Watch { path, quiet }) => {
            commands::sync::run(path, quiet, true, false).await
        }
        Some(Commands::Status { path, json }) => commands::status::run(path, json).await,
        Some(Commands::Query {
            text,
            kind,
            limit,
            meaning,
            json,
        }) => commands::query::run(text, kind, limit, meaning, json).await,
        Some(Commands::Explore { query, json }) => commands::explore::run(query, json).await,
        Some(Commands::Remember {
            text,
            title,
            kind,
            tags,
            files,
            triggers,
            confirm,
            purge,
            when,
            operation_id,
            json,
            topic,
            path,
        }) => {
            commands::memory::run_remember(commands::memory::RememberArgs {
                topic,
                path,
                text,
                title,
                kind,
                tags,
                files,
                triggers,
                confirm,
                purge,
                when,
                operation_id,
                json,
            })
            .await
        }
        Some(Commands::Notes { command, json }) => {
            commands::memory::run_notes(command.unwrap_or(NotesCommands::List), json)
        }
        Some(Commands::Artifact { command, json }) => commands::intel_cmd::run_artifact(
            command.unwrap_or(ArtifactCommands::List {
                topic: None,
                query: None,
                limit: None,
            }),
            json,
        ),
        Some(Commands::Intel { command, json }) => {
            commands::intel_cmd::run_intel(command.unwrap_or(IntelCommands::Overview), json).await
        }
        Some(Commands::Track {
            command,
            json,
            session,
        }) => {
            commands::intel_cmd::run_track(
                command.unwrap_or(TrackCommands::List {
                    kind: None,
                    status: None,
                    own: false,
                    waiting_office_hours: None,
                    older_than_min: None,
                    limit: None,
                }),
                json,
                session,
            )
            .await
        }
        Some(Commands::Recall {
            query,
            cue,
            id,
            depth,
            limit,
            session,
            turn,
            keyword,
            trigger,
            file,
            symbol,
            kind,
            all,
            since,
            until,
            as_of,
            json,
        }) => 'recall: {
            if all {
                let kind = kind.clone().unwrap_or_default();
                break 'recall commands::memory::run_recall_all(&kind, json).await;
            }
            let bounds = commands::memory::recall_bound(since.as_deref(), true).and_then(|from| {
                let to = match (as_of, until.as_deref()) {
                    (Some(ms), _) => Some(ms),
                    (None, Some(text)) => commands::memory::recall_bound(Some(text), false)?,
                    // A named `--since` alone means that period ("last week").
                    (None, None) => commands::memory::recall_period_end(since.as_deref()),
                };
                Ok((from, to))
            });
            let (since, until) = match bounds {
                Ok(b) => b,
                Err(e) => {
                    eprintln!("{e}");
                    std::process::exit(2);
                }
            };
            commands::memory::run_recall(
                query,
                cue,
                id,
                depth,
                limit,
                ax_memory::MemoryFilter {
                    session,
                    turn,
                    keyword,
                    trigger,
                    file,
                    symbol,
                    kind,
                    since,
                    until,
                },
                json,
            )
            .await
        }
        Some(Commands::History {
            query,
            export,
            project,
            dry_run,
            since,
            until,
            conversations,
            all,
            import_chats,
            vendor,
            sources,
            quiet,
            session,
            from_session,
            agent,
            folder,
            commit,
            cursor,
            kind,
            limit,
            id,
            depth,
            json,
            clear,
        }) => {
            if query.as_deref() == Some("default-project") {
                commands::memory::run_history_default_project(export, clear, json)
            } else if query.as_deref() == Some("coverage") {
                commands::memory::run_history_coverage(json).await
            } else if query.as_deref() == Some("unassigned") {
                commands::memory::run_history_unassigned(json).await
            } else if query.as_deref() == Some("assign") {
                match export {
                    Some(id) => {
                        commands::memory::run_history_assign(
                            &id.to_string_lossy(),
                            project,
                            dry_run,
                            json,
                        )
                        .await
                    }
                    None => Err("ax history assign needs the chat id: ax history unassigned lists them".to_string()),
                }
            } else if query.as_deref() == Some("import") && (vendor.is_some() || sources || export.is_none()) {
                if export.is_some() {
                    Err("--vendor imports agent chats; leave out the EXPORT file".to_string())
                } else {
                    commands::memory::run_chat_import(
                        vendor.as_deref(),
                        dry_run || sources,
                        since.as_deref(),
                        project.as_deref(),
                        json,
                        quiet,
                    )
                    .await
                }
            } else if query.as_deref() == Some("import") {
                match export {
                    Some(export) => {
                        commands::memory::run_history_import(export, project, dry_run, json).await
                    }
                    None => Err("ax history import needs the claude.ai export: a .zip or conversations.json".to_string()),
                }
            } else if export.is_some() || project.is_some() || dry_run || vendor.is_some() || sources || quiet {
                Err("EXPORT, --project, --dry-run, --vendor, --sources and --quiet go with `ax history import`".to_string())
            } else {
            let range = commands::memory::HistoryRange {
                since,
                until,
                conversations,
                session,
                kind,
                all,
                import_chats,
                agent,
                folder,
                commit,
                cursor,
                from_session,
            };
            commands::memory::run_history(query, range, limit, id, depth, json).await
            }
        }
        Some(Commands::CaptureGit { limit, quiet, json }) => {
            commands::memory::run_capture_git(limit, quiet, json).await
        }
        Some(Commands::Memory { action }) => match action {
            MemoryCommands::Export { tag, out, quiet } => {
                commands::memory::run_export(Some(tag), out, quiet).await
            }
            MemoryCommands::Import { path, quiet } => {
                commands::memory::run_import(path, quiet).await
            }
            MemoryCommands::Reindex { json } => commands::memory::run_reindex(json).await,
            MemoryCommands::PruneFileChanges { apply, json } => {
                commands::memory::run_prune_file_changes(apply, json).await
            }
            MemoryCommands::List {
                kind,
                text,
                from_session,
                on,
                off,
                scope,
                limit,
                offset,
                json,
            } => {
                let enabled = if on { Some(true) } else if off { Some(false) } else { None };
                commands::memory_manage::run_list(
                    commands::memory_manage::ListArgs {
                        kind,
                        text,
                        from_session,
                        enabled,
                        scope,
                        limit,
                        offset,
                    },
                    json,
                )
                .await
            }
            MemoryCommands::Get { id, json } => commands::memory_manage::run_get(id, json).await,
            MemoryCommands::Edit {
                id,
                title,
                body,
                body_stdin,
                kind,
                tags,
                json,
            } => {
                commands::memory_manage::run_edit(
                    commands::memory_manage::EditArgs {
                        id,
                        title,
                        body,
                        body_stdin,
                        kind,
                        tags,
                    },
                    json,
                )
                .await
            }
            MemoryCommands::Enable { id, json } => {
                commands::memory_manage::run_set_enabled(id, true, json).await
            }
            MemoryCommands::Disable { id, json } => {
                commands::memory_manage::run_set_enabled(id, false, json).await
            }
            MemoryCommands::Forget { id, yes, json } => {
                commands::memory_manage::run_forget(id, yes, json).await
            }
        },
        Some(Commands::Settings { action }) => match action {
            SettingsCommands::Get { json } => commands::settings_cmd::run_get(json).await,
            SettingsCommands::Set { values, json } => commands::settings_cmd::run_set(&values, json).await,
        },
        Some(Commands::Specs { action }) => match action {
            SpecsCommands::List { json } => commands::memory_manage::run_specs(serde_json::json!({"action": "list"}), json).await,
            SpecsCommands::Get { id, json } => commands::memory_manage::run_specs(serde_json::json!({"action": "get", "id": id}), json).await,
            SpecsCommands::Plan { id, json } => commands::memory_manage::run_specs(serde_json::json!({"action": "plan", "id": id}), json).await,
            SpecsCommands::Save { id, based_on, file, json } => match std::fs::read_to_string(&file) {
                Ok(body) => commands::memory_manage::run_specs(serde_json::json!({"action": "save", "id": id, "basedOn": based_on, "body": body}), json).await,
                Err(error) => Err(format!("cannot read {}: {error}", file.display())),
            },
            SpecsCommands::Import { json } => commands::memory_manage::run_specs(serde_json::json!({"action": "import"}), json).await,
            SpecsCommands::Approve { id, version, json } => commands::memory_manage::run_specs(serde_json::json!({"action": "approve", "id": id, "version": version}), json).await,
        },
        Some(Commands::Delivery { action }) => match action {
            DeliveryCommands::Manifest {
                session,
                turn,
                json,
            } => {
                commands::memory_manage::run_delivery(
                    serde_json::json!({"action": "manifest", "sessionId": session, "turnId": turn}),
                    json,
                )
                .await
            }
            DeliveryCommands::Artifact {
                session,
                turn,
                role,
                index,
                sha256,
                out,
                json,
            } => {
                commands::memory_manage::run_delivery_artifact(
                    serde_json::json!({"action": "artifact", "sessionId": session, "turnId": turn,
                        "role": role, "index": index, "sha256": sha256}),
                    out,
                    json,
                )
                .await
            }
            DeliveryCommands::Replay {
                session,
                turn,
                base,
                last,
                destination,
                json,
            } => {
                let destination = if destination.is_absolute() {
                    destination
                } else {
                    std::env::current_dir()
                        .unwrap_or_default()
                        .join(destination)
                };
                commands::memory_manage::run_delivery(
                    serde_json::json!({"action": "replay", "sessionId": session, "turnId": turn,
                        "baseCommit": base, "finalCommit": last, "destination": destination}),
                    json,
                )
                .await
            }
        },
        Some(Commands::Sessions { action }) => match action {
            SessionsCommands::List {
                limit,
                offset,
                status,
                agent,
                source,
                spec,
                plan,
                since,
                until,
                json,
            } => {
                commands::memory_manage::run_sessions_list(
                    limit,
                    offset,
                    commands::memory_manage::SessionListFilter {
                        status,
                        agent,
                        source,
                        spec,
                        plan,
                        since,
                        until,
                    },
                    json,
                )
                .await
            }
            SessionsCommands::Get {
                id,
                limit,
                offset,
                json,
            } => {
                commands::memory_manage::run_sessions_get(id, limit, offset, json).await
            }
            SessionsCommands::Doctor { json } => {
                commands::memory_manage::run_sessions_recovery("doctor", false, json).await
            }
            SessionsCommands::Repair {
                dry_run,
                close_stale,
                drop_dangling,
                json,
            } => {
                commands::memory_manage::run_sessions_repair(
                    dry_run,
                    close_stale,
                    drop_dangling,
                    json,
                )
                .await
            }
            SessionsCommands::Delete { id, path } => {
                let root = commands::resolve_project_root(path);
                match ax_usage::is_session_deleted(&root, &id).await {
                    Ok(true) => Err(format!(
                        "session {id} is already deleted (undo: ax sessions undelete {id})"
                    )),
                    Err(error) => Err(error),
                    Ok(false) => match ax_usage::delete_session(&root, &id).await {
                    Ok(true) => {
                        println!("session {id} deleted (undo: ax sessions undelete {id})");
                        Ok(())
                    }
                    Ok(false) => {
                        println!(
                            "session {id} is not registered in this project; it is marked deleted so older records do not bring it back (undo: ax sessions undelete {id})"
                        );
                        Ok(())
                    }
                    Err(error) => Err(error),
                    },
                }
            }
            SessionsCommands::Undelete { id, path } => {
                let root = commands::resolve_project_root(path);
                match ax_usage::undelete_session(&root, &id).await {
                    Ok(true) => {
                        println!("session {id} is no longer deleted; ax sessions repair recovers what older records hold of it");
                        Ok(())
                    }
                    Ok(false) => Err(format!("session {id} was not deleted in this project")),
                    Err(error) => Err(error),
                }
            }
        },
        Some(Commands::Node { name }) => commands::node::run(name).await,
        Some(Commands::How { tool, limit, json }) => {
            let mut args = serde_json::json!({ "action": "how", "tool": tool });
            if let Some(limit) = limit {
                args["limit"] = serde_json::json!(limit);
            }
            commands::intel_cmd::run_action(args, json).await
        }
        Some(Commands::Fix { error, limit, json }) => {
            let mut args = serde_json::json!({ "action": "fix", "query": error.join(" ") });
            if let Some(limit) = limit {
                args["limit"] = serde_json::json!(limit);
            }
            commands::intel_cmd::run_action(args, json).await
        }
        Some(Commands::Restore { path, limit, json }) => {
            // A path as the person typed it, from the folder they are in.
            let path = std::path::absolute(&path)
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or(path);
            let mut args = serde_json::json!({ "action": "restore", "path": path });
            if let Some(limit) = limit {
                args["limit"] = serde_json::json!(limit);
            }
            commands::intel_cmd::run_action(args, json).await
        }
        Some(Commands::Spec { spec }) => commands::spec::show(spec).await,
        Some(Commands::SpecCreate { body }) => commands::spec::create_from_json(body).await,
        Some(Commands::SpecPlan { body }) => commands::spec::alternative_from_json(body).await,
        Some(Commands::SpecImport { body }) => commands::spec::import_from_json(body).await,
        Some(Commands::SpecClassify { body }) => commands::spec::classify_from_json(body).await,
        Some(Commands::SpecRevise { body }) => commands::spec::revise_from_json(body).await,
        Some(Commands::SpecAmend { body }) => commands::spec::revise_spec_from_json(body).await,
        Some(Commands::SpecLink { body }) => commands::spec::link_from_json(body).await,
        Some(Commands::SpecSelect { body }) => commands::spec::select_from_json(body).await,
        Some(Commands::SpecCompare { body }) => commands::spec::compare_from_json(body).await,
        Some(Commands::SpecTree { body }) => commands::spec::list_from_json(body).await,
        Some(Commands::SpecProvenance { body }) => commands::spec::provenance_from_json(body).await,
        Some(Commands::SpecApprove { body }) => commands::spec::approve_from_json(body).await,
        Some(Commands::SpecFlag { value }) => commands::spec::flag_from_value(value).await,
        Some(Commands::SpecReview) => commands::spec::review_queue().await,
        Some(Commands::SpecPolicy { body }) => commands::spec::policy_from_json(body).await,
        Some(Commands::SpecCompatibility { body }) => {
            commands::spec::compatibility_from_json(body).await
        }
        Some(Commands::ReplayReference { body }) => commands::replay::reference(body).await,
        Some(Commands::ReplayRun { manifest_id }) => commands::replay::run(manifest_id).await,
        Some(Commands::ReplayStatus { run_id }) => commands::replay::status(run_id).await,
        Some(Commands::ReplayPilotPrepare { dir }) => commands::replay::pilot_prepare(dir),
        Some(Commands::ReplayPilotScore { dir }) => commands::replay::pilot_score(dir),
        Some(Commands::Files { json }) => commands::files::run(json).await,
        Some(Commands::Context { task }) => commands::context::run(task).await,
        Some(Commands::Preflight {
            path,
            prompt,
            prompt_stdin,
            files,
            session,
            context_mode,
            known_context,
            context_reset,
            branch,
            json,
            model_job,
            wait: _,
            skip,
            model_wait_ms,
            ctx,
            used,
            eval,
        }) => {
            match eval {
                Some(fixtures) => commands::preflight::run_eval(path, &fixtures, json).await,
                None => commands::preflight::run(commands::preflight::PreflightArgs {
                ctx,
                used,
                path,
                prompt,
                prompt_stdin,
                files,
                session,
                context_mode,
                known_context,
                context_reset,
                branch,
                json,
                model_job,
                skip,
                model_wait_ms,
            })
            .await,
            }
        }
        Some(Commands::ModelJob { job, serve }) => {
            use ax_neural::semantic::answer_model::preflight;
            match (job, serve) {
                (_, true) => preflight::serve_worker(preflight::WORKER_IDLE),
                (Some(job), false) => {
                    preflight::run(&job);
                    Ok(())
                }
                (None, false) => Err("give a job id or --serve".to_string()),
            }
        }
        Some(Commands::Tool(tool)) => commands::tool_cmd::run(tool.into()).await,
        Some(Commands::Session { action }) => commands::session_cmd::run(action.into()).await,
        Some(Commands::Durable { action }) => commands::durable_cmd::run(action.into()).await,
        Some(Commands::Turn { action }) => commands::turn_cmd::run(action.into()).await,
        Some(Commands::Cache { action }) => commands::cache_cmd::run(action.into()).await,
        Some(Commands::Doctor {
            mode,
            path,
            json,
            capabilities,
            fix,
        }) => {
            if capabilities {
                commands::doctor::run_capabilities(path, json).await
            } else {
                commands::doctor::run(mode, path, json, fix).await
            }
        },
        Some(Commands::Db { action }) => match action {
            DbCommands::Check { path, db, quick, json } => {
                commands::db::run_check(path, db, quick, json).await
            }
            DbCommands::Repair {
                path,
                db,
                dry_run,
                salvage,
                stop_writers,
                json,
            } => commands::db::run_repair(path, db, dry_run, salvage, stop_writers, json).await,
        },
        Some(Commands::Callers { symbol }) => commands::callers::run(symbol).await,
        Some(Commands::Callees { symbol }) => commands::callees::run(symbol).await,
        Some(Commands::Impact { symbol }) => commands::impact::run(symbol).await,
        Some(Commands::Cycles { limit, json }) => commands::cycles::run(limit, json).await,
        Some(Commands::Path { from, to, json }) => commands::path::run(from, to, json).await,
        Some(Commands::Api {
            module,
            limit,
            json,
        }) => commands::api::run(module, limit, json).await,
        Some(Commands::Insights {
            path,
            resolution,
            god_limit,
            surprising_limit,
            json,
        }) => commands::insights::run(path, resolution, god_limit, surprising_limit, json).await,
        Some(Commands::Report {
            path,
            out,
            resolution,
            stdout,
        }) => commands::report::run(path, out, resolution, stdout).await,
        Some(Commands::Export { action }) => match action {
            ExportCommands::Okf {
                path,
                out,
                limit,
                check,
                ci,
                publish_wiki,
                dry_run,
                no_push,
                json,
            } => {
                commands::export_okf::run(commands::export_okf::ExportOkfArgs {
                    path,
                    out,
                    limit,
                    check,
                    ci,
                    publish_wiki,
                    dry_run,
                    no_push,
                    json,
                })
                .await
            }
            ExportCommands::Concepts { path, out, limit } => {
                commands::export_concepts::run(path, out, limit).await
            }
            ExportCommands::GraphHtml {
                path,
                out,
                resolution,
                limit,
            } => commands::export::run_graph_html(path, out, resolution, limit).await,
            ExportCommands::Graph {
                path,
                format,
                out,
                resolution,
                limit,
            } => commands::export::run_graph(path, out, &format, resolution, limit).await,
        },
        Some(Commands::Validate { path, ci, json }) => {
            commands::validate::run(path, ci, json).await
        }
        Some(Commands::Affected {
            files,
            stdin,
            base,
            depth,
            filter,
            json,
            quiet,
        }) => {
            commands::affected::run(commands::affected::AffectedArgs {
                files,
                stdin,
                base,
                depth,
                filter,
                json,
                quiet,
            })
            .await
        }
        Some(Commands::Diff { base, json }) => commands::diff::run(base, json).await,
        Some(Commands::TestImpact { base, json }) => commands::test_impact::run(base, json).await,
        Some(Commands::Ship {
            path,
            watch,
            evaluate,
            ci,
            draft,
            title,
            port,
            open,
            auto_commit,
            revert_on_fail,
            quiet,
        }) => {
            commands::ship::run(commands::ship::ShipArgs {
                path,
                watch,
                evaluate,
                ci,
                draft,
                title,
                port,
                open,
                auto_commit,
                revert_on_fail,
                quiet,
            })
            .await
        }
        Some(Commands::Unlock { path }) => commands::unlock::run(path).await,
        Some(Commands::Daemon { path, action }) => {
            let act = match action {
                Some(DaemonCommands::Stop) => commands::daemon::DaemonAction::Stop,
                Some(DaemonCommands::Restart) => commands::daemon::DaemonAction::Restart,
                Some(DaemonCommands::Status) | None => commands::daemon::DaemonAction::Status,
            };
            commands::daemon::run(path, act).await
        }
        Some(Commands::Web { path, port, open }) => commands::web::run(path, port, open).await,
        #[cfg(feature = "admin")]
        Some(Commands::Admin { options }) => commands::admin::run(options).await,
        #[cfg(feature = "desktop")]
        Some(Commands::Desktop { .. }) => {
            Err("internal: `ax desktop` must run on the OS main thread (handled in main())".into())
        }
        #[cfg(not(feature = "desktop"))]
        Some(Commands::Desktop {
            path,
            port,
            bind,
            allow_anonymous_lan,
        }) => {
            if allow_anonymous_lan {
                std::env::set_var("AX_WEB_ALLOW_ANONYMOUS_LAN", "1");
            }
            commands::desktop::run(path, port, bind)
        }
        Some(Commands::Share {
            path,
            port,
            bind,
            open,
            token,
        }) => commands::share::run(path, port, bind, open, token).await,
        Some(Commands::Lsp { action }) => match action {
            LspCommands::Status { json } => commands::lsp::run_status(json).await,
            LspCommands::Enrich { path, limit, json } => {
                commands::lsp::run_enrich(path, limit, json).await
            }
        },
        Some(Commands::Cursor { action }) => match action {
            CursorCommands::Auth { action } => match action {
                CursorAuthCommands::Status { json } => commands::cursor::run_status(json),
                CursorAuthCommands::List { json } => commands::cursor::run_list(json),
                CursorAuthCommands::Save {
                    name,
                    label,
                    from_auth_json,
                    email,
                    membership,
                    subscription_status,
                    sign_up_type,
                } => commands::cursor::run_save(
                    name,
                    label,
                    from_auth_json,
                    email,
                    membership,
                    subscription_status,
                    sign_up_type,
                ),
                CursorAuthCommands::Use { name, force, json } => {
                    commands::cursor::run_use(name, force, json)
                }
                CursorAuthCommands::Show { name, json } => commands::cursor::run_show(name, json),
            },
        },
        Some(Commands::Skill { action }) => commands::skill_catalog::run(action).await,
        Some(Commands::Policy { action }) => match action {
            PolicyCommands::Index { path, force } => commands::policy::run_index(path, force).await,
            PolicyCommands::Shared { action } => match action {
                SharedPolicyCommands::Add { location, name } => {
                    commands::shared_policy::add(&location, name.as_deref())
                }
                SharedPolicyCommands::List { json } => commands::shared_policy::list(json),
                SharedPolicyCommands::Remove { id } => commands::shared_policy::remove(&id),
                SharedPolicyCommands::Sync { id } => commands::shared_policy::sync(id.as_deref()),
            },
            PolicyCommands::Import {
                path,
                from_host: Some(host),
                user,
                dry_run,
                json,
            } => commands::policy::run_import_from_host(path, &host, user, dry_run, json).await,
            PolicyCommands::Import { path, .. } => commands::policy::run_import(path).await,
            PolicyCommands::Pull {
                url,
                path,
                name,
                force,
            } => {
                commands::policy::run_pull(url, path, name, force).await
            }
            PolicyCommands::Export { path, out } => commands::policy::run_export(path, out).await,
            PolicyCommands::Match {
                prompt,
                path,
                file,
                json,
                full,
            } => commands::policy::run_match(path, prompt, file, json, full).await,
            PolicyCommands::Dedup {
                path,
                dry_run,
                json,
            } => commands::policy::run_dedup(path, dry_run, json).await,
            PolicyCommands::Rules { path, json } => commands::policy::run_rules(path, json).await,
            PolicyCommands::Skills { path, json } => commands::policy::run_skills(path, json).await,
            PolicyCommands::Agents { path, json } => commands::policy::run_agents(path, json).await,
            PolicyCommands::Skill { name, path } => commands::policy::run_skill(path, name).await,
            PolicyCommands::Quality {
                id,
                verdict,
                json,
                path,
            } => commands::skill_catalog::audit_rule(id, verdict, json, path).await,
            PolicyCommands::Stats {
                days,
                agent,
                kind,
                json,
                path,
            } => commands::policy::run_stats(path, days, agent, kind, json).await,
            PolicyCommands::Guard {
                file,
                path,
                delete,
                json,
            } => commands::policy::run_guard(path, file, delete, json).await,
            PolicyCommands::Sync { path, fix, force } => commands::policy::run_sync(path, fix, force).await,
            PolicyCommands::Test {
                path,
                json,
                self_check,
            } => commands::policy::run_test(path, json, self_check).await,
            PolicyCommands::Capture {
                prompt,
                path,
                file,
                yes,
                json,
            } => commands::policy::run_capture(path, prompt, file, yes, json).await,
            PolicyCommands::AgentsDir { name, path } => {
                commands::policy::run_agents_dir(path, name)
            }
            PolicyCommands::Storage { action } => match action {
                PolicyStorageCommands::Status { path, json } => {
                    commands::policy::run_storage_status(path, json).await
                }
                PolicyStorageCommands::Database {
                    path,
                    global,
                    migrate: _,
                    yes,
                    keep_files,
                    json,
                } => {
                    commands::policy::run_storage_set(
                        path,
                        PolicyStorage::Database,
                        global,
                        yes,
                        keep_files,
                        json,
                    )
                    .await
                }
                PolicyStorageCommands::Files {
                    path,
                    global,
                    migrate: _,
                    yes,
                    json,
                } => {
                    commands::policy::run_storage_set(
                        path,
                        PolicyStorage::Files,
                        global,
                        yes,
                        false,
                        json,
                    )
                    .await
                }
                PolicyStorageCommands::SetItem {
                    id,
                    storage,
                    path,
                    keep_file,
                    json,
                } => {
                    commands::policy::run_storage_set_item(path, id, storage, keep_file, json).await
                }
            },
            PolicyCommands::Stack { action } => match action {
                PolicyStackCommands::List { json } => commands::policy::run_stack_list(json),
                PolicyStackCommands::Detect { path, json } => {
                    commands::policy::run_stack_detect(path, json)
                }
                PolicyStackCommands::Apply {
                    ids,
                    path,
                    force,
                    yes,
                    json,
                } => commands::policy::run_stack_apply(path, ids, force, yes, json).await,
                PolicyStackCommands::Remove { id, path, json } => {
                    commands::policy::run_stack_remove(path, id, json).await
                }
                PolicyStackCommands::Status { path, json } => {
                    commands::policy::run_stack_status(path, json)
                }
                PolicyStackCommands::Upgrade { path, json } => {
                    commands::policy::run_stack_upgrade(path, json).await
                }
            },
            PolicyCommands::Pack { action } => match action {
                PolicyPackCommands::Export {
                    path,
                    tag,
                    out,
                    quiet,
                } => commands::policy::run_pack_export(path, tag, out, quiet).await,
                PolicyPackCommands::Import {
                    path,
                    pack,
                    force,
                    quiet,
                } => commands::policy::run_pack_import(path, pack, force, quiet).await,
                PolicyPackCommands::Status { path, json } => {
                    commands::policy::run_pack_status(path, json).await
                }
                PolicyPackCommands::Install {
                    name,
                    path,
                    force,
                    list,
                    json,
                } => commands::policy::run_pack_install(path, name, force, list, json).await,
                PolicyPackCommands::Zip {
                    path,
                    out,
                    name,
                    description,
                    rules,
                    skills,
                } => {
                    commands::policy::run_pack_zip(path, out, name, description, rules, skills)
                        .await
                }
            },
            PolicyCommands::Review { action } => match action {
                PolicyReviewCommands::List { path, json } => {
                    commands::policy::run_review_list(path, json).await
                }
                PolicyReviewCommands::Show { id, path, json } => {
                    commands::policy::run_review_show(path, id, json).await
                }
                PolicyReviewCommands::Approve { id, path } => {
                    commands::policy::run_review_approve(path, id).await
                }
                PolicyReviewCommands::Reject { id, path } => {
                    commands::policy::run_review_reject(path, id).await
                }
            },
            PolicyCommands::Share { action } => match action {
                PolicyShareCommands::Config { path, json } => {
                    commands::policy_share::run_config(path, json).await
                }
                PolicyShareCommands::Sync {
                    path,
                    pull,
                    push,
                    json,
                } => commands::policy_share::run_sync(path, pull, push, json).await,
            },
            PolicyCommands::Managers { action } => match action {
                PolicyManagersCommands::List { json, db } => {
                    commands::policy_managers::run_list(json, db.as_deref()).await
                }
                PolicyManagersCommands::Grant { member, json, db } => {
                    commands::policy_managers::run_change(&member, true, json, db.as_deref())
                        .await
                }
                PolicyManagersCommands::Revoke { member, json, db } => {
                    commands::policy_managers::run_change(&member, false, json, db.as_deref())
                        .await
                }
            },
            PolicyCommands::Enable { id, path } => commands::policy::run_enable(path, id).await,
            PolicyCommands::Disable { id, path } => commands::policy::run_disable(path, id).await,
            PolicyCommands::History { path, json } => {
                commands::policy::run_policy_history(path, json)
            }
            PolicyCommands::RestoreItem { id, path, json } => {
                commands::policy::run_policy_restore_item(path, id, json).await
            }
            PolicyCommands::Restore {
                zip,
                path,
                preview,
                decisions,
            } => commands::policy::run_policy_restore(path, zip, preview, decisions).await,
        },
        Some(Commands::Auth { action }) => match action {
            AuthCommands::Microsoft { action } => match action {
                MicrosoftAuthCommands::Login => commands::policy_share::ms_login().await,
                MicrosoftAuthCommands::Logout => commands::policy_share::ms_logout(),
                MicrosoftAuthCommands::Status { json } => commands::policy_share::ms_status(json),
            },
        },
        Some(Commands::PromptHook) => commands::prompt_hook::run().await,
        Some(Commands::SessionHook) => commands::session_hook::run().await,
        Some(Commands::StopHook) => commands::stop_hook::run().await,
        Some(Commands::ContextHook { event }) => commands::context_hook::run(event).await,
        Some(Commands::TurnHook { phase }) => commands::turn_hook::run(phase).await,
        Some(Commands::ReadGuard { ide }) => commands::read_guard::run(&ide).await,
        Some(Commands::WatchdogChild {
            parent_pid,
            timeout_ms,
        }) => {
            ax_mcp::run_watchdog_child(parent_pid, timeout_ms);
            Ok(())
        }
        Some(Commands::UpgradeApply {
            parent_pid,
            staging,
            dest,
        }) => commands::upgrade::run_upgrade_apply(parent_pid, staging, dest),
        Some(Commands::Version) => {
            let version = format!("{}{}", env!("CARGO_PKG_VERSION"), BUILD_SUFFIX);
            if !ui::print_banner(&version) {
                println!("{} {version}", ui::accent("ax"));
            }
            // The commit and build time: "hoe laat is deze versie gebouwd?".
            let build = ax_mcp::build_info::details();
            if !build.is_empty() {
                println!("{build}");
            }
            Ok(())
        }
        Some(Commands::Upgrade {
            version,
            check,
            local,
            json,
        }) => {
            if json {
                crate::version_check::run_check_json().await
            } else {
                commands::upgrade::run(version, check, local).await
            }
        }
        Some(Commands::Telemetry { action }) => commands::telemetry::run(action).await,
        Some(Commands::Savings {
            action,
            period,
            from,
            to,
            json,
        }) => match action {
            Some(SavingsAction::Import {
                claude,
                cursor,
                all,
            }) => commands::savings::run_import(claude, cursor, all).await,
            Some(SavingsAction::TagSession {
                agent,
                session_id,
                model,
            }) => commands::savings::run_tag_session(agent, session_id, model).await,
            Some(SavingsAction::Hook { action }) => match action {
                SavingsHookAction::Install => commands::savings::run_hook_install(),
            },
            None => commands::savings::run_summary(period, from, to, json).await,
        },
        Some(Commands::Pricing { action }) => match action {
            PricingAction::Sync { force } => commands::pricing::run_sync(force).await,
            PricingAction::Status { json } => commands::pricing::run_status(json).await,
            PricingAction::List { source, json } => commands::pricing::run_list(source, json).await,
            PricingAction::History {
                model,
                source,
                days,
                json,
            } => commands::pricing::run_history(model, source, days, json).await,
        },
        Some(Commands::Costs {
            action,
            period,
            from,
            to,
            json,
        }) => {
            if let Some(CostsAction::Limits { range, json: limits_json }) = &action {
                return_on_limits(range.as_deref(), *limits_json || json).await
            } else {
            let name = match action {
                Some(CostsAction::Today) => "today",
                Some(CostsAction::Month) => "month",
                Some(CostsAction::Session) => "session",
                Some(CostsAction::Model) => "model",
                Some(CostsAction::Project) => "project",
                Some(CostsAction::Limits { .. }) | None => "summary",
            };
            commands::costs::run(name, period, from, to, json, None).await
            }
        }
        Some(Commands::Bootstrap {
            path,
            dry_run,
            verify,
            json,
        }) => commands::bootstrap::run(path, dry_run, verify, json),
        #[cfg(feature = "orchestration")]
        Some(Commands::Schedule { action }) => commands::orch::run_schedule(action).await,
        #[cfg(feature = "orchestration")]
        Some(Commands::AgentRuns { action }) => commands::orch::run_run(action).await,
        #[cfg(feature = "orchestration")]
        Some(Commands::Event { action }) => commands::orch::run_event(action).await,
        #[cfg(feature = "orchestration")]
        Some(Commands::Workflow { action }) => commands::orch::run_workflow(action).await,
        #[cfg(feature = "orchestration")]
        Some(Commands::Audit { limit, json }) => commands::orch::run_audit(limit, json).await,
        #[cfg(feature = "orchestration")]
        Some(Commands::Vendor { action }) => commands::orch::run_vendor(action).await,
        #[cfg(feature = "orchestration")]
        Some(Commands::Worker { action }) => commands::orch::run_worker(action).await,
        Some(Commands::Agent { action }) => match action {
            #[cfg(feature = "orchestration")]
            AgentAction::Registry(command) => commands::orch::run_agent(command).await,
            AgentAction::Economics {
                path,
                session,
                json,
            } => commands::agent::run_economics(path, session, json).await,
            AgentAction::Optimize {
                path,
                report: _,
                json,
            } => commands::agent::run_optimize(path, json).await,
        },
        Some(Commands::Bridge {
            command,
            json,
            agent,
            session,
        }) => commands::bridge::run(command, json, agent, session).await,
        Some(Commands::Offline { action }) => commands::offline::run(action).await,
        Some(Commands::Budget { action }) => match action {
            Some(BudgetAction::Plan { json }) => commands::budget_cmd::run_plan(json, None).await,
            None => commands::budget_cmd::run_plan(false, None).await,
            Some(BudgetAction::Simulate {
                cycles,
                days,
                model,
                strategy,
                cost_per_cycle,
                json,
            }) => {
                commands::budget_cmd::run_simulate(
                    cycles,
                    days,
                    model,
                    strategy,
                    cost_per_cycle,
                    json,
                    None,
                )
                .await
            }
            Some(BudgetAction::Set {
                project,
                enabled,
                monthly,
                currency,
                usd_per_eur,
                working_days,
                hours,
                warning,
                critical,
                hard,
                mode,
                context_tokens,
            }) => commands::budget_cmd::run_set(
                project,
                ax_usage::BudgetSectionPatch {
                    enabled,
                    monthly,
                    currency,
                    usd_per_eur,
                    billing: None,
                    working_days,
                    hours_per_day: hours,
                    warning_percent: warning,
                    critical_percent: critical,
                    hard_limit_percent: hard,
                    mode,
                    context_budget_tokens: context_tokens,
                },
            ),
            Some(BudgetAction::Reset { project, undo }) => {
                commands::budget_cmd::run_reset(project, undo)
            }
        },
        Some(Commands::DocsCatalog { action }) => match action {
            DocsCatalogAction::Sync {
                skip_wiki_pull,
                dry_run,
                json,
            } => commands::docs_catalog::run_sync(skip_wiki_pull, dry_run, json).await,
        },
        Some(Commands::Plugins { action }) => match action {
            PluginsAction::List { path, json } => commands::plugins_cmd::run_list(path, json),
            PluginsAction::Trust { path, names } => {
                commands::plugins_cmd::run_trust(path, names, false)
            }
            PluginsAction::Untrust { path, names } => {
                commands::plugins_cmd::run_trust(path, names, true)
            }
        },
        #[cfg(feature = "replication")]
        Some(Commands::Server { action }) => match action {
            ServerAction::Init {
                config,
                role,
                cluster,
                project,
                path,
                primary,
            } => server_cli::init(&config, role, cluster, project, path, primary),
            ServerAction::Status { config } => server_cli::status(&config),
            ServerAction::Run {
                config, bind, allow_private_http, discovery_port, advertise, sync_interval_seconds, push_port, auto_apply_memories, managed
            } => server_http::run(
                &config,
                server_http::RunOptions {
                    bind,
                    allow_private_http,
                    discovery_port,
                    advertise,
                    sync_interval_seconds,
                    push_port,
                    auto_apply_memories,
                    managed,
                },
            ).await,
            ServerAction::Discover { config, port, seconds } =>
                match server_cli::load(&config) {
                    Ok(config) => server_discovery::discover(&config, port, seconds).await,
                    Err(error) => Err(error),
                },
            ServerAction::Enroll { config } => server_cli::enroll(&config).await,
            ServerAction::Sync { config } => server_replica::sync(&config).await,
            ServerAction::Apply { config } => server_replica::sync_with_apply(&config, true).await,
        },
        Some(Commands::Global { action }) => match action {
            GlobalAction::Init => commands::global::run_init().await,
            GlobalAction::Sync { path } => commands::global::run_sync(path).await,
            GlobalAction::Status => commands::global::run_status().await,
        },
        Some(Commands::Mcp { action }) => match action {
            McpAction::Remote { action } => match action {
                RemoteMcpAction::Register { config, name, native_client_id, cursor_client_id, vscode_client_id } => {
                    match ax_mcp::remote::RemoteConfig::load(&config) {
                        Ok(config) => {
                            let clients = if native_client_id.is_some() || cursor_client_id.is_some() || vscode_client_id.is_some() {
                                Some(ax_global_db::remote_mcp_publications::ClientRegistrations { ax_proxy: native_client_id, cursor: cursor_client_id, vscode: vscode_client_id })
                            } else { None };
                            ax_mcp::remote::publications::register(&config, name.as_deref(), clients).await.map(|snapshot| {
                                println!("{}", serde_json::json!({"publisherId":snapshot.id,"projects":snapshot.projects.len(),"registered":true}));
                            })
                        }
                        Err(error) => Err(error),
                    }
                }
                RemoteMcpAction::Serve { config: config_path, port, bind, socket } => {
                    let config_path = match config_path {
                        Some(path) => Ok(ax_mcp::remote::config::resolve_config_path(&path)),
                        None => ax_mcp::remote::config::default_config_path().inspect(|path| {
                            eprintln!("Using the remote MCP configuration {}", path.display());
                        }),
                    };
                    match config_path.and_then(|config_path| ax_mcp::remote::RemoteConfig::load(&config_path).map(|config| (config, config_path))) {
                        Ok((config, config_path)) => {
                            for project in &config.projects {
                                start_replication(&project.root).await;
                            }
                            ax_mcp::remote::serve_from_file(config, &config_path, bind, port, socket).await
                        }
                        Err(error) => Err(error),
                    }
                }
                RemoteMcpAction::Init { config, path, project, public_url, key_id, grant, port, json } => commands::mcp::run_remote_init(config, path, project, public_url, key_id, grant, port, json),
                RemoteMcpAction::Key { config, id, grant, projects, json } => commands::mcp::run_remote_key(config, id, grant, projects, json),
                RemoteMcpAction::Login { url, client_id, write } => ax_mcp::remote::client::login(url, client_id, write).await,
                RemoteMcpAction::Status => ax_mcp::remote::credentials::connections().map(|connections| {
                    let rows: Vec<_> = connections.into_iter().map(|c| serde_json::json!({"url":c.url,"issuer":c.issuer,"expires_at":c.expires_at,"state":if c.expires_at > ax_mcp::remote::credentials::now() { "stored" } else { "expired" }})).collect();
                    println!("{}", serde_json::json!({"connections":rows}));
                }),
                RemoteMcpAction::Logout { url } => ax_mcp::remote::client::logout(&url).await,
                RemoteMcpAction::Proxy { url } => ax_mcp::remote::client::proxy(url).await,
            },
            McpAction::Audit {
                path,
                session,
                window_minutes,
                json,
            } => commands::mcp::run(path, session, window_minutes, json),
        },
        Some(Commands::Offload { action }) => match action {
            Some(OffloadCommands::Status) => {
                commands::offload::run(Some("status".into()), None, None)
            }
            Some(OffloadCommands::SetEndpoint { url, key_env }) => {
                commands::offload::run(Some("set-endpoint".into()), Some(url), key_env)
            }
            Some(OffloadCommands::Clear) => {
                commands::offload::run(Some("clear".into()), None, None)
            }
            None => commands::offload::run(Some("status".into()), None, None),
        },
        Some(Commands::Model { json, action }) => commands::model::run(action, json).await,
        Some(Commands::Answer {
            question,
            path,
            json,
        }) => commands::answer::run(&question.join(" "), path.as_deref(), json).await,
        Some(Commands::Neural { path, action }) => match commands::neural::project_root(path) {
            Err(error) => Err(error),
            Ok(root) => match action {
                Some(NeuralCommands::Export { out }) => commands::neural::export(root, out).await,
                other => match neural_request(other) {
                    Ok((name, args)) => commands::neural::run(root, name, args).await,
                    Err(error) => Err(error),
                },
            },
        },
        Some(Commands::Serve { mcp, daemon, path }) if mcp && daemon => {
            let root = commands::resolve_target_dir(path);
            start_replication(&root).await;
            ax_mcp::run_daemon(root).await.map_err(|e| e.to_string())
        }
        Some(Commands::Serve { mcp, path, .. }) if mcp => {
            let root = path.map(std::path::PathBuf::from);
            if let Some(project) = ax_mcp::resolve_mcp_project_root(root.clone()) {
                start_replication(&project).await;
            }
            ax_mcp::run_stdio_server(root)
                .await
                .map_err(|e| e.to_string())
        }
        Some(Commands::Serve { .. }) => Err("use ax serve --mcp".to_string()),
    };

    if let Some(notice) = busy_notice {
        notice.abort();
    }
    #[cfg(feature = "orchestration")]
    if let Some((pool, run, window)) = attribution {
        if let Err(error) = window.attribute(&pool, &run).await {
            tracing::warn!("the writes of run {run} were not attributed: {error}");
        }
    }

    if let Some(tap) = tap {
        let printed = tap.finish();
        if let Some(tool) = twin.as_deref() {
            ax_usage::stash_cli_output(tool, &printed);
        }
    }

    if result.is_ok() && should_check_update && !says_init_due_itself {
        notify_init_due();
    }
    if result.is_ok() && should_check_update {
        version_check::maybe_notify_update().await;
    }

    if let Some(name) = cmd_name {
        if !matches!(name.as_str(), "telemetry" | "serve" | "upgrade") {
            if let Ok(mut t) = ax_telemetry::telemetry().lock() {
                t.record_usage("cli_command", &name, result.is_ok(), None);
                t.persist_sync();
            }
            // Sending waits on the network: a command does it at most every
            // quarter of an hour, so it never makes a command slow.
            ax_telemetry::flush_global_if_due(
                ax_telemetry::DEFAULT_FLUSH_TIMEOUT_MS,
                ax_telemetry::CLI_FLUSH_EVERY_MS,
            )
            .await;
            // Transport-agnostic activity: one central recorder for every CLI command.
            // Skips hooks (cmd_name is None for those). The session is the CLI
            // binding (`--session`, AX_SESSION, current CLI session), else AX_SESSION.
            let root = commands::resolve_project_root(None);
            let session = ax_usage::process_session().or_else(|| {
                std::env::var("AX_SESSION")
                    .ok()
                    .filter(|s| !s.trim().is_empty())
            });
            let summary = format!(
                "cli cmd={name} status={}",
                if result.is_ok() { "ok" } else { "fail" }
            );
            // Best-effort observability: never fail the CLI if usage.db is unavailable.
            let _ = ax_usage::record_cli_command(
                &root,
                &name,
                session.as_deref(),
                result.is_ok(),
                Some(started.elapsed().as_millis() as i64),
                &summary,
            )
            .await;
            if let Err(err) = ax_usage::flush_cli_call(
                &name,
                Some(&root),
                started.elapsed().as_millis() as i64,
                result.is_ok(),
            )
            .await
            {
                ax_usage::log_cli(Some(&root), format!("savings log failed: {err}"));
            }
        }
    }

    if git_hook {
        // A hook never fails the Git command that ran it. The error text can carry
        // session or project details, so the hook prints only that it failed; running
        // the same command without the hook shows the reason.
        if result.is_err() {
            eprintln!("ax (git hook): the command failed; run it in a terminal to see why");
        }
        return;
    }
    if let Err(e) = result {
        let root = commands::resolve_project_root(None);
        let holder =
            ax_utils::file_lock::live_lock_holder(&ax_context::directory::get_ax_dir(&root));
        eprintln!("{}", ui::err_line(explain_busy_error(&e, holder)));
        std::process::exit(1);
    }
    let status = commands::pending_exit_status();
    if status != 0 {
        std::process::exit(status);
    }
}

/// A hook run returns at once while Git is in the middle of a rebase,
/// cherry-pick, revert, merge or bisect: Git runs the hooks for every step,
/// and the index is synced once the operation has finished.
fn skip_in_git_hook() -> bool {
    let cwd = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
    ax_sync::git_operation_in_progress(&cwd).is_some()
}

/// How long a command may run silently before a person is told that another
/// ax process holds the index.
const BUSY_NOTICE_AFTER: std::time::Duration = std::time::Duration::from_secs(3);

/// Tell a person at the terminal when this command is still running while
/// another ax process updates the index. Hooks, servers and `--quiet` runs
/// stay silent, and so does any run whose stderr is not a terminal.
fn spawn_busy_notice(cmd: &Option<Commands>) -> Option<tokio::task::JoinHandle<()>> {
    use std::io::IsTerminal;
    if !wants_busy_notice(cmd) || !std::io::stderr().is_terminal() {
        return None;
    }
    let ax_dir = ax_context::directory::get_ax_dir(&commands::resolve_project_root(None));
    Some(tokio::spawn(async move {
        tokio::time::sleep(BUSY_NOTICE_AFTER).await;
        let me = std::process::id();
        if let Some(pid) = ax_utils::file_lock::live_lock_holder(&ax_dir).filter(|p| *p != me) {
            eprintln!("{}", ui::dim(busy_notice_text(pid)));
        }
    }))
}

fn wants_busy_notice(cmd: &Option<Commands>) -> bool {
    cmd.is_some()
        && !is_hidden_helper(cmd)
        && !is_admin(cmd)
        && !matches!(
            cmd,
            Some(Commands::Serve { .. })
                | Some(Commands::Web { .. })
                | Some(Commands::Desktop { .. })
                | Some(Commands::Daemon { .. })
                | Some(Commands::Unlock { .. })
                | Some(Commands::Version)
                | Some(Commands::Install { .. })
                | Some(Commands::Uninstall)
                | Some(Commands::Upgrade { .. })
                | Some(Commands::Index { quiet: true, .. })
                | Some(Commands::Sync { quiet: true, .. })
                | Some(Commands::Watch { .. })
        )
}

fn busy_notice_text(pid: u32) -> String {
    format!(
        "Another ax process (PID {pid}) is updating the index; this command may wait for it. Ctrl-C stops waiting."
    )
}

/// A SQLite "database is locked" error says nothing a person can act on. Name
/// the process that holds the index instead; any other error passes through.
fn explain_busy_error(error: &str, holder: Option<u32>) -> String {
    if !(error.contains("database is locked") || error.contains("SQLITE_BUSY")) {
        return error.to_string();
    }
    match holder.filter(|pid| *pid != std::process::id()) {
        Some(pid) => format!(
            "The index is busy: another ax process (PID {pid}) is writing to it. Try again when it finishes, or run `ax daemon restart` if it is stuck."
        ),
        None => "The index is busy: another process is writing to it. Try again in a moment, or run `ax daemon restart` if this keeps happening.".to_string(),
    }
}

/// Start configured knowledge replication for a project. The full build also
/// brings the Command Center's remote host back; a build without the
/// `replication` feature skips it.
async fn start_replication(root: &std::path::Path) {
    #[cfg(feature = "web")]
    let started = ax_web::replication_setup::auto_start(root).await;
    #[cfg(all(feature = "replication", not(feature = "web")))]
    let started = ax_replication_setup::setup::auto_start(root).await;
    #[cfg(feature = "replication")]
    if let Err(error) = started {
        tracing::warn!("replication automatic startup failed: {error}");
    }
    #[cfg(not(feature = "replication"))]
    let _ = root;
}

/// Whether this command may refresh the managed IDE instruction files in the
/// current project. Hidden hook and helper commands run on every agent tool
/// call and stay side-effect free; uninstall and uninit remove those files.
fn should_refresh_ide_files(cmd: &Option<Commands>) -> bool {
    // Bare `ax` only prints the welcome screen.
    cmd.is_some()
        && !is_hidden_helper(cmd)
        && !is_admin(cmd)
        && !matches!(
            cmd,
            Some(Commands::Version) | Some(Commands::Uninstall) | Some(Commands::Uninit { .. })
        )
}

/// `ax admin`: the interface for a remote Ax. It works on no project on this
/// computer, so it writes no IDE files here, waits for no index and, like the
/// other long-running interfaces, prints no update notice.
fn is_admin(cmd: &Option<Commands>) -> bool {
    #[cfg(feature = "admin")]
    {
        matches!(cmd, Some(Commands::Admin { .. }))
    }
    #[cfg(not(feature = "admin"))]
    {
        let _ = cmd;
        false
    }
}

/// Whether the command line starts `ax admin` in a build that has it.
fn names_admin(args: &[String]) -> bool {
    cfg!(feature = "admin") && args.get(1).is_some_and(|a| a == "admin")
}

/// Tell a person at a terminal that the installed ax asks for an `ax init` in this
/// project. Pipes stay clean: an agent reads it from `ax status` or `ax_status`.
fn notify_init_due() {
    use std::io::IsTerminal;
    if !std::io::stderr().is_terminal() {
        return;
    }
    let root = commands::resolve_project_root(None);
    if let Some(due) = ax_utils::init_stamp::due(&root, env!("CARGO_PKG_VERSION")) {
        eprintln!("{}", ui::warn_line(commands::welcome::due_line(&due)));
    }
}

fn should_notify_update(cmd: &Option<Commands>) -> bool {
    !is_hidden_helper(cmd)
        && !is_admin(cmd)
        && !matches!(
            cmd,
            Some(Commands::Serve { .. })
                | Some(Commands::Web { .. })
                | Some(Commands::Desktop { .. })
                | Some(Commands::Upgrade { .. })
                | Some(Commands::Version)
                | Some(Commands::Index { quiet: true, .. })
                | Some(Commands::Sync { quiet: true, .. })
                | Some(Commands::Watch { quiet: true, .. })
        )
}

/// A hidden hook or helper command (`cli_command_name` gives it no name).
/// These run on every agent tool call or as child processes, so they get no
/// telemetry name, no update notice and no IDE file refresh.
fn is_hidden_helper(cmd: &Option<Commands>) -> bool {
    cmd.is_some() && cli_command_name(cmd).is_none()
}

/// Telemetry name of a command, or `None` for a hidden hook or helper. The
/// match is exhaustive, so every new command must decide here.
/// Commands an agent runs as the CLI twin of an MCP tool. They are bound to a
/// session before they run (see `ax_usage::cli_session`).
fn binds_cli_session(name: &str) -> bool {
    if matches!(name, "session" | "turn" | "tool") {
        return false;
    }
    ax_usage::cli_mcp_tool(name).is_some()
        || matches!(
            name,
            "policy"
                | "durable"
                | "history"
                | "memory"
                | "spec"
                | "insights"
                | "report"
                | "cycles"
                | "test-impact"
        )
}

/// Whether `--session` on this command filters what is read (the memories of
/// that chat) instead of naming the chat the command runs in.
fn session_flag_is_a_filter(command: Option<&str>) -> bool {
    matches!(command, Some("recall" | "history"))
}

/// The value of `--session` / `--session=<id>` on the command line, if any.
fn session_flag_from_argv(args: impl IntoIterator<Item = String>) -> Option<String> {
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        if arg == "--session" {
            return args.next().filter(|v| !v.starts_with("--"));
        }
        if let Some(value) = arg.strip_prefix("--session=") {
            return Some(value.to_string());
        }
    }
    None
}

/// The MCP tool a CLI command stands for: the known pairs, else `ax_<command>`
/// when ax serves a tool of that name. Its call is logged like the tool's.
fn cli_twin_tool(command: &str) -> Option<String> {
    if let Some(tool) = ax_usage::cli_mcp_tool(command) {
        return Some(tool.to_string());
    }
    let tool = format!("ax_{}", command.replace('-', "_"));
    (!ax_mcp::ToolHandler::tool_definitions(&[tool.as_str()]).is_empty()).then_some(tool)
}

fn cli_command_name(cmd: &Option<Commands>) -> Option<String> {
    match cmd {
        None => Some("welcome".into()),
        Some(Commands::Install { .. }) => Some("install".into()),
        Some(Commands::Uninstall) => Some("uninstall".into()),
        Some(Commands::Init { .. }) => Some("init".into()),
        // Claude Code runs the bare command after every response: a hidden helper.
        Some(Commands::Statusline { action: None }) => None,
        Some(Commands::Statusline { .. }) => Some("statusline".into()),
        Some(Commands::Configure(_)) => Some("configure".into()),
        Some(Commands::Skills { .. }) => Some("skills".into()),
        Some(Commands::Rules { .. }) => Some("rules".into()),
        Some(Commands::Uninit { .. }) => Some("uninit".into()),
        Some(Commands::Index { .. }) => Some("index".into()),
        Some(Commands::Sync { .. }) => Some("sync".into()),
        Some(Commands::Watch { .. }) => Some("watch".into()),
        Some(Commands::Status { .. }) => Some("status".into()),
        Some(Commands::Query { .. }) => Some("query".into()),
        Some(Commands::Explore { .. }) => Some("explore".into()),
        Some(Commands::Remember { .. }) => Some("remember".into()),
        Some(Commands::Notes { .. }) => Some("project-memory".into()),
        Some(Commands::Artifact { .. }) => Some("artifact".into()),
        Some(Commands::Intel { .. }) => Some("intel".into()),
        Some(Commands::Track { .. }) => Some("track".into()),
        Some(Commands::Recall { .. }) => Some("recall".into()),
        Some(Commands::History { .. }) => Some("history".into()),
        Some(Commands::CaptureGit { .. }) => Some("capture-git".into()),
        Some(Commands::Memory { .. }) => Some("memory".into()),
        Some(Commands::Node { .. }) => Some("node".into()),
        Some(Commands::How { .. }) => Some("how".into()),
        Some(Commands::Fix { .. }) => Some("fix".into()),
        Some(Commands::Restore { .. }) => Some("restore".into()),
        Some(Commands::Spec { .. }) => Some("spec".into()),
        Some(Commands::SpecCreate { .. }) => Some("spec-create".into()),
        Some(Commands::SpecPlan { .. }) => Some("spec-plan".into()),
        Some(Commands::SpecImport { .. }) => Some("spec-import".into()),
        Some(Commands::SpecClassify { .. }) => Some("spec-classify".into()),
        Some(Commands::SpecRevise { .. }) => Some("spec-revise".into()),
        Some(Commands::SpecAmend { .. }) => Some("spec-amend".into()),
        Some(Commands::SpecLink { .. }) => Some("spec-link".into()),
        Some(Commands::SpecSelect { .. }) => Some("spec-select".into()),
        Some(Commands::SpecCompare { .. }) => Some("spec-compare".into()),
        Some(Commands::SpecTree { .. }) => Some("spec-tree".into()),
        Some(Commands::SpecProvenance { .. }) => Some("spec-provenance".into()),
        Some(Commands::SpecApprove { .. }) => Some("spec-approve".into()),
        Some(Commands::SpecFlag { .. }) => Some("spec-flag".into()),
        Some(Commands::SpecReview) => Some("spec-review".into()),
        Some(Commands::SpecPolicy { .. }) => Some("spec-policy".into()),
        Some(Commands::SpecCompatibility { .. }) => Some("spec-compatibility".into()),
        Some(Commands::ReplayReference { .. }) => Some("replay-reference".into()),
        Some(Commands::ReplayRun { .. }) => Some("replay-run".into()),
        Some(Commands::ReplayStatus { .. }) => Some("replay-status".into()),
        Some(Commands::ReplayPilotPrepare { .. }) => Some("replay-pilot-prepare".into()),
        Some(Commands::ReplayPilotScore { .. }) => Some("replay-pilot-score".into()),
        Some(Commands::Files { .. }) => Some("files".into()),
        Some(Commands::Context { .. }) => Some("context".into()),
        Some(Commands::Preflight { .. }) => Some("preflight".into()),
        Some(Commands::Tool(_)) => Some("tool".into()),
        Some(Commands::Session { .. }) => Some("session".into()),
        Some(Commands::Delivery { .. }) => Some("delivery".into()),
        Some(Commands::Sessions { .. }) => Some("sessions".into()),
        Some(Commands::Specs { .. }) => Some("specs".into()),
        Some(Commands::Settings { .. }) => Some("settings".into()),
        Some(Commands::Durable { .. }) => Some("durable".into()),
        Some(Commands::Turn { .. }) => Some("turn".into()),
        Some(Commands::Cache { .. }) => Some("cache".into()),
        Some(Commands::Doctor { .. }) => Some("doctor".into()),
        Some(Commands::Db { .. }) => Some("db".into()),
        Some(Commands::Callers { .. }) => Some("callers".into()),
        Some(Commands::Callees { .. }) => Some("callees".into()),
        Some(Commands::Impact { .. }) => Some("impact".into()),
        Some(Commands::Cycles { .. }) => Some("cycles".into()),
        Some(Commands::Path { .. }) => Some("path".into()),
        Some(Commands::Api { .. }) => Some("api".into()),
        Some(Commands::Insights { .. }) => Some("insights".into()),
        Some(Commands::Report { .. }) => Some("report".into()),
        Some(Commands::Export { .. }) => Some("export".into()),
        Some(Commands::Validate { .. }) => Some("validate".into()),
        Some(Commands::Affected { .. }) => Some("affected".into()),
        Some(Commands::Diff { .. }) => Some("diff".into()),
        Some(Commands::TestImpact { .. }) => Some("test-impact".into()),
        Some(Commands::Ship { .. }) => Some("ship".into()),
        Some(Commands::Unlock { .. }) => Some("unlock".into()),
        Some(Commands::Daemon { .. }) => Some("daemon".into()),
        Some(Commands::Version) => Some("version".into()),
        Some(Commands::Upgrade { .. }) => Some("upgrade".into()),
        Some(Commands::Telemetry { .. }) => Some("telemetry".into()),
        Some(Commands::Savings { .. }) => Some("savings".into()),
        Some(Commands::Pricing { .. }) => Some("pricing".into()),
        Some(Commands::Costs { .. }) => Some("costs".into()),
        Some(Commands::Bridge { .. }) => Some("bridge".into()),
        Some(Commands::Offline { .. }) => Some("offline".into()),
        Some(Commands::Budget { .. }) => Some("budget".into()),
        Some(Commands::Agent { .. }) => Some("agent".into()),
        #[cfg(feature = "orchestration")]
        Some(Commands::Schedule { .. }) => Some("schedule".into()),
        #[cfg(feature = "orchestration")]
        Some(Commands::AgentRuns { .. }) => Some("run".into()),
        #[cfg(feature = "orchestration")]
        Some(Commands::Event { .. }) => Some("event".into()),
        #[cfg(feature = "orchestration")]
        Some(Commands::Workflow { .. }) => Some("workflow".into()),
        #[cfg(feature = "orchestration")]
        Some(Commands::Audit { .. }) => Some("audit".into()),
        #[cfg(feature = "orchestration")]
        Some(Commands::Vendor { .. }) => Some("vendor".into()),
        #[cfg(feature = "orchestration")]
        Some(Commands::Worker { .. }) => Some("worker".into()),
        Some(Commands::Bootstrap { .. }) => Some("bootstrap".into()),
        Some(Commands::DocsCatalog { .. }) => Some("docs-catalog".into()),
        Some(Commands::Plugins { .. }) => Some("plugins".into()),
        #[cfg(feature = "replication")]
        Some(Commands::Server { .. }) => Some("server".into()),
        Some(Commands::Global { .. }) => Some("global".into()),
        Some(Commands::Mcp { .. }) => Some("mcp".into()),
        Some(Commands::Offload { .. }) => Some("offload".into()),
        Some(Commands::Model { .. }) => Some("model".into()),
        Some(Commands::Answer { .. }) => Some("answer".into()),
        Some(Commands::ModelJob { .. }) => None,
        Some(Commands::Neural { .. }) => Some("neural".into()),
        Some(Commands::Web { .. }) => Some("web".into()),
        #[cfg(feature = "admin")]
        Some(Commands::Admin { .. }) => Some("admin".into()),
        Some(Commands::Desktop { .. }) => Some("desktop".into()),
        Some(Commands::Share { .. }) => Some("share".into()),
        Some(Commands::Lsp { .. }) => Some("lsp".into()),
        Some(Commands::Cursor { .. }) => Some("cursor".into()),
        Some(Commands::Skill { .. }) => Some("skill".into()),
        Some(Commands::Policy { .. }) => Some("policy".into()),
        Some(Commands::Auth { .. }) => Some("auth".into()),
        Some(Commands::PromptHook) => None,
        Some(Commands::SessionHook) => None,
        Some(Commands::StopHook) => None,
        Some(Commands::ContextHook { .. }) => None,
        Some(Commands::TurnHook { .. }) => None,
        Some(Commands::ReadGuard { .. }) => None,
        Some(Commands::WatchdogChild { .. }) => None,
        Some(Commands::UpgradeApply { .. }) => None,
        Some(Commands::Serve { .. }) => Some("serve".into()),
    }
}

/// Log filter for the CLI: `--quiet` anywhere on the command line hides ax INFO lines, and so
/// does `ax turn-hook`, which runs on every agent prompt.
fn log_directive(args: &[String]) -> &'static str {
    let turn_hook = args.get(1).is_some_and(|a| a == "turn-hook");
    if turn_hook || args.iter().skip(1).any(|a| a == "--quiet") {
        "ax=warn"
    } else {
        "ax=info"
    }
}

#[cfg(test)]
mod refresh_ide_files_tests {
    use super::{should_refresh_ide_files, Cli};
    use clap::Parser;

    fn refreshes(argv: &'static [&'static str]) -> bool {
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn(move || should_refresh_ide_files(&Cli::try_parse_from(argv).unwrap().command))
            .unwrap()
            .join()
            .unwrap()
    }

    #[test]
    fn hooks_helpers_and_removal_commands_skip_the_refresh() {
        for argv in [
            &["ax", "read-guard", "--ide", "claude"][..],
            &["ax", "prompt-hook"],
            &["ax", "session-hook"],
            &["ax", "stop-hook"],
            &["ax", "turn-hook", "end"],
            &["ax", "watchdog-child", "1", "10"],
            &["ax", "uninstall"],
            &["ax", "uninit"],
            &["ax", "version"],
        ] {
            assert!(!refreshes(argv), "{argv:?} must not refresh IDE files");
        }
    }

    #[test]
    fn hidden_helpers_print_no_update_notice() {
        for argv in [
            &["ax", "read-guard", "--ide", "claude"][..],
            &["ax", "prompt-hook"],
            &["ax", "session-hook"],
            &["ax", "stop-hook"],
            &["ax", "turn-hook", "end"],
            &["ax", "watchdog-child", "1", "10"],
        ] {
            let notifies = std::thread::Builder::new()
                .stack_size(16 * 1024 * 1024)
                .spawn(move || {
                    let cli = Cli::try_parse_from(argv).unwrap();
                    (
                        super::is_hidden_helper(&cli.command),
                        super::should_notify_update(&cli.command),
                    )
                })
                .unwrap()
                .join()
                .unwrap();
            assert_eq!(notifies, (true, false), "{argv:?}");
        }
    }

    /// `ax admin` works on a remote Ax: it leaves this folder's IDE files alone
    /// and, as a long-running interface, prints no update notice.
    #[cfg(feature = "admin")]
    #[test]
    fn admin_touches_no_project_here() {
        for argv in [
            &["ax", "admin"][..],
            &["ax", "admin", "--port", "0", "--no-open"],
            &["ax", "admin", "connections"],
        ] {
            let seen = std::thread::Builder::new()
                .stack_size(16 * 1024 * 1024)
                .spawn(move || {
                    let cli = Cli::try_parse_from(argv).unwrap();
                    (
                        should_refresh_ide_files(&cli.command),
                        super::should_notify_update(&cli.command),
                        super::wants_busy_notice(&cli.command),
                        super::cli_command_name(&cli.command),
                    )
                })
                .unwrap()
                .join()
                .unwrap();
            assert_eq!(
                seen,
                (false, false, false, Some("admin".to_string())),
                "{argv:?}"
            );
        }
        let args = |line: &str| line.split(' ').map(String::from).collect::<Vec<_>>();
        assert!(super::names_admin(&args("ax admin --verbose")));
        assert!(!super::names_admin(&args("ax status admin")));
    }

    #[test]
    fn regular_commands_refresh() {
        assert!(refreshes(&["ax", "status"]));
        assert!(refreshes(&["ax", "sync"]));
    }
}

#[cfg(test)]
mod option_value_tests {
    use super::Cli;
    use clap::Parser;

    fn parses(argv: &'static [&'static str]) -> bool {
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn(move || Cli::try_parse_from(argv).is_ok())
            .unwrap()
            .join()
            .unwrap()
    }

    /// Options that did nothing are gone, so clap refuses them instead of
    /// letting the user believe they were applied.
    #[test]
    fn options_that_were_ignored_are_refused() {
        assert!(parses(&["ax", "files", "--json"]));
        assert!(!parses(&["ax", "files", "--format", "tree"]));
        assert!(parses(&["ax", "index", "--quiet"]));
        assert!(!parses(&["ax", "index", "--verbose"]));
    }

    #[test]
    fn memory_list_scope_accepts_its_three_names_only() {
        assert!(parses(&["ax", "memory", "list"]));
        assert!(parses(&["ax", "memory", "list", "--scope", "kept"]));
        assert!(parses(&["ax", "memory", "list", "--scope", "automatic"]));
        assert!(parses(&["ax", "memory", "list", "--scope", "all"]));
        assert!(!parses(&["ax", "memory", "list", "--scope", "everything"]));
        assert!(!parses(&["ax", "memory", "list", "--scope", "Kept"]));
        assert!(!parses(&["ax", "memory", "list", "--scope"]));
    }

    #[test]
    fn doctor_rejects_unknown_modes() {
        assert!(parses(&["ax", "doctor", "--mode", "cli"]));
        assert!(parses(&["ax", "doctor", "--mode", "all"]));
        assert!(!parses(&["ax", "doctor", "--mode", "full"]));
        assert!(!parses(&["ax", "doctor", "--mode", "al"]));
    }

    #[test]
    fn install_rejects_unknown_modes() {
        assert!(parses(&["ax", "install", "--mode", "full"]));
        assert!(parses(&["ax", "install", "--mode", "cli-only"]));
        assert!(parses(&["ax", "install", "--mode", "cli_only"]));
        assert!(parses(&["ax", "install", "--mode", "CLI-ONLY"]));
        assert!(!parses(&["ax", "install", "--mode", "clionly"]));
    }

    #[test]
    fn recall_and_history_accept_the_mcp_depths_only() {
        assert!(parses(&["ax", "recall", "x", "--depth", "archive"]));
        assert!(parses(&["ax", "history", "--depth", "hot"]));
        assert!(!parses(&["ax", "recall", "x", "--depth", "deep"]));
        assert!(!parses(&["ax", "history", "--depth", "deep"]));
        assert!(parses(&["ax", "history", "--depth", "backup"]));
    }
}

#[cfg(test)]
mod log_directive_tests {
    use super::log_directive;

    fn args(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn quiet_hides_info() {
        assert_eq!(
            log_directive(&args(&["ax", "capture-git", "--quiet"])),
            "ax=warn"
        );
    }

    #[test]
    fn default_keeps_info() {
        assert_eq!(log_directive(&args(&["ax", "capture-git"])), "ax=info");
    }

    #[test]
    fn quiet_as_a_value_does_not_count() {
        assert_eq!(
            log_directive(&args(&["ax", "remember", "be --quiet-ish"])),
            "ax=info"
        );
    }

    #[test]
    fn turn_hook_is_always_quiet() {
        assert_eq!(log_directive(&args(&["ax", "turn-hook", "end"])), "ax=warn");
        assert_eq!(
            log_directive(&args(&["ax", "recall", "turn-hook"])),
            "ax=info"
        );
    }
}

#[cfg(test)]
mod neural_request_tests {
    use super::{neural_request, Cli, Commands};
    use clap::Parser;
    use serde_json::{json, Value};
    use std::path::Path;

    /// The dispatch command and arguments that `ax neural <words>` sends. Parsed
    /// on a 16 MiB stack like `main`: in debug builds the derived parser
    /// overflows the 2 MiB stack of a test thread.
    fn request(words: &[&str]) -> Result<(&'static str, Value), String> {
        let argv: Vec<String> = ["ax", "neural"]
            .iter()
            .chain(words)
            .map(|word| word.to_string())
            .collect();
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn(move || match Cli::try_parse_from(&argv).unwrap().command {
                Some(Commands::Neural { action, .. }) => neural_request(action),
                _ => panic!("{argv:?} is not a Neural command"),
            })
            .unwrap()
            .join()
            .unwrap()
    }

    async fn send(root: &Path, db: &ax_db::Database, words: &[&str]) -> Value {
        let (name, args) = request(words).unwrap();
        ax_neural::dispatch::handle(root, name, &args, Some(db.pool()))
            .await
            .unwrap_or_else(|error| panic!("ax neural {words:?}: {error}"))
    }

    #[test]
    fn each_subcommand_sends_the_mcp_command_and_argument_names() {
        const BLOCKS: &str = r#"[{"id":"a","class":"optional","text":"t"}]"#;
        let cases: Vec<(&[&str], &str, Value)> = vec![
            (&[], "status", json!({})),
            (&["status"], "status", json!({})),
            (
                &["search", "parser errors"],
                "search",
                json!({ "query": "parser errors" }),
            ),
            (
                &["rank", "fix it", "--blocks", BLOCKS],
                "rank",
                json!({ "query": "fix it", "blocks": [{ "id": "a", "class": "optional", "text": "t" }] }),
            ),
            (
                &["predict", "fix the parser"],
                "predict",
                json!({ "task": "fix the parser" }),
            ),
            (&["explain"], "explain", json!({})),
            (
                &[
                    "feedback",
                    "e1",
                    "parser",
                    "success",
                    "--skill-id",
                    "parse-errors",
                    "--retry-count",
                    "2",
                ],
                "feedback",
                json!({
                    "executionId": "e1",
                    "taskCategory": "parser",
                    "outcome": "success",
                    "contextIds": [],
                    "skillIds": ["parse-errors"],
                    "ruleIds": [],
                    "retryCount": 2,
                    "inputTokens": 0,
                    "outputTokens": 0
                }),
            ),
            (&["graph"], "graph", json!({})),
            (&["models"], "models", json!({})),
            (
                &["model-status", "m"],
                "model_status",
                json!({ "modelId": "m" }),
            ),
            (&["benchmark"], "benchmark", json!({})),
            (&["benchmark-abc"], "benchmark-abc", json!({})),
            (&["embed-bakeoff"], "embed-bakeoff", json!({})),
            (&["path-validate"], "path-validate", json!({})),
            (
                &["learn"],
                "learn",
                json!({"seed":1,"validationRatio":0.25,"datasetVersion":"feedback-export","modelVersion":"rank-prior-1"}),
            ),
            (&["evaluate"], "evaluate", json!({})),
            (&["share"], "share", json!({})),
            (
                &["promote", "m", "2", "--explicit"],
                "promote",
                json!({
                    "modelId": "m",
                    "version": "2",
                    "explicit": true
                }),
            ),
            (&["rollback", "m"], "rollback", json!({ "modelId": "m" })),
            (
                &["register", "m", "1", "abc"],
                "register",
                json!({
                    "modelId": "m",
                    "version": "1",
                    "checksum": "abc",
                    "modelType": "embedding",
                    "datasetVersion": "unspecified",
                    "platforms": "untested",
                    "metrics": {}
                }),
            ),
        ];
        for (words, name, args) in cases {
            assert_eq!(request(words), Ok((name, args)), "ax neural {words:?}");
        }
        let error = request(&["export", "--out", "rows.json"]).unwrap_err();
        assert!(error.contains("no MCP command"), "{error}");
    }

    #[tokio::test]
    async fn model_commands_built_by_the_cli_work_through_the_shared_dispatcher() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let db = ax_db::Database::open(&root.join("neural-test.db"))
            .await
            .unwrap();
        let metrics = r#"{"precision":0.8,"bakeoff":{"families":{"named_trigger":{"scored":1,"hits":1},"paraphrase":{"scored":1,"hits":1},"abstention":{"scored":1,"hits":1},"delivery_budget":{"scored":1,"hits":1}}}}"#;
        for (version, checksum) in [("1", "aaa"), ("2", "bbb")] {
            let words = ["register", "m", version, checksum, "--metrics", metrics];
            send(root, &db, &words).await;
        }
        // Registered metrics are claims: a model ax cannot run is never promoted.
        let (name, args) = request(&["promote", "m", "2", "--explicit"]).unwrap();
        let error = ax_neural::dispatch::handle(root, name, &args, Some(db.pool()))
            .await
            .unwrap_err();
        assert!(error.contains("cannot be run by ax"), "{error}");
        let status = send(root, &db, &["model-status", "m"]).await;
        assert_eq!(status["promotedChecksum"], Value::Null);
        let (name, args) = request(&["rollback", "m"]).unwrap();
        let error = ax_neural::dispatch::handle(root, name, &args, Some(db.pool()))
            .await
            .unwrap_err();
        assert_eq!(error, "no promoted model to roll back");
        let models = send(root, &db, &["models"]).await;
        let models = models["models"].as_array().unwrap();
        assert_eq!(models.len(), 2);
        assert!(models.iter().all(|model| model["promoted"] == false));
    }
}

#[cfg(test)]
mod busy_tests {
    use super::{explain_busy_error, wants_busy_notice, Cli};
    use clap::Parser;

    /// Parse on a roomy stack, like `ax` itself does: the command enum is large.
    fn with_command<T: Send + 'static>(
        argv: &'static [&'static str],
        check: impl FnOnce(&Option<super::Commands>) -> T + Send + 'static,
    ) -> T {
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn(move || check(&Cli::try_parse_from(argv).unwrap().command))
            .unwrap()
            .join()
            .unwrap()
    }

    #[test]
    fn locked_database_error_names_the_holder() {
        let raw =
            "database error: (code: 5) database is locked: INSERT OR IGNORE INTO schema_versions";
        let text = explain_busy_error(raw, Some(u32::MAX));
        assert!(text.contains(&format!("PID {}", u32::MAX)), "{text}");
        assert!(!text.contains("INSERT"), "{text}");
        let unknown = explain_busy_error(raw, None);
        assert!(unknown.starts_with("The index is busy"), "{unknown}");
    }

    #[test]
    fn own_pid_is_not_reported_as_the_holder() {
        let text = explain_busy_error("database is locked", Some(std::process::id()));
        assert!(!text.contains("PID"), "{text}");
    }

    #[test]
    fn other_errors_pass_through_unchanged() {
        assert_eq!(
            explain_busy_error("project not initialized - run ax init", Some(1)),
            "project not initialized - run ax init"
        );
    }

    #[test]
    fn quiet_and_helper_commands_get_no_busy_notice() {
        assert!(with_command(&["ax", "status"], wants_busy_notice));
        assert!(with_command(&["ax", "sync"], wants_busy_notice));
        assert!(!with_command(&["ax", "sync", "--quiet"], wants_busy_notice));
        assert!(!with_command(
            &["ax", "turn-hook", "end"],
            wants_busy_notice
        ));
        assert!(!with_command(&["ax"], wants_busy_notice));
    }

    #[test]
    fn bare_ax_is_the_welcome_screen_and_refreshes_nothing() {
        let (name, refreshes) = with_command(&["ax"], |cmd| {
            (
                super::cli_command_name(cmd),
                super::should_refresh_ide_files(cmd),
            )
        });
        assert_eq!(name.as_deref(), Some("welcome"));
        assert!(!refreshes);
    }
}

/// `ax artifact`: versioned documents in `.ax/artifacts/`, as `ax_artifact`.
#[derive(Subcommand, Debug, Clone)]
pub enum ArtifactCommands {
    /// Every artifact, newest first
    List {
        #[arg(long)]
        topic: Option<String>,
        #[arg(long)]
        query: Option<String>,
        #[arg(long)]
        limit: Option<u64>,
    },
    /// Artifacts about these words
    Search { query: String },
    /// One version (the newest without --version)
    Show {
        slug: String,
        #[arg(long)]
        version: Option<u32>,
    },
    /// A new artifact; the body is read from --body or stdin
    Create {
        #[arg(long)]
        title: String,
        #[arg(long, help = "plan, report, overview, spec, review, notes or document")]
        kind: Option<String>,
        #[arg(long, help = "The project note topic it belongs to")]
        topic: Option<String>,
        #[arg(long)]
        body: Option<String>,
        #[arg(long)]
        slug: Option<String>,
        #[arg(
            long = "attach",
            value_name = "FILE",
            help = "A file to attach (screenshot, HTML, data); repeat for more"
        )]
        attach: Vec<String>,
    },
    /// A new version; the body is read from --body or stdin (kept when only attachments change)
    Update {
        slug: String,
        #[arg(long)]
        body: Option<String>,
        #[arg(long, help = "What changed, in a few words")]
        note: Option<String>,
        #[arg(long)]
        title: Option<String>,
        #[arg(
            long = "attach",
            value_name = "FILE",
            help = "A file to add or replace (same name); repeat for more"
        )]
        attach: Vec<String>,
        #[arg(
            long = "remove-attachment",
            value_name = "NAME",
            help = "An attachment the new version drops"
        )]
        remove_attachment: Vec<String>,
    },
    /// One attachment of a version: its hash, size and stored path; --out copies it
    Attachment {
        slug: String,
        name: String,
        #[arg(long)]
        version: Option<u32>,
        #[arg(long, value_name = "FILE")]
        out: Option<String>,
    },
    /// Unified diff of two versions
    Diff {
        slug: String,
        #[arg(long)]
        from: Option<u32>,
        #[arg(long)]
        to: Option<u32>,
    },
    /// Write an old version as the newest
    Restore { slug: String, version: u32 },
    /// Remove an artifact with every version
    Delete { slug: String },
}

/// `ax track`: the work tracker, as `ax_track`.
#[derive(Subcommand, Debug, Clone)]
pub enum TrackCommands {
    /// One entity's snapshot with its age (pr:<repo>/<id>, wi:<project>/<id>, or pr:<id>)
    Get {
        key: String,
        #[arg(
            long,
            help = "Say it is stale when fetched longer ago than this many minutes"
        )]
        max_age_min: Option<i64>,
    },
    /// One entity's events, newest first
    History {
        key: String,
        #[arg(
            long,
            value_delimiter = ',',
            help = "Only these event types (published,vote_changed,review_request_sent,…)"
        )]
        types: Vec<String>,
        #[arg(long)]
        limit: Option<i64>,
    },
    /// The tracked entities, most recently fetched first
    List {
        #[arg(long, help = "pr or wi")]
        kind: Option<String>,
        #[arg(long, help = "PR status or work item state")]
        status: Option<String>,
        #[arg(long, help = "Only own pull requests")]
        own: bool,
        #[arg(
            long,
            help = "Open, published PRs without approval waiting at least this many office hours"
        )]
        waiting_office_hours: Option<f64>,
        #[arg(long, help = "Fetched longer ago than this many minutes")]
        older_than_min: Option<i64>,
        #[arg(long)]
        limit: Option<i64>,
    },
    /// Store a snapshot (JSON from --snapshot or stdin); an unchanged field stores nothing
    Put {
        key: String,
        #[arg(long)]
        snapshot: Option<String>,
        #[arg(long, help = "When it was fetched (RFC 3339, default now)")]
        fetched_utc: Option<String>,
    },
    /// Record an own action: review_request_sent, reminder_sent, thread_replied, comment_posted, pr_published, commit_pushed, vote_cast, work_item_updated, note
    Event {
        key: String,
        #[arg(value_name = "TYPE")]
        kind: String,
        #[arg(long)]
        channel: Option<String>,
        #[arg(long)]
        post_id: Option<String>,
        #[arg(long)]
        thread_id: Option<String>,
        #[arg(long)]
        commit: Option<String>,
        #[arg(long)]
        vote: Option<i64>,
        #[arg(long)]
        reviewer: Option<String>,
        #[arg(long)]
        url: Option<String>,
        #[arg(long)]
        note: Option<String>,
        #[arg(long, help = "When it happened (RFC 3339, default now)")]
        at: Option<String>,
    },
}

/// `ax intel`: project intelligence in `.ax/intel/`, as `ax_intel`.
#[derive(Subcommand, Debug, Clone)]
pub enum IntelCommands {
    /// Every topic with its note, artifacts and pending proposals
    Overview,
    /// One topic: note, memories, artifacts, recent turns
    Topic { topic: String },
    /// Kept turns, newest first
    Turns {
        #[arg(long)]
        query: Option<String>,
        #[arg(long)]
        limit: Option<u64>,
    },
    /// The earlier-work block a preflight with this prompt shows
    Earlier { prompt: String },
    /// Where work in this project was left: the latest sessions, the ones on this branch or on the files changed now first
    Resume {
        #[arg(long, help = "A branch other than the one checked out")]
        branch: Option<String>,
        #[arg(
            long,
            help = "The first prompt of the chat: the sessions about it first, and the feature it names"
        )]
        prompt: Option<String>,
        #[arg(
            long,
            help = "How many sessions (default 5, at most 10); with --session-id how many turns (default 6, at most 20)"
        )]
        limit: Option<u64>,
        #[arg(
            long,
            value_name = "ID",
            help = "One session (its id or the start of it): its last turns in full"
        )]
        session_id: Option<String>,
    },
    /// What each feature took: its turns, the turns the person asked for, sessions, commits and days
    Features {
        #[arg(long, help = "How many features (default 20, at most 200)")]
        limit: Option<u64>,
    },
    /// One feature in full: where it stands and what it took
    Feature {
        #[arg(help = "A branch, a pull request number or a part of a branch name")]
        name: String,
    },
    /// What every kept turn and recorded chat holds on the subject a prompt names: the sessions that worked on it
    Subject {
        #[arg(help = "The prompt (or --stdin)")]
        prompt: Option<String>,
        #[arg(long, help = "Read the prompt from stdin")]
        stdin: bool,
    },
    /// What you asked before in other chats that reads like a prompt, from every kept turn and recorded chat
    Asked {
        #[arg(help = "The prompt (or --stdin)")]
        prompt: Option<String>,
        #[arg(long, help = "Read the prompt from stdin")]
        stdin: bool,
    },
    /// What the features most like a plan took: counts, no forecast
    Estimate {
        #[arg(help = "The text of the plan (or --stdin)")]
        plan: Option<String>,
        #[arg(long, help = "Read the plan from stdin")]
        stdin: bool,
        #[arg(long, help = "How many features (default 5, at most 20)")]
        limit: Option<u64>,
    },
    /// The rebuild test: prepare a merged feature to be built again from the commit before it
    #[command(name = "rebuild-prepare")]
    RebuildPrepare {
        #[arg(help = "A branch, a pull request number or a part of a branch name")]
        name: String,
        #[arg(help = "A new folder for the rebuild")]
        dir: std::path::PathBuf,
        #[arg(long, help = "Write only task.json and README.md, no checkout per arm")]
        no_worktrees: bool,
    },
    /// The rebuild test: count what each arm took
    #[command(name = "rebuild-score")]
    RebuildScore {
        #[arg(help = "The folder ax intel rebuild-prepare made")]
        dir: std::path::PathBuf,
    },
    /// Memories ax proposes
    Proposals {
        #[arg(long, help = "pending (default), accepted, merged, dismissed or all")]
        status: Option<String>,
        #[arg(
            long,
            help = "Only proposals of this origin: model, agent or session-state"
        )]
        origin: Option<String>,
    },
    /// Durable facts from every agent's session-state folders (checkpoints, plans, notes, memories) as proposals
    ScanSessions {
        #[arg(
            long,
            help = "One vendor (claude, codex, cursor-cli, copilot-cli, cursor-ide, vscode-copilot, gemini); default all"
        )]
        vendor: Option<String>,
        #[arg(long, help = "Report what would be proposed; store nothing")]
        dry_run: bool,
        #[arg(long, help = "Read unchanged files again")]
        force: bool,
        #[arg(long, help = "Import new chat turns first (as ax history import)")]
        import_turns: bool,
    },
    /// Save a proposal as a memory (or merge it into the one it repeats)
    Accept { id: String },
    /// Dismiss a proposal
    Dismiss { id: String },
    /// Merge duplicate vault memories (only lists them without --apply)
    Dedupe {
        #[arg(long)]
        apply: bool,
    },
    /// Turn a host's own memory files into pending proposals (read only on the source)
    #[command(name = "import-host")]
    ImportHost {
        /// The host whose memory to read: vscode-copilot (the VS Code Copilot memory tool)
        #[arg(long, default_value = "vscode-copilot")]
        from: String,
        /// Read this folder instead of the VS Code memory-tool folders
        #[arg(long)]
        dir: Option<String>,
        /// Report what would be proposed without writing
        #[arg(long)]
        dry_run: bool,
    },
    /// Add durable lines to the topic notes, each with its source (ax runs this itself after a turn)
    Promote {
        /// The kept turn whose directive to add
        #[arg(long)]
        turn: Option<String>,
        #[arg(long)]
        path: Option<String>,
        #[arg(long)]
        quiet: bool,
    },
    /// Write the answer model's summaries of the newest turns (ax starts this itself)
    Summarize {
        #[arg(long)]
        path: Option<String>,
        #[arg(long)]
        quiet: bool,
        #[arg(long)]
        limit: Option<usize>,
    },
}

/// `ax notes`: the project memory (`.ax/memory/`), as `ax_project_memory`.
#[derive(Subcommand, Debug, Clone)]
pub enum NotesCommands {
    /// The index: one line per topic note
    List,
    /// One note
    Show { topic: String },
    /// What a preflight with this prompt shows
    Preflight { prompt: String },
    /// Write a note; the body is read from --body or stdin
    Set {
        topic: String,
        #[arg(long)]
        body: Option<String>,
        #[arg(long, help = "One line for the index")]
        description: Option<String>,
    },
    /// Add a dated line to a note
    Append {
        topic: String,
        line: String,
        #[arg(long)]
        description: Option<String>,
    },
    /// Remove a note
    Delete { topic: String },
}
