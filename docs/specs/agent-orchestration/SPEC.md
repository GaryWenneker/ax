# Agent orchestration: registry, scheduling, execution and workflows

Status: **draft, not approved.** Captured on 2026-11-29 from the owner's request ([REQUEST.md](REQUEST.md)). Spec approval: not obtained. No implementation may start from this draft; approval is a person ([spec-driven](../spec-driven/SPEC.md), lifecycle step 3).

Plan: [PLAN.md](PLAN.md).

This is the master spec. It holds the architecture facts, the decisions, and one row per requirement. Each slice in the plan gets its own detail spec with executable scenarios (inputs, expected outputs, error cases) before its code is written, the way `remote-admin-settings-rest` did with `SPEC-D`, `SPEC-E`, `SPEC-F`.

## Goal

Ax holds the definition of a custom agent once, exports it to the vendors that can take it, runs it through the vendors that can run it, schedules it, and records what happened. Ax does not become a coding agent. It gives existing agents their context and decides when and under which limits they run.

## Not in this spec

- A model runtime, a tool-calling loop, or a chat product. `ax-agent` keeps its terminal runner; it is not extended into a vendor.
- Primary election or failover. Replication has one configured Primary today and that stays.
- Exactly-once side effects. Dispatch is durable and idempotent; an uncertain outcome is recorded as `unknown_outcome` and reconciled by a person or a rule.
- UI automation of a vendor, or any undocumented vendor API.

## Existing architecture (verified 2026-11-29, ax 10.1.2, 38 crates)

| Area | What exists | Where | Verdict |
|---|---|---|---|
| Project store | SQLite `.ax/ax.db` through sqlx; versioned migrations; graph, memory, policy rules and skills, agent sessions and turns, ship state | `ax-db` (`migrations.rs`, `schema.rs`) | Reuse for project-scoped definitions and run records |
| Machine store | `~/.ax/global.db`: members, roles, clients, scopes, node credentials, audit, company policy | `ax-global-db` (`access.rs`, `policy.rs`) | Reuse for global agents and for authorization |
| Usage store | `~/.ax/usage.db`: usage events, call log, working context, durable transcripts, documents and checkpointed tasks, prices | `ax-usage` (`store.rs`, `durable.rs`) | Reuse for usage and cost; durable tasks are the model for resumable steps |
| Specs and plans | `specs`, `spec_revisions`, `plans`, `plan_revisions`, `approval_events`, `workstreams`, `plan_selections` in `ax.db`; uncapped append-only revisions with content hash and `based_on`; an agent cannot approve; `hierarchy_v2` flag is off | `ax-usage` (`spec_registry.rs`, `spec_hierarchy.rs`) | Reuse the revision and approval pattern for agents, schedules and workflows |
| Policy revisions | `policy_revisions`, listed twenty at a time, no approval status | `ax-policy` (`revisions.rs`) | Do not reuse for definitions (same reasoning as spec-driven) |
| Rules and skills | Matcher, guard, hierarchy (company, workspace, member), `.agents/` Git copy, IDE seeding that creates missing files only | `ax-policy` (`matcher`, `guard`, `ide_seed`, `agents_share`) | Reuse for agent skills and rules; reuse the ownership rule for generated vendor files |
| Context | Task analyzer, retrieval, builder, formatter; preflight engine shared by CLI and MCP; token budget selection | `ax-context`, `ax-mcp` (`engine`), `ax-usage` (`context_plan.rs`) | Reuse as the only context resolver |
| Manifests and replay | Sealed `context_manifests`, selection receipts, approvals, `replay_runs`; `ax replay-run`, `replay-status`. Marked experimental: `resolve_context` and `store_manifest` are not called outside tests | `ax-usage` (`context_authority.rs`) | Extend for execution snapshots; the unused paths are a risk |
| Sessions and turns | `ax turn begin/event/checkpoint/finish/fail`, working context, session links to specs | `ax-usage` (`turn_lifecycle.rs`, `working_context.rs`) | Reuse: one execution attempt is one session with turns |
| Replication | Protocol 3: one configured Primary, replicas pull over authenticated HTTP(S), signed LAN UDP notification, content-addressed chunks, a table whitelist, per-origin namespaces; received rules and skills wait for review; no election | `ax-db` (`replication.rs`), `ax-usage` (`replication.rs`), `ax-cli` (`server_*.rs`), `ax-replication-setup` | Extend the whitelist; the Primary is the scheduler authority |
| Long-running process | `ax server run`; managed service with auto start; MCP daemon with interval tasks | `ax-cli` (`server_http.rs`), `ax-replication-setup` (`setup.rs`), `ax-mcp` (`daemon.rs`) | Host the scheduler in `ax server run`, not in the MCP daemon |
| Events | In-process `ShipEventBus` for Git; `notify` file watcher; `ax_activity_event` rows; Command Center SSE | `ax-ship`, `ax-sync`, `ax-usage`, `ax-web` | No persisted bus exists. Add one envelope table and feed it from these sources |
| Auth | Roles and client scopes, node credentials per project, OAuth with PKCE for remote MCP, API keys, audit function | `ax-global-db` (`access.rs`), `ax-mcp` (`remote/`) | Reuse; workers authenticate as nodes |
| Vendor detection | Target catalog and probes for editors (cursor, vscode, windsurf, zed, kiro, antigravity, jetbrains) and CLI agents (claude and others); config writers per target | `ax-installer` (`detect.rs`, `targets.rs`, `ide_choice.rs`) | Extend this catalog; do not add a second detector |
| Agent crates | `ax-agent`: terminal config, profiles, chat runner. `ax-pi`: observes a Pi run and advises; Pi owns execution | `ax-agent`, `ax-pi` | Not a registry. Leave as they are |
| Cost and budget | Catalog quotes labelled estimated, unknown or actual; monthly budget with warn and deny levels; deny is advice (`enforced: false`) | `ax-usage` (`budget.rs`, `cost.rs`, `pricing*.rs`), [budget.md](../../budget.md) | Extend with scopes and a reservation ledger; keep the three labels |
| Interfaces | Flat CLI with JSON bodies; MCP tools; remote MCP; `ax-admin` talks to a remote Ax only through remote MCP tools; Command Center is being phased out | `ax-cli`, `ax-mcp`, `ax-admin` | One service crate behind all of them; new admin pages go to `ax-admin` only |
| Time | `chrono` and `chrono-tz` already in `ax-usage`; no cron parser | `crates/ax-usage/Cargo.toml` | One new dependency (cron parser), named in the slice spec |
| YAML | `serde_yaml` 0.9 in the workspace | `Cargo.toml` | Use for export and import only |

