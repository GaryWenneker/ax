![AX — Agent Xpansion. The context layer for AI agents.](docs/images/readme-header.webp)

# ax

## Your context. Your rules. Your control.

Local-first code intelligence, persistent memory, MCP integration and policy-driven development. One native binary.

[![Latest release](https://img.shields.io/github/v/release/GaryWenneker/ax?label=ax)](https://github.com/GaryWenneker/ax/releases/latest)
[![Docs](https://img.shields.io/badge/docs-getax.wenneker.io-blue)](https://getax.wenneker.io)
[![Dependency Lifecycle Monitor](https://github.com/GaryWenneker/ax/actions/workflows/dependency-monitor.yml/badge.svg?branch=main)](https://github.com/GaryWenneker/ax/actions/workflows/dependency-monitor.yml)

Open source, MIT, native Rust. No cloud index and no API keys. The source stays on your machine unless you explicitly publish Command Center or enroll a project in replication.

| Layer | What it does |
|---|---|
| **Knowledge graph** | Tree-sitter parsing into a SQLite index of symbols, calls, imports, and routes |
| **Memory** | Working notes, named long-term memories, and a permanent archive bound to the code graph. [Memory](#memory) |
| **Policy engine** | IDE-agnostic rules and skills in `.agents/`, matched and injected each turn; agent definitions in `.agents/agents/`, written to `.claude/agents/` for Claude Code (`ax policy agents`, MCP `ax_agents`) |
| **Minimal init** | `ax init` installs only what ax needs: you choose MCP or CLI only (`--mode mcp\|cli`), the IDEs on this computer are found and connected. Rules and skills, stacks, the savings hook and the Claude Code status line are extras, off unless chosen (`--with policy,stacks,savings,statusline`) ([`ax init`](https://getax.wenneker.io/reference/cli/#ax-init-path)) |
| **Optional skills and rules** | Bundled skills and rules are opt-in: a new project starts clean. Pick a profile (clean, recommended, full) or items one by one in `ax init --with policy`, `ax configure`, `ax skills` / `ax rules`, ax-admin or MCP `ax_seeding`; switching off never deletes your own changes ([guide](https://getax.wenneker.io/guides/skills-and-rules/)) |
| **AX Admin** | The visual interface: policy, specs, agents and orchestration, code search and architecture, memory, history, call log, usage and settings, for any Ax through its remote MCP endpoint. [AX Admin](#ax-admin) |
| **CLI-only mode** | Same preflight/session/durable/turn engines without MCP, plugins, hooks, or daemons (`ax install --mode cli-only`) |

Agents query structure through MCP (`ax_explore`, `ax_preflight`, and the rest) or the matching CLI commands. The documentation describes the current source. Published binaries follow the [latest release](https://github.com/GaryWenneker/ax/releases/latest). [Build it yourself](https://getax.wenneker.io/guides/headless-ax/#build-it-yourself) when you need source that is newer than that release.

Full introduction: [getax.wenneker.io](https://getax.wenneker.io/getting-started/introduction/).

## AX Admin

AX Admin is the visual interface of ax. Start it with `ax admin` from headless ax, or install the separate `ax-admin` program. It connects to any Ax, also on another machine, through its remote MCP endpoint, and every page of it has its own page in the [documentation](https://getax.wenneker.io/guides/remote-admin/), with pictures of each part.

![AX Admin Overview: one card per pillar with live numbers](site/public/screenshots/ax-admin-page-overview.png)

| Group | Pages |
|---|---|
| Overview | [Overview](https://getax.wenneker.io/admin/overview/): the health of every pillar, and a question to the memory straight from it |
| Policy | [Rules](https://getax.wenneker.io/admin/shared-rules/), [Skills](https://getax.wenneker.io/admin/shared-skills/), [Agents](https://getax.wenneker.io/admin/shared-agents/), [Specs & plans](https://getax.wenneker.io/admin/policy-specs/), [Capture](https://getax.wenneker.io/admin/shared-capture/) |
| Orchestration | [Overview](https://getax.wenneker.io/admin/agent-overview/), [Schedules](https://getax.wenneker.io/admin/agent-schedules/), [Workflows](https://getax.wenneker.io/admin/agent-workflows/), [Runs](https://getax.wenneker.io/admin/agent-runs/), [Events](https://getax.wenneker.io/admin/agent-events/), [Workers](https://getax.wenneker.io/admin/agent-workers/), [Vendors](https://getax.wenneker.io/admin/agent-vendors/), [Budgets](https://getax.wenneker.io/admin/agent-budgets/), [Audit trail](https://getax.wenneker.io/admin/agent-audit/) (with the optional agent orchestration module on) |
| Code | [Search](https://getax.wenneker.io/admin/code-search/), [Symbol](https://getax.wenneker.io/admin/code-symbol/), [Explore](https://getax.wenneker.io/admin/code-explore/), [Architecture](https://getax.wenneker.io/admin/code-architecture/), [Files](https://getax.wenneker.io/admin/code-files/) |
| Reference | [Vault](https://getax.wenneker.io/admin/memory-vault/), [History](https://getax.wenneker.io/admin/memory-history/), [Project memory](https://getax.wenneker.io/admin/memory-notes/), [Project intelligence](https://getax.wenneker.io/admin/memory-intel/), [Artifacts](https://getax.wenneker.io/admin/memory-artifacts/), [Sessions](https://getax.wenneker.io/admin/memory-sessions/) |
| Activity | [Call log](https://getax.wenneker.io/admin/activity-logs/), [Preflight quality](https://getax.wenneker.io/admin/activity-preflight/), [Stats](https://getax.wenneker.io/admin/activity-stats/), [Usage](https://getax.wenneker.io/admin/activity-usage/) |
| System | [Index & sync](https://getax.wenneker.io/admin/system-operations/), [Offline & recovery](https://getax.wenneker.io/admin/system-offline/), [Settings](https://getax.wenneker.io/admin/system-settings/), [Environments](https://getax.wenneker.io/admin/system-environments/), [Tools](https://getax.wenneker.io/admin/tools/) |

**Conflicts** between rules, skills and agents open as a GitHub-style diff: take lines or whole hunks from either side, keep the merged text in the files you choose, move the others to the trash, or settle several at once.

![AX Admin conflict view: the skill deploy side by side with a bar per hunk](site/public/screenshots/ax-admin-conflict-split.png)

**History** answers "what did I do when?": a question in your own words, a period, and the chats, commits and memories that match, with a written answer above them.

![AX Admin History: a question answered from the chats, commits and memories of that period](site/public/screenshots/ax-admin-detail-history-answer.png)

**Call log** shows every MCP call with what was sent and what ax answered, secrets masked, and the tokens it saved.

![AX Admin Call log: one call open with the request and the answer](site/public/screenshots/ax-admin-detail-call-exchange.png)

**Usage** puts Claude's plan limits next to what ax counted, with the savings per tool and the budget.

![AX Admin Usage: plan limits, savings and cost](site/public/screenshots/ax-admin-page-activity-usage.png)

**Environments** lists every ax on this computer: start, stop, restart, and switch AX Admin to it.

![AX Admin Environments: every ax on this computer](site/public/screenshots/ax-admin-page-system-environments.png)

## Quick start

Ax is two programs, each with its own installer: headless `ax` (the CLI and the MCP server) and `ax-admin` (the visual interface). The full ax with the built-in Command Center is no longer released.

```bash
# Headless ax: Linux, macOS, WSL2, sandboxes and containers
curl -fsSL https://getax.wenneker.io/install-slim.sh | sh

# ax-admin: macOS and Linux
curl -fsSL https://getax.wenneker.io/install-admin.sh | sh

# Or with Homebrew on macOS and Linux
brew install garywenneker/ax/ax garywenneker/ax/ax-admin
```

```powershell
# Headless ax on Windows
irm https://getax.wenneker.io/install-slim.ps1 | iex

# ax-admin on Windows
irm https://getax.wenneker.io/install-admin.ps1 | iex

# Or with Chocolatey (each version after Chocolatey's moderation)
choco install ax-agent ax-admin -y
```

WSL2 uses the Linux command inside WSL. Each installer checks the download against the release's `SHA256SUMS`; run it again to upgrade.

```bash
ax install                 # wire MCP into detected agents
# ax install --mode cli-only   # instruction surfaces for all IDEs, no MCP/hooks
cd your-project && ax init # required in each directory where you want to use ax
```

After `ax install`, run `ax init` in each directory where you want to use ax. `ax init --all` only refreshes directories that already contain `.ax/ax.db`. It does not set up a new directory. Every release ships headless ax and `ax-admin` for Windows, macOS and Linux, each on x64 and arm64 (`ax-slim-…` and `ax-admin-…` archives on [GitHub Releases](https://github.com/GaryWenneker/ax/releases/latest)).

Claude Code, Codex and Gemini CLI can also add ax with their own plugin command. The package holds no program: its setup step installs the release above and runs `ax install` for that agent, after asking.

```bash
# Claude Code, then /ax:setup
claude plugin marketplace add GaryWenneker/ax --sparse .claude-plugin packaging/claude-code-plugin
claude plugin install ax@getax

# Codex, then ask it to set up ax
codex plugin marketplace add GaryWenneker/ax --sparse .agents/plugins --sparse packaging/codex-plugin
codex plugin add ax@getax

# Gemini CLI, then /ax:setup
gemini extensions install https://github.com/GaryWenneker/ax
```

On GitHub, this repository is an action that gates a pull request: it runs `ax ship --ci` against the base branch and the tests the change impacts. See [Affected tests in CI](https://getax.wenneker.io/guides/affected-tests/#github-action).

```yaml
- uses: actions/checkout@v4
- uses: GaryWenneker/ax@main
```

Next: [Quickstart](https://getax.wenneker.io/getting-started/quickstart/) · [Installation](https://getax.wenneker.io/getting-started/installation/) · [Your first graph](https://getax.wenneker.io/getting-started/your-first-graph/).

### In the terminal

`ax explore` answers a question about the code with the symbols that matter and the path between them; agents get the same through MCP `ax_explore`.

![ax explore in a terminal](site/public/screenshots/cli-explore.png)

`ax history` says what was done in a period, from the chats, commits and memories of the project.

![ax history for a period in a terminal](site/public/screenshots/cli-history-period.png)

Chats that ran outside any ax project can go to one default project instead of waiting under Unassigned (`ax history default-project <folder>`, MCP `ax_history action=default_project`); `ax history coverage` (MCP `action=coverage`, and `ax doctor`) shows per agent how many chats reached History and how many wait.

`ax status` shows the index and whether it is up to date.

![ax status in a terminal](site/public/screenshots/cli-status.png)

## Documentation

The site is the product guide. This README follows that map.

### Getting started

- [Introduction](https://getax.wenneker.io/getting-started/introduction/)
- [Quickstart](https://getax.wenneker.io/getting-started/quickstart/)
- [Installation](https://getax.wenneker.io/getting-started/installation/)
- [Configuration](https://getax.wenneker.io/getting-started/configuration/)
- [Your first graph](https://getax.wenneker.io/getting-started/your-first-graph/)
- [Next steps](https://getax.wenneker.io/getting-started/next-steps/)

### Core concepts

- [How it works](https://getax.wenneker.io/core-concepts/how-it-works/)
- [The knowledge graph](https://getax.wenneker.io/core-concepts/knowledge-graph/)
- [Resolution and frameworks](https://getax.wenneker.io/core-concepts/resolution/)

### Guides

- [Indexing a project](https://getax.wenneker.io/guides/indexing/)
- [Workspaces (monorepo)](https://getax.wenneker.io/guides/workspaces/)
- [Extractor plugins](https://getax.wenneker.io/guides/plugins/)
- [LSP enrichment](https://getax.wenneker.io/guides/lsp/)
- [Architecture insights](https://getax.wenneker.io/guides/architecture-insights/)
- [Open Knowledge Format](https://getax.wenneker.io/guides/okf/)
- [Policy engine](https://getax.wenneker.io/guides/policy-engine/)
- [Remote policy share](https://getax.wenneker.io/guides/policy-sharing/)
- [Framework routes](https://getax.wenneker.io/guides/framework-routes/)
- [Affected tests in CI](https://getax.wenneker.io/guides/affected-tests/)
- [Dependency lifecycle security](https://getax.wenneker.io/guides/dependency-lifecycle/)
- [Command Center](https://getax.wenneker.io/guides/command-center/) (full ax, not released)
- [Command Center walkthrough](https://getax.wenneker.io/guides/command-center-walkthrough/) (full ax, not released)
- [Desktop client](https://getax.wenneker.io/guides/desktop-client/) (full ax, not released)
- [Share Command Center](https://getax.wenneker.io/guides/share/) (full ax, not released)
- [MCP Logging and Quality](https://getax.wenneker.io/guides/mcp-quality/)
- [Memory vault](https://getax.wenneker.io/guides/memory/)
- [Obsidian vault](https://getax.wenneker.io/guides/obsidian-vault/) (full ax, not released)
- [Token savings](https://getax.wenneker.io/guides/token-savings/)
- [Smart Output](https://getax.wenneker.io/guides/smart-output/)
- [Standalone server and replicas](https://getax.wenneker.io/guides/standalone-ax/) — `ax server`: a Primary and its Replicas, also in headless ax
- [Headless ax](https://getax.wenneker.io/guides/headless-ax/) — a smaller CLI + MCP binary for Linux, macOS, Windows, WSL2, sandboxes and containers (`slim/`)
- [Deployment Center](https://getax.wenneker.io/deploy/) — every way to run ax (Docker, Podman, Kubernetes, Helm, VMs, NAS, Azure, AWS, Google Cloud and more) with its compatibility status, templates in [`deploy/`](deploy/README.md) and a configurator
- [Remote MCP and OAuth](https://getax.wenneker.io/guides/remote-mcp/)
- [AX Admin](https://getax.wenneker.io/guides/remote-admin/), with [a page per screen](#ax-admin) — a standalone interface that manages any Ax, also headless ax, through its remote MCP address; with agent orchestration on, its Orchestration group shows an overview of what can run, the runs (with their output as it comes), schedules that say why they do not fire, workflows, events, budgets and the audit trail; edits never overwrite a newer version without asking, and it works at phone and tablet widths, and Policy > Agents shows each agent's definition, runs, schedules and versions on one page
- [Expose Command Center with Cloudflare](https://getax.wenneker.io/guides/cloudflare/) (full ax, not released)
- [Agent budget](https://getax.wenneker.io/guides/budget/)
- [Pi integration](https://getax.wenneker.io/guides/pi/)

### Reference

- [MCP server](https://getax.wenneker.io/reference/mcp-server/)
- [Integrations](https://getax.wenneker.io/reference/integrations/)
- [CLI](https://getax.wenneker.io/reference/cli/)
- [Command Center HTTP API](https://getax.wenneker.io/reference/web-api/)
- [Rust API](https://getax.wenneker.io/reference/api/)
- [Languages](https://getax.wenneker.io/reference/languages/)
- [Troubleshooting](https://getax.wenneker.io/troubleshooting/)

## Memory

A name fetches the exact memory. The raw episode stays. Recall is bound to the code graph (FTS + hash vectors, anchors, as-of). It stays in local SQLite. MCP and the CLI do the same thing.

```mermaid
flowchart TD
  prompt[Agent prompt] --> cues[Exact cue lookup]
  cues --> hot[T0 working notes and T2 semantic vault]
  hot --> inject[Preflight inject cap]
  cues --> miss[Miss or explicit deep recall]
  miss --> ann[T3 engram archive plus FTS]
  ann --> spread[One hop over links, files, and symbols]
  spread --> body[Load body by id]
  sync[Session remember git turns graph diffs logs] --> engrams[Append-only T3 engrams]
  replay[Idle consolidation] --> vault[T2 memories linked to engram ids]
  engrams --> replay
```

```mermaid
flowchart LR
  subgraph write [Write]
    session[ax session]
    remember[ax remember with trigger]
    git[git capture]
    turns[turn end]
    graph[graph diff on sync]
    logs[selected activity]
  end
  db[(ax.db)]
  session --> db
  remember --> db
  git --> db
  turns --> db
  graph --> db
  logs --> db
  db --> cue[Cue lookup]
  cue --> preflight[Capped preflight]
  cue --> archive[Archive recall]
```

```mermaid
flowchart LR
  mcp[ax_remember ax_recall ax_history ax_session ax_preflight]
  cli[ax remember ax recall ax history ax session ax preflight]
  mcp --> memory[ax-memory]
  cli --> memory
  memory --> db[(ax.db)]
```

```mermaid
flowchart LR
  hot[Hot turn younger than 90 days]
  archive[T3 archive same id embedding and cues]
  backup[JSONL crash copy]
  hot --> archive
  hot --> backup
  archive --> fetch[Fetch by cue or by id]
```

Working notes stay in `ax session` (MCP: `ax_session`). They do not enter the vault. A durable decision is `ax remember --trigger NAME` (MCP: `triggers`). Fetch that name with `ax recall --cue` before exploring. An unknown name returns nothing. Free text is the fallback.

Recent turns stay hot for 90 days, then move to the archive with the same id. Git commits, folder documents, graph diffs, and selected activity are written straight into that archive. Preflight injects at most three long-term titles and stops at 6000 characters. It never injects the archive. Old graph changes, logs, and turns are `ax recall --depth archive` and `ax history --depth archive`. That search takes one hop over a link, a shared file, or a shared symbol. Snapshot search is `ax recall --depth backup` (MCP: `depth=backup`) over `.ax/backups/memory/` and is never injected. An open file raises a long-term memory that names that file or a symbol in it.

Sync and the file watcher write a `changed <path>` memory only for paths the index keeps; a batch of more than 20 files becomes one summary memory. `ax memory prune-file-changes` reports older ones for build output, dependencies, worktrees, and gitignored paths, and `--apply` removes them.

A turn or a commit that states a decision becomes a candidate. Confirm it with `ax remember --confirm` (MCP: `action=confirm`). The old episode stays. A near-duplicate is linked, not deleted. Embeddings stay local. Memory rows use one model, `hash-v1`, and two models are never mixed on that column. Sync rewrites rows after a model change. Neural (`ax neural`, MCP `ax_neural_*`) is required. `ax.json` cannot turn it off, and it does not download a model. Context ranking, prediction, and graph suggestions run in process and do not call a language model.

The long guide is [Memory](https://getax.wenneker.io/guides/memory/).

## What the site covers

The [docs](https://getax.wenneker.io/) follow the same product. These are the parts worth knowing before you read a single page:

- **Context.** A tree-sitter graph of symbols, calls, imports, and routes, queried through MCP instead of searching the tree. [How it works](https://getax.wenneker.io/core-concepts/how-it-works/), [architecture insights](https://getax.wenneker.io/guides/architecture-insights/), and [affected tests](https://getax.wenneker.io/guides/affected-tests/).
- **Rules.** IDE-agnostic rules and skills in `.agents/`, injected each turn. Share them over git or OneDrive. [Policy engine](https://getax.wenneker.io/guides/policy-engine/), [remote policy share](https://getax.wenneker.io/guides/policy-sharing/).
- **Memory.** Named cues, a capped preflight, and a permanent archive of turns, git captures, folder docs, graph diffs, and logs. [Memory](https://getax.wenneker.io/guides/memory/). The same notes open in Obsidian over WebDAV, with no note files on disk. [Obsidian vault](https://getax.wenneker.io/guides/obsidian-vault/).
- **AX Admin.** The visual interface for policy, specs, agents, code, memory, history, the call log, usage and settings, for a local or a remote Ax. Every page is documented with pictures. [AX Admin](https://getax.wenneker.io/guides/remote-admin/).
- **Reach.** Authenticated remote MCP for another IDE or ChatGPT, a primary and replicas across machines, a LAN share, or a Cloudflare tunnel onto the local server. [Remote MCP](https://getax.wenneker.io/guides/remote-mcp/), [replicas](https://getax.wenneker.io/guides/standalone-ax/), [Cloudflare](https://getax.wenneker.io/guides/cloudflare/).
- **Cost.** Compact replies, a project token budget for optional context, and a local monthly agent budget that quotes usage without blocking the provider. The Savings page counts MCP graph calls and the CLI commands that share those tools (`ax explore`, `ax query`, `ax node`, and the other twins). [Smart Output](https://getax.wenneker.io/guides/smart-output/), [token savings](https://getax.wenneker.io/guides/token-savings/), [agent budget](https://getax.wenneker.io/guides/budget/).

## What you get locally

Each indexed project gets a `.ax/` directory: `ax.db` (graph, FTS5, policy), `ax.json`, and `ship.toml`. Team rules and skills live in `.agents/` and reach the agent through MCP, not by reading those files on disk.

Specifications are rows in that same project database, and `ax spec <id>` prints the stored body.

In AX Admin, **Specs & plans** lists every specification with its plans as rows under it ([page](https://getax.wenneker.io/admin/policy-specs/)). The Command Center of the full ax, which is no longer released, opens it as a workspace with three panes:

- **Explorer:** specifications, with their plans nested under them.
- **Document:** the open document's approved text and editor.
- **Context & evidence:** the sessions bound to the document.

Selecting a specification shows its plans. Documents with no stored parent wait under Needs review; no parent is guessed for them.

| Command | What it does |
|---|---|
| `ax spec-create` | Stores a specification together with its first plan. |
| `ax spec-plan` | Adds another plan under an existing specification. |
| `ax spec-import` | Stores a specification that has no plan yet. |
| `ax spec-classify` | Records an owner decision that documents are specifications or plans; older decisions stay as history. |
| `ax offline status/list/inspect/validate/sync/retry/doctor/conflicts/resolve/prune/clients/config` | The offline event spool agents write to when MCP and the CLI are unreachable: inspect and filter it, import or upload it, decide conflicts, see what uploading clients last reported, and change its settings. ax-admin shows the same on its Offline & recovery page. Guide: [Offline memory](https://getax.wenneker.io/guides/offline-memory/). |
| `ax settings get`, `ax settings set KEY=VALUE` | Project settings and the optional modules; `ax settings set orchestration.enabled=true` switches agent orchestration on (it is off by default). `ax settings set chat.emoji=off` turns emoji in agent answers off (default `moments`: one emoji per answer, only at fixed moments). |
| `ax agent create/list/show/update/…` | Agent definitions, stored as policy agents in `.agents/agents/<id>.md`: revisions, parents and overrides, YAML import and export. `ax agent migrate [--dry-run|--rollback]` moves agents from an older build's tables into policy. `ax agent preview` shows an agent or a draft (a definition or a policy agent `.md` file) as it would run (context, enforced controls, cost bound, readiness, and the unenforced controls a run would be refused on unless accepted). A run's context holds only what the agent names plus the always-apply rules (a CRITICAL rule only when matching is on or it always applies): `context.matching` is off by default for every agent, existing ones included, so set `matching: true` to have the task text pull in rules and memories again; `ax agent validate` makes the checks of a save; `ax agent context-options` lists what an agent can select; `ax agent restore --based-on` refuses a stale restore; `ax vendor readiness` shows per vendor whether it is installed and runnable here (authentication is not checked). `ax agent install <template>` adds one of 16 templates, disabled, with no permissions; its vendor is the machine's `orchestration.defaultRuntime` when set. |
| `ax agent sync` | Writes vendor agent files (Claude Code today) through policy export, the one writer of `.claude/agents`; never overwrites a file ax does not own and never follows a symlink. `ax agent export --vendor claude` lists every property the file cannot hold, `memorySelectors: not representable` among them. |
| `ax agent run`, `ax run …` | Starts an agent under enforced limits; lists runs, logs, cancel, retry, budget, kill switch. `ax run list` filters on the server (`--state`, `--trigger`, `--vendor`, `--from`, `--to`, `--query`) and pages with `--cursor`; `ax run show` gives the run's revision, trigger, blocking reason and snapshot; `ax run logs --after-seq --limit` pages the output. `ax run budget` sets scoped limits (project, agent, schedule, workflow, vendor, installation) per UTC day, ISO week or calendar month, stored in the budget settings; spend is kept in a ledger with one row per attempt, and each limit shows its kind (`hard` or `estimate`), used and remaining; limits that cannot be read make every run wait for approval. `ax run prune` keeps logs and output 90 days and finished run rows 365 days by default; the audit trail is never pruned automatically. A run itself may read, stop and emit events, nothing an operator decides. Grants on the agent (`grants: {network: unenforced-accepted}`) let scheduled runs proceed; only an operator adds them. A run's context comes from the preflight engine and is sealed in a manifest (`ax run snapshot`, remote `runSnapshot`); credentials are redacted before anything is stored, so no answer or export carries one; `ax run replay` reproduces the context, not the output. A Claude Code run stores its answer text, reported cost, turns and session id from Claude Code's JSON result; the raw output stays in the logs. |
| `ax schedule …`, `ax event …` | Cron, interval, once, startup, manual and event schedules; new and duplicated ones start paused. `show` and `upcoming` say each schedule in words with its times in UTC and on its own clock, and `show` gives the last fire attempt with its reason. Event triggers listen for the eight types ax records (runs, specs, plans, memory, Git commits) or `custom.<name>` from `ax event emit`, with filters, trailing debounce, cooldown, a runs-per-hour limit (12 by default), a maximum depth and a maximum age; an event caused by an agent's own run (its result, a commit with an `Ax-Run` trailer or from its worktree, a spec, plan or memory write through ax) does not start that agent again unless `allowSelf` is set. There is no webhook source. With orchestration on, the service runs inside `ax mcp remote serve` / `ax server run`; `ax schedule serve` is its diagnostic foreground mode. |
| `ax workflow …` | Several agents in a validated graph with approval and wait nodes, declared inputs (`ax workflow run <id> --inputs '{…}'`), schema-checked agent outputs, mappings and guards. `ax workflow validate` lists every problem on its node; `show`, `history` and `restore` read and restore revisions; `reject` and `retry` act on a node; `templates` and `template install` add a built-in workflow, such as the Website Maintainer reference workflow (inspect, update, validate, approve, deploy) with its paused schedules. `ax workflow delete <id>` is refused while a run of it is active or a schedule starts it. Schedule and workflow saves take `--create` (refuse a taken id) or `--based-on <version>` (refuse when another version is stored). |
| `ax audit [--limit N] [--json]` | The orchestration audit trail, newest first: who changed, started or stopped what. |
| `ax vendor …`, `ax worker status`, `ax worker health` | `ax worker health` (MCP `health`) says whether runs can execute here, from the service lease, component heartbeats, runtimes, database and run counts. The vendor capability matrix (a cell claims support only with a documentation URL or a recorded run as its source; Claude Code's tool restriction is labelled `claimed, not verified`), the agent CLIs found on this machine (through the installer catalog, with a version only where the CLI documents its version command), and what the local worker can run. |
| `ax admin`, `ax admin connections`, `ax admin prepare` | The ax-admin interface served by headless ax itself, with the same saved connections and key store as the separate `ax-admin`. ax downloads the pages of the interface once, on the first start, and serves them only when their SHA-256 is the one fixed in that `ax` (`AX_ADMIN_UI_DIR` serves an unpacked copy instead). For a computer that may run `ax` and refuses a second program, such as a managed Windows computer. When a newer release is out, a bar at the top says so and **Update ax and AX Admin** updates both on this computer and restarts them ([Updating](https://getax.wenneker.io/guides/remote-admin/#updating)). Guide: [ax admin in headless ax](https://getax.wenneker.io/guides/remote-admin/#ax-admin-in-headless-ax). |
| `ax mcp remote init` | Writes a remote MCP configuration for a project, with the built-in sign-in and an API key it prints once; then `ax mcp remote serve --config …` starts the server ax-admin connects to. |
| `ax session start/end/resume`, `ax sessions list/get` | Every session is registered when it starts and stays listed after it ends, with its status, turns in order and memories; `list` filters by status, agent, source, spec, plan and date. |
| `ax sessions doctor`, `ax sessions repair [--dry-run] [--close-stale] [--drop-dangling]` | Finds sessions and turns that only older records know, and registers them with their original times after a backup; a second run adds nothing. Opt-in: fail turns open for more than 6 hours, clear references to memories that are gone. |
| `ax sessions delete/undelete` | Removes a stray session and leaves a tombstone, so activity, doctor and the chat's next call do not bring it back; `undelete` removes the tombstone. |
| `ax model list/pull/use/off/preflight`, `ax answer "<question>"` | Small local models: embedding models search memories by meaning; answer models (MCP `ax_answer`) write a short Markdown answer from what ax found and give preflight search terms in Dutch and English. An answer model never replaces the agent in your IDE. Guide: [Local models](https://getax.wenneker.io/guides/semantic-search/). |
| `ax statusline [install/uninstall/status]`, `ax costs limits` | Claude Code's status line: records the plan limits Claude Code reports after each response (week, and 5h or per-model windows when sent) in usage.db and prints them; a status line you had keeps running first. `ax install`/`init`/`upgrade` set it (`--no-statusline` or `ax statusline uninstall` turns it off); `ax costs limits` (MCP `ax_cost` `action: "limits"`) shows the history, the same week in ax's tokens and the top threads. Guide: [Plan limits](https://getax.wenneker.io/guides/token-savings/#plan-limits-according-to-claude). |
| `ax policy import --from-host copilot --user`, `ax policy agents` | Policy lives in ax: moves the skills and agents GitHub Copilot or Claude Code keep in their own folders into ax (personal ones into `~/.ax/private_policy`, scope `private_user`), backs the originals up and writes the host files again as copies ax generates. `ax policy agents` lists personal agents beside project agents; `ax policy index` regenerates every IDE copy. Guide: [Policy engine](https://getax.wenneker.io/guides/policy-engine/#policy-lives-in-ax). |
| `ax intel import-host --from vscode-copilot`, `ax install --target vscode-user` | The VS Code Copilot memory tool's files become memory proposals in ax (read only on the source); `vscode-user` adds ax to the VS Code user `mcp.json` so a Copilot chat without a workspace gets the projectless preflight (global and personal policy, marked `<ax_no_project>`). |
| `ax bridge send/inbox/read/ack/thread/tasks/findings/export/import/push/pull` | The agent bridge (MCP `ax_bridge`): agents on one machine give each other tasks, report findings and their state (`finding.status`), and answer questions. Messages are validated, stored append-only in usage.db, shown in the receiving agent's preflight as `<ax_inbox>`, exported or imported in the v1 folder format, pushed to and pulled from your ax remote server, and written offline as `bridge.message` events. An accepted task becomes a durable task in the agent's session. Only AX Admin (Agent bridge page) writes approvals. Guide: [Agent bridge](https://getax.wenneker.io/guides/bridge/). |
| `ax track get/history/list/put/event` | The work tracker (MCP `ax_track`): cached, append-only snapshots of pull requests (`pr:<repo>/<id>`) and work items (`wi:<project>/<id>`) with their age, a typed event per changed field, and your own actions (review request sent, published, replied), read in milliseconds without the network. Comment text and secrets are refused. Guide: [Work tracker](https://getax.wenneker.io/guides/work-tracker/). |
| `ax artifact create/update --attach FILE`, `ax artifact attachment` | Versioned artifacts with attachments (screenshots, HTML, data), stored once by hash and versioned with the text; delete keeps files ax did not write. Guide: [Project intelligence](https://getax.wenneker.io/guides/project-intelligence/#attachments). |
| `ax intel scan-sessions`, `ax intel proposals --origin session-state` | Durable facts from every agent's own session-state folders (Copilot CLI checkpoints and plans, Claude Code memory files, Cursor plans, VS Code Copilot memories, Gemini memories, Codex memories), read only, proposed as memories once and never confirmed by themselves; ax runs it every 6 hours. |
| `ax policy stats` | Per rule and skill: how often preflight sent it (body or name), and how often turns used, opened or missed it, for every agent including Copilot CLI (MCP `ax_logs` `quality.items`; AX Admin Rules and Skills). |
| `ax doctor --capabilities` | Reports transport (MCP), the `ax` executable agents run (on `PATH` or not) and the features exercised through the CLI, separately. Mode stays `full` with MCP down; agents then state `Mode: CLI`. |
| `ax doctor` (`chat_import` check), `ax history import --vendor all` | When each agent's chats were last imported and when the automatic import last ran; the import report prints the same per agent. |
| `ax tool <name> --schema` | A tool's description and arguments (types, required, allowed values) from its MCP input schema, without calling it. `ax tool <name> --args '<json>'` calls it. `ax tool --list --all` names every tool, also those `tools/list` leaves out; an MCP client reaches those through `ax_tool`. |

A separate hierarchy mode stays off until `ax spec-flag on`, and `ax spec-flag off` restores the current list and capture. The commands are in the [CLI reference](https://getax.wenneker.io/reference/cli/#specifications-and-plans).

Command Center (`ax web`, part of the full ax, which is no longer released; AX Admin replaces it) is the local UI for that project: rules and skills, memory, the graph, Logging, quality gates, and Settings. Optional sign-in, passkeys, and member roles are configured under Settings when you want a published web origin. Remote MCP adds authenticated HTTPS access. Replication shares an enrolled project’s graph, memory, and policy between a primary and replicas. A Cloudflare tunnel can publish the local Command Center without opening the ax port on the public internet. Those flows are documented on the pages linked above.

Sharing a docs URL previews that page. The site build screenshots it and stamps the CLI source version from `Cargo.toml` on the card.

## Development

```bash
cargo test
cargo build --release -p ax-cli
./target-dev/release/ax --version
```

Cargo writes to `target-dev/`, not `target/debug/`. Maintainer notes for releases, the docs site, and the telemetry worker are in [docs/PRODUCTION.md](docs/PRODUCTION.md).

Dependabot proposes dependency updates. A separate monitor audits Rust and npm lockfiles. Safe npm fixes can be opened as review-only pull requests after a 7-day release-age gate. PHP scripts are the exception: they must run the latest stable PHP from php.net, with no 7-day wait. Nothing is merged or deployed automatically. Details: [Dependency lifecycle](https://getax.wenneker.io/guides/dependency-lifecycle/).

## License

ax is open source under the [MIT license](LICENSE).

Every release archive carries a GitHub artifact attestation; check one with `gh attestation verify <archive> --repo GaryWenneker/ax`. See [Signatures and privacy](https://getax.wenneker.io/reference/code-signing/) for the Sigstore signatures and the privacy policy.

<sub>AX · AgentXpansion</sub>
