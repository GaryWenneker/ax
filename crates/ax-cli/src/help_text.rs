//! Detailed help text and clap color styles.

use clap::builder::styling::{AnsiColor, Effects, Style, Styles};

pub fn styles() -> Styles {
    Styles::styled()
        .header(Style::new().effects(Effects::BOLD))
        .usage(Style::new().effects(Effects::BOLD))
        .literal(AnsiColor::BrightGreen.on_default())
        .placeholder(AnsiColor::Green.on_default())
        .valid(AnsiColor::Green.on_default())
        .invalid(AnsiColor::Red.on_default().effects(Effects::BOLD))
        .error(AnsiColor::Red.on_default().effects(Effects::BOLD))
}

pub const ROOT_LONG: &str = "Structured context for AI agents — entirely on your machine.

Graph it. Remember it. Ship it. Knowledge graph (.ax/), memory vault, team policy
(.ax/policy/), and Command Center — one Rust binary, CLI + MCP.

Run `ax install` to connect ax to your agents (Cursor, Claude Code, etc.), then `ax init`
inside a project. `ax` with no arguments shows where to start.";

pub const ROOT_AFTER: &str = "Examples:
  ax init                  Initialize and index the current project
  ax explore \"auth flow\"   Natural-language explore (same as ax_explore MCP)
  ax sync --watch          Keep the index fresh while you work
  ax callers greet         Who calls this symbol?

Environment:
  AX_FORCE_COLOR=1   Force colors (overrides NO_COLOR from Cursor/CI shells)
  AX_UNICODE=1       Force Unicode glyphs (spinners, checkmarks) on Windows
  AX_ASCII=1         Force ASCII glyphs everywhere
  NO_COLOR           Disable ANSI colors; output to a pipe or file is never colored
  AX_NO_BANNER=1     Hide the logo in help, install and version output

Docs: https://getax.wenneker.io/";

pub const INSTALL_LONG: &str = "Interactive installer for AI agent MCP configs.

Detects installed agents (Cursor, Claude Code, Codex, opencode, Gemini, Kiro, etc.)
and writes ax MCP server entries pointing at the `ax` binary on PATH.

Does not index a project — run `ax init` inside a repo after install.

Examples:
  ax install               Run the interactive installer
  ax install --yes         Non-interactive (detected agents)
  ax install --yes --all   Configure every supported agent";

pub const UNINSTALL_LONG: &str =
    "Remove ax entries from agent MCP configuration files, and ax's agent
instructions from the project in the current directory.

Agent instructions (the AGENTS.md block, IDE rule files and blocks): only the
ax content nobody edited is removed, as `ax uninit` does; edited files and
your own text are kept and listed. --keep-instructions leaves all of them in
place.

Does not delete ~/.ax or project .ax/ indexes. Use `ax uninit` per project.

Examples:
  ax uninstall             Remove ax from all detected agent configs and this project's instructions
  ax uninstall --keep-instructions   Keep AGENTS.md and IDE rules as they are";

pub const INIT_LONG: &str = "Initialize ax in a project directory and build the index.

Creates .ax/ (ax.db, ax.json, ship.toml, lock file), runs a full index on first init,
installs git hooks, installs the Cursor savings hook, imports Claude and Cursor
savings logs, then offers the interactive agent installer.

--no-hooks leaves the git hooks out; keep the index fresh with `ax sync` or `ax sync --watch`.

If the project is already initialized, runs an incremental sync instead of a full re-index.
Use `ax index` or `ax index --force` when you need a full rebuild.

Refuses home directory / filesystem roots unless you pass --force on index.

`ax init --all` walks the home directory (four levels, skipping hidden and
dependency folders) and refreshes directories that already contain `.ax/ax.db`.
A git repo or other software project without that database is left untouched.
It does not ask questions. Install and upgrade run this automatically.
Set AX_SKIP_PROJECT_INIT=1 to skip. Use `ax init` in a directory to create a
new ax project.

Examples:
  ax init                  Init + index current directory
  ax init ./services/api   Init a subdirectory
  ax init --all            Refresh existing ax projects under the home directory
  ax index --force         Rebuild the index from scratch";