`ax agent` already exists as a command (Pi economics: `economics`, `optimize`). `ax server`, `ax budget`, `ax costs`, `ax skill` and `ax replay-run` exist. `ax schedule`, `ax workflow`, `ax run`, `ax vendor` and `ax worker` are free.

## Decisions

| # | Decision | Alternative not taken, and why |
|---|---|---|
| D1 | One new crate, `ax-orchestrator`, holds the domain model and every operation as a function over a pool. CLI, MCP, remote MCP and `ax-admin` call those functions and add no logic. | Logic per interface: that is the duplication the request forbids, and `ax specs` already proves the shared-engine shape. |
| D2 | The database is the authority. Definitions (agents, schedules, workflows) are append-only revisions with content hash, `based_on`, status and approval events, copied from the spec tables' shape. YAML is an export and import format, never read at run time. | Files as the source: two current copies, the conflict spec-driven already rejected. |
| D3 | Project-scoped definitions and run records live in `.ax/ax.db`. Global agents live in `~/.ax/global.db`. Tables are added by a new numbered migration; no existing table changes shape. | A separate orchestrator database: a second store to back up, replicate and repair. To be re-checked in slice 1 against write contention with the indexer; if contention is measured, run-state tables move to their own file and this row is revised. |
| D4 | Precedence, lowest to highest: template, parent agent (inheritance chain), global agent, project agent, project override, vendor override. Scalars replace. Lists replace unless the override says `append`. Permissions and budgets can only narrow at each step. A cycle or a missing parent rejects the save. | Deep merge everywhere: not deterministic for lists, and it lets a child widen a permission. |
| D5 | The scheduler runs only inside `ax server run` on the Primary, or on a single node with no replication. A Replica never fires a time trigger or claims a schedule. A Replica may act as a worker that claims work from the Primary over authenticated HTTP. A disconnected Replica runs nothing unless a schedule is marked `offline_safe` and the node has explicit local authority. | Scheduler in the MCP daemon: MCP must stay optional. Scheduler on every node with a lock: there is no election and no shared lock service, so two nodes would both believe they own the lock after a partition. |
| D6 | Claiming is one SQLite transaction that sets owner, lease expiry and a fencing token that only increases. Every later write by a worker carries the token; a lower token is refused. | Advisory file locks: not visible to remote workers and not fenced. |
| D7 | A persisted event table with a versioned envelope (event id, type, source, time, project, correlation id, causation id, origin chain). Existing sources (ship Git watcher, file watcher, spec and plan writes, memory writes, run completion, webhooks) append to it. Triggers read from it. Deduplication is on event id plus an idempotency key. | Extending `ShipEventBus`: in-process only, lost on restart. |
| D8 | Vendor adapters extend the `ax-installer` target catalog. One trait covers detect, version, capabilities, validate, import, export, availability, execute, cancel, normalize output, usage, continue session. An adapter that cannot do an operation returns `Unsupported` with a reason; it never returns an empty success. | A second vendor list in the new crate: two catalogs that drift. |
| D9 | The capability matrix is one data file in the repository, per vendor and version range, with a state per capability: `supported`, `partial`, `export_only`, `runtime_unavailable`, `unsupported`, `not_verified`. Every cell starts as `not_verified`. A cell changes only with a link to official documentation or a recorded real run. The locations in the request are candidates, not contracts. | Hard-coded tables per adapter: not machine-readable in one place, and nothing forces evidence. |
| D10 | Generated vendor files carry an ownership record (path, content hash, agent id and version) in the database. Ax writes a path only when it is absent or when its hash still matches the record. Anything else is a conflict that needs `--force` or an import. | Marker comments alone: several vendor formats have no comment syntax, and `preserve-user-policy` already requires this behaviour. |
| D11 | Limits are enforced by Ax around the vendor process: wall-clock timeout and kill, process group, working directory in a Git worktree, environment allowlist, budget reservation, approval gate. A restriction the selected runtime and worker cannot enforce (for example network or tool restrictions) blocks the run with the unsupported control named. Instructions to the agent are never counted as enforcement. | Best-effort with a warning: that is the unsafe default the request rules out. |
| D12 | One execution attempt is one Ax session. Its context comes from the existing preflight and context builder with the agent's skills, rules, specs, plans and memory selectors as inputs, and is stored as a sealed manifest (extended `context_manifests`). Replay reuses `replay_runs`. Replay never re-runs side effects: it runs with deployment, push and network permissions removed unless a person grants them for that replay. | A new snapshot store: a parallel replay system next to the one that exists. |
| D13 | Budgets extend `ax-usage` budget settings with scopes (agent, schedule, execution, workflow, project, vendor, installation) and periods (day, week, month). A reservation ledger reserves the estimate in the same transaction that queues the run. Cost keeps the labels estimated, actual and unknown; unknown is never stored as zero and never counted as zero against a limit: a run with unknown cost under a monetary limit needs a non-monetary limit (time, turns, tokens) or approval. | Enforcing on reported cost only: most vendors report nothing, so the limit would never bind. |
| D14 | Everything is off by default. `orchestration.enabled` is false after upgrade. Templates install disabled and with no deployment, network, filesystem-write or Git permission. Received (replicated) agent, schedule and workflow definitions arrive disabled and wait for review, like rules and skills. | On after upgrade: existing installations would start running agents. |
| D15 | CLI names: agent definitions go under the existing `ax agent` command as new subcommands (`list`, `create`, `show`, ...); `economics` and `optimize` keep their names. New top-level commands: `ax schedule`, `ax workflow`, `ax run`, `ax vendor`, `ax worker`. Every command has `--json`. | `ax agents`: a second noun for the same thing. Renaming the Pi commands: breaks existing use. |
| D16 | Admin pages are added to `ax-admin` only, through remote MCP tools that call the service crate. The lists follow the existing `ax-admin` list component with sortable columns. | Pages in the Command Center: it is being phased out. |
| D17 | Workflows are validated as acyclic graphs. The only loop is a `bounded_loop` node with a required maximum; it expands to a counted sequence at run time. Control flow reads structured step results validated against a declared schema, never agent prose. A step's effective permissions are the intersection of project, workflow and agent permissions. | Free-form agent-to-agent messaging as control: not bounded and not auditable. |

