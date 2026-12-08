# Agent orchestration overhaul: master specification

Spec id in ax: `agent-orchestration-overhaul`. Status: **approved by the owner on 2026-12-08** ("Goedgekeurd", in the session after the merge of pull request #493). Written on 2026-12-02 in phase 01 as a draft; the later changes are in the revision notes of SPEC-09, SPEC-10 and SPEC-11, approved on 2026-12-07.

Audit: [AUDIT.md](AUDIT.md) (defects `OD-*`, architecture problems `OA-*`). Plans: [PLANS.md](PLANS.md) and `PLAN-01.md` … `PLAN-12.md`. Earlier spec, still the record of the original request: [../agent-orchestration/SPEC.md](../agent-orchestration/SPEC.md) (requirements `AO-*`), with the approved revision [SPEC-1B](../agent-orchestration/SPEC-1B.md).

## Goal

Make the orchestration code that already exists **correct, optional, safe and single-sourced**. Do this before any new capability is added on top of it.

An owner who enables the module can then:
- define an agent once, as policy;
- export it to the vendors whose format is verified;
- run it by hand, on a schedule, from an event or in a workflow, through a host process that keeps running;
- rely on every limit Ax says it enforces;
- see the true state in the CLI, MCP and ax-admin.

An owner who does not enable it pays nothing: no tables, no processes, no preflight tokens.

## Relationship to the earlier spec

- This spec **does not rewrite** the approved `agent-orchestration` spec, revision 2 with SPEC-1B. It is a new spec that:
  - records where the code drifted from that agreement (AUDIT §2);
  - names the target state;
  - maps every earlier `AO-*` id to an `AOO-*` requirement or marks it deferred (table at the end).
- Where this spec and SPEC-1B differ, the difference is listed under "Decisions". It needs the owner's approval like any other row.

## Not in scope

- A model runtime, a tool-calling loop or a chat product. `ax-agent` and `ax-pi` stay as they are, and Pi still owns its own runtime (`pi-owns-runtime`).
- Primary election or failover.
- Exactly-once side effects. An uncertain outcome is recorded as `unknown_outcome`.
- Old ax (`ax-web`, `ax-desktop-client`): read only (`slim-ax-only`).
- New vendor runtimes beyond Claude Code before phase 09 verifies them.

## Architecture (target)

```text
            .agents/agents/<name>.md  (Git copy)          ~/.ax/config.json  orchestration.enabled
                       │                                              │
                       ▼                                              ▼
 ax-policy ── policy_agents (ax.db, ax-db migration) ──► ax-orchestrator (service crate)
     │  the only definition store and the only                │  run model, queue, leases, fencing
     │  vendor-file writer (ownership via export_hash)        │  schedules, events, workflows
     │                                                         │  budgets over ax-usage
     ▼                                                         │  context via the preflight engine
 .claude/agents/<name>.md (owned by policy)                    │  vendor adapters via ax-installer catalog
                                                               ▼
                                 Host: `ax server run` ── scheduler task + worker pool (N slots)
                                 (`ax schedule serve` = foreground alias of the same function)
                                                               │
                               CLI (`ax agent|schedule|workflow|run|vendor|worker`), local MCP,
                               remote MCP `ax_orchestration`, ax-admin pages:
                               thin adapters, no logic (call-site test)
```

| Layer | Owner | Rule |
|---|---|---|
| Agent definition | `ax-policy` (`policy_agents`) | One store. The orchestrator reads policy and never writes definitions. Inheritance and overrides, if the owner keeps them (Q3), become policy fields resolved by one function. |
| Run, schedule, workflow, event, budget-ledger state | `ax-orchestrator` | Tables are created by ax-db numbered migrations, in `.ax/ax.db` only. Nothing is created in `~/.ax/global.db` unless global agents are approved (Q2). |
| Host | `ax server run` | Owns the scheduler task and a bounded worker pool. `ax schedule serve` calls the same function in the foreground. |
| Interfaces | ax-cli, ax-mcp, ax-admin | Parse, authorize, call one service function, format. A test lists the call sites (AO-9-05). |
| Context | ax-mcp preflight engine (shared by CLI and MCP) | No second resolver. The snapshot is stored as a `context_manifests` row. |
| Cost | ax-usage budget, cost and prices | The orchestrator keeps a reservation ledger linked to ax-usage scopes. |
| Vendor | ax-installer target catalog plus the adapter trait in ax-orchestrator | One catalog. A capability is supported only with evidence. |

## Decisions

| # | Decision | Alternative not taken |
|---|---|---|
| N1 | **One definition store: policy agents.** `orch_agents` is migrated into `policy_agents` and then made read-only. The `Registry` API keeps its signatures as a facade over policy for one release. | Keep both. That is the current split that makes policy agents unrunnable (OD-01). |
| N2 | **Optional module, two levels.** <ul><li>Compile time: a cargo feature `orchestration`, on in slim ax, that can be left out of a build.</li><li>Run time: `orchestration.enabled` (machine `true`, project not `false`).</li></ul> With the module off: <ul><li>no `orch_*` table is created or read;</li><li>every mutating or run-starting entry point refuses with one shared error;</li><li>listing commands answer "module off";</li><li>admin shows a single "Orchestration is off" state instead of empty lists.</li></ul> | A runtime switch alone. Reads would still create tables (OD-17), and the gates are scattered (OD-08). |
| N3 | **One gate function** `ax_orchestrator::gate(ctx, Operation)` is called by every entry point. It checks module state, kill switch, role or scope, and run identity. A test enumerates `Operation` and asserts that every CLI and MCP handler calls it. | Per-handler checks. They drift, as OD-08 shows. |
| N4 | **The host is `ax server run`.** A scheduler task, a bounded worker pool (default 2 slots) and an explicit scheduler lease row (owner, expiry, fencing) form a single-scheduler guarantee per project. The Replica check fails closed. | The foreground `serve` loop. It blocks, and one error kills it (OD-02, OD-04). |
| N5 | **Run executions are tasks, not inline loop steps.** The tick never awaits a run. Each worker slot claims, prepares (heartbeating) and executes independently. Loop errors are logged per item and never end the host. | The current inline loop. |
| N6 | **A missed fire is decided against the fire's own due time, measured by a tick that is never blocked.** The default missed policy for new schedules becomes `RunOnce`. Existing schedules keep their stored value. | Keep `Skip` with blocked ticks (OD-03). |
| N7 | **Every worker write is fenced.** The repository functions that write run state take a `Fence { run_id, token }`. Unfenced variants exist only for human actions and are named `*_by_person`. | Fence some writes (OD-10). |
| N8 | **Run identity separation.** <ul><li>A run's process gets `AX_RUN_ID` plus a per-run capability token that the orchestrator stores hashed.</li><li>Any ax command that receives a run token, or runs with `AX_RUN_ID` set, is denied every operation in the `operator` class: approve, kill switch, budget, enable, accept-unenforced, schedule changes.</li><li>Causation is read from the token, never from the environment variable alone.</li></ul> | Trust the OS user (OD-06, OD-34). |
| N9 | **Controls a runtime cannot enforce become explicit grants.** Example: `grants: { network: "unenforced-accepted" }`. A grant is stored on the agent as policy, approved by a person, audited, and valid for every trigger kind. `--accept-unenforced` stays as a one-run grant for manual runs only. | A CLI flag only. Scheduled runs of safe agents can never run (OD-19). |
| N10 | **Unknown cost is never zero.** <ul><li>An approved run under a monetary limit reserves its `maxCostUsd`. Without one it reserves the limit's per-run default, or is refused.</li><li>Retries add a ledger row; they do not overwrite one.</li><li>An unparsable limit fails closed.</li></ul> | The current ledger (OD-15, OD-27, OD-32). |
| N11 | **Prompt and context reach the vendor through stdin or a temp file with mode 0600**, never argv. | argv (OD-31). |
| N12 | **Redaction is ax-usage `redact`, applied at the repository boundary** to every stored text: log, output, error, snapshot, event payload, audit detail. The orchestrator's own `redact.rs` is removed. | Three implementations, one of them missing output (OD-05). |
| N13 | **Migrations are ax-db numbered migrations**, with a column-shape repair step for databases written by the first build pass. Every migration is tested forward from a fixture of the 2026.3.0 schema. | `ensure_schema` by table name (OD-11). |
| N14 | **Run state stays in `.ax/ax.db` unless phase 12 measures contention.** The threshold is p95 claim or heartbeat latency over 250 ms, or any lease lost, while `ax sync` runs. If it is crossed, run state moves to `.ax/orchestration.db` by a decision recorded as a spec revision. | Move now, without a measurement. |
| N15 | **Admin: one Agents page.** It lives under Policy, extended with Run, Schedules and History tabs. The orchestration group keeps Schedules, Workflows, Runs, Workers and Vendors. An error is never shown as an empty state. | Two pages over two stores (OD-56). |
| N16 | **No capability is reported from a mock.** Matrix cells change only with documentation links or a recorded real run (old D9, unchanged). | n/a |

## Requirements by area

Each requirement has an id, acceptance criteria and a checkbox in its phase plan. This section names the areas and where they live. A box is ticked only with the evidence named in that phase's `EVIDENCE-<nn>.md`.

| Area | Plan | Ids |
|---|---|---|
| Audit and specification | [PLAN-01](PLAN-01.md) | AOO-01-* |
| Architecture: single definition store, migrations | [PLAN-02](PLAN-02.md) | AOO-02-* |
| Optional module activation and gates | [PLAN-03](PLAN-03.md) | AOO-03-* |
| Execution engine correctness | [PLAN-04](PLAN-04.md) | AOO-04-* |
| Scheduler host and workers | [PLAN-05](PLAN-05.md) | AOO-05-* |
| Security | [PLAN-06](PLAN-06.md) | AOO-06-* |
| Budgets and cost | [PLAN-07](PLAN-07.md) | AOO-07-* |
| Structured agent editor (context, snapshot and replay are in PLAN-05, slice 05-F; corrected per SPEC-08 C7) | [PLAN-08](PLAN-08.md) | AOO-08-* |
| Scheduling and event automation (corrected per SPEC-09 C1) | [PLAN-09](PLAN-09.md) | AOO-09-* |
| Visual workflow designer (corrected per SPEC-10 C1) | [PLAN-10](PLAN-10.md) | AOO-10-* |
| Monitoring, budgets and performance (corrected per SPEC-10 C1) | [PLAN-11](PLAN-11.md) | AOO-11-* |
| Performance, migration tests, failure suite, docs, independent audit | [PLAN-12](PLAN-12.md) | AOO-12-* |

### Cross-cutting requirements (verified in every phase)

- [ ] **AOO-X-01** Nothing in a phase changes behaviour for an installation with the module off.
  - *Acceptance:* the phase's evidence contains a run of `tests/module_off.rs` (created in phase 03) and the preflight baseline comparison, both green.
- [ ] **AOO-X-02** Every fixed `OD-*` has a test that fails on the audited commit `7938f5bc` and passes after the fix.
  - *Acceptance:* the evidence lists the test name per `OD-*` and the RED output.
- [ ] **AOO-X-03** Existing functionality listed in AUDIT §4 keeps its tests green.
  - *Acceptance:* the named tests pass in the phase's evidence run.
  - Any change to an assertion is listed and justified. Weakening one is forbidden.
- [ ] **AOO-X-04** Docs ship with the feature (`docs-with-features`): site and README in the same change, with no per-version pages.
  - *Acceptance:* the evidence links the doc diff.
- [ ] **AOO-X-05** The old-coder workflow runs per phase: detail spec, then RED, GREEN, REFACTOR, gauntlet, review loop until a round has no findings, then evidence.
  - *Acceptance:* the evidence holds the review rounds table.
- [ ] **AOO-X-06** Builds follow `slim-ax-only`:
  - ask the owner before each build;
  - build locally;
  - clean up after the build.
  - *Acceptance:* the evidence records the owner's yes and the space freed.

## Performance targets

These are measured against the baseline in AUDIT §5, using the same build profile for before and after.

| Metric | Target |
|---|---|
| Preflight with the module off | No regression over 5% median wall time and 0 extra `orch_*` reads. |
| Preflight with the module on | Same as off: preflight never reads orchestration tables. |
| Scheduler tick while N runs execute | p95 tick latency under 1 s for N up to the worker slots. Never blocked by a run. |
| Heartbeat | Every 10 s (lease 60 s). p95 write latency under 250 ms with `ax sync` running. |
| Log writes | Batched: at most 1 transaction per 250 ms per run. No lost lines (sequence assigned in memory per run). |
| Idle host | At most 1 write statement per tick when the queue is empty. Target 0: the claim query reads first. |
| Memory | The host's orchestration RSS overhead is under 30 MB with 2 idle slots, measured as the difference from `ax server run` without the module. |

## Migration

- Database:
  - Numbered ax-db migrations create or repair every `orch_*` table in `.ax/ax.db`.
  - In the release after, `orch_agents`, `orch_agent_revisions` and `orch_agent_overrides` are imported into `policy_agents` (resolved, source recorded) and become read-only.
  - `~/.ax/global.db` orchestration tables stay untouched and are reported. They are imported only if Q2 is approved.
- Files:
  - `orch_vendor_files` rows whose hash matches the file become policy `export_hash` ownership.
  - Mismatches are reported as conflicts. Nothing is overwritten.
- Behaviour changes that an owner sees are listed in each phase plan's "Old and new behaviour" table and in the release note:
  - OD-08: `schedule trigger` refused while the module is off;
  - OD-15: approved unknown-cost runs reserve;
  - OD-19: grants instead of the flag;
  - N6: the new missed-run default.
- Rollback:
  - The previous binary ignores the new columns and tables.
  - Policy agents created by the import stay valid for the previous binary, because that format exists since SPEC-1B.
  - Down-migrations are not written.

## Testing strategy

| Level | What |
|---|---|
| Unit | State machine, fencing, ledger arithmetic, cron, missed-run planning, gate matrix, redaction at the boundary, grant evaluation |
| Integration (SQLite, real ax-db pool and busy timeout) | Claim and lease under two processes, scheduler lease, migration from a 2026.3.0 fixture, contention with `ax sync` |
| Process | Fake vendor binaries: exit codes, hang, grandchild, secret printing, huge output, SIGTERM-ignoring child |
| End-to-end | CLI with no MCP installed; remote MCP parity; ax-admin browser stories for each of the six pages (error, empty, populated) |
| Failure | Kill the host mid-run; SQLITE_BUSY injected; corrupt schedule row; cancel racing completion; disk full on the log; clock jump |
| Real runtime | Claude Code only where installed and credentialed. Every other vendor cell stays `not_verified` (N16). |

## Points the owner must decide

| # | Question | Recommended |
|---|---|---|
| Q1 | Approve this spec and PLAN-02? | Required before phase 02. |
| Q2 | Global agents: keep them, which means extending policy agents to company or workspace scope, or drop them with a migration report? | Drop them for now. Policy has no global agent kind (SPEC-1B P2). |
| Q3 | Inheritance and overrides: keep them, which means adding policy fields, or flatten them? | Flatten at import. Re-add only when an agent needs them. |
| Q4 | Builds in this cloud environment: `slim-ax-only` forbids them, yet phase work needs tests. Allow `cargo test` here, or run every gauntlet on the owner's machine? | The owner decides. Until then, no further builds here. |
| Q5 | Is `ax schedule serve` kept as a foreground alias? | Keep it as an alias that respects the scheduler lease. |
| Q6 | New default missed policy `RunOnce` (N6)? | Yes, for new schedules only. |

## Must not

- Start a scheduler, worker or run while the module is off.
- Create any table on a read.
- Overwrite a vendor file Ax does not own.
- Report a capability as supported from a mock.
- Store or replicate a credential value, or a secret, in any stored field.
- Count an instruction to an agent as enforcement.
- Edit old ax files.
- Tick a requirement box without evidence.

## Earlier requirement ids mapped

| Earlier `AO-*` | Now |
|---|---|
| AO-1-01..09 (registry) | AOO-02 (single store on policy), plus AOO-12 for the CLI consolidation (corrected per SPEC-10 C1) |
| AO-1-10, AO-3-15, AO-4-05..07 (replication, remote workers) | **deferred** until after phase 12; recorded in PLAN-12 as the follow-up spec |
| AO-2-* | AOO-06 (vendor runtime integration; corrected per SPEC-09 C1) |
| AO-3-01..18 | AOO-09 (triggers, DST, overlap, missed runs, idempotency, loop protection, pause and resume; corrected per SPEC-09 C1), plus AOO-04 (queue, lease, fencing); AO-3-15 is deferred (above) |
| AO-4-* | AOO-04 |
| AO-5-* | AOO-05 (slice 05-F: context from the preflight engine, sealed manifest, replay; corrected per SPEC-08 C7) |
| AO-6-* | AOO-10 (workflow designer, engine, data flow, restart; corrected per SPEC-10 C2). New node kinds stay **deferred**: conditions are guards on edges and triggers are schedule and event targets (SPEC-10 U2). |
| AO-7-* | AOO-07 |
| AO-8-* | AOO-06 |
| AO-9-* | AOO-12 (interfaces and the call-site test AO-9-05; corrected per SPEC-10 C1) |
| AO-10-* | AOO-11; AO-10-03 (schedule editor, calendar, event triggers) is AOO-09 (corrected per SPEC-09 C1) |
| AO-11-* | AOO-04-12, AOO-12 |
| AO-12-01..03 (templates) | AOO-06-08 (templates become policy agents) and AOO-08-05 (template search, preview and install in the editor); corrected per SPEC-09 C1 |
| AO-12-04 (an agent's own commits do not trigger it again) | AOO-09 (corrected per SPEC-09 C1) |
| AO-13-*, AO-14-*, AO-15-* | AOO-12 |