pub const UNINIT_LONG: &str =
    "Remove ax from a project: its agent instructions, the git sync hooks, then .ax/.

Permanently deletes everything in .ax/: the index and stored memories (ax.db),
project rules and skills (policy/), shared memories (memory/) and backups.
Lists what .ax/ holds and asks first; without a terminal it needs --yes.

Agent instructions (the AGENTS.md block, IDE rule files and blocks): only the
ax content nobody edited is removed; edited files and your own text are kept
and listed. On a terminal without --yes ax asks first. --keep-instructions
leaves all of them in place. Does not touch agent MCP configs.

Examples:
  ax uninit                Remove .ax/ from current project (asks first)
  ax uninit --yes          Remove without asking (scripts, CI)
  ax uninit --yes --keep-instructions   Keep AGENTS.md and IDE rules as they are
  ax uninit ./legacy-app   Remove from a specific path";

pub const INDEX_LONG: &str = "Rebuild the index from scratch (full scan + extract + resolve).

Use when the watcher is off, after large git operations, or when debugging extraction.
Normal workflows use `ax init` once then `ax sync` or `ax sync --watch`.

Shows a colored progress bar with spinner unless --quiet.

Options:
  --force    Clear the database before indexing
  --quiet    No progress bar or summary line
  --verbose  Reserved for extra diagnostics

Examples:
  ax index                 Re-index current project
  ax index --force         Wipe DB and rebuild
  ax index --quiet         CI-friendly silent run";

pub const SYNC_LONG: &str = "Incremental index update — only changed files since last run.

Compares file size and modification time against the index, re-parses dirty files,
removes stale entries, then resolves cross-references when anything changed.

Shows the same colored progress bar as `ax index` unless --quiet.

Examples:
  ax sync                  Update index for dirty files
  ax sync --watch          Watch filesystem until Ctrl+C
  ax sync --quiet          No progress bar or summary line";

pub const WATCH_LONG: &str = "Watch for file changes and auto-sync (alias for `ax sync --watch`).

Debounced incremental indexing. Leave running in a terminal while agents work.

Examples:
  ax watch                 Watch current project
  ax watch ./monorepo/pkg  Watch a specific root";

pub const STATUS_LONG: &str =
    "Show index statistics: node/edge/file counts, unresolved refs, last indexed time.

Examples:
  ax status                Human-readable summary
  ax status --json         Machine-readable JSON";

pub const QUERY_LONG: &str = "Full-text search over indexed symbols (FTS5).

Returns matching nodes by name and kind. For natural-language questions use `ax explore`.

Options:
  --kind <kind>    Filter by node kind (function, class, file, ...)
  --limit <n>      Max results (default from query layer)
  --meaning        Also find symbols by meaning (needs a search-by-meaning model:
                   ax model pull multilingual-e5-small --use); Dutch or English
  --json           JSON array output

Examples:
  ax query auth              Search symbols matching \"auth\"
  ax query \"where is the password checked\" --meaning
  ax query User --kind class --limit 20
  ax query handler --json";

pub const EXPLORE_LONG: &str =
    "Explore an area: summary, blast radius, callers/callees, and numbered source.

Same output shape as the ax_explore MCP tool. Optional BYO LLM offload via `ax offload`.

Examples:
  ax explore \"how does login work\"
  ax explore greet --json    Structured JSON for scripts";

pub const NODE_LONG: &str = "One symbol's details, or a file with line numbers and dependents.

Mirrors the ax_node MCP tool.

Examples:
  ax node greet              Lookup symbol by name
  ax node path/to/file.ts    File-centric view when name omitted";

pub const FILES_LONG: &str = "List indexed files and detected languages.

Examples:
  ax files                   Plain list
  ax files --json            JSON with paths and languages";

pub const CONTEXT_LONG: &str = "Build task-oriented markdown context for a coding task.

Assembles relevant symbols, subgraph, and file markers for agent prompts.

Examples:
  ax context \"add rate limiting to the API\"";

pub const CALLERS_LONG: &str = "Find symbols that call the given function/method/class.

Traversal follows call edges outward (who invokes this?).

Examples:
  ax callers authenticate
  ax callers main::handler";