## Requirements

A box is ticked only with evidence named in the slice's `EVIDENCE` file. Ids are stable; a dropped requirement keeps its id and is marked withdrawn.

### Phase 0: discovery and specification

- [x] **AO-0-01** Existing architecture documented (table above).
- [x] **AO-0-02** Spec stored in Ax as a draft revision (`agent-orchestration`, `ax spec agent-orchestration`).
- [x] **AO-0-03** Plan stored and versioned in Ax under the spec (`agent-orchestration-plan`).
- [x] **AO-0-04** Every requirement has an id and a checkbox.
- [x] **AO-0-05** Decisions, alternatives, risks and dependencies recorded.
- [x] **AO-0-06** Backward compatibility evaluated (section below).
- [ ] **AO-0-07** Spec approved by the owner.

### Phase 1: agent registry

- [ ] **AO-1-01** Typed Rust model with: id, name, description, version, scope, instructions, vendor, model, fallbacks, tools, skills, rules, specs, plans, memory selectors, permissions, budget, execution policy, metadata.
- [ ] **AO-1-02** Create, update, delete, archive, enable, disable.
- [ ] **AO-1-03** Every save is a new revision; history is uncapped; any revision can be restored as a new revision (rollback).
- [ ] **AO-1-04** Global scope and project scope; a project sees global agents and its own.
- [ ] **AO-1-05** Templates, inheritance, project overrides and vendor overrides resolve with the precedence in D4; the resolved agent is the same for the same inputs.
- [ ] **AO-1-06** Clone creates a new id with the source recorded.
- [ ] **AO-1-07** Validation rejects unknown fields, missing references, a cycle in inheritance, and an override that widens a permission or budget.
- [ ] **AO-1-08** Dependency tracking: which agents, schedules and workflows reference an agent, skill, rule, spec or plan; delete is refused while referenced.
- [ ] **AO-1-09** YAML export and import round-trip to the same content hash; import creates a draft revision; no credential value is exported.
- [ ] **AO-1-10** Definitions replicate through protocol 3; received definitions are disabled and pending review.

