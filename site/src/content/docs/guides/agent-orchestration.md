---
title: Agents, schedules and workflows
description: Define an agent once in ax, write it out for a vendor, run it under limits ax enforces, schedule it, and combine agents in workflows.
---

ax can hold the definition of a custom agent, write that definition as a vendor's own agent file, start the agent through a vendor's command-line runtime, schedule it, and record every run. ax does not replace the vendor's agent. It decides what the agent is, when it runs, and under which limits.

![A run open](/screenshots/ax-admin-page-agent-runs-open.png)

Everything on this page works from the CLI. MCP is not needed.

![ax mcp audit](/screenshots/cli-run-mcp-audit.png)

## An optional module, off until you turn it on

Agent orchestration is an optional module and is off after an install or an upgrade. It is switched on per machine. Use ax-admin (**Settings > Optional modules > Agent orchestration**) or the CLI:

![ax agent install --help](/screenshots/cli-help-agent-install.png)

```bash
ax settings set orchestration.enabled=true
ax settings get          # every setting; machine settings are marked "(whole machine)"
```

Both store the switch in `~/.ax/config.json` (`{ "orchestration": { "enabled": true } }`). The machine decides. A project can only take something away: it can switch the module off for itself (`orchestration.project.enabled=false`, stored as `"orchestration": { "enabled": false }` in its `ax.json`) or lower the concurrency. A project cannot switch the module on where the machine has it off.

![An existing project: refused until Re-run on an existing project is ticked](/screenshots/ax-admin-init-rerun.png)

| Setting | Scope | Default | What it does |
|---|---|---|---|
| `orchestration.enabled` | machine | off | The master switch |
| `orchestration.autoStart` | machine | on | Run the orchestration service inside the long-running ax process (see below). Off: nothing runs by itself |
| `orchestration.maxConcurrency` | machine | 1 | Most runs active at once in a project (1 to 32) |
| `orchestration.defaultRuntime` | machine | none | The runtime for an agent that names none (`claude`) |
| `orchestration.defaultTimeoutSecs` | machine | 900 | The timeout of an agent without its own (30 to 86,400 seconds) |
| `orchestration.defaultMaxTurns` | machine | none | The turn limit of an agent without its own |
| `orchestration.defaultMaxCostUsd` | machine | none | Reserved for a run of an agent without a cost limit, so a cost limit can bind it |
| `orchestration.monthlyLimitUsd` | machine | none | An older form of the machine's monthly cost limit: read as an `installation` limit per calendar month and moved into the budget settings on the next read (see [Cost](#cost)) |
| `orchestration.project.enabled` | project | on | Switch the module off for this project only |
| `orchestration.project.maxConcurrency` | project | none | Lower the machine's maximum for this project |

While the module is off:

![A workflow run on the canvas](/screenshots/ax-admin-page-agent-workflows-open.png)