pub const CALLEES_LONG: &str = "Find symbols called by the given function/method.

Traversal follows call edges inward (what does this invoke?).

Examples:
  ax callees handle_request
  ax callees App::run";

pub const IMPACT_LONG: &str = "Blast-radius subgraph for a symbol — what breaks if you change it?

Returns nodes and edges within the impact radius (same semantics as ax_impact MCP).

Examples:
  ax impact UserService
  ax impact validate_token";

pub const AFFECTED_LONG: &str =
    "Reverse impact: test files affected by changes to given source paths.

Use before/after editing to find tests that exercise changed code.

Examples:
  ax affected src/auth/login.ts
  ax affected packages/api/src/handler.rs src/db/user.rs";

pub const UNLOCK_LONG: &str = "Clear a stale .ax/ax.lock left by a crashed process.

When a live process still holds the lock, only that process is stopped, and
only when it is an ax process (SIGTERM first, SIGKILL after 5 seconds).
Other ax processes keep running.

Examples:
  ax unlock
  ax unlock ./services/worker";

pub const DAEMON_LONG: &str = "MCP background daemon control (TCP / named pipe per project).

The daemon shares one index connection for multiple MCP clients (Cursor, VS Code, …).
`restart` clears a stuck daemon and stale locks.

Subcommands:
  status    Show pid, port, socket path from .ax/daemon.json
  stop      Stop the running daemon for this project root: checks that the
            recorded pid is an ax daemon, sends SIGTERM, waits, then SIGKILL.
            A pid that now belongs to another program is left running.
  restart   Stop + start a fresh daemon (same as Command Center Reload MCP)

Examples:
  ax daemon status
  ax daemon stop
  ax daemon restart
  ax daemon ./repo status";

pub const VERSION_LONG: &str = "Print the installed ax version.

Also available as `ax -V` / `ax --version`.";

pub const UPGRADE_LONG: &str = "Self-update from GitHub Releases, getax.wenneker.io as fallback.
Non-interactive — no confirmation prompt.

Downloads the platform bundle for your OS/arch. On Windows, extracts to %LOCALAPPDATA%\\ax\\current
(matching install.ps1), updates ~/.cargo/bin/ax.exe when present, and exits immediately — a detached
`ax upgrade-apply` helper (no PowerShell needed) finishes the swap after this process exits.
Open a new terminal and run `ax version`.

The archive is checked against the release's SHA256SUMS before it is installed; a missing
or different checksum stops the upgrade. A --local archive is checked against a SHA256SUMS
in the same folder when one is there.

Examples:
  ax upgrade               Download and install latest available release (always reinstalls)
  ax upgrade v2.0.0        Install a specific tag
  ax upgrade --check       Check only
  ax upgrade --local       Install from dist/ax-<platform>.zip (after .\\scripts\\ship-local.ps1)

If you are on ax 0.1.x (cargo install), use install.ps1 / install.sh once, then `ax upgrade` works:
  irm https://getax.wenneker.io/install.ps1 | iex

Background notices after other commands are cached ~24h. Disable with AX_NO_UPDATE_CHECK=1.";

pub const TELEMETRY_LONG: &str = "Anonymous usage telemetry (opt-in/out).

Records command names and coarse buckets — never source code or paths.
Endpoint: getax.wenneker.io/v1/events (see docs/TELEMETRY.md).

Examples:
  ax telemetry status
  ax telemetry on
  ax telemetry off

Also: DO_NOT_TRACK=1 or AX_TELEMETRY=0 disables sending.";

pub const WEB_LONG: &str = "Start a local web server and open the ax graph viewer in the browser.

Serves a React dashboard at http://localhost:<port> that lets you browse nodes,
files, and edges of the current project's index without the CLI.

Options:
  --port <port>   Port to listen on (default 7070)
  --open          Open the browser automatically after starting

Examples:
  ax web                   Start the viewer on port 7070
  ax web --port 8080       Use a different port
  ax web --open            Start and immediately open in browser
  ax web ./my-project      Browse a specific project root";

#[cfg(feature = "admin")]
pub const ADMIN_LONG: &str = "Serve the ax-admin interface for a remote Ax from this program.