### Phase 2: vendor adapters

- [ ] **AO-2-01** Adapter trait with the twelve operations in D8.
- [ ] **AO-2-02** Capability matrix data file covering the eighteen capabilities in the request, per vendor and version range, with the six states in D9.
- [ ] **AO-2-03** Configuration compatibility and runtime compatibility are separate fields.
- [ ] **AO-2-04** Each of the eighteen listed vendors, and Windsurf, Devin, Augment, Trae, Aider and Pi, has a matrix row with its state and its source; a vendor with no verified format has no adapter.
- [ ] **AO-2-05** Claude Code adapter: export, import, validate, execute headless, cancel, usage. First adapter because its format and non-interactive mode can be checked on this machine.
- [ ] **AO-2-06** Further adapters, one per slice, each only after its format is verified against official documentation.
- [ ] **AO-2-07** Sync supports dry run, preview, file diff, selective agents, explicit vendor selection, and automatic regeneration when a definition changes.
- [ ] **AO-2-08** Ownership tracking and conflict detection as in D10; an unmanaged file is never overwritten without `--force`.
- [ ] **AO-2-09** Import of a hand-maintained vendor file into a draft agent.
- [ ] **AO-2-10** Compatibility report lists every property the target cannot hold; nothing is dropped silently.
- [ ] **AO-2-11** An unsupported capability that affects security or permissions blocks execution.
- [ ] **AO-2-12** Each adapter has its own tests against recorded fixtures of the official format.

### Phase 3: scheduler