- Nothing starts: no run, schedule, event, workflow, retry, approval or replay. The command says so and how to switch it on.
- Reading and stopping still work on what is stored: list, show, logs, cancel, pause, the kill switch. A project that has never used orchestration stays without its tables.
- A read shows what is stored, and creates, changes or upgrades nothing, also in `~/.ax`. A store that an older ax wrote (its schema step is older than this build's) is read as it is: ax reads a private in-memory copy of its orchestration tables, where a column or table a newer ax added reads as its default or as empty, and the store itself is opened read-only. Only a table that does not exist at all reads as empty; a read that fails says why and never answers an empty list. Stopping work (cancelling a run, pausing a schedule, the kill switch) changes the store, and on such a store first brings it to the current schema step.
- ax-admin hides the Orchestration pages (Overview, Schedules, Workflows, Runs, Events, Workers, Vendors, Budgets, Audit trail) and their addresses. The Policy page **Agents** (definitions for the IDE) stays; its Run, Schedules, History and Logs tabs say orchestration is off and make no call. A page or an agent's Run tab that is open when the module is switched off elsewhere shows that orchestration is off, and why, on its next refresh, instead of its rows and their buttons: while the module is off every read of orchestration data carries the module state (`module.enabled: false`, with its `reason`). Only the reads of agent definitions (the list and the versions) are not marked.

Switching it off stops what runs:

![The Agents page with an agent from the repository, from a shared global location and from a shared ax server](/screenshots/ax-admin-shared-routes-agents.png)

- A running agent's process is stopped within a few seconds and the run is recorded as `cancelled`.
- Runs that wait are cancelled, and the service stops.
- Agents, schedules, runs, logs and snapshots are kept.

When it is switched on again, a run that was queued before is cancelled instead of started by surprise.

![ax agent run --help with the workspace, base and context options](/screenshots/cli-agent-run.png)

A process that an agent run started can read these settings but cannot change them (see [What a run may change](#what-a-run-may-change)).

![The Agent output section](/screenshots/ax-admin-page-system-settings-section-agent-output.png)

## The orchestration service

Nothing needs to stay open in a terminal. The long-running ax process of the machine runs the orchestration service for every project it serves:

![A schedule open](/screenshots/ax-admin-page-agent-schedules-open.png)

- `ax mcp remote serve`, the server ax-admin talks to;
- `ax server run` on a replication node.

The service starts within a few seconds of switching the module on, and stops when it is switched off. `orchestration.autoStart=false` keeps it from starting by itself.

![The Add a limit modal](/screenshots/ax-admin-page-agent-budgets-new.png)

| Part | What it does |
|---|---|
| Scheduler | Fires due schedules. A broken schedule is paused and named; the others keep firing. |
| Events | Records changes (specs, plans, memory, Git) and starts the schedules that wait for them. |
| Workflows | Moves workflow runs on when their runs end. |
| Maintenance | Recovers runs whose worker disappeared, and prunes old logs and runs (see [Retention](#retention)). |
| Worker pool | Runs up to `orchestration.maxConcurrency` agents at once, each on its own. A long run takes one slot and delays nothing else. |

One process per project runs the service, the holder of its lease. A second process on the same project, such as another server or `ax schedule serve`, stands by and takes over when the first stops or its lease runs out. A replication Replica never runs it: the Primary schedules and executes. If the role cannot be read, nothing runs. The same holds for a run started in a terminal: on a Replica, or where the role cannot be read, `ax agent run` and `ax run replay` (without `--no-wait`) are refused before anything is stored, and `ax schedule serve --once` is refused too.

![ax agent run --help](/screenshots/cli-help-agent-run.png)

**Stopping.** On Ctrl-C or SIGTERM the service:

![Agents with their definitions](/screenshots/ax-admin-shared-policy-agents.png)

1. stops taking new runs;
2. gives running agents 30 seconds to finish;
3. then stops each agent's process group: SIGTERM, a 10-second grace period, then SIGKILL.

**After a crash.** If the process dies, the next service records the runs it held as `unknown_outcome` (or `interrupted` if they had not started). It stops the processes they left on this machine. It does not run them again: a person decides with `ax run retry`.

![ax run --help](/screenshots/cli-help-run.png)

`ax worker status` shows whether the service runs, in which process, and when it last checked in.

![ax worker --help](/screenshots/cli-help-worker.png)

**Health.** `ax worker health` (with `--json`), the remote `health` action, the `health` of `overview` and the admin's Overview all read one health model, each part from what the system recorded: whether the module is on; the service from its lease, with the owner, host and the age of its heartbeat; the heartbeat of each component (scheduler, events, workflows, maintenance, workers) that the lease holder reported, with its age and how often it failed in a row; the runtimes found here (detected at most once a minute); the database: the schema step it recorded, the busy errors (SQLITE_BUSY) this process met since it started, the size of the `-wal` file and the last integrity incident; and the queue depth, active, waiting and blocked runs, counted over every run. It says ready only when all of them hold, and names each one that does not, such as *no orchestration service runs: runs are recorded but not executed* or *the kill switch is on*. With the module off it reads nothing but the module. The server's unauthenticated `/health` keeps `ready: true` while the server answers, and adds `orchestration`: how many of the services it hosts are running, on standby, stopped or stopping, how many have a component that failed three times in a row, and `ready` when none has; it names no project, path or owner and reads no database. `ax schedule serve` runs the same service in a terminal for diagnostics; `ax schedule serve --once` does one pass and exits, and refuses while a service holds the lease.

![ax schedule --help](/screenshots/cli-help-schedule.png)

## Define an agent

In a terminal, with one agent and one schedule defined:

![ax agent list and ax schedule list in a terminal](/screenshots/cli-agents.png)

A project agent is a policy agent: the file `.agents/agents/<id>.md`, indexed into `.ax/ax.db` like rules and skills (see [Policy engine](/guides/policy-engine/)). The policy `name` is the agent id that schedules, workflows and runs use. `ax agent …`, the remote `ax_orchestration` tool and `ax_policy_manage kind=agent` all read and write that one file, and all of them refuse a save that widens an inherited restriction. `ax agent create` takes a YAML or JSON definition and writes it as that file:

![ax agent create --help](/screenshots/cli-help-agent-create.png)

An `ax agent …` command in an indexed project, and each `ax_orchestration` action that passes the module gate (all but `module`), reads `.agents/agents` in first. When that fails (for example the lock file `.ax/agents.lock` cannot be opened), the answer still comes, from the agents indexed before, with a warning: the CLI prints it on stderr, and the remote tool puts it in a `warning` field and at the end of its text. An error answer carries it too, so an agent that was not read in never just looks missing.

![ax agent --help: the agents from a terminal](/screenshots/cli-help-agent.png)

```yaml
id: reviewer
name: Reviewer
description: Reviews changes against the spec.
instructions: |
  Review the diff. Report findings only.
vendor: claude
model: sonnet
tools:
  allow: [Read, Grep, Glob]
permissions:
  filesystem: read
budget:
  maxTurns: 20
  maxCostUsd: 2
executionPolicy:
  timeoutSecs: 900
  maxRetries: 1
  keepWorktree: false
```

```bash
ax agent create reviewer.yaml
ax agent list
ax agent show reviewer
ax agent update reviewer reviewer.yaml
ax agent history reviewer
ax agent restore reviewer 1
ax agent enable reviewer
```

Every change to the file, through ax or by hand, is a new revision and raises the agent's version; agent history is not capped, because runs record the version they ran. `ax agent history` and `ax agent restore` read that history. A deleted agent that is created again goes on from its last version number. `ax agent` and `ax_orchestration` read `.agents/agents` first, so a file added or changed by hand is the agent they see; listing and showing agents works while orchestration is off and creates no orchestration table. A save based on an older version than the current one is refused as a conflict, also when another process saved in between. A new agent made with `ax agent create` is disabled; a hand-written file without `enabled` is enabled. A run needs the agent enabled and its policy status `approved`.

![ax agent history --help](/screenshots/cli-help-agent-history.png)

`--global` stores an agent in the machine store (`~/.ax/global.db`), where every project sees it. A global agent is not written to `.claude/agents`; clone it into the project for that. A project's override of a global agent is a policy file with `overrides: global` that holds only the narrowing fields. An override that sets `kind`, `parent`, `context`, `grants`, `vendorOverrides`, `tags`, `owner`, `extra` or `displayName` is refused by name: those come from the global agent. A hand-written override file that holds one of them is reported as a problem with the agent instead of being read without it.

![Import agent chats](/screenshots/ax-admin-detail-history-import-agents.png)

`ax agent delete` is refused while a schedule, an event trigger or a workflow node names the agent; the error lists them.

![ax agent templates](/screenshots/cli-run-agent-templates.png)

The frontmatter keys of an agent file:

![The agent editor on its Context section](/screenshots/ax-admin-detail-agent-editor.png)

| Key | Meaning |
|---|---|
| `name` | The agent id |
| `displayName`, `description`, body | Name, description and instructions |
| `kind`, `parent` | `agent` or `template`; the parent id |
| `overrides` | `global`: a project override of the global agent with this id |
| `vendor`, `model`, `fallbacks` | Runtime choice |
| `tools`, `disallowedTools` | Tools allowed and denied |
| `maxTurns`, `budget` | `budget` holds `maxCostUsd`, `maxInputTokens`, `maxOutputTokens`, `maxDurationSecs` |
| `permissions`, `executionPolicy` | What the run may do and its limits |
| `skills`, `rules`, `specs`, `plans`, `memory` | References, checked at save |
| `vendorOverrides` | Per-vendor patches |
| `tags`, `owner` | Metadata |

### Move agents from an older build

Builds before this one kept orchestrator agents in their own tables (`orch_agents`). Until they are moved, `ax agent` refuses to change such an agent and says so.

![ax agent show --help](/screenshots/cli-help-agent-show.png)

```bash
ax agent migrate --dry-run      # each agent with its outcome; writes nothing
ax agent migrate                # writes a backup, then moves them
ax agent migrate --rollback     # undoes the last run from its backup
```

Each project agent becomes a policy file with its id, every revision, its version and its enabled state (an archived agent becomes disabled), plus `importedFrom: orch:<id>@<version>`. This project's overrides of global agents become `overrides: global` files. A Claude Code file the old writer owned, and that nobody edited since, is taken over by policy export. The outcome per agent is `imported`, `merged` (a policy agent with the same content exists) or `conflict` (it differs, or policy keeps the history of an earlier agent with that id, whose version numbers are taken: nothing is written for that agent). An agent that cannot be imported leaves nothing behind, so a second run after the cause is fixed imports it whole. If even that cleanup fails, the error says so and names the agent to remove before the next run. A second run changes nothing. The backup is `.ax/backups/agent-migrate-<time>.json`. A rollback puts an old Claude Code file back only where the file is gone or unchanged, never through a symbolic link; anything else is listed as not restored. The old tables are only read from then on; global agents stay where they are. Before the migration, an agent the old tables hold can still be disabled or archived there.

![ax policy history](/screenshots/cli-run-policy-history.png)

### Upgrade from an older build

A project store and `~/.ax` written by an older build, back to the first release, open in this one:

![An event open](/screenshots/ax-admin-page-agent-events-open.png)

- The module stays off until you turn it on. While it is off, the reads (`ax run list`, `ax agent list`, `ax schedule list`, the admin and MCP reads) show the stored runs, agents and schedules, and nothing adds a table or a column or records a schema step.
- The first orchestration call after it is on brings the store to the current schema step. Runs, their state changes, logs and output, schedules, agents, overrides, the audit trail and the flags are kept. Each run that reserved or ran gets one row in the budget ledger; a second open adds none.
- The old period limits move once into the budget settings (`ax budget`), and the machine's `orchestration.monthlyLimitUsd` becomes an installation limit. Other settings stay as they were. The old project key stays in the store, unread, for an older build.
- Stored agents keep working through the old tables until `ax agent migrate` moves them (see above). Global agents stay global.
- A store whose recorded schema steps or indexes were lost is repaired on the next check, without duplicating ledger rows.

The orchestrator of the previous build (the one before this orchestration work) still opens an upgraded store and reads its runs, logs, schedules and stored agents. That was checked for reading only, with the orchestrator library of that build rather than its whole program, and not for global agents. An older build knows neither the budget ledger nor the scoped limits, so do not start runs with it on an upgraded store.

![The Agents page with an agent open](/screenshots/ax-admin-page-shared-agents.png)

### When something fails

| What happens | What you see |
|---|---|
| The process that runs a run is killed | The next service records the run as `unknown_outcome`, stops its processes and does not run it again. |
| Another writer holds the database (SQLITE_BUSY) | The write waits up to the busy timeout, then fails with *database is locked*; nothing is stored, and the busy count in the health model goes up. A read that fails is an error, never an empty list. |
| The disk is full while a run writes its log | The run stops at the first lines it cannot store. When the failure can be written the run is `failed` with *log store failed*; when not, its lease runs out and it becomes `unknown_outcome`. It is never `completed`. |
| A schedule cannot be read | It is paused and named in the audit (`schedule.invalid`); the others keep firing. |
| The clock jumps forward | The missed policy of each schedule decides (`skip`, `runOnce`, `catchUp`, `reschedule`); the missed fire times are recorded. |
| The clock jumps back | Nothing fires again: each fire time is answered once. |
| A second host runs the service | One holds the lease and runs; the other stands by and names it, and takes over when the first stops. |
| The service lease is taken by another host | The old holder stands by and runs nothing more. |
| No runtime for the agent's vendor | The run ends blocked, naming the vendor; nothing is started. |
| The kill switch | Running runs are cancelled, new runs are refused, schedules fire nothing, and the health model names it. |

### Parents and overrides

An agent can name a `parent`. Layers merge in this order, lowest first: the parent chain, the project's override of a global agent (`ax agent override`), then the `vendorOverrides` entry for the vendor in use. A run started without a vendor uses the agent's vendor (or the machine's default runtime), and its approval, cost reservation and model come from the agent with that vendor's override applied, as `ax agent preview` shows it. A scalar replaces the value below it. A list replaces the list below it unless `listMode` says `append`.

![ax agent preview --help](/screenshots/cli-help-agent-preview.png)

Permissions, budgets, execution limits and tool lists can only stay the same or get narrower from one layer to the next. A save that would widen one is refused and names the field. `ax agent show reviewer --resolved` prints the merged result and the layers it came from.

![ax agent list --help](/screenshots/cli-help-agent-list.png)

Permissions default to nothing: no filesystem, no network, no commit, no push, no deployment.

![The Budget card on a subscription](/screenshots/ax-admin-detail-usage-budget-plan.png)

## Write the agent for a vendor

```bash
ax agent sync --agent reviewer --dry-run
ax agent sync --agent reviewer
ax agent export reviewer --vendor claude
ax agent import .claude/agents/old.md --vendor claude
```

For Claude Code, `sync` runs policy export, the one writer of `.claude/agents/<id>.md`; policy also exports on every save. The file holds what Claude Code reads (`name`, `description`, `tools`, `disallowedTools`, `model`, `maxTurns`) and any keys ax does not know; orchestration keys such as `permissions`, `budget` and `parent` stay in `.agents/agents`. `memory` as text is Claude Code's own key and is exported; as a map it is ax's memory selector and is not. ax writes a path only when the file is absent or still has the hash ax wrote. A file you made or edited by hand is a conflict: ax leaves it alone unless you pass `--force`, or you take it in with `ax agent import --vendor`. `--force` replaces a regular file and never follows a symbolic link. The file of a disabled or deleted agent is removed only when ax owns it.

![ax agent import --help](/screenshots/cli-help-agent-import.png)

`ax agent export <id> --vendor claude` prints the adapter's file and lists, on standard error, every property of the agent that the file cannot hold. Nothing is dropped without a line saying so. The file holds the id (as `name`), the description, the instructions, the model, the tool allow list and `maxTurns`; its folder stands for the vendor. Everything else that is set is listed: `permissions`, `tools.deny`, the cost, token and time limits of `budget`, `executionPolicy`, `fallbacks`, `skills`, `rules`, `specs`, `plans`, `memorySelectors` (`not representable`), `metadata`, `grants` and `context`; `name` when the display name is not the id; `kind` for a template; `parent`, whose settings are merged into the file; `listMode`, whose lists are already merged; `vendorOverrides` for any vendor but Claude Code, whose own override is merged in; and `vendor` when the agent's vendor is another one, since a Claude Code file cannot name it. When the agent sets `budget.maxCostUsd`, the `budget` line also says `cost cap (post-hoc): checked after the run against the reported cost`, and the report lists it under `unenforced`, as the agent preview does. This adapter file and the file policy export writes (above) are not the same yet: policy export also writes `disallowedTools`, which the adapter reports as dropped.

![ax agent export --help](/screenshots/cli-help-agent-export.png)

### Vendors

```bash
ax vendor list
ax vendor detect
ax vendor capabilities claude
```

The capability matrix has one entry per vendor and a state per capability: `supported`, `partial`, `export_only`, `runtime_unavailable`, `unsupported` or `not_verified`. A cell is `not_verified` until it has a source of one of two forms: a documentation URL (`https://…`) or a recorded run (`run:<evidence file>#<anchor>`). The schema test in the test suite fails when a `supported` or `partial` cell has no such source, when any cell has free text as its source, or when a vendor's `configuration` or `runtime` is `supported` or `partial` while none of its cells is. Only Claude Code has an adapter today. Every one of its cells is `not_verified` for now: its file format was seen to load on 2026-11-29, but that observation is not a source of either form, so it is kept in the vendor's notes instead. Claude Code applies an agent's tool lists itself; ax does not. Until a recorded run shows it, `ax vendor capabilities claude` and every run's snapshot (`enforcement`) say `tools: claimed, not verified`. The run gate still counts the tool lists as applied, so no run that started before is blocked now. The recorded run is made with `docs/specs/agent-orchestration-overhaul/evidence/record-claude.sh --yes` on a machine where Claude Code is logged in. It makes four short paid calls (model `haiku` unless `MODEL` is set): a base call, a control call that allows Bash with `--allowedTools "Read,Bash"`, the same call with `--disallowedTools Bash` added, and a model call. Bash can reach the answer only by printing a random value that is in an environment variable, never in the prompt. The summary says Bash was denied only when the control call ran it; otherwise the verdict is `INCONCLUSIVE`. The script passes the prompt on stdin only, and saves the redacted JSON output and a summary to `evidence/claude-runs/`. Nothing is uploaded.

![ax vendor --help](/screenshots/cli-help-vendor.png)

`ax vendor detect` (and the remote `vendors` action) looks for each CLI the way the AI-agent installer does, through the ax-installer catalog: an npm install, the `which`/`where` result, then `~/.local/bin`. It lists every CLI in the catalog, then every matrix vendor the catalog does not list, marked `not in the catalog`. A vendor with an adapter (Claude Code) is the exception: it is reported as its runs start it, the first `claude` on PATH, because the catalog would prefer an npm install that can be another version. On Windows that is `claude.exe` only; this path is not tested on Windows. For an npm install, `executable` is the CLI's script and `launcher` is `node`. A version is read only when the CLI's own documentation shows the version command: today Claude Code and Kiro (`--version`). Any other found CLI is listed with no version and a note that says why; no version is guessed. A version command gets no input and 10 seconds. On Linux and macOS it runs in its own process group: when it hangs, or exits but leaves a child holding its output, the whole group is killed. Because the group is its own, Ctrl-C at the terminal does not reach it: `ax vendor detect` and `ax worker status` (or `list`), the two commands that start version commands, catch Ctrl-C and SIGTERM, kill the version commands still running with all they started, start no new one, wait up to 3 seconds for detection to end, and exit with an error that says how many they killed. `ax mcp remote serve` does the same when it shuts down, so a `vendors` or `workers` request in progress ends instead of waiting out each command's limit; both actions detect on a blocking thread, not on the server's async workers. On Windows a version command is not in a group of its own: the two commands still catch Ctrl-C and start no new version command, but kill none, and say so (not tested on Windows). When it fails, the version is `unknown` and `versionError` says why. `--json` keeps the fields `vendor`, `configured`, `executable` and `version`, and adds `inCatalog`, `launcher`, `versionError` and `note`. `configured` (the vendor's folder in the project) is checked only for vendors with an adapter. `ax worker status` still lists only the runtimes ax can run.

![ax mcp remote serve --help: the server a cloud deploy runs](/screenshots/cli-help-mcp-remote-serve.png)

Everything ax does with a vendor goes through one adapter with twelve operations: detect, version, capabilities, validate, import, export, availability, execute, cancel, normalize output, usage and continue session. An operation a vendor's adapter does not have is refused with `<operation> for vendor <id> is not supported`; it is never skipped silently. The Claude Code adapter does not continue sessions yet, because that flag is not verified.

![A vendor open](/screenshots/ax-admin-page-agent-vendors-open.png)

## Run an agent

![ax-admin: the Runs page](/screenshots/ax-admin-page-agent-runs.png)

```bash
ax agent run reviewer --prompt "Review the last commit"
ax agent run reviewer --prompt "Review the last commit" --workspace ../review-run --base 3f1063eb  # in its own kept worktree
ax run list
ax run show <run-id>
ax run logs <run-id> --follow
ax run cancel <run-id>
ax run retry <run-id>
ax run snapshot <run-id>
```

ax resolves the agent, stores a snapshot of what the run was given with its hash, starts the vendor runtime as a child process, records its output line by line, and stops it at the timeout.

![The output of a run](/screenshots/ax-admin-detail-run.png)

`ax run list` filters on the server: `--state`, `--trigger`, `--agent`, `--vendor`, `--from` and `--to` (UTC days or milliseconds) and `--query` (text in the run's id, agent or reason). A run that is not among the newest is found all the same, and `--cursor` reads the next, older page. In ax-admin the Runs page has the same filters above its table (**Apply filters**, **Clear filters**), and scrolling to the end of the table reads the next, older runs with the cursor; a read that failed says so with **Try again**, and is never shown as the end of the list. A run's detail shows its agent revision, runtime, model, trigger with its reference, attempt, cost with its kind, the reason it is blocked and its snapshot. The output is read in pages of 500 lines after the last line shown (`ax run logs --after-seq --limit`, remote `run` with `afterSeq` and `limit`).

![The Audit trail filtered on one agent](/screenshots/ax-admin-page-agent-audit-filtered.png)

The person who starts a run by hand (`ax agent run`, remote `runStart`) is in the audit trail as `run.start`; a scheduled, event or workflow run is not, its trigger names it. A retry (`run.retry`), an automatic requeue after a failure (`run.requeue`) and every refusal by a budget (`run.budget_refused`, with the reason: at the start, at a retry or requeue, and at an approval over the limit) are audited as well.

![ax agent validate --help](/screenshots/cli-help-agent-validate.png)

`ax run cancel` (remote `runCancel`) ends a run that no worker holds at once (`cancelled`) and asks the worker of a running run to stop it (`cancelling`). A run that is already `cancelling` is left as it is: a second cancel does not mark it `cancelled` while its process may still run. Its worker ends it once the process stopped; when that worker is gone, its lease expires and the run becomes `unknown_outcome`, since nothing confirmed that its process stopped. The cancel still holds: the run is never started again by itself, and when it is a workflow node's run, the node ends `cancelled` (not *interrupted by a restart*) and makes no new attempt, even with `retries` left.

![install-slim.sh installing headless ax](/screenshots/cli-installer-run.png)

- **A vendor needs a runtime.** A run is refused when it is queued, before anything is stored, if no runtime on this machine serves its vendor: `failed: no runtime for vendor 'nope'`. ax has a runtime for `claude`. An agent without a vendor uses the machine's default runtime, and is refused when there is none.
- **The environment is an allowlist.** The runtime's process gets `PATH`, `HOME`, `USER`, `LOGNAME`, `LANG`, `LC_ALL`, `TERM`, `TMPDIR` and `SHELL`, the runtime's own variables, `AX_RUN_ID` and `AX_RUN_TOKEN`. Tokens and keys in the environment of ax itself (`GITHUB_TOKEN`, `AWS_SECRET_ACCESS_KEY`, …) are not passed. A variable is added only when the agent names it in `executionPolicy.env` and holds the grant `env:<NAME>` (see [Restrictions ax cannot enforce](#restrictions-ax-cannot-enforce-block-the-run)).
- **The prompt goes through standard input.** The prompt and the project context are written to the runtime's standard input, which is then closed. They are never in its arguments or its environment, where other users of the machine could read them. Claude Code gets the prompt with `claude -p` and the agent's instructions in a temporary file only you can read (`--append-system-prompt-file`), removed when the run ends.
- **The lease holds from the claim.** The worker renews its lease from the moment it claims a run, so slow context or a slow worktree cannot make recovery take a run that is still being prepared.
- **The process group is stopped on every way out.** A cancel, a timeout, the module going off and the end of the run stop the runtime's whole process group: SIGTERM, a 10-second grace period, then SIGKILL. When the worker returns early with an error, or its task is dropped, the group is killed at once. On Windows the runtime runs in a job object that kills every process in it when the run ends; a process the runtime starts in the instant before it is put in the job is not in it. The Windows job object has not been tested on Windows yet. A run moves through recorded states (`queued`, `preparing`, `running`, `completed`, `failed`, `timed_out`, `cancelled` and others); a move that is not allowed is refused.

### Restrictions ax cannot enforce block the run

Telling an agent not to use the network is not a control. If the agent's permissions restrict something the runtime does not enforce on this worker, ax does not start the run and names what is missing:

![The Audit trail](/screenshots/ax-admin-page-agent-audit.png)

```text
blocked: this runtime cannot enforce the network restriction, the filesystem restriction
```

For one manual run an operator can accept that gap with `ax agent run reviewer --accept-unenforced`. To accept it for every run of the agent (manual, scheduled, event and workflow runs alike), an operator gives the agent a grant:

![ax agent templates --help](/screenshots/cli-help-agent-templates.png)

```yaml
grants:
  network: unenforced-accepted
  git: unenforced-accepted
  env:GITHUB_TOKEN: unenforced-accepted
executionPolicy:
  env: [GITHUB_TOKEN]
```

| Grant | What it allows |
|---|---|
| `network`, `filesystem`, `tools` | Runs although the runtime does not enforce that restriction. |
| `git` | Pushing (with `permissions.gitPush`), and runs although the git restriction is not enforced. Without it, an agent cannot push, whatever its permissions say. |
| `deploy` | Deploying (with `permissions.deploy`), and runs although the deployment restriction is not enforced. Without it, an agent cannot deploy. |
| `env:<NAME>` | The run gets the variable `<NAME>` from the environment of the process that runs it, when `executionPolicy.env` names it. |

`grants` is an orchestration key of the agent's policy file. It is never written to the `.claude/agents` copy, and it is not inherited from a parent agent. Only an operator adds a grant (the owner at this machine, or a remote admin credential for its own project). A save by a run that adds one is refused, naming the grant, and written to the audit trail; removing a grant is allowed to anyone who may save the agent. Every change of grants is in the audit trail (`agent.grants`) when the project has orchestration tables. A grant is read from the stored agent only: a field such as `grants` or `acceptUnenforced` in an event payload or a prompt changes nothing. A replay uses none of the agent's grants, so it never pushes or deploys and is given none of the agent's variables. The snapshot of each run lists the grants it used, the controls that went unenforced and the variables it was given or refused.

![ax policy agents](/screenshots/cli-run-policy-agents.png)

An agent that allowed pushing or deployment before grants existed now needs the `git` or `deploy` grant for that.

![The Workers page](/screenshots/ax-admin-page-agent-workers.png)

### Cost

![ax-admin: the Budgets page](/screenshots/ax-admin-page-agent-budgets.png)

A run's cost is `reported` when the runtime printed one, otherwise `unknown`. Unknown is never shown or counted as zero. For Claude Code, ax reads the JSON result Claude Code prints (`--output-format json`): the run's stored output is its `result` text, and `total_cost_usd`, `num_turns` and `session_id` go to the run's cost (`reported`), `turns` and `vendorSession` (`ax run show` prints the last two). The raw JSON stays in the run's logs. When there is no `result` (a run that hit its turn limit, for example) the output is the printed text, as for any other runtime, and when the text is not JSON, cost, turns and session are unknown. Claude Code's documentation calls `total_cost_usd` a client-side estimate, not billing data. This reading follows Claude Code's documented result shape and is not yet checked against a recorded run.

![ax turn status](/screenshots/cli-run-turn-status.png)

```bash
ax run budget --max-cost-per-day 10 --max-runs-per-day 50 --per-run-default 2      # the project, per UTC day
ax run budget --max-cost-per-month 200                                              # the project, per calendar month
ax run budget --scope agent --target reviewer --period week --max-cost 5 --per-run-default 1
ax run budget --scope vendor --target claude --period month --max-cost 40
ax run budget --scope installation --period day --max-runs 200                      # every project on this machine
ax run budget --scope agent --target reviewer --period week --remove
ax run budget           # each limit with its kind, used and remaining, and the cost per agent
ax run budget --json    # the same as MCP `limits`
ax budget               # the ax-usage budget, and the orchestration limits with their use
```

A limit with scope `agent` names a stored agent: `ax run budget` and remote `limitsSet` refuse one for an agent that does not exist.

![ax budget plan](/screenshots/cli-run-budget-plan.png)

Orchestration limits are part of the budget settings, under `orchestrationLimits`. Each limit has a scope, a period and at least one amount:

![IDE connection status](/screenshots/cc-settings-agents-dark.png)

| Field | Values |
|---|---|
| `scope` | `project`, `agent`, `schedule`, `workflow`, `vendor` or `installation` |
| `target` | the agent, schedule, workflow or vendor id; not set for `project` and `installation` |
| `period` | `day`, `week` (ISO, from Monday) or `month` (calendar), always in UTC |
| `maxRuns` | the most runs started in the period, above 0 |
| `maxCostUsd` | the most money in the period, above 0 |
| `perRunDefaultUsd` | what a run reserves under this limit when its agent sets no `budget.maxCostUsd`, above 0 |

`installation` limits are stored in `~/.ax/config.json`; the others in the project's `ax.json`. A limit in the other file is an error. One scope, target and period has at most one limit; setting it again replaces it.

![ax track event: a Teams review request of your own](/screenshots/cli-track-event.png)

```json
{
  "orchestrationLimits": [
    { "scope": "agent", "target": "reviewer", "period": "week", "maxCostUsd": 5, "perRunDefaultUsd": 1 },
    { "scope": "project", "period": "day", "maxRuns": 50 }
  ]
}
```

The monthly ax-usage budget (`budget` in the same files) is a separate setting and works as before. The ledger of what runs spent stays in the project's orchestrator database; `ax budget` and ax-usage do not open it while the module is off.

![ax budget --help](/screenshots/cli-help-budget.png)

Every limit that applies to a run binds it: the project's, the installation's, its agent's, its vendor's, its schedule's (when a schedule started it) and its workflow's (when it is a node of a workflow run). A run is counted toward each of them. When more than one refuses a run, the narrowest is named, in the order schedule, workflow, agent, vendor, project, installation, with its numbers: *agent reviewer: weekly cost $4.20 used + $1.00 reserve passes $5.00*, or *project: daily runs: 50 started, the limit is 50*. Spend before the start of the period does not count: a day starts at 00:00 UTC, a week on Monday 00:00 UTC, a month on its first day at 00:00 UTC.

![ax skills list](/screenshots/cli-run-skills-list.png)

Period limits are checked when a run is created, in the same transaction, so two runs cannot both take the last of a limit. A queued run reserves an amount: its agent's `budget.maxCostUsd`, else the `perRunDefaultUsd` of the most specific applying limit that sets one, else the machine's `orchestration.defaultMaxCostUsd`. Under a cost limit, a run for which none of these is set cannot be bounded: it waits for approval, and approving it is refused, naming what to set, until one is.

![ax budget set --help](/screenshots/cli-help-budget-set.png)

**Limits from an older build.** The project limits of an older build (`ax run budget` per day and per 30 days, stored in the orchestrator database) and the machine's `orchestration.monthlyLimitUsd` move once into the budget settings: a day limit stays a project limit per UTC day, the 30-day limit becomes a project limit per calendar month, and `monthlyLimitUsd` becomes an `installation` limit per month. The move happens on the first `ax run budget`, `ax budget` or MCP `limits` / `limitsSet` while the module is on; until then the old limits still bind, read the new way. It runs once: the old database value is left in place for an older build and is no longer read, and `monthlyLimitUsd` is removed from `config.json`. Old limits that cannot be read are not moved and keep every run waiting for approval until `ax run budget --clear` ends them. Two changes come with it: a cost per 30 days is now a cost per calendar month, and a project limit no longer replaces the machine's monthly limit; both bind.

![ax budget plan --help](/screenshots/cli-help-budget-plan.png)

Budgets are kept in a ledger: one row per attempt of a run, with what the attempt reserved and what the runtime reported, never overwritten by a later attempt. Spend is the sum over the ledger: the reported cost where it is known, the reservation where it is not, so an attempt of unknown cost is never counted as zero. The budget is checked again, in the same transaction, when a person approves a run (`ax run approve`) and when a run is retried (by a person with `ax run retry`, or by the executor after a failed attempt): an approval or a retry that would pass a limit makes the run `budget_exceeded` and starts nothing, and a retry that fits reserves a new ledger row. A person's retry is in the audit trail (`run.retry`). An upgrade moves each existing run into the ledger once, as one row for its latest attempt. A row whose attempt has ended but still reads as a reservation (an older build ended the run, or it was cancelled before it started) is counted as the run says: its reported cost when there is one, otherwise unknown at its reservation.

![ax policy guard](/screenshots/cli-run-policy-guard.png)

Each limit has a kind. `hard`: checked before the run starts (the run limits, and the money limits, with each run's reservation). `estimate`: checked after the run against the cost the runtime reported; that is the agent's own `budget.maxCostUsd`, which is listed as `cost cap (post-hoc)` in the agent preview and in the export report (`ax agent export --vendor`): a run is not stopped when it passes it, it ends `budget_exceeded` afterwards. The cost per agent counts every attempt and shows runs of unknown cost as `unknown (N runs)`, never `$0.00`.

![ax agent economics --help](/screenshots/cli-help-agent-economics.png)

Limits that cannot be parsed fail closed: while any entry of `orchestrationLimits` cannot be read, every run waits for approval and approving is refused, and `ax run budget`, `ax budget`, MCP `limits` and the admin's Budgets page show the file, the stored text and the parse error. `ax run budget --clear` (the project's `ax.json`) or `ax run budget --scope installation --clear` (`config.json`) removes what cannot be read; so does fixing the file.

![ax budget reset --help](/screenshots/cli-help-budget-reset.png)

### Stop everything

```bash
ax run kill-switch on
ax run kill-switch status
ax run kill-switch off
```

While it is on, no run is created, claimed or started, and running runs are asked to stop.

![ax memory list](/screenshots/cli-run-memory-list.png)

## Schedule an agent

![ax-admin: the Schedules page](/screenshots/ax-admin-page-agent-schedules.png)

```yaml
id: nightly-review
agent: reviewer
timezone: Europe/Amsterdam
trigger:
  kind: cron
  expression: "30 2 * * *"
overlap: skip
missed: runOnce
prompt: Review what changed today.
```

```bash
ax schedule preview nightly.yaml                 # the checks of a save and the next fire times; nothing is stored
ax schedule create nightly.yaml
ax schedule show nightly-review                  # the schedule in words, and its last fire attempt
ax schedule next nightly-review --count 10       # in UTC and on the schedule's clock
ax schedule upcoming --days 7                    # every active cron, interval and once schedule
ax schedule resume nightly-review
ax schedule pause nightly-review
ax schedule duplicate nightly-review nightly-copy
ax schedule trigger nightly-review --request-id deploy-42
ax schedule history nightly-review
ax schedule serve
```

A schedule is its own record; an agent can have several. A new schedule is stored paused, on every interface. `ax schedule duplicate` (remote `scheduleDuplicate`) copies a schedule to a new id with every other field as it is; the copy is a new schedule, stored paused, and a taken id is refused with `exists`. A save keeps what a stored schedule starts: a change of an agent schedule into a workflow schedule, or the other way, is refused on every interface (`ax schedule update`, remote `scheduleSave`, the admin) with *schedule deploys starts workflow flow; a save cannot change it to start an agent. Create a new schedule with another id for an agent instead*. Its last fire, its history and the rows of the events it handled name runs of the kind it starts; a schedule for the other kind is a new schedule.

![The Vendors page](/screenshots/ax-admin-page-agent-vendors.png)

| Trigger `kind` | Fields | Fires |
|---|---|---|
| `cron` | `expression` (five fields) | On the clock of the schedule's `timezone` (default `UTC`) |
| `interval` | `everySecs` (at least 10) | Every so many seconds, counted in real time |
| `once` | `at` (milliseconds since the epoch) | Once |
| `startup` | none | When the orchestration service starts. `ax schedule serve --once` fires them only while no service start has fired them yet |
| `manual` | none | Only when someone triggers it |
| `event` | `eventType` and the fields under [Events](#events) | When a matching event is recorded |

Any schedule can be triggered by hand, also a paused one. Triggers of one schedule in the same 2-second window are one run; with `--request-id` (remote `requestId`, up to 128 characters) a repeated request returns the run of the first.

![ax settings get](/screenshots/cli-run-settings-get.png)

The other fields: `overlap` and `missed` (below), `maxConcurrent` (1 to 100, for `parallel`), `catchUpLimit` (at most 50, default 3), `startAt` and `endAt` (milliseconds; no fire outside them; a `once` whose time lies before `startAt` or after `endAt` is refused: *the once time must lie between Starts at (startAt) and Ends at (endAt)*, and one stored before that check never fires, not on resume either), `priority`, `prompt` and `maxRunsPerHour` (1 to 3600). Without `maxRunsPerHour`, an event trigger allows 12 runs per hour and the other triggers have no limit. The limit counts the schedule's runs created in the last hour, not skipped or over-budget ones; a fire over it is refused as `rate_limited`.

![ax model check](/screenshots/cli-run-model-check.png)

With orchestration on, the orchestration service (above) fires schedules; `ax schedule serve` runs that service in the foreground for diagnostics. A Replica never runs it, and `--allow-replica` is ignored. Each fire time creates at most one run, also when two processes see it: the next fire time moves on only when it still holds the time that was fired.

![ax model status](/screenshots/cli-run-model-status.png)

`ax schedule show`, `ax schedule preview` and the remote `schedules`, `scheduleShow` and `scheduleUpcoming` describe a schedule in words, from one text the admin shows as well: *Weekdays at 09:00 (Europe/Amsterdam). If a run is still going: skip this one. If ax was off at a fire time: run once when back. Clock changes: a time skipped by a clock change runs at the first minute after it; a repeated time runs once.* `ax schedule next`, `upcoming` and `preview` print each time in UTC and on the schedule's clock with its offset and zone. For an active schedule, `next` (and the remote `scheduleNext`) starts from the time the scheduler fires next, as `upcoming` does: an hourly interval resumed at 10:00 says 11:00, 12:00, also when you ask at 10:20. When that time passed without a fire (for example while ax or the scheduler was not running, or while the kill switch was on), the times the missed policy still fires come first, marked overdue: a `once` schedule's time always, the last passed time with `runOnce`, up to `catchUpLimit` of them with `catchUp`, none with `skip` or `reschedule`; a time less than 90 seconds late is listed and fires whatever the policy. The scheduler fires them on its next pass once it runs, and the times after them are the ones that pass stores. The admin's drawer and the agent editor's Scheduling section mark such a time *(overdue: passed without a fire; the scheduler fires it on its next pass once it runs)*. `upcoming` and the Overview's next runs list no overdue time; they start from the times after it, the same ones `next` lists. A paused schedule's first time is the one resuming it now would store: a `once` whose time passed and that never fired is that time, marked *(overdue: passed without a fire; it fires when the schedule is resumed)*, since no pass fires it while it is paused and resuming fires it at once (`list`, `show` and the remote `nextFire` read the same time); any other paused schedule counts from now. `upcoming` covers every enabled `cron`, `interval` and `once` schedule from now, never a time before it (`--days`, default 7, at most 366), lists at most 500 times and says when more fall in the window, and marks a time whose offset differs from the one before (a clock change). An enabled schedule whose fire times cannot be worked out (a stored zone or cron expression that no longer parses) does not fail it: the others are listed and it is named, *nightly: its next fire time cannot be worked out: <error>* (`unplanned` in the JSON). Its `nextFire` is null with `nextFireError` set also while its stored next time is still ahead, since the scheduler's pass at that time pauses it.

![The schedule editor](/screenshots/ax-admin-detail-schedule.png)

- **Clock changes.** A time skipped by a clock change runs at the first minute after it; a repeated time runs once, at its first occurrence. This holds for crons that fire more than once an hour too. An interval is counted in real time, so a clock change does not move it. Tests cover Europe/Amsterdam in spring and autumn, Australia/Sydney and Asia/Kolkata.
- **Overlap.** `skip` records a skipped run while the previous one is going; `queue` waits; `replace` cancels the previous one once the new run is stored (a fire that is refused, or that finds its run again because it was repeated, cancels nothing; a new run that waits for approval cancels nothing until it is approved, and then cancels the earlier ones); `parallel` allows up to `maxConcurrent`. The check runs inside the write that stores the run, so two schedulers cannot both take the last place. Event fires follow the same policy, and the same `startAt` and `endAt`.
- **Missed fire times.** A fire time more than 90 seconds late counts as missed (the service was down, or the module was off). `skip` runs none, `runOnce` runs once when back, `catchUp` runs the missed times, at most the last `catchUpLimit` (with `0`, none: *run none of the missed times*), and `reschedule` runs none. After a pass that found its time missed, an interval counts its next time from that pass, whatever the policy: one interval after it (`reschedule` counts from the pass itself, the other policies from 1 ms before it). A cron keeps to its clock: its next time is the first one after the pass. A new schedule gets `runOnce`; a stored schedule keeps the value in its body. A `once` schedule that was missed fires once, whatever the policy, and so does one resumed after its time that never fired. The first missed time of a pass goes through the overlap policy as usual; the catch-up times after it are queued behind it whatever the policy, so a catch-up is never skipped or cancelled by its own runs.
- **Last fire.** Each schedule keeps its last fire attempt (`lastFire`: when, the outcome, the reason and the run): `started` (the reason names the run and its state, such as `waiting_for_approval` with why), `skipped` by the overlap policy, `cooldown` or `rate_limited` by its limits, `refused` with the reason (for example a disabled agent, no runtime, or a period budget that is used up), `missed` when the missed policy ran none of the passed times (*3 fire time(s) passed without a fire (ax or its scheduler was not running, or the kill switch was on); the missed policy skip runs none of them*), or `expired` when a debounced fire came due more than `maxAgeSecs` after its quiet period ended. A fire refused because the module is off stores nothing. Only `refused` means the schedule cannot fire as it is; its last fire then also carries `notFiring`, one sentence with what to do, which the admin, `ax schedule show` and the remote `schedules` and `scheduleShow` all show: *Not firing: agent `helper` is disabled — enable it or pause this schedule*. The advice follows the cause: enable or unarchive the agent, create it, point the schedule at an agent made from a template, install the vendor's command or pick another vendor, turn the kill switch off, raise the period limit or wait for the next period, or loosen the restrictions the runtime cannot enforce; any other cause reads *fix the cause or pause this schedule*. Changing or resuming the schedule clears its last fire; the runs stay in its history and a refusal stays in the audit trail. `ax schedule show`, `ax schedule history` and the remote `schedules`, `scheduleShow` and `scheduleHistory` include it.
- **Lost workers.** A worker holds a run with a lease. When the lease runs out, a run that had not started becomes `interrupted` and a run that had started becomes `unknown_outcome`; the lost worker can no longer write to it.
- **One writer.** Every write a worker makes to its run (its state, snapshot, log lines, process group, result and retry) carries the fencing token of its claim. A write with an older token is refused and changes nothing. A person who ends a claimed run, such as a cancel before it started, raises the token, so the worker writes nothing more to it.
- **Cancel wins.** When a person cancels a running run and its process then ends on its own, the run is `cancelled` and keeps the output and exit code the process left.
- **Stranded runs.** A run a stopped process left `pending` for over a minute goes through its gates again: it is queued, waits for approval, or is over budget. When a gate refuses it (the kill switch, a disabled or removed agent), it is `cancelled` with the message `blocked: <reason>`. A run left `retrying` goes back to the queue.
- **Retry delay.** A run queued for another attempt is not claimed before its delay is over, also when it is started by id.
- **Logs.** Output lines are stored in batches of up to 200 lines or half a second, numbered without gaps. When a batch cannot be stored, the run stops and fails with `log store failed: …`; lines are never dropped silently.
- **No `paused` run state.** Schedules pause; runs do not. A run an older version stored as `paused` becomes `interrupted` when the project is opened, with an event that says why.

### Schedule a workflow

A schedule starts a workflow when it names `workflow` instead of `agent` (exactly one of the two):

![The context menu of an agent](/screenshots/ax-admin-detail-agent-menu.png)

```yaml
id: nightly-flow
workflow: review-flow
trigger:
  kind: cron
  expression: "0 3 * * *"
prompt: Review what changed today.
```

The workflow must exist and must not have a required input without a default; otherwise the save is refused. Every trigger kind works, also events. Each fire starts one workflow run with the schedule's `prompt` as its input (for an event, the prompt with the fenced payload) and records the schedule, the trigger and the event depth on it; a repeated fire returns the run it started before. `overlap: skip` skips a fire while a workflow run of the schedule is going, `replace` cancels the earlier ones, `parallel` starts a fire while fewer than `maxConcurrent` workflow runs of the schedule are going and skips it otherwise (*2 workflow runs are going; the limit is 2*), and `queue` starts each fire (a workflow run does not wait in a queue). An event trigger's `cooldownSecs`, `maxRunsPerHour`, the kill switch and the window hold as for an agent. An event schedule that starts a workflow does not fire on an event caused by a run of one of the workflow's own agents. `ax schedule trigger` and the remote `scheduleTrigger` return the workflow run; its last fire is `started` with *workflow run <id> of workflow <id> is <state>*, and `ax schedule show` says *It starts workflow <id>.*

![ax rules list](/screenshots/cli-run-rules-list.png)

In ax-admin, **New schedule** on the Schedules page has **Starts**: *Agent* or *Workflow*. *Workflow* replaces the agent with a list of the stored workflows, and **Prompt** becomes **Input**, the workflow's `{{input}}`. It is saved as `workflow: <id>`. **Check and preview** makes the checks of a save, the target check included, so a workflow it cannot start is refused there, in the server's words, such as *workflow <id> requires input site, which a schedule does not give*, and **Save** stays held until a check passes. **Edit** opens a workflow schedule with its workflow chosen; a stored schedule keeps what it starts (the server refuses a save that would change it), so **Starts** cannot be changed there: make a new schedule to start something else. The Starts column, the drawer and an event's **Listening schedules** name the workflow; its link opens that workflow in the designer on the Workflows page. The drawer's History lists the workflow runs the schedule started, read on the server by the schedule's id (`scheduleHistory` `workflowRuns`, `ax schedule history`), so another schedule of the same workflow that fires more often does not push them out. A workflow run link opens that run on its graph, also one older than the newest runs the Workflows page lists, and a run that cannot be read says why. A listening schedule's row takes what it started from its run, not from the schedule as it is now: a workflow run is named with its workflow and linked to it on the Workflows page, and an agent run is linked on the Runs page, also when the schedule was deleted since. Only a row for which neither is known, such as one whose run and schedule are both gone, shows its run id without a link. In the designer, **Started by** shows each schedule's status as the Schedules page does: *paused*; *not running: kill switch* or *not running: no host*; *Not firing* with its reasons, the refused last fire and a next fire time that cannot be worked out (both sentences when both hold); *finished* with why it has no fire time left; *enabled; host not reported* when the kill switch or the host could not be read; and *active* only when it fires. When the workflows or schedules cannot be read, the form and the event say so; they never show an empty list.

![ax server status](/screenshots/cli-run-server-status.png)

## Workflows

```yaml
id: review-flow
name: Review and fix
inputs:
  target: { type: string, required: true }
  depth: { type: enum, values: [quick, full], default: quick }
nodes:
  - id: review
    kind: agent
    agent: reviewer
    prompt: "Review {{inputs.target}} ({{inputs.depth}})"
    timeoutSecs: 600
    output:
      schema:
        type: object
        properties:
          passed: { type: boolean }
          summary: { type: string, maxLength: 2000 }
          files: { type: array, items: { type: string } }
        required: [passed, summary]
  - id: fix
    kind: agent
    agent: fixer
    needs: [review]
    when: { node: review, field: passed, op: eq, value: false }
    prompt: "Fix what the review found: {{nodes.review.output.summary}}"
  - id: gate
    kind: approval
    needs: [review]
    when: { node: review, outcome: completed }
    timeoutSecs: 86400
```

```bash
ax workflow validate flow.yaml
ax workflow create flow.yaml
ax workflow show review-flow
ax workflow run review-flow --inputs '{"target": "the last commit", "depth": "full"}'
ax workflow run old-flow --input "the last commit"
ax workflow status <workflow-run-id>
ax workflow approve <workflow-run-id> gate
ax workflow reject <workflow-run-id> gate --reason "not before the release"
ax workflow retry <workflow-run-id> fix
ax workflow cancel <workflow-run-id>
ax workflow runs
ax workflow history review-flow
ax workflow restore review-flow 1 --based-on 2
ax workflow delete review-flow
```

Nodes are `agent`, `approval` and `wait`. Nodes with the same `needs` run in parallel; a node that needs several waits for all of them (a join). A cycle is refused when the workflow is stored. `ax workflow cancel` on a run that already completed or failed is refused; cancelling a cancelled run again changes nothing. A workflow run ends `completed` when every node completed or was skipped, `failed` when a node failed, and `cancelled` when a node was cancelled: a cancelled agent run cancels its node, and the nodes that need it are skipped.

![ax workflow --help](/screenshots/cli-help-workflow.png)

**Inputs.** A workflow may declare `inputs`, each with a `type` (`string`, `number`, `boolean` or `enum` with its `values`), `required` and a `default`. They are checked when the run starts: a missing required input, a value of the wrong type or an input the workflow does not declare refuses the start and names the input, and nothing is stored. Defaults fill what is not given. The values are stored redacted. A workflow without `inputs` takes one text, `--input` (the remote `input`; `prompt` is its older name), as before.

![ax sessions repair --dry-run](/screenshots/cli-sessions-repair-dry-run.png)

**Structured outputs.** An agent node may declare `output: {schema}`, a JSON Schema subset: the output is an object with `properties` and `required`; a property has a `type` (`string`, `number`, `integer`, `boolean`, an `array` of strings, or a nested `object`) and may set `enum`, `minimum`, `maximum` and `maxLength`. At most 32 properties and 8 KiB of schema. When the node's run completes, its result (the runtime's answer, or its output when there is no answer) must parse as JSON and match the schema. That check runs on the result as the runtime gave it, before anything is redacted. A result that does not match fails the node with `output does not match its schema: <path>: <why>` (for example `$.passed: expected true or false`); the run itself stays as it ended. Only the validated object is stored for the node, without the fields the schema does not declare and redacted value by value, and `ax workflow status --json` and `workflowRun` show it as the node's `output`.

![ax policy match](/screenshots/cli-run-policy-match.png)

**Mappings.** An agent node's prompt may use `{{inputs.<name>}}` and `{{nodes.<id>.output.<field>}}`, and `{{input}}` for the one text. Each value is placed inside a fence of backticks longer than any run of backticks in it, so a value cannot close its fence and turn into instructions, and is cut at 8 KiB (the prompt says so). A string is placed as it is, anything else as JSON. A mapping to an input that is not declared, to a node that is not an ancestor (needed, directly or through other nodes), or to a field the node's schema does not declare is refused when the workflow is stored.

![ax notes list](/screenshots/cli-run-notes-list.png)

**Guards.** `when` is a guard on a node this node needs. `{node, outcome}` reads its recorded outcome, `completed` or `failed` (the older `{node, is}` still loads and behaves the same). `{node, field, op, value}` reads a field of its stored output; `op` is `eq`, `ne`, `lt`, `le`, `gt`, `ge` (numbers), `in` (a list of values) or `exists`, and without `op` it is `eq` with a value and `exists` without one. A field guard reads only a node that completed, only fields its schema declares, and the stored value, so a field that was redacted reads as redacted. A guard never reads what an agent wrote outside its validated output. When a guard does not hold, the node is skipped, and so is what needs it.

![The Workflows page](/screenshots/ax-admin-page-agent-workflows.png)

**Node options.** An agent node may set `vendor` (the agent's own or one of its fallbacks'), `model` (the agent's own for that vendor or a fallback's), `timeoutSecs`, `retries` (0 to 5) and `maxCostUsd`. Each may narrow what the agent allows and never widen it: a save that widens one is refused and names the field. The vendor is the run's vendor. The model, timeout and cost limit apply to the node's run: the run uses that model, stops at the shorter timeout and reserves the lower cost bound, and its stored record keeps them (`limits`). A node with `retries` retries itself (below), and the executor then does not also retry its run; a node without `retries` keeps the agent's own retries.

![ax global status](/screenshots/cli-run-global-status.png)

**Node states.** A node is `pending`, `running`, `waiting_for_approval`, `blocked`, `completed`, `failed`, `skipped` or `cancelled`. `ax workflow status --json` and `workflowRun` also give each node a `liveState` read from its run: `queued` while the run waits for a worker, `approval-required` while an approval node or the node's run waits for approval, else the node's state. A node is `blocked` with its reason when its run could not start for a cause that passes: the kill switch is on, ax has no runtime for the vendor here, or a period budget is used up. A blocked node starts again on a later pass once the cause is gone; while a budget stays used up, no over-budget run is stored for it on each pass. A cause that does not pass (a disabled or removed agent, a restriction the runtime cannot enforce) fails the node. A workflow run has no `blocked` state: it stays `running` while a node is blocked, and a cancel ends a blocked node as `cancelled`.

![ax offload status](/screenshots/cli-run-offload-status.png)

**Retries and attempts.** A node with `retries: N` starts a new run after its run ended `failed`, `timed_out`, `unknown_outcome` or `interrupted`, up to N times; a run a person cancelled is not retried, also when its worker was lost while it stopped and the run ended `unknown_outcome` from `cancelling`: the node then ends `cancelled`; `attempt` and `retriesUsed` say where it is. Each run's key is `workflow:<workflow run>:<node>` for the first attempt and `workflow:<workflow run>:<node>:<attempt>` after it, so two services that retry the same node at the same time start one run. A person can retry a `failed`, `blocked` or `cancelled` node: it starts a new attempt with its retries counted from zero, the nodes that need it and were skipped or cancelled become `pending` again, a failed or cancelled workflow run goes back to `running`, and the retry is audited as `workflow.retry`. A retry, a cancel and a service pass at the same time start at most one run, and a service pass that read the node's state just before a retry skips, starts or ends nothing on that read: the nodes that need the retried node wait for its new attempt, and the new attempt ends only on its own run (or its own wait or approval deadline), never on the run of the attempt before. A node whose previous run is still stopping (a cancel asked it to stop) cannot be retried yet: *node fix: the previous attempt's run <id> is still stopping; retry once it ended*. Cancelling the workflow run again does not change that: a run that is stopping stays `cancelling` until its worker ended it. The same holds for the nodes the retry would open again: while a skipped or cancelled node that needs the retried one still has a run that is stopping, the whole retry is refused with that message naming that node, and nothing moves. `ax run retry` (remote `runRetry`) refuses the run of a workflow node and says to retry the node instead: `ax workflow retry <workflow-run-id> <node>` (remote `workflowRetry`). In the admin, **Retry** on a node of a workflow run does the same (see *A workflow run on the canvas* below).

![ax offline list](/screenshots/cli-run-offline-list.png)

**Wait and approval.** A wait node has `secs` on the node (`{ id: pause, kind: wait, secs: 600 }`), 1 to 604800 (seven days). An approval node may set `timeoutSecs` (up to thirty days): when no one answered in time it fails with `approval timed out`. A person approves a waiting node, or rejects it with a reason of at most 2000 characters (a longer one is refused and nothing changes): it then fails with `rejected by <who>: <reason>`, the reject is audited as `workflow.reject`, and the nodes that need it are skipped unless they test that failure. Reject with `ax workflow reject <workflow-run-id> <node> --reason "…"` (remote `workflowReject`), or with **Reject** on the node in the admin. An agent node whose run waits for run approval is answered the same way: `ax workflow approve` (remote `workflowApprove`) approves its run, and a reject cancels that run before it starts and fails the node with the reason; both are audited on the workflow run (`workflow.approve`, `workflow.reject`).

![ax test-impact](/screenshots/cli-run-test-impact.png)

**Restarts.** Progress is in the database. When the orchestration service stops and starts again (`ax mcp remote serve`, `ax server run` or `ax schedule serve` restarted, or the machine rebooted), nodes that wait go on where they were: an approval still waits and can be approved or rejected afterwards, a `wait` ends at its time, and a node whose needs have not finished stays pending. A node whose agent run was mid-run does not resume, and is never run twice by itself:

![ax server run --help](/screenshots/cli-help-server-run.png)

- A graceful stop gives running runs the grace period (30 seconds) to finish. A workflow node's run that is still going then is stopped and recorded as a restart cuts it off: `interrupted` when it had not started, `unknown_outcome` when it had, with *the service stopped while the run was going*. It is not a person's cancel, so the workflow is not cancelled. Other runs are cancelled.
- After a crash, the next service records the same once the run's lease has run out.

Then the node starts its next attempt when it has `retries` left (a new run under the key of that attempt), and otherwise fails with *interrupted by a restart: run <id> ended <state>*; the nodes that need it are skipped. An agent run the executor retries is stored as failed and queued again in one write, so a workflow never reads that attempt as the node's failure. An integration test stops and starts the service mid-workflow, gracefully and by a crash, and checks each of these (`crates/ax-orchestrator/tests/workflows_restart.rs`).

![ax policy managers](/screenshots/cli-run-policy-managers.png)

The orchestration service moves workflow runs on; `ax workflow status` and the remote `workflowRun` only read. Every step of a workflow run is a write that holds only while the run goes on and the node is still where the step found it (in the same state, and for a step decided on the node's own run or deadline, on the same attempt, run and deadline), and an agent node's run is stored in the same write that starts the node. So a service tick, an approve and a cancel at the same time, also from different processes, start no agent run in a cancelled workflow run and no node twice; a cancel stops the runs its nodes already have. A workflow run that cannot be moved on (its stored copy is damaged) does not hold the others back: the service goes on with them and records why in the audit trail (`workflow.advance_failed`, once while the reason stays the same).

![ax daemon status](/screenshots/cli-run-daemon-status.png)

**Validation.** One check runs before every save, on `ax workflow validate` and on the remote `workflowValidate`, and returns every problem at once, each on its node or edge with the field it is about. A node that cannot be read (a missing `agent` or `secs`, a value of the wrong type, an unknown `kind` or one that is not a name) is a problem on that node, one for each part that cannot be read: its `needs`, its guard (`when`) and the rest, each on its own field. Its id, what of its `needs` and guard reads, and the other nodes are still checked. What depends on settings it does not give yet is checked once it reads: whether its output declares the field a mapping or a guard reads (a guard's `op` and `value` are checked now), and, while its `needs` is not a list, a name or null, which nodes are not connected, whether its guard's node is among what it needs, and which nodes are the ancestors of it and of the nodes below it:

![ax artifact list](/screenshots/cli-run-artifact-list.png)

- references: a `needs` or a guard that names a node that does not exist (on its edge), two nodes with one id;
- required settings and bounds: an agent node names its agent and has a `prompt` that is not empty, a wait node's `secs` (a key on the node, beside `kind: wait`) is 1 to 604800, `retries` 0 to 5, `timeoutSecs` 1 or more, `maxCostUsd` more than 0, an output schema in the subset above;
- connectivity: in a graph of more than one node, a node that needs none and that none needs is not connected;
- cycles: each node on a cycle, or that needs one;
- mappings and guards: they read an ancestor only, and only fields its output declares;
- unknown keys, with their path (`unknown key: nodes[2].colour`): a save refuses them, so a typo is never dropped without a word;
- for each agent node, its agent: it exists, is enabled and is not a template, the runtime of its vendor is ready on this machine, it holds the grants a run needs on that runtime (an operator grants them on the agent; a workflow never grants anything), and the node's options do not widen its limits.

A refused save stores nothing and names every problem. `ax workflow validate --json` and `workflowValidate` give `{valid, order, problems}`, each problem `{node?, edge? {from, to}, field, message}`. A workflow that was stored with keys ax does not know (written by a newer ax, for instance) still loads and runs without them: `ax workflow show` and `workflowShow` list them as `unknownKeys`, next to `problems`, what the check finds in the stored workflow now, such as an agent that was disabled since. An optional top-level `layout: {nodeId: {x, y}}` holds where the designer places each node; the engine ignores it, and it is stored and versioned with the workflow. JSON and YAML give the same canonical form; comments and key order are not kept.

![ax validate](/screenshots/cli-run-validate.png)

**Revisions.** Each change is a new version. `ax workflow history <id>` (remote `workflowHistory`) lists the revisions, oldest first, with who saved each; `ax workflow restore <id> <version>` (remote `workflowRestore`) writes an earlier one again as a new version, checked as a save, and takes `--based-on` (`basedOn`) like a save. A restore is audited as `workflow.restore`. The list of runs is `ax workflow runs [<id>]` (remote `workflowRuns`); it was `ax workflow history` before.

![ax track list](/screenshots/cli-run-track-list.png)

**Templates.** `ax workflow templates` (remote `workflowTemplates`) lists the built-in workflows, and `ax workflow template install <template> --new-id <id>` (remote `workflowTemplateInstall` with `newId`) stores one as a new workflow, checked as a save; a taken id is refused with `exists`. `sign-off` is a person's approval (seven days to answer) followed by an hour's wait, to put before or after agent nodes. `website-maintainer` is the Website Maintainer workflow (below). A template may need agents and bring schedules: `workflowTemplates` lists them as `agents` and `schedules`. The install is refused while an agent it runs does not exist, and says which agent templates to install; its schedules are stored paused, renamed after `--new-id`, and a taken schedule id is refused with `exists` before anything is stored.

![ax policy agents-dir --help](/screenshots/cli-help-policy-agents-dir.png)

### The Website Maintainer workflow

The reference workflow keeps the project website in step with the product and deploys only what a person approved:

![ax db check](/screenshots/cli-run-db-check.png)

```text
inspect ──(needsUpdate = true)──▶ update ──▶ validate ──(passed = true)──▶ approve ──▶ deploy
```

| Node | Kind | Agent | Output |
|---|---|---|---|
| `inspect` | agent, 1 retry | `website-maintainer` | `{needsUpdate: boolean, summary: string}` |
| `update` | agent, only when `inspect.needsUpdate = true` | `website-maintainer` | `{changed: boolean, files: string[]}` |
| `validate` | agent, 1 retry | `website-maintainer` | `{passed: boolean, report: string}` |
| `approve` | approval, only when `validate.passed = true`, seven days to answer | | |
| `deploy` | agent, never retried by itself | `website-deployer` | `{deployed: boolean, report: string}` |

Each agent prompt starts with its step line (*Website Maintainer step: inspect.*), and the values a step needs come in through mappings, fenced: `{{input}}` (what started the run) in `inspect`, the inspection's `summary` in `update`, the changed `files` in `validate`, and the validation `report` in `deploy`. Guards read only the validated outputs. When nothing needs an update, the run ends `completed` after `inspect`, with `update`, `validate`, `approve` and `deploy` skipped and nothing changed; a validation that does not pass skips the approval and the deploy.

![ax report](/screenshots/cli-run-report.png)

```bash
ax agent install website-maintainer
ax agent install website-deployer
# give both a vendor and the grants their runtime needs, and website-deployer alone
# the deploy permission; then enable them
ax agent enable website-maintainer
ax agent enable website-deployer
ax workflow template install website-maintainer
ax schedule resume website-maintainer-workflow-on-spec-updated
ax schedule resume website-maintainer-workflow-every-30-minutes
```

The install stores two paused schedules that start the workflow: `website-maintainer-workflow-every-30-minutes` (one run at a time, one run when ax was off at a fire time) and `website-maintainer-workflow-on-spec-updated`, an event trigger on `spec.updated` (one run at a time, then five minutes in which further spec changes start nothing), with the event's payload fenced in the input. A run can also be started by hand with `ax workflow run website-maintainer --input "…"`. The deploy permission is set by an operator on `website-deployer`; the workflow grants nothing. In the browser story of the admin (`e2e/workflow-designer.spec.ts`), a stand-in runtime answers each step and its deploy step deploys nothing; the recorded run is `docs/specs/agent-orchestration-overhaul/evidence/10/website-maintainer-run.json`.

![ax specs](/screenshots/cli-run-specs.png)

A workflow with an active run cannot be deleted: the refusal names the run. Nor can a workflow that a schedule starts: the refusal names the schedule, so delete it or point it at another workflow first. Finished runs stay readable after a delete, because each run keeps its own copy of the definition.

![ax cycles](/screenshots/cli-run-cycles.png)

A save with the CLI creates or changes whatever is stored under the id. Over remote MCP, where several people change the same definitions, `agentSave`, `scheduleSave` and `workflowSave` of a stored definition must name `create` or `basedOn`; a save that names neither is refused with `conflict` and nothing changes. `--create` (`create: true` in the admin) refuses a taken id with `exists`, so a new workflow or schedule never overwrites another. `--based-on <version>` (`basedOn`) refuses the save with `conflict` when another version is stored by then, also when two saves land at the same time. A remote `workflowSave` may also name the stored workflow it starts from with `id`; a body with another id is then refused and nothing is stored, so an edit of one workflow cannot overwrite another one. The admin sends `id` with every edit. `ax audit` lists who changed, started or stopped what, newest first. That includes agents (`agent.create`, `agent.update`, `agent.restore`, `agent.delete`) and every change of an `orchestration.*` setting (`settings.change`).

![ax audit --help](/screenshots/cli-help-audit.png)

## Templates

```bash
ax agent templates
ax agent install website-maintainer --with-schedule
```

Sixteen agent templates ship with ax; `website-deployer` is the deploy step of the Website Maintainer workflow. Installing one creates an ordinary agent that is disabled and has no permissions and no budget; you set those. Its vendor is this machine's `orchestration.defaultRuntime` when you have set one (`ax settings set orchestration.defaultRuntime=claude`), else none. In a project, the agent is a policy agent: `ax agent install code-reviewer` writes `.agents/agents/code-reviewer.md`. With `--global` it is a global agent in the machine's store, which is not a policy file and is not written to any project. `--with-schedule` also stores the reference schedule (every 30 minutes, one run at a time), paused.

![ax agent optimize --help](/screenshots/cli-help-agent-optimize.png)

## Events

![ax-admin: the Events page](/screenshots/ax-admin-page-agent-events.png)

A schedule can fire on an event instead of a time:

![ax turn event --help](/screenshots/cli-help-turn-event.png)

```yaml
id: on-commit
agent: website-maintainer
prompt: Check whether the site needs an update.
trigger:
  kind: event
  eventType: git.commit
  filter: { branch: main }
  debounceSecs: 60
  maxWaitSecs: 600
  cooldownSecs: 300
  maxDepth: 3
maxRunsPerHour: 6
```

```bash
ax event types                                   # the types ax records, with their source
ax event emit custom.deploy --payload '{"env":{"name":"prod"}}' --source ci --key "$CI_PIPELINE_ID"
ax event list --type custom.deploy --outcome started
ax event show <event-id>                         # the payload and a row per listening schedule
ax run list --event <event-id>
ax run list --correlation <correlation-id>
```

### Event types

The orchestration service records these by itself, each change once:

![ax mcp audit --help](/screenshots/cli-help-mcp-audit.png)

| Event | When | Payload |
|---|---|---|
| `run.completed` | a run ended completed | `runId`, `agent`, `state`, `attempt` |
| `run.failed` | a run ended failed or timed out | `runId`, `agent`, `state`, `attempt` |
| `spec.updated` | a new spec revision was stored | `id`, `version`, `status`, `origin` |
| `spec.approved` | a spec revision was approved, or its approval changed | `id`, `version`, `action` |
| `plan.updated` | a new plan revision was stored | `id`, `version`, `status` |
| `plan.approved` | a plan revision was approved, or its approval changed | `id`, `version`, `action` |
| `memory.changed` | a memory was added or changed | `id`, `kind`, `title` |
| `git.commit` | a new commit on the project's checked-out branch | `branch`, `revision`, `previous` |

History from before the service first looked starts nothing. `git.commit` gives one event per new commit, at most the newest 50 per look; when the head is not a descendant of the last one seen (a reset, another branch), only the new head is an event.

![ax track event --help](/screenshots/cli-help-track-event.png)

Other events come from outside, through `ax event emit` or the remote action `eventEmit`. An event trigger names one of the eight types above or a custom type `custom.<name>` (a-z, 0-9, dot, dash and underscore; at most 100 characters); a save that names another type is refused with the field named. An emit from outside records a custom type only. The types `run.*`, `git.*`, `spec.*`, `plan.*` and `memory.*` are reserved: only ax records them, and an emit from outside is refused; any other type is refused as well, because no trigger can name it. The source a caller gives (`--source`, default `cli`; `source` for `eventEmit`, default `mcp`) is 1 to 64 of A-Z, a-z, 0-9 and `. _ : @ / -`; it is stored as given and shown as `external: <source>`. `--key` makes a repeated delivery count once; deliveries without a key are separate events. A key from outside never matches an event ax records itself. A payload is at most 64 KiB, and credentials in it are redacted before it is stored.

![ax event --help](/screenshots/cli-help-event.png)

No webhook, file-watch or push source exists. To start a schedule from a CI job or a deployment, call `ax event emit custom.<name>` there.

![ax lsp status](/screenshots/cli-run-lsp-status.png)

Each event carries an id, a type, a source, a time, a correlation id, the run that caused it with that run's agent, and how many hops it is from its first cause (`depth`).

![ax cache status](/screenshots/cli-run-cache-status.png)

### The fields of an event trigger

| Field | Default | Allowed | What it does |
|---|---|---|---|
| `eventType` | | a type above or `custom.<name>` | The event to wait for |
| `filter` | none | at most 16 rows; a key is 1 to 64 of A-Z, a-z, 0-9, `_`, `.` and `-`; a value at most 256 characters | Every row must match the payload |
| `debounceSecs` | 0 | 0 to 86400 | Wait for a quiet period (below) |
| `maxWaitSecs` | 10 × `debounceSecs` | at least `debounceSecs`, at most 864000 | The longest a burst waits |
| `cooldownSecs` | 0 | 0 to 86400 | No run within this long after the schedule's last run, counted between event times; an event handled late counts only runs whose event came at or before its own |
| `maxDepth` | 3 | 1 to 10 | An event this many hops or more from its first cause starts nothing |
| `allowSelf` | false | | Let events caused by the schedule's own agent start it |
| `maxAgeSecs` | 3600 | 1 to 604800 | An event older than this when it is handled starts nothing |

`maxRunsPerHour` is a field of the schedule; for an event trigger it is 12 when it is not set.

![ax neural status](/screenshots/cli-run-neural-status.png)

A filter key with dots also matches a nested field: `env.name: prod` matches `{"env":{"name":"prod"}}`. A field with the exact name, dots included, is tried first. A string compares as it is; any other value compares as its JSON text, so `"3"` matches the number 3 and `"true"` the boolean.

![Import agents](/screenshots/ax-admin-agents-import.png)

**Debounce** works on the trailing edge. A matching event waits as the schedule's one pending fire. A later matching event takes its place, and the earlier one's outcome is `debounced`. The run starts when no matching event came for `debounceSecs`, or `maxWaitSecs` after the first event of the burst, whichever comes first, and it gets the payload of the last event. A burst of five events gives one run; a steady stream still fires at `maxWaitSecs`. An event that is handled only after a later event of the same schedule was (a retry once a lease ran out, see below) depends on when that later event came. When it came within `debounceSecs` of the retried event, it joined that event's burst, and the burst fired without it: the retried event is `debounced` with *a later event of the same schedule was already handled* and opens no second fire. When it came later, it started a new burst. If an earlier event of the schedule came within `debounceSecs` before the retried one and its burst already fired, the retried event belonged to that burst: it is `debounced` with *its burst already fired without it*, and that burst keeps its one run (with the payload it fired with). Otherwise the retried event's own burst ended on its own: that burst fires with the retried event's payload. It waits as a pending fire as usual and fires once its deadline has passed, at once when it already has. When a newer burst already waits as the schedule's pending fire, that one is left alone and the retried event fires at once, by itself. Times count from when each event was recorded. Saving a change to the schedule (any field), pausing it or deleting it drops its pending fire: the waiting event's outcome is `refused`, with *the schedule was changed before it fired* (or *paused*, *deleted*). The outcome stays when the schedule is deleted, so the event's detail says what became of it, and a schedule created again under the same id does not inherit the fire. A save that does not change the body keeps it. When the fire comes due, the event must still match the schedule's event type and filter. The pending reason names the latest fire time on the schedule's clock: *waiting for 60 seconds without a matching event; it fires by 2026-03-29 03:10 +02:00 Europe/Amsterdam at the latest*.

![ax policy storage](/screenshots/cli-run-policy-storage.png)

**Cooldown** counts from the time of the event that started the schedule's last run (or, for a run no event started, its creation) to the time the new event was recorded, so a backlog handled late keeps the spacing of its events; skipped and over-budget runs do not count.

![ax export concepts](/screenshots/cli-run-export-concepts.png)

### What starts and what does not

For each schedule that listens for the event's type and whose filter matches, in this order:

![ax policy agents --help](/screenshots/cli-help-policy-agents.png)

1. `expired`: the event is older than `maxAgeSecs` when it is handled. A debounced event is checked when it enters the burst; the burst's fire is checked from its deadline, so a quiet period as long as the max age still fires, but a fire that comes due more than `maxAgeSecs` after its deadline (the module was off or the kill switch on meanwhile) is `expired`, per event and as the last fire, and starts nothing.
2. `self_trigger`: a run of the schedule's own agent caused it, and `allowSelf` is off.
3. `too_deep`: it is `maxDepth` hops or more from its first cause.
4. `outside_window`: now is before `startAt` or after `endAt`.
5. With `debounceSecs`, the event waits (`pending`, later `debounced`) as described above.
6. The fire goes through the schedule's one fire path, the same as a time fire: the overlap policy (`skipped`), the cooldown (`cooldown`), `maxRunsPerHour` (`rate_limited`), then run creation with its gates: the module, the kill switch, the agent, the runtime, the budget, approval and grants. A refusal there is `refused` with its reason, except for the module switched off or the kill switch turned on during the pass: then nothing is stored for the event, which is handled again once the switch allows it (and only while it is younger than `maxAgeSecs`), and a debounced fire waits again. Otherwise the outcome is `started` and names the run.

Each outcome is stored per event and schedule, and a fire attempt is also the schedule's last fire. A due debounced fire that `self_trigger`, `too_deep` or `outside_window` stops is stored for the event only, as for an event without debounce; only `expired` is also its last fire. An event that starts nothing is also written to the audit trail with the reason. Each event is claimed with a lease of 5 minutes before it is handled, so two schedulers on one database never both handle it; waiting events are handled in the order they came, up to 200 per pass. A pass then fires only the debounced bursts whose deadline is before the oldest event still unhandled, whether the pass left it behind at the limit or another pass holds its claim; a later burst waits for the pass that handles that event, so a backlog over 200 events of one burst, or an event of the burst that another scheduler is handling, still gives one run, with the last payload. A claim left by a process that stopped holds such a burst back for at most the lease of 5 minutes, after which the next pass handles the event and the burst fires. The event counts as handled (`processed`) only once every schedule has handled it. When handling an event fails (a database error, or the module switched off or the kill switch turned on during the pass), the claim is dropped and the next pass handles it again. A debounced fire whose run could not be made for such a failure waits again, unless its schedule was paused, changed or deleted meanwhile: then its event is `refused` with *the schedule was paused before it fired* (or *changed*, *deleted*). When a new burst of the schedule started meanwhile, that burst keeps its own pending fire and the failed one does not come back: its event is `refused` with *the fire failed (&lt;error&gt;) and a later event of the schedule now waits*. The event a pending fire waits on is kept by `prune` until the fire is made; one removed all the same is `refused` with *the event was removed before it fired*. A process that stops while it handles an event leaves its claim; once the lease has run out, the next pass takes the event again. Every event is so handled at least once, and a retry does no work twice: a schedule that already has an outcome for the event is left alone, and a run made before its outcome was stored is found again by its key, so a retry starts no second run. The lease needs every process that shares a project store (the scheduler, `ax mcp remote serve`, the CLI) to run the same ax version: an older version does not know the claim and can handle a claimed event as well. An event that comes after a burst's quiet period ended, before a pass fired it, starts a new burst; the old one fires first. An event is stamped with its time before it is stored, so it can become visible only after a pass fired the burst it belongs to. Such an event, recorded from the burst's first event up to the deadline the burst fired at, is `debounced` with *its burst already fired without it* and starts no second run; one recorded after that deadline (a burst cut short by `maxWaitSecs`, for example) starts a new burst. Changing, pausing or deleting the schedule forgets the bursts that fired.

![ax mcp remote --help](/screenshots/cli-help-mcp-remote.png)

### Which run caused an event

An agent cannot trigger itself forever, because the events its work causes carry its run. That run sets the event's correlation id, its origin agent, and its depth (the run's depth plus one). A run started by an event carries the event's correlation id and depth. A workflow run starts a correlation of its own: the agent runs of its nodes carry the workflow run's id as their correlation id, and so do the events they cause, so a chain that passes through a workflow goes on under the workflow run's id. The event that started the workflow run names it in its row. An event caused by a run:

![ax policy quality](/screenshots/cli-run-policy-quality.png)

- `run.completed` and `run.failed`: the run that ended.
- `ax event emit` and `eventEmit` from inside a run: that run. The run comes from the process's identity (see [What a run may change](#what-a-run-may-change)), not from a variable it could change.
- A commit a run made in its own worktree, recorded when the run ends, once that commit reaches the project's checked-out branch with the same hash. This mark wins over a trailer.
- Else, a commit whose message has an `Ax-Run: <run id>` trailer naming a run that ax has stored, whenever the commit was made. A commit copied with a new hash (a rebase, a squash or a cherry-pick) is not recognised by the mark; its trailer is, so a person who lands an agent's work does not trigger that agent again. When a commit names several runs (a squash), the run with the greatest depth is the cause, the latest started on a tie. A trailer naming a run ax does not have is no cause. A trailer is trusted text: whoever can commit can name any run. That can only hold a run back (as a self-trigger or too deep) or make the event deeper; it never starts a run.
- A spec or plan revision, an approval or a memory write made by a process of the run through ax's local MCP server or one of the commands `ax remember`, `ax memory`, `ax specs`, `ax spec …` and `ax capture-git`. Only a process that still has the run's variables (`AX_RUN_TOKEN` or `AX_RUN_ID`) is checked. ax compares what those tables hold before and after the call, so a write another process makes at the same moment is counted as the run's as well; it is then held back as the run's own, never an extra run.

Any other change has no cause and starts a new chain at depth 0: a write made another way (a remote MCP server, another command, the database directly), a commit without either mark, and a change whose run was pruned.

![ax offline status](/screenshots/cli-run-offline-status.png)

### The payload in the prompt

A run that an event starts gets the schedule's `prompt`, then the event's type and source, then the payload as data in a fence of backticks longer than any run of backticks inside it, so the payload cannot close the fence. The payload is cut at 8 KiB, with a note of its full size. It is labelled as data, not instructions, and cannot change what the agent may do: grants are read from the stored agent only.

![ax plugins list](/screenshots/cli-run-plugins-list.png)

### No replay after a pause

An event older than `maxAgeSecs` (default one hour) when it is handled starts nothing; its outcome is `expired`. While the kill switch is on, the sources are not read at all. When the module is switched on again, or the kill switch is turned off, the sources move to now: specs, plans, approvals, memory and commits that changed meanwhile become no events. Events recorded with `ax event emit` while the kill switch was on wait, and are handled afterwards only while they are younger than `maxAgeSecs`. While the module is off, nothing can be emitted.

![ax policy stats](/screenshots/cli-run-policy-stats.png)

### Read what came of an event

`ax event list` (remote `events`) lists events, newest first, each with its source label, depth, correlation id and a summary such as *2 schedules: 1 started, 1 cooldown*. It filters by `--type`, `--outcome`, `--correlation` and `--from-run` (the run that caused the event), in the database, so `--limit` counts matching events. `--correlation` and `--from-run` take an id or its first 8 or more characters, as the admin shows ids; a shorter value is refused. `ax event show` (remote `event`) gives the payload and one row per schedule: each stored outcome with its reason, which names the run a `started` row made (for a schedule that starts a workflow, a workflow run: *workflow run <id> of workflow <w> is …*; `--json` and the admin give the row's `workflow`), and each schedule that listens for the type without one, with why: `paused`, `waiting` (not handled yet), `not_matched` (its filter) or `none` (it listened only after the event was handled). `ax run list --event <id>` and `--correlation <id>` (remote `runs` with `event` and `correlation`) list the agent runs an event or a chain started. A workflow run an event started is named in the event's row, and listed by `ax schedule history` and `ax workflow runs`; the agent runs of its nodes belong to the workflow run, not to the event.

![ax path](/screenshots/cli-run-path.png)

## What a run is given

When ax starts a run it builds project context for the task with the same engine as `ax preflight` and `ax_preflight`, and adds it to the prompt as reference material. A run gets what the agent names: its `rules` and `skills`, the bodies of its `specs` and `plans`, and the memories its `memory` selector names by tag (`tags`, `maxItems`). The team's rules and skills that always apply (`alwaysApply`) come with it. Nothing is added because the task text matches it, unless the agent turns matching on: with matching off, a CRITICAL rule that the task text, a glob or a recalled memory would have pulled in is left out too, and an empty task still gets the named context. The context has a token budget:

![ax preflight](/screenshots/cli-run-preflight.png)

```yaml
context:
  maxTokens: 8000   # the default
  required: false   # true: a run whose context cannot be built fails
  matching: false   # the default; true also adds the rules, skills and memories the task text matches
memory:
  tags: [release-notes]
  scopes: [global]  # without `project`, no memory of this project is read
```

Since phase 08 `matching` is off by default, for every agent: an agent that relied on the task text to pull in a rule or a memory gets it only when it names it, or sets `matching: true`. `ax agent preview <id> --prompt "…"` (remote `agentPreview`) shows the context a run would get, built by the same function, before anything runs.

![ax context](/screenshots/cli-run-context.png)

A run has no chat, so building its context writes nothing to the session notes, caches or memory of an interactive session; your own preflight answers stay the same. When the context cannot be built (a broken index, a rule the agent names that no longer exists), the run's history records `context failed: <reason>` and the run goes on without it. With `required: true` the run fails with that message instead.

![ax intel overview](/screenshots/cli-run-intel-overview.png)

Each run's context is sealed in a manifest: the resolved agent, the prompt, the trigger, the repository revision, the context with its hash, the rules and skills it matched, the budget report, the grants used and the variables passed. `ax run snapshot <run-id>` prints it as JSON, and the remote action `runSnapshot` answers it with the manifest id and hash; a run from before manifests shows its old snapshot, and a missing one is named (`run <id> has no snapshot`) instead of shown as empty. Its SHA-256 is stored with it and computes again from the body. Text that looks like a credential is replaced by `[redacted]` before it is stored: the prompt, the output, the error, the snapshot, every log line, run and workflow messages, workflow input, event payloads and audit detail. The redactor is the one ax uses for its own logs. It knows provider keys (GitHub, GitLab, Slack, AWS, OpenAI and Anthropic `sk-` keys and others), bearer tokens, `password=`-style pairs, JSON Web Tokens, private key blocks (also when a run prints one line by line) and passwords in URLs; ids and commit hashes stay. Grant names such as `env:GITHUB_TOKEN` are kept in the snapshot, because their value is never a secret. Because the store holds no credential, nothing read from it does either: every `ax_orchestration` answer and the YAML and vendor exports of an agent are checked by a leak test with ten credential shapes, and `ax run show --json`, `ax run snapshot --json`, `ax run logs` and `ax agent export` by a run of the headless binary. Definitions (agents, schedules, workflows) are the owner's own text and are not redacted. A prompt is stored redacted too, and the run is given the stored prompt, so a token typed into a prompt never reaches the agent.

![ax policy stack](/screenshots/cli-run-policy-stack.png)

A run that may write files in a Git repository works in its own worktree under `.ax/runs/<run-id>`, so two runs cannot damage each other's files. Your working tree is not touched. When the run ends its worktree is removed (`git worktree remove --force`, then `git worktree prune`). It is kept when the agent sets `executionPolicy.keepWorktree: true`, or when the run did not complete and left changes, so you can look at them; the run's `workdir` names it. Prune removes kept worktrees of runs that ended before its cutoff.

![ax savings](/screenshots/cli-run-savings.png)

```bash
ax run replay <run-id>
ax run replay <run-id> --mode latest
ax run diff <run-id> <replay-id>
ax run prune --days 30
```

Replay is the remote action `runReplay` (`id`, `mode` `original` or `latest`, optional `vendor` and `acceptUnenforced`) and **Replay** in a finished run's detail in ax-admin, which asks first. It needs the right to start runs, starts the replay without push or deployment permission, and is audited as `run.replay`. A replay uses none of the agent's grants by itself, so on a runtime that cannot enforce the agent's restrictions (Claude Code) it is blocked as a run without grants is. The person who asks for it can accept that for this replay only, as for a manual run: `ax run replay <run-id> --accept-unenforced` (remote `acceptUnenforced: true`, operators only, audited as `run.accept_unenforced`). The replay then also gets the variables the agent holds `env:` grants for; push and deployment stay off whatever is accepted, since a replay never uses a `git` or `deploy` grant. The context is reproduced; a model may still answer differently.

![ax telemetry](/screenshots/cli-run-telemetry.png)

### Retention

The service prunes by itself, at most once an hour. Unless you change it:

![ax budget simulate --help](/screenshots/cli-help-budget-simulate.png)

| What | Kept for |
|---|---|
| Logs, snapshots, sealed manifests, output and kept worktrees of finished runs; handled events | 90 days after the run ended (or the event was recorded) |
| Finished run rows with their state changes, run tokens, write marks and budget ledger rows; finished workflow runs with their nodes once none of their runs is left | 365 days after the run ended |
| The audit trail | Never pruned automatically |

A run that has not finished is never pruned, and neither is a run whose workflow run has not ended. A budget period is at most a calendar month, so the ledger rows of a run go with it; the cost per agent then covers the runs that are kept.

![ax bridge inbox](/screenshots/cli-run-bridge-inbox.png)

```bash
ax run prune                                      # the retention that applies
ax run prune --auto-days 30 --auto-run-days 730   # change it; 0 turns one off
ax run prune --days 30 --run-days 400             # prune now
```

`replay` runs a finished run again: `original` uses the agent and the context exactly as that run's manifest holds them, without building the context again; `latest` uses the agent as it is now and builds the context again. A replay never has push or deployment permission, uses none of the agent's grants (no `env:` variables either), and a runtime that cannot enforce that may not replay. `--vendor <v>` replays with another vendor only when the vendor matrix says that vendor runs without a person (`nonInteractiveExecution` is `supported`); otherwise it is refused and the cell is named. The context is reproducible; the output is not, because a model may answer differently. `prune --days` removes logs, snapshots (with their hash) and output of runs that ended long ago, and their kept worktrees, and keeps the run rows and their state changes; `--run-days`, like the automatic run retention above, also removes finished run rows with their state changes and ledger rows. The audit trail stays. It also removes handled events older than its cutoff, except the event a debounced fire still waits on, and the record of debounced bursts that fired before it. A replay of a pruned run is refused when you ask for it: `run <id> has no snapshot (pruned)`.

![ax offline prune --help](/screenshots/cli-help-offline-prune.png)

## What a run may change

Every orchestration change passes one gate: in `ax agent`, `ax run`, `ax schedule`, `ax workflow` and `ax event`, in the remote tool, in `ax_settings`, in `ax_policy_manage` for agents and in `ax policy enable` and `disable` for an agent. Each operation has a class, and who asks decides which classes are allowed:

![ax policy enable --help](/screenshots/cli-help-policy-enable.png)

| Class | Operations | Owner, remote admin | Agent run |
|---|---|---|---|
| Read | list, show, logs | yes | yes |
| Stop | kill switch on, cancel | yes | yes |
| Run self | emit an event | yes | yes, when its run is known |
| Author | change an agent or workflow, start a run | yes | no |
| Operator | approve, kill switch off, budgets, enable or disable an agent, schedules, the module switch, grants, accept unenforced restrictions, prune | yes | no |

A remote credential without the admin grant is not offered the orchestration tool at all.

![ax pricing](/screenshots/cli-run-pricing.png)

A refusal names the operation (`a run cannot turn the kill switch off; ask an operator`) and is written to the audit trail with the run.

![ax offline doctor](/screenshots/cli-run-offline-doctor.png)

ax knows a process is part of a run without trusting its variables. Each run's process gets `AX_RUN_TOKEN`, a random token whose SHA-256 is stored while the run is active and removed when it ends. A process that unsets the token and `AX_RUN_ID` is still found: on Linux and macOS by the process group the run started it in, on Windows by the run's named job object, but only from inside the run's own project: from another directory, a Windows process that unsets both variables is taken for the owner (this Windows path has not been tested on Windows yet). A process that leaves its run's process group on purpose (`setsid`) is not found this way. The run a process belongs to comes from its token, then from its process group or job; `AX_RUN_ID` alone names a run only while that run is active, so a process cannot borrow a finished run's id to reset the depth of the events it emits. When the project store cannot be read during this check, or the run a process names is no longer active, the process is treated as a run whose id is unknown, never as the owner: only reading and stopping are allowed. It cannot emit an event, because an event without its run as the cause would start a new chain at depth 0. `ax settings` asks who it is only to change an `orchestration.*` setting, and refuses that change when the project store cannot be read. Any store error counts, such as a lock or an unreadable file, and trying again once the store can be read works.

![ax settings --help](/screenshots/cli-help-settings.png)

This is a gate, not a sandbox. It stops an agent from changing orchestration through ax. It does not stop a process from changing files the operating system lets it write.

![ax affected](/screenshots/cli-run-affected.png)

## ax-admin and remote MCP

![ax-admin: the Orchestration overview with readiness, health and run figures](/screenshots/ax-admin-page-agent-overview.png)

A remote ax offers the tool `ax_orchestration` to a credential with the admin grant. ax-admin uses it for the pages of the **Orchestration** group: Overview, Schedules, Workflows, Runs, Events, Workers, Vendors, Budgets and Audit trail. The group appears only while the module is on. Agents are on one page, under **Policy > Agents**, because an agent is a policy file: its Definition tab shows the file, and its Run, Schedules, History and Logs tabs show what it runs with, its schedules, its versions and its runs. While the module is off those tabs say so and make no call.

![ax costs](/screenshots/cli-run-costs.png)

- **Overview** says whether runs can execute here: the module, the orchestration service, the vendor runtimes found and the kill switch, each with what is missing. Its **Health** card shows each part of the health model (see [The orchestration service](#the-orchestration-service)) with the server field it comes from. Below that come the run figures: running, queued, waiting for approval (with how many wait in workflows), blocked, recent failures, success rate, cost, enabled agents and schedules, and the next scheduled runs. Each figure names the server field it comes from. A figure the server did not send reads *not reported*, never 0. A cost the runtime did not report is *unknown*, never $0.00. Running, queued, waiting for approval and blocked are counted over every run; recent failures, success rate and cost count the latest runs only, and the page says how many and which figures. A blocked run (one a gate refused before it ran, with the message `blocked: <reason>`) is counted as blocked only: it is not a failure, it is left out of the success rate, and it has no cost to be unknown. *Unknown cost* counts finished runs that started.
- Every list is one kind of table. A column head sorts. A search box looks in the text columns and a filter narrows to one value of a column. The table is a virtual list: its scrollbar spans every row at once and only the rows in view are drawn, so there are no pages to turn and nothing to load more of. **Open** shows a row in a drawer: a run's state changes and output, a schedule's next fire times, a workflow run's nodes, an event's payload, a vendor's capabilities. Events and the audit trail load the latest 200 entries, and the footer says so when older ones are not shown. Runs counts every run that matches, filtered by the server (see [Run an agent](#run-an-agent)), and reads only the hundred runs in view, at their offset; dragging to the end reads only the oldest. An agent's own runs tab does the same. On Runs, rows can be selected and cancelled together; that asks first and names how many active runs it stops.
- **Schedules** says, for each schedule, the server's description in words and its last fire. When the last fire of an enabled schedule was refused, its status is a *Not firing* badge with a warning mark, with the server's sentence below it: *Not firing: <reason> — <advice>* (an older server sends no sentence; the admin then shows *Not firing: <reason>* and the drawer adds what to do, for example *Enable the agent, or pause this schedule*). The Status column filters on *Not firing* and *finished*. An enabled *once*, cron or interval schedule that the server plans no fire time for (`nextFire` is null and `nextFireError` is null: a *once* that fired, or a cron or interval whose next time would fall after its `endAt`, also while that end is still ahead, such as a daily 09:00 cron that ends today at 17:00 once today's 09:00 fired) is *finished*, with the reason below it, the same words the drawer's next fire times and the agent editor's next fire use for it: *No fire time left: the once time has passed.* for a *once* (*No fire time left: its time falls outside its start and end.* for a *once* stored, before that check, with its time before its *Starts at* or after its *Ends at*; the editor now refuses such a *once*: *The once time must lie between Starts at (startAt) and Ends at (endAt).*); *No fire time left: its next time would fall after its end (endAt).* for a cron or interval with an `endAt`; otherwise *No fire time left.* Event, startup and manual triggers have no fire time of their own and are never finished. An enabled schedule whose next fire the server cannot work out (`nextFireError`: a stored zone or cron expression that no longer parses, saved before a check that refuses it now) is not finished: the list still loads, its status is *Not firing* with *Not firing: its next fire time cannot be worked out: <error> — fix the schedule or pause it* below it, and the drawer and the agent editor say the same sentence instead of next fire times. **Next run** is the server's planned next fire (`nextFire`), the first time the drawer's next fire times list: a stored time more than 90 seconds late that the missed policy skips (skip, start again from now) is not shown, and a time that passed without a fire and still fires reads *(overdue)*, with the full note (*overdue: passed without a fire; the scheduler fires it on its next pass once it runs*) as its description. A paused schedule has no next run. The drawer shows the same sentence, then *Refused at <time>.*, then the fire's facts. It describes that fire, and saving or resuming the schedule clears it. A fire held back by a cooldown or by `maxRunsPerHour` is not a problem: the schedule stays active and its drawer notes *Last fire held back by cooldown: <reason>* (or *by maxRunsPerHour*). **Duplicate** (in the row and the drawer) makes a paused copy. **Upcoming** lists the fire times of every enabled schedule from now to the end of the seventh day (today included), as a list or a week calendar that show the same days, each in your zone and on the schedule's own clock, with clock changes said in words; a read that fails says so with **Try again**, never as an empty list. An enabled schedule the server cannot plan is named in a warning above the times, *<id>: its next fire time cannot be worked out: <error>*, and the other times stay listed; the Overview's next runs say the same. The schedule editor has the fields of each trigger kind, the event fields above among them, and offers the event types the server lists plus a custom type; it starts a new schedule with missed set to `runOnce`. A refused save shows the server's text and keeps the draft. The agent editor's **Scheduling** section shows the same status for each of the agent's schedules, with its description and its next fire in your zone and on the schedule's own clock. The Overview's **Next scheduled runs** lists the next ten fire times of the coming seven days the same way; a read that fails says so with **Try again**.
- **Events** lists recorded events, newest first, with their source label (outside sources read *external: …*), correlation id, cause, depth and outcome summary, filtered by the server. An event's drawer shows the payload and one row per listening schedule with its outcome, reason and run. The page lists the event types that exist and what records each.
- **Budgets** lists each limit with its kind, used and remaining, and the cost per agent, and lists, adds, changes and removes the limits per scope (project, agent, schedule, workflow, vendor, installation) and period (UTC day, ISO week, calendar month). The form checks the numbers and the target and asks before it saves; a change keeps the scope, target and period. A refusal shows the server's words, and a list that cannot be read shows the error, never an empty page. Limits that cannot be read are shown with their file and text, with a button to clear them.
- **Audit trail** is `ax audit`: who changed, started or stopped what.

The switches are enable, run, pause, resume, approve, cancel, retry and the kill switch. Each one runs once, even when clicked twice. A refused action shows the server's reason, and a refused list shows the error with **Try again**, never an empty list. The Run tab shows what an agent resolves to (vendor, model, layers, skills, rules, tools, context, permissions, budget). An agent is edited in one editor (see *The agent editor* below), and **From a template** installs a template; a schedule is made in a form that describes the cron expression in words and previews the next fire times and a calendar; a workflow is made in the designer (see *The workflow designer* below).

![ax skill audit --help](/screenshots/cli-help-skill-audit.png)

- **Start** (a workflow) opens a form first, for the input; an empty one is allowed. The form sends once and closes only when the server accepted it; a refusal is said and the form stays.
- **Run** (an agent) opens the run dialog. It takes the prompt (empty is allowed) and a vendor, offering only vendors that can run on this machine. Below them is the preview for that prompt and vendor, read again shortly after either changes: whether it is ready to run, each control with what the runtime does with it, the cost bound, the limits, and the context the run would get. **Run** stays disabled, with the reason beside it, while the stored agent does not pass the checks of a save (`agentValidate`), while the preview is being read or could not be read, or while something keeps the agent from running. A check, the vendors or the preview that could not be read shows the reason and **Try again**, which reads it again (the preview for the prompt and vendor in the dialog). When the vendors could not be read, **Run** says so (*The vendors could not be read: …*), not that no vendor can run, and the preview says there is none without a vendor. When the agent restricts something the runtime does not enforce and holds no grant for it, the dialog names those controls and asks to accept them for this run (`acceptUnenforced`). Only an operator can, and the acceptance is audited. While **Run** is in flight, Escape, a click beside the dialog and the close button do not close it. After **Run** the dialog shows the run's state and follows it until it is over; a refusal is shown with the server's words and the dialog stays.
- A schedule's **Edit** opens the stored schedule in the same form; saving stores a new version and keeps the fields the form does not show: `maxConcurrent` (shown only when overlap is *run in parallel*), `catchUpLimit` (shown only when missed is *catch up*), and the stored window (`startAt`, `endAt`) when the browser cannot read the schedule's timezone: such a field shows empty, and left empty it goes back as stored, so the window is not cleared. A *once* time is entered on the clock of the schedule's timezone, not the browser's. **Delete** asks first, for a schedule and for a workflow.
- A new schedule, workflow or agent is saved with `create: true`, so a taken id is refused and said (*That id is taken*), never overwritten. A change is saved with `basedOn` the version it started from. An open editor keeps the text and the version it opened with, also while the page around it refreshes. A read that fails while a draft is open is said above **Save**; the draft stays. When the module is switched off elsewhere, an open schedule or workflow draft stays on screen with **Save** disabled, and the editor says, above **Save**, that it can be saved once the module is on again. When it is switched off in this window (Settings), the Schedules and Workflows pages and an agent's Schedules tab go away with the module, and a schedule or workflow draft open there goes with them. Each of these editors reads again every 10 seconds (an edit its stored data, a new schedule or workflow the list, a new agent from a template the templates), so it sees the module go off elsewhere; **Install** is disabled with it. When that read fails, the editor says so above **Save** and says the module state as the last one read (*Orchestration was off at the last good read*). When another version was stored meanwhile, the save is refused (*A newer version is stored*). **Reload and compare** shows the stored version beside your draft. **Take the stored version** replaces the draft. **Keep my changes** saves your draft over it on the next save.
- A schedule's status is what it does, not only its switch, checked in this order: *paused* when it is switched off; *not running: kill switch* or *not running: no host* when the kill switch is on or the orchestration service does not run; *Not firing* when its last fire was refused or the server cannot work out its next fire (`nextFireError`); *finished* when it is a *once*, cron or interval schedule that the server plans no fire time for (an older server that sends no `nextFire`: no stored next fire time); otherwise *active*, or *enabled; host not reported* when the overview did not say whether the kill switch is on or the service runs.
- **Workers** says whether the service runs (*Host: running* or *Host: absent*); with no host, runs are recorded but not executed, and Runs, Schedules and Workflows say so above their lists (not while the module is off: then nothing new is recorded). **New schedule** needs the list of agents; when that read is refused it shows the error with **Try again**, not an empty form. Once the form is open, a later read of the agents (a row action reads it again) that fails is said above **Save**, and the form and its draft stay; a newer list does not empty it. While no agent is chosen the select says *Choose an agent*, so an agent from a newer list can be picked. The Run tab follows the agent's latest run: when a new run starts, its output replaces the old one. A run's drawer asks every 3 seconds for the log lines after the last one it has, at most 500 at a time (and at once again while more follow), and stops asking once the run has finished and its output is read. When one of those reads fails after a good one, the state, the state changes and the output read so far stay, with an alert above them: *The run could not be read again: <reason>. This is the last read, from <time>.* The drawer goes on asking, and the alert goes once a read succeeds again; a first read that fails shows the error and **Try again**. The **Runs** list and an agent's **Logs** tab, read again every 5 seconds, do the same: a failed read keeps the last list and the run that is open on it, with *The runs could not be read again: …* above it. A vendor capability shows its source: a documentation link, or the recorded run.

The server records runs, and the orchestration service in that same server executes them.

![Users & roles: what a connection may do is decided by the server](/screenshots/ax-admin-page-system-settings-section-users-roles.png)

### The workflow designer

![ax-admin: the workflow designer with an agent node and an approval node](/screenshots/ax-admin-detail-workflow-designer.png)

**New workflow** and a workflow's **Edit** on the Workflows page open the designer: a canvas, a configuration panel, a list view of the same graph, and the source.

![A session opened from the call log](/screenshots/ax-admin-page-activity-logs-open.png)

- **Add** places an agent, approval or wait node (keys A, P and W). A new node gets a free id (`agent-1`), its defaults (a wait of 60 seconds) and a place right of the others.
- Drag a node to move it. Drag from its round port onto another node to connect them: the node you drop on needs the one you started from (`needs`). A connection that would make a cycle, a node needing itself or a need that is there already is refused, and the line above the canvas says why. With the keyboard, select a node, press C (or **Connect**), then press Enter on the node that needs it; **Add a need** in the panel does the same.
- Click or press Enter on a node or connection to select it. Delete (or **Delete selection**) removes it; removing a node also removes it from the needs and guards of the others. The arrow keys move the selected node (Shift for bigger steps). Escape clears the selection or stops connecting.
- **Auto-layout** (L) places every node again: layers from left to right in the order the nodes need each other, ordered to cross as few connections as it can, with room for the guard labels. Drag the background to pan, use the wheel or **Zoom in**, **Zoom out** and **Fit** (+, - and 0) to zoom.
- **Started by**, above the canvas of a stored workflow, lists the schedules and events that start it. Each one shows its kind (*cron*, *event* and so on), its trigger in words and its status as the Schedules page says it, all as text: *paused*; *not running: kill switch* or *not running: no host*; *Not firing* with its reasons, the refused last fire and a next fire time that cannot be worked out (both when both hold); *finished* with why it has no fire time left; *enabled; host not reported* when the kill switch or the host could not be read; and *active* only when it fires. A workflow nothing starts says so. When the schedules cannot be read, it shows the error, or the last list read with a note that it is the last one. It never shows that nothing starts the workflow.
- Positions are stored in the workflow's `layout` block, so a workflow opens as it was saved. Moving a node, connecting or removing stores the place of every node on screen.
- The panel edits the selected node: its id (followed into needs, guards, layout and the `{{nodes.<id>.output.<field>}}` mappings in every prompt; only that exact id, not an id that starts with it), the agent, prompt, vendor, model, timeout, retries, cost limit and output schema (as JSON) of an agent node, the timeout of an approval node, and the seconds of a wait. A selected connection, and a node with needs, edit the guard: always, an outcome (`completed` or `failed`), or a field of the needed node's output with a comparison and a value. With nothing selected, the panel edits the workflow's id and name; declared inputs are edited in the source. A stored workflow keeps its id: while one is edited, its id field is read-only, as the schedule form's is, and a source that names another id holds **Save** with *A stored workflow keeps its id: this one is <id> …*. To store a workflow under another id, create a new workflow.
- A field guard starts without a field and says so: its label reads *if review.(no field chosen) = ""* until a field is chosen. **Field** offers the fields the needed node's output schema declares. **Comparison** is the one the server applies: without `op`, `eq` when there is a value and `exists` when there is none; `exists` has no value. **Value** is read as JSON when it is JSON (`3` is a number, `true` a boolean, `["a","b"]` a list, which `in` needs) and as text otherwise (`ok` is the text *ok*; `"3"` in quotes is the text *3*). The box keeps what you type. `null` is refused with why: the server reads a JSON `null` as no value at all, so type `"null"` in quotes for the text *null*, or choose `exists`; until then **Save** waits, as for a number that does not read. A `null` in the source is read as the server reads it, as a key that is not there: `"field": null` is no field guard but an outcome guard, a `"value": null` without `op` is `exists`, and a comparison without a value is labelled *(no value)*.
- A number, output schema or node id that does not read yet stays in its field with its problem, and **Save** waits until it is fixed or cleared; the line under Save names the field. A node id is checked as you type (an id that does not read or is taken) and applied when you leave the field or press Enter. Selecting another node shows that node's own values: text typed for one node never shows on another.
- A guarded connection is drawn dashed with its guard in words on it, such as *if review completed*. **Dependency view** (D) marks the ancestors and the dependants of the selected node with the words *ancestor* and *dependant*. Nothing is said by colour alone: a selected node reads *selected*, a node with problems *2 problems*.
- **Graph as a list** lists every node with the connections into it, as buttons that select them, for screen readers and keyboards.
- **Check** runs `workflowValidate` and shows every problem on its node or connection and in a list below the canvas; a problem in the list selects what it is about. A refused save shows the same problems. An answer is shown only for the canvas it checked: a change made while a check is on its way drops its answer, so press **Check** again. A refused save checks the refused workflow at once, also while a **Check** is on its way.
- **Edit** opens the stored workflow as `workflowShow` reads it. When the stored body has keys this ax does not know (written by another ax version or by hand), they are left out of the canvas and the source, and **Keys ax does not know** above the canvas names each one with its path (`unknown key: nodes[0].tint`). A save stores the workflow without them, so **Save** first asks *Save without the unknown keys?*: **Keep editing** stores nothing, **Save without them** stores the new version without them. To keep them, close without saving and use the ax version that wrote them. After a refused save, **Reload and compare** reads the stored version the same way and names its unknown keys; **Take the stored version** and **Keep my changes** make that version, and its unknown keys, the ones the next save starts from, so **Save** asks about the keys of that version and not about those of the version first opened.
- **Close**, **Edit** on another row and **New workflow** ask *Discard the workflow changes?* while the canvas or the source has changes that are not saved: **Keep editing** keeps the draft, **Discard** drops it. Without changes they close or open at once. Closing or reloading the browser tab with changes warns too. **Edit** reads the workflow first: when two **Edit** clicks cross, the last one clicked opens. While a save is on its way (*Saving…*) the canvas, its panel, the source and **Check** are locked, and **Close**, **Edit** and **New workflow** wait for the save to finish; what is stored is what was shown when **Save** was pressed, and the answer closes only the designer that saved.
- The source shows the canonical form as JSON or YAML (**Source format**). Edits in either view change the canvas, and edits on the canvas rewrite the source. Comments and key order are not kept. While the source does not read, the canvas shows the last version that did and cannot be edited, and the format cannot be switched.

### A workflow run on the canvas

**Open** on a row of **Workflow runs** shows that run on the graph it was started with (`workflowRun` sends that definition as `workflow`, so a later change to the workflow does not move it), at its stored positions or laid out automatically. The graph is read-only.

![ax history today --limit 1 shows one request and the line with the cursor of the earlier page](/screenshots/cli-history-pages.png)

- Each node says its live state in words on its second line, beside its kind: *Pending*, *Queued* (its run waits for a worker), *Running*, *Approval required* (an approval node, or an agent node whose run waits for run approval), *Blocked*, *Completed*, *Failed*, *Skipped* or *Cancelled*. The border colour follows the state, but the words are always there. A blocked node shows its reason (*Reason: over budget: …*), a failed node its error (*Error: …*), and a node with structured output a short summary of it.
- While the run is `running` it is read again every 3 seconds; once it ended it is not. A first read that is refused or gets no answer shows the server's error and **Try again**, never an empty graph. When a later read fails, the run stays on screen as it was last read, with an alert above it: *The workflow run could not be read again: <reason>. This is the last read, from <time>.* A question that is open stays open with what was typed in it, and the alert goes once a read succeeds again. The **Workflow runs** list, read again every 5 seconds, does the same: a failed read keeps the last list and the run that is open on it.
- Select a node (click it, or focus it and press Enter) to see its state, reason or error, output, attempt and agent run, with what can be done with it:
  - **Approve** (A) and **Reject** (R) on a node that waits for approval in a run that goes on. Approve asks first; Reject asks for a reason of at most 2000 characters, and says under the field how many are used (*12 of 2000 characters.*), counted as the server counts them: without the whitespace the server trims around the reason (the Unicode White_Space set, so a byte order mark counts), and one character per Unicode character, so an emoji is one. The field never cuts what is typed or pasted: over the limit, the dialog says by how much under the field (*100 characters over the limit.*, which also describes the field to a screen reader) and holds Reject until the reason is shortened. A screen reader hears only the crossings: *Too long: Reject is held.* when the reason goes over, and *Within the limit: Reject is available again.* when it comes back. When the server refuses the Reject, its dialog stays open with the reason and says why; Cancel closes it. When a read shows that the node no longer waits for approval (approved or rejected elsewhere, or the run ended), the question closes and says so: *gate is no longer waiting for approval: it is completed now.* The same holds for Cancel run once the run has ended. The node fails with *rejected by <who>: <reason>*, and what needs it is skipped unless it tests that failure.
  - **Retry** (T) on a failed, blocked or cancelled node: a new attempt, as `ax workflow retry`.
  - **Cancel run** (X) while the run is `running`, after a question. Its running nodes are stopped, no further node starts, and the run ends `cancelled`.
- Each action runs once, even when clicked twice, and is busy while it runs. A refused action shows the server's reason beside the canvas.
- **Nodes as a list** lists every node with its state, reason or error and output in words, as buttons that select them, for screen readers and keyboards.

### The agent editor

![ax-admin: an agent with its Run tab open](/screenshots/ax-admin-detail-agent-run.png)

**Edit** on an agent's Definition tab, and **New agent**, open one editor for the whole agent. It saves the policy file through `ax_policy_manage`, the one write path: a new agent with `create: true`, a change with `basedOn` the version it opened. Keys ax does not know are kept, in their place; a key that is a whole number (such as `2024`) keeps its value but moves before the other keys, as the browser orders such keys first. The editor has these sections: General, Instructions, Context, Skills and rules, Specifications and plans, Vendor and model, Permissions, Execution, Scheduling, Budget, Version history and Advanced. **Edit as Source** shows the frontmatter as YAML or JSON beside the body; a text that does not read names its line and blocks **Save**, and the form keeps its values until the text reads. A YAML alias (`*name`) does not read: write the value itself, and quote text that starts with `*`. The name of a stored agent does not change here: a source with another `name` blocks **Save** and points to **Duplicate**.

![A rule opened, with the rules and skills it names](/screenshots/ax-admin-shared-policy-item.png)

- A new agent starts restrictive: approval before it runs, a 30-minute timeout, 20 turns, the machine's default cost cap (filled in when it is read after the editor opened and nothing was changed yet, also into the source text in source mode; when it cannot be read, the editor says so until a cap is set under Budget or in the source, and the agent has no cap until then), files read-only, no network, Git commit, push and deploy off, no tool list (all tools of the runtime), and `context.matching` off.
- While the module is on, Skills and rules, Specifications and plans, and the memory tags are pickers over what the project has (`contextOptions`), with a search box and, for rules and skills, a scope filter. A selected item says whether it is *set here* or *inherited from* the layer that sets it (after a preview). A name the project does not have is said, and the save is refused until it exists or is removed.
- **Vendor** lists the vendors ax knows, each with its readiness: *Runnable here*, or *Not runnable* with the reason (not installed, or no runtime for it here). Authentication is never checked. A vendor that cannot run here can still be stored. The model is free text: ax has no model catalog.
- **Preview** shows the draft as it would run, before it is saved (`agentPreview` with the draft): whether it is ready to run and what keeps it from running (including *the draft has changes that are not saved; a run uses the stored vN*), each control with what the runtime does with it, the cost bound, the limits, and the context a run would get for the task text, built by the function a run uses. A change after the preview marks it as old. A preview that fails is said there and does not block **Save**. When the vendors cannot be read, the Preview section says so with the reason and offers the agent's own vendor only.
- Permissions has **Check enforcement**: for the vendor, each restriction reads *Enforced by the runtime*, *Cannot be enforced on this runtime: an instruction only*, or the vendor's own claim (*Claimed, not verified*), and *Not restricted* when the agent restricts nothing there. Grants and vendor overrides are shown, and edited in source mode.
- While the module is off, Vendor and model, Permissions, Execution, Budget and Scheduling are stored as fields with a note that nothing runs; the pickers, readiness and preview are not shown, and no orchestration call is made. The editor follows the module while it is open: switched off elsewhere, it keeps the draft and still saves.
- Closing the editor with changes that are not saved (Escape, a click beside it, **Cancel** or the close button) asks *Discard unsaved changes?*; **Keep editing** goes back to the draft. Closing or reloading the browser tab then warns too. Escape in a dialog over the editor closes that dialog only, and in a search box with text it clears the search (also the template search of **From a template**). When a button that had the keyboard focus goes away (**Take the stored version**, **Keep my changes**), the focus moves to the section heading or **Save**, and stays in the editor. The command palette (Cmd/Ctrl+K) does not open while the editor or another dialog is open.
- A number field that does not read (*At least 1*, *A whole number*) keeps its text and its problem when you switch sections or to source mode, and blocks **Save** until it is fixed, or until the value under it is replaced (in source mode, or by **Take the stored version**).
- While **Save** is in flight the editor is read-only and does not close: Escape, a click beside it and the close button do nothing, and **Cancel** is disabled. So nothing typed after the click is lost, and the answer can never close an editor opened after it.
- A save over a newer version is refused (*A newer version is stored*); **Reload and compare** shows the stored version, **Take the stored version** replaces the draft, also the text of a number field that is on screen, and **Keep my changes** saves the draft over it.
- **Scheduling** lists the schedules that run the agent, each with the status the Schedules page shows, *Not firing* with the server's sentence included. **Edit** opens the schedule editor of the Schedules page for that schedule, and **Add schedule** opens it for a new schedule with this agent chosen, each in a dialog over the agent editor; after a save the list is read again. While that dialog is open the agent editor under it cannot switch sections, change to source mode, take a stored version or save, so nothing there drops the schedule form. The schedule form is a draft of its own and does not count as a change of the agent: closing it with changes (Escape, a click beside it, **Cancel** or the close button) asks *Discard the schedule changes?*, and while its **Save** is in flight it does not close; closing or reloading the browser tab with changes in it warns too. When the module is switched off elsewhere while it is open, the form stays open with its text, says that the module is off, and disables its **Save**. When it closes, the keyboard focus goes back to **Add schedule** or **Edit**, or to the agent editor when that button is gone. An answer that holds no list of schedules is said as such, never as *No schedule runs this agent*. A new agent is saved first; with the module off the section says that nothing runs, and for a key that is not offered `ax_orchestration` it says that the schedules are read through agent orchestration, which is not offered to this key.
- **Version history** lists every stored version, newest first, with who saved it and when. **Compare vN** shows that version beside the stored one; **Restore vN** asks first, then stores it as a new version (`agentRestore` with `basedOn` the version the editor opened): no version is removed. A project agent's restore writes that version's file as it was, also the keys ax does not know (such as Claude Code's `permissionMode`); only the switch and the review status stay as they are. A restore after someone else saved is refused with *A newer version is stored*.

On the Agents page, while the module is on, **From a template** opens the templates: search by name, description or tag, read a template's definition before installing, and choose the new agent's name (a free one is proposed; a taken name is said before the install). **Install** adds it, off and with no permissions; **Install and customize** also opens it in the editor. The dialog says which vendor the agent gets: the machine's default runtime, or none when the machine sets none. **Duplicate** on an agent copies its definition to a new agent under a name you choose; the copy is off and its history starts at v1 (`agentClone`). With the module off, neither is shown, and a templates dialog that is open when the module goes off elsewhere says so and disables **Install**. While **Install** or **Duplicate** is in flight, its dialog does not close and **Cancel** is disabled.

![A search result opened as a symbol](/screenshots/ax-admin-page-code-search-open.png)

Reads that ax-admin makes with an admin key (a client that names itself `ax-admin`, calling a tool or action that only reads) leave no trace in the project's activity: no call row in the usage database, no session event and no line in the verbose log, so the admin's polling does not fill the Call log. Its changes, and any call from another client with the same key, are recorded as before.

![ax-admin Usage: plan limits according to Claude, the same week in ax's tokens, and the top threads](/screenshots/ax-admin-detail-usage-limits.png)

A remote credential with the admin grant is audited as itself (`key:<id>`, or the member it was issued to), not as a shared name. It changes project agents only: enabling, disabling or saving a global agent is refused with `global agents are changed on the machine (ax agent …)`.

![Adopting a global rule whose id the project already has asks first](/screenshots/ax-admin-shared-routes-replace.png)

## What is not there yet

- Remote workers. Runs execute on the machine that holds the project's service lease.
- Replication of agents, schedules and workflows.
- Isolation stronger than a worktree: network, filesystem and Git restrictions are checked, not sandboxed, so a runtime that cannot enforce them is refused.
- A local (stdio) MCP tool for these commands.
- Adapters for vendors other than Claude Code.
- A cost cap that stops a run while it runs: the agent's `budget.maxCostUsd` is checked after the run (`cost cap (post-hoc)`).
- A recorded run with a real Claude Code runtime: the Claude Code adapter is tested with stand-in runtimes only, and its capabilities stay `not_verified`.
- Webhook, file-watch and push event sources. File changes outside Git and pushes to a remote emit no event by themselves; call `ax event emit custom.<name>`.