The same interface as the separate ax-admin program, with the same saved
connections (~/.ax-admin, or AX_ADMIN_HOME) and the same key store. It listens
on this computer only and reaches the remote Ax through its MCP address. Use it
where `ax` may run and a separate `ax-admin` program may not, such as a managed
Windows computer.

ax holds no interface files. The first start downloads them once from the
GitHub release of this version (ax-admin-ui.tar.gz), checks the download
against the SHA-256 built into this ax, and keeps it in ~/.ax-admin/ui.
AX_ADMIN_UI_DIR names an unpacked copy to serve instead, for a computer that
cannot reach GitHub; AX_ADMIN_UI_URL names another address for the same file.

Options:
  --port <port>   Loopback port for the interface (default 7080; 0 picks a free port)
  --no-open       Do not open the browser
  --allow-sleep   Let the computer sleep and lock (by default it stays awake)
  --verbose       Log ax-admin's own debug diagnostics

Examples:
  ax admin                       Start the interface and open the browser
  ax admin --port 0 --no-open    Pick a free port and print the address
  ax admin connections           List saved connections (never keys)
  ax admin version               Print the version and the interface this ax serves";

pub const DESKTOP_LONG: &str = "Open the native wgpu Command Center (egui/eframe).

Embeds the same ax-web HTTP API in-process — no browser required. Use a free
port if `ax web` already owns 7070.

Options:
  --port <port>   Embedded ax-web listen port (default 7070)
  --bind <addr>   Bind address (default 127.0.0.1)

Examples:
  ax desktop
  ax desktop --port 17070
  ax desktop ./my-project --port 17070 --bind 127.0.0.1";

#[cfg(feature = "intelligence")]
pub const INTELLIGENCE_LONG: &str =
    "AX Intelligence: an optional layer that analyses the context ax delivers.

Off by default. With no configuration it calls no model and costs nothing.
Settings live in the \"intelligence\" key of ~/.ax/config.json; a project's
ax.json may only restrict them. A credential is given by reference
(env:NAME, keychain:NAME or file:/path) and never as a value in a file.

The action is given as words. Arguments are --set key=value pairs or a JSON
object with --input. Output is readable text, or with --json the same JSON the
ax_intelligence MCP tool returns. A failed action exits with status 1.