- [ ] **AO-3-01** Schedule is its own entity with revisions; targets an agent or a workflow; an agent has zero or more.
- [ ] **AO-3-02** Time triggers: cron, interval, one-shot, startup, manual.
- [ ] **AO-3-03** Event triggers: Git, file, spec, plan, memory, agent run, webhook, dependency, conditional.
- [ ] **AO-3-04** Versioned event envelope as in D7.
- [ ] **AO-3-05** Properties: enabled, timezone, start and end, next and last run, windows, blackouts, priority, maximum concurrent, maximum per period, jitter, retry with exponential backoff, timeout, conditions.
- [ ] **AO-3-06** Daylight saving: a skipped local time runs once at the next valid instant; a repeated local time runs once.
- [ ] **AO-3-07** Overlap policies: skip, queue, replace, parallel within the limit.
- [ ] **AO-3-08** Missed-run policies: skip, run once, catch up (bounded count and age), reschedule.
- [ ] **AO-3-09** Durable queue; atomic claim; lease with heartbeat; fencing token (D6).
- [ ] **AO-3-10** Idempotency key per trigger firing; event deduplication.
- [ ] **AO-3-11** Crash and restart recovery: an expired lease moves the run to `interrupted` or `unknown_outcome`, never silently back to `running`.
- [ ] **AO-3-12** Retry management and a dead-letter list.
- [ ] **AO-3-13** Graceful shutdown stops claiming and waits or releases.
- [ ] **AO-3-14** Worker registration, capability report, and backpressure when no capacity exists.
- [ ] **AO-3-15** Only the Primary schedules (D5); two nodes given the same event start one run.
- [ ] **AO-3-16** Loop protection: correlation and causation ids, origin chain, debounce, cooldown, per-chain depth limit, per-period run limit.
- [ ] **AO-3-17** Pause, resume, trigger now, show next runs.
- [ ] **AO-3-18** All of it works through the CLI with MCP not installed.

### Phase 4: execution engine

- [ ] **AO-4-01** The eighteen lifecycle steps in the request, each recorded as a state transition or an event.
- [ ] **AO-4-02** Persisted state machine with the sixteen states; an invalid transition is refused and logged.
- [ ] **AO-4-03** Policies: duration, turns, tokens where reported, retries, tool, filesystem, Git and network restrictions, approval, cancel and terminate.
- [ ] **AO-4-04** A restriction that cannot be enforced rejects the run with the control named (D11).
- [ ] **AO-4-05** Local worker in `ax server run`; remote workers authenticate with node credentials.
- [ ] **AO-4-06** Workers report OS, architecture, runtimes and versions, capacity, network, accessible projects, isolation.
- [ ] **AO-4-07** Worker and vendor selection is automatic and explains a refusal.
- [ ] **AO-4-08** Live log stream and stored log.
- [ ] **AO-4-09** Timeout kills the process group and records `timed_out`.
- [ ] **AO-4-10** Runs that change code use a Git worktree per run.
- [ ] **AO-4-11** A run works with no IDE open.

### Phase 5: context

- [ ] **AO-5-01** Context comes from the existing preflight and builder; no second resolver.
- [ ] **AO-5-02** Inputs: project and global memory, code graph, specs, plans, instructions, rules, skills, previous runs, sessions and turns, workflow inputs, trigger, repository state; selected within a token budget.
- [ ] **AO-5-03** Sealed snapshot with the seventeen fields in the request and a context hash.
- [ ] **AO-5-04** Secrets are redacted before the snapshot is stored (`ax-usage` `redact`).
- [ ] **AO-5-05** Inspect a snapshot; export it as JSON.
- [ ] **AO-5-06** Replay with the original context, with the latest context, or with another compatible vendor; compare outputs.
- [ ] **AO-5-07** Replay removes side-effect permissions by default (D12).
- [ ] **AO-5-08** Reports say context reproducibility, not output reproducibility.
- [ ] **AO-5-09** Works with MCP not installed.

### Phase 6: workflows

- [ ] **AO-6-01** Workflow entity with revisions and templates.
- [ ] **AO-6-02** Node types: agent run, condition, parallel, join, approval, wait, webhook, notification, subworkflow.
- [ ] **AO-6-03** Sequential, parallel and conditional execution with typed variables and input and output mappings.
- [ ] **AO-6-04** Structured result validation against a declared schema.
- [ ] **AO-6-05** Retry and failure handling per node; cancellation.
- [ ] **AO-6-06** Resume after restart from the last completed node.
- [ ] **AO-6-07** Workflow budget and permissions; a step never exceeds them (D17).
- [ ] **AO-6-08** Steps may use different vendors and models.
- [ ] **AO-6-09** A cycle, a dangling edge or an unbounded loop rejects the save.
- [ ] **AO-6-10** The spec-updated example workflow from the request runs end to end with mock runtimes.

### Phase 7: budget

- [ ] **AO-7-01** Budgets per agent, schedule, execution, workflow, project, vendor, day, week, month, installation.
- [ ] **AO-7-02** Monetary and non-monetary limits.
- [ ] **AO-7-03** Tracked: duration, input, output and cached tokens, requests, turns, estimated cost, reported cost, cost of failed runs and retries.
- [ ] **AO-7-04** Versioned prices; billing kind per vendor (API, subscription, included credits, unknown).
- [ ] **AO-7-05** Unknown cost is shown as unknown everywhere.
- [ ] **AO-7-06** Policies: warn, pause scheduling, reject, cancel, require approval, switch to an authorized runtime.
- [ ] **AO-7-07** Atomic reservation: concurrent runs cannot together pass a limit.
- [ ] **AO-7-08** A fallback runtime is used only when it is on the agent's list and inside the same budget.
- [ ] **AO-7-09** Reports say which limits are estimates and which are hard.

### Phase 8: security

- [ ] **AO-8-01** Roles and scopes from `ax-global-db` gate every operation; project-level authorization.
- [ ] **AO-8-02** Agent and workflow permissions; tool allowlist and denylist; Git branch restrictions.
- [ ] **AO-8-03** Credentials are references to a store, never values, in definitions, exports, snapshots, logs and replication.
- [ ] **AO-8-04** Deploy, push, destructive filesystem work and production changes need an explicit grant.
- [ ] **AO-8-05** Approval gates cannot be passed by an agent or by a trigger payload.
- [ ] **AO-8-06** Kill switch stops claiming and cancels running work on every worker.
- [ ] **AO-8-07** Audit record for every change and every run decision.
- [ ] **AO-8-08** Memory, repository content, webhook payloads and tool output are untrusted; they cannot change an enforced policy.
- [ ] **AO-8-09** Secret-leak tests over exports, snapshots, logs and replication payloads.

### Phase 9: interfaces

- [ ] **AO-9-01** CLI commands for agents, schedules, workflows, runs, vendors and workers as in D15, each with `--json`.
- [ ] **AO-9-02** Remote MCP tools with the same operations and field names.
- [ ] **AO-9-03** Local MCP tools where they help an agent in a chat.
- [ ] **AO-9-04** A full run from creation to result with MCP not installed.
- [ ] **AO-9-05** No operation is implemented outside the service crate (checked by a test that lists call sites).

### Phase 10: admin

- [ ] **AO-10-01** Navigation: Agents, Schedules, Workflows, Runs, Workers, Vendors.
- [ ] **AO-10-02** Agent list with the twelve columns, sortable; detail with the ten tabs.
- [ ] **AO-10-03** Schedule editor, cron builder, plain description, timezone, next ten runs, calendar, event triggers, policies, pause, resume, run now, validation.
- [ ] **AO-10-04** Workflow editor with a graph view and a structured source view of the same definition.
- [ ] **AO-10-05** Run dashboard: running, queued, upcoming, failures, success rate, tokens, cost over time, workers, runtimes.
- [ ] **AO-10-06** Vendor matrix with the six states.
- [ ] **AO-10-07** Existing `ax-admin` styling, contrast rules, and usable at phone width.

### Phase 11: observability

- [ ] **AO-11-01** Each run stores the twenty items in the request.
- [ ] **AO-11-02** Runs link to schedule, workflow, agent, session, turns, specs and plans.
- [ ] **AO-11-03** Retention and size limits for logs and snapshots, through the existing retention settings.

### Phase 12: templates

- [ ] **AO-12-01** The fifteen templates, installable, disabled, with no deployment, network, filesystem-write or Git permission.
- [ ] **AO-12-02** Website Maintainer reference agent with the configuration in the request, built from the existing `.claude/agents/website-maintainer.md`.
- [ ] **AO-12-03** A run with nothing to change finishes as completed with no commit and no deployment.
- [ ] **AO-12-04** The agent's own commits and deployments do not trigger it again.

### Phase 13: tests

- [ ] **AO-13-01** Unit tests for the ten areas in the request.
- [ ] **AO-13-02** Integration tests for the twelve areas.
- [ ] **AO-13-03** End-to-end scenarios, the twelve in the request, with mock runtimes.
- [ ] **AO-13-04** Failure tests, the thirteen in the request.
- [ ] **AO-13-05** Real-runtime tests where the runtime and credentials exist; every other vendor cell stays `not_verified`.

### Phase 14: documentation