Actions:
  status                         Level, providers, budgets, schema versions
  enable | disable               Switch it on (level 1, local only) or off
  set level --set level=2        0 deterministic, 1 local, 2 external allowed
  set offline --set offline=true No request leaves this machine
  provider list|add|remove|enable|disable
  capability list|enable|disable
  credential list | set NAME | remove --set name=NAME
  budget status|set|remove|simulate
  usage                          What was reserved and spent (ax's estimate)
  cache status|clear
  schema status|migrate|rollback
  audit                          One row per request, newest first
  context analyse                Which context blocks a task needs
  memory analyse|propose         Duplicates, contradictions, obsolete memories
  spec validate | plan validate  Checkboxes, evidence, stale plans, drift
  replay validate                Replay package and exact verification
  code analyse                   Findings from graph facts
  predict | agent match
  evaluate | benchmark           Development part | holdout part, stored
  evaluation list
  proposal list|inspect|approve|reject|request revision|rollback
  job list|run|cancel            schedule list|add|remove
  strategy list | signals | feedback
  shared discover|share|grant|revoke|unshare

Examples:
  ax intelligence status
  ax intelligence enable
  ax intelligence provider add --set name=local --set type=ollama --set enabled=true
  ax intelligence credential set work        (reads the value from standard input)
  ax intelligence budget set --set limit=10
  ax intelligence budget simulate --set inputPrice=1 --set outputPrice=4
  ax intelligence spec validate --input spec-input.json --json";

pub const OFFLOAD_LONG: &str =
    "Configure optional LLM offload for `ax explore` (BYO OpenAI-compatible API).

Stored in ~/.ax/config.json or via AX_OFFLOAD_URL / AX_OFFLOAD_KEY env vars.

Subcommands:
  status          Show current endpoint and key env name
  set-endpoint    Save base URL (must end with /v1)
  clear           Remove offload config

Examples:
  ax offload status
  ax offload set-endpoint https://api.openai.com/v1 --key-env OPENAI_API_KEY
  ax offload clear";

pub const CURSOR_LONG: &str =
    "Save and restore Cursor IDE auth sessions for fast subscription switching.

Snapshots cursorAuth/* keys from state.vscdb plus auth.json into ~/.ax/cursor-auth/.
Close Cursor before `use`, then restart Cursor after applying a profile.

Examples:
  ax cursor auth status
  ax cursor auth save enterprise --label \"Work\"
  ax cursor auth save personal --from-auth-json --email you@gmail.com --membership pro_plus
  ax cursor auth list
  ax cursor auth use personal
  ax cursor auth use enterprise --force";

pub const SAVINGS_LONG: &str = "Show estimated context-token savings from ax MCP graph queries.

Formula: (unique files × avg file tokens) − graph response tokens. Each ax_explore / graph
MCP call logs response size and a counterfactual file-read estimate in ~/.ax/usage.db.

Period filters:
  week            Last 7 days
  month_to_date   From the 1st of the current month (default)
  month           Last 30 days
  year            From January 1 of the current year
  custom          Requires --from YYYY-MM-DD (optional --to)

Examples:
  ax savings
  ax savings --period week --json
  ax savings import --all
  ax savings import --claude --cursor
  ax savings tag-session --session-id <uuid> --model composer-2.5-fast
  ax savings hook install";

pub const EXPORT_OKF_LONG: &str =
    "Export an Open Knowledge Format (OKF) Markdown bundle from the indexed graph.

Writes one YAML-frontmatter Markdown page per concept (functions, types, …) with
Calls / Called by links — a git-diffable OKF projection of `.ax/ax.db`.

Configure the relative output path in ax.json under `okf` (default: `.ax/knowledge`).
Optional `okf.azdoWiki` publishes the bundle to an Azure DevOps Wiki (or any git wiki)
when you pass `--publish-wiki` (requires network credentials via git; no secrets in ax).

Examples:
  ax export okf
  ax export okf --out knowledge
  ax export okf --check --ci
  ax export okf --publish-wiki --dry-run
  ax export concepts          # alias for ax export okf";

pub const DOCS_CATALOG_LONG: &str = "Sync an optional git wiki + workspace documentation into ax.db.

Pulls the wiki set in docsCatalog.wiki_remote (git clone/pull; skipped when unset),
scans .docs/, agent skills, and script READMEs, writes .ax/memory/documentation-catalog.jsonl, imports into ax.db,
and runs ax sync. Same engine powers the Command Center Memory page.

Configure ax.json under docsCatalog: name, wiki_remote, wiki_local, wiki_apps_subdir,
wiki_root_url, wiki_integrations_dir, wiki_products_page, wiki_products_skip, skill,
jsonl_path, docs_root, skills_root, scripts_root. All keys are optional.

Examples:
  ax docs-catalog sync
  ax docs-catalog sync --skip-wiki-pull
  ax docs-catalog sync --dry-run
  ax docs-catalog sync --json";

pub const GLOBAL_LONG: &str = "Aggregate project indexes into ~/.ax/global.db.

Copies nodes, files, and edges from this project's .ax/ax.db. Duplicate
file hashes across projects become shared_knowledge and cross_project_refs.

Override the database path with AX_GLOBAL_DB.

Examples:
  ax global init
  ax global sync
  ax global status";

pub const PRICING_LONG: &str = "Sync and inspect daily model prices from OpenRouter.

Snapshots land in ~/.ax/usage.db and drive Savings cost estimates and the Command Center
Prices page. ax web / MCP auto-sync once per calendar day; use this command to force or inspect.

OpenRouter needs no API key. Optional overrides: ~/.ax/pricing.toml (wins over synced rates).

Examples:
  ax pricing sync
  ax pricing sync --force
  ax pricing status
  ax pricing list
  ax pricing list --json
  ax pricing history claude-sonnet --days 30";

pub const MCP_LONG: &str =
    "Audit MCP quality by correlating Cursor transcripts with .ax/mcp-verbose.log.

Scores preflight/enrichment/policy-tool usage and estimates token waste when agents
fall back to Read/Grep instead of ax graph tools. Same engine powers the Command Center
Quality slide-out (status-bar Q chip). Verbose MCP logs are always written.

Exit code 2 when critical findings are present (CI-friendly).

Examples:
  ax mcp audit
  ax mcp audit --window-minutes 60
  ax mcp audit --session <uuid>
  ax mcp audit --session path/to/transcript.jsonl --json";

pub const LEARNED_MEMORY_LONG: &str =
    "Learned memory: knowledge derived from this project's confirmed memories and
approved spec and plan revisions, with the exact revision of every source, in a
separate store under ~/.ax/learned-memory/. Advisory only: the sources stay
authoritative, and deleting, disabling or superseding a source invalidates what
was derived from it. Nothing leaves the machine.

Off by default. Enable it on the machine in ~/.ax/config.json:
  \"memoryProviders\": {\"enabled\": true, \"providers\": {\"learned\": true}}
A project's ax.json may only switch it off. While off, only `status` and
`hardware` work; the other subcommands fail with `prohibited` (exit 8).

Reflection datasets: `dataset` lists, builds, validates and shows question and
answer datasets generated from the knowledge records with local templates (no
model). Every item cites verified evidence; datasets never leave the machine.
`dataset list`, `dataset show` and `dataset validate` only read. `dataset build`
writes a new dataset (and revokes datasets whose evidence changed); preview it
with `--dry-run`, which writes no dataset. Over MCP the same operations are the
`ax_learned_memory` actions dataset_list, dataset_show, dataset_validate and
dataset_build (admin remotely; dryRun: true previews).

Training is optional and off by default. It needs learned memory, plus
\"learnedMemory\": {\"training\": {\"enabled\": true, \"trainer\": {\"command\": [...]}}}
and a base model listed in the machine config; ax runs that external trainer
without a shell and never downloads a model. `hardware` reports this machine and
why training is off. `train` runs one job to a draft adapter that nothing
activates (`--dry-run` checks everything and prints the trainer request without
starting it); `train status` and `train cancel` follow a job.
`--allow-unsupported-hardware` is a local operator override only. `evaluate`
scores a dataset's held-out items with the retrieval baseline and records the
feasibility gate, which stays not_measured until a learned model is measured;
`feasibility` shows it.

Examples:
  ax learned-memory status --json
  ax learned-memory consolidate --dry-run
  ax learned-memory consolidate
  ax learned-memory show knw_0123456789abcdef
  ax learned-memory conflicts --state open
  ax learned-memory conflicts resolve <conflict_id> --resolution \"kept the newer decision\"
  ax learned-memory dataset list --json
  ax learned-memory dataset build --dry-run
  ax learned-memory dataset build --seed 7
  ax learned-memory dataset validate <dataset_version>
  ax learned-memory dataset show <dataset_version> --items 20
  ax learned-memory hardware
  ax learned-memory train --dry-run --param rank=8
  ax learned-memory train --dataset <dataset_version> --seed 1
  ax learned-memory train status <job_id> --json
  ax learned-memory train cancel <job_id>
  ax learned-memory evaluate --dataset <dataset_version>
  ax learned-memory feasibility --json

Docs: docs/LEARNED_MEMORY.md";

pub const STATUSLINE_LONG: &str = "Claude Code's status line command. Claude Code pipes a JSON object on stdin \
after each response; when the plan has limits it holds rate_limits.<window>.used_percentage and resets_at. \
`ax statusline` stores them in ~/.ax/usage.db (when a value changes, at least hourly) and prints \
model · context · week (and 5h when sent). A status line you already had runs first; its output stays.

`ax install`, `ax init` and `ax upgrade` set it in ~/.claude/settings.json. Turn it off with \
`ax statusline uninstall` (your own command comes back), `--no-statusline` or AX_NO_STATUSLINE=1.

History: `ax costs limits --range 30d`, or ax_cost with action=limits.";

#[cfg(test)]
mod tests {
    use super::ROOT_AFTER;

    #[test]
    fn root_help_links_the_live_docs_site() {
        assert!(ROOT_AFTER.ends_with("Docs: https://getax.wenneker.io/"));
    }
}