- [ ] **AO-14-01** The sixteen documentation items in the request, on the site and in the README, in the same change as each feature (`docs-with-features`), with no per-version pages.
- [ ] **AO-14-02** Migrations are numbered, tested forward, and tested against a database from the current release.
- [ ] **AO-14-03** After upgrade nothing runs until `orchestration.enabled` is set.

### Phase 15: audit

- [ ] **AO-15-01** Independent review against this spec by a fresh-context verifier (`old-coder`, independent verification).
- [ ] **AO-15-02** Final report with the twelve categories in the request; untested items are listed as untested.

## Backward compatibility

- New tables only, added by a numbered migration. No existing table, command, tool or JSON field changes.
- `ax agent economics` and `ax agent optimize` keep working; new subcommands are added beside them.
- A peer on an older build ignores the new replication datasets: they are optional manifest entries, the way the neural manifest was added.
- `orchestration.enabled` defaults to false. With it off, `ax server run` starts no scheduler loop and no worker.
- The existing advisory budget is unchanged for interactive use. Enforcement applies only to runs that Ax starts.
- Rollback: the previous binary ignores the new tables. A down-migration is not written; the tables are left in place.

## Risks and dependencies

| Risk | Effect | Handling |
|---|---|---|
| Vendor formats and headless modes are unverified for most of the list | An adapter that writes a file the vendor ignores | D9: no evidence, no adapter; the matrix shows `not_verified` |
| `context_authority` is experimental and partly unused | Snapshots and replay depend on code no product path exercises | Slice 5 starts by wiring and testing the existing paths before extending them |
| Write contention in `ax.db` between the indexer and a busy queue | Slow claims, lock errors | Measured in slice 1; D3 is revised if it shows |
| One Primary, no election | The scheduler stops when the Primary is down | Stated as a limit; missed-run policies cover the restart |
| Process-level enforcement differs per OS | Network and filesystem limits are not enforceable everywhere | D11: block and name the control; container workers are the path to stronger isolation |
| Cost is unknown for most vendors | Monetary limits do not bind | D13: unknown needs a non-monetary limit or approval |
| Scope | Fifteen phases; a first usable path is slices 1 to 6 of the plan | Slices are ordered so each one ships something that works alone |
| New dependency: a cron expression parser | Supply chain | Named with its justification in the slice 3 spec; audited with `cargo audit` |

## Points the owner must decide

1. **Budget.** Preflight reports the monthly budget at 2062% of €180. With enforcement (D13) every run would be refused until the budget or its reset changes. Building this also spends against that budget.
2. **Approval.** This draft needs a person's approval before any slice starts. The request says to continue without routine confirmation; spec approval is not routine in this repository (`old-coder-mandatory`, spec-driven lifecycle).
3. **`hierarchy_v2`.** The flag is off. The plan is stored under the spec with `ax spec-create`, which works with the flag off; preflight delivery and plan capture through the hierarchy stay off until the owner turns the flag on.
4. **Working tree.** `crates/ax-usage/src/budget.rs` and four other files have uncommitted changes that are not part of this work. Slice 7 touches the same file.
5. **Admin lists.** The request asks for compact sortable tables. `calm-lists` forbids tables on Command Center list pages. D16 assumes that rule does not bind `ax-admin`.
6. **Positioning.** The request's tagline replaces the current one on the homepage and README. `memory-usp-docs` requires memory to stay named as a primary capability there.

## Must not

- Start a scheduler, a worker or a run on an installation that has not set `orchestration.enabled`.
- Overwrite a vendor file Ax does not own.
- Report a capability as supported from a mock.
- Store or replicate a credential value.
- Count an instruction to an agent as a security control.
- Publish a release, deploy, or push to a protected branch as part of this work without the owner saying so.

## Revisions after approval

Appended; the text above is as approved in revision 2.

- **R1 (2026-11-29, approved by the owner with `SPEC-1.md`).** D3 and the backward-compatibility section say the tables are added by a numbered migration. `ax-db` migrations run only on `.ax/ax.db`, and global agents live in `~/.ax/global.db`. `ax-orchestrator` therefore owns its schema through `ensure_schema(pool)`, the pattern the spec and plan tables use (`ensure_hierarchy_schema`), applied to whichever pool it is given. `CURRENT_SCHEMA_VERSION` in `ax-db` does not change. The rest of D3 stands.
