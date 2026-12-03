# Audit: agent orchestration (phase 01 of 12)

Date: 2026-12-02. Commit audited: `7938f5bc` (main, ax 2026.3.0). Branch of this work: `ccr-1c3a22de-jkmzkj`.

Spec: [SPEC.md](SPEC.md). Plans: [PLANS.md](PLANS.md). Earlier work: [../agent-orchestration/](../agent-orchestration/).

Status: **audit complete, nothing implemented.** No code was changed in this phase.

## How this audit was made

| Item | What was done |
|---|---|
| ax workflow | The ax MCP server was **not reachable** in this session (`ax MCP unreachable: no ax_* tools exposed`). Mode: **DEGRADED**. The CLI was built from this commit and used for `ax init`, `ax status` and `ax preflight`. The prompt hook that `ax init` installs delivered policy for the rest of the session. |
| Prior context | No `~/.ax` existed in this container, so no memories, sessions or stored specs from the owner's machine were available. The earlier context was recovered from the repository instead: `docs/specs/agent-orchestration/{REQUEST,SPEC,SPEC-1,SPEC-1B,PLAN,EVIDENCE-1B}.md` and commit `95842fb8` ("Add agent orchestration: …"). |
| Code reading | Three independent read-only passes covered the backend, the admin frontend and reliability. Each claim carries a `file:line`. |
| Live checks | A throwaway project was used, with a fake `claude` binary on `PATH` that prints its arguments and a secret-shaped string. Script: [evidence/smoke.sh](evidence/smoke.sh). Output: [evidence/smoke.log](evidence/smoke.log). |
| Tests | **Not run.** The CRITICAL rule `slim-ax-only` requires asking the owner before every local build and forbids builds in the cloud. One build of `ax` had already been made before that rule reached this session, because preflight was unavailable. No further build (`cargo test`) was started. See "Baseline: tests". |

Labels used below:
- **live**: reproduced with the built binary.
- **code**: confirmed by reading the code at the named line.
- **unverified**: inferred, not yet shown.

## 1. Confirmed defects

### Critical

| ID | Defect | Where | Evidence |
|---|---|---|---|
| OD-01 | **Two agent stores; the runtime reads only the one SPEC-1B replaced.** Policy agents (`policy_agents`, `.agents/agents/*.md`, ax-admin Policy › Agents) cannot be run, scheduled or used in a workflow. `create_run` reads `orch_agents` through `Registry::get`. | `crates/ax-orchestrator/src/store.rs`, `runs.rs:612`; `crates/ax-policy/src/agents.rs` | **live** S9: `policy_agents` has 1 row, and `ax agent run pol-agent` gives `agent pol-agent was not found` |
| OD-02 | **The scheduler runs runs inline and one at a time.** `while let Some(run) = exec::work_once(..)` runs each run to completion (default timeout 900 s) before the next tick. During that time recovery, ticks, source polling, events and workflows all stop. `maxConcurrent > 1` has no effect. | `crates/ax-cli/src/commands/orch.rs:1076-1084` | **code** |
| OD-03 | **A long run silently drops scheduled fires.** A fire more than `GRACE_MS = 90 s` late counts as missed. The default `Missed::Skip` turns it into no run. Combined with OD-02, any run longer than about 90 s drops the following fire. | `crates/ax-orchestrator/src/schedule.rs:65-66,124,440,454` | **code** |
| OD-04 | **Any error ends the scheduler process.** Every step uses `.map_err(err)?`, with no supervisor. Causes: one corrupt schedule body (`schedule.rs:437`), a heartbeat failure caused by SQLITE_BUSY (StaleWorker), or the cancel/complete race (OD-12). | `orch.rs:1051-1084` | **code** |
| OD-05 | **Secrets are stored raw in run output.** Log lines are redacted. `orch_runs.output` and `orch_runs.error` are not. | `crates/ax-orchestrator/src/exec.rs:535-546` → `finish:582-590` | **live** S7b/S8: 1 run row holds `ABCDEFGH12345SECRET`, and 0 of 19 log rows do |
| OD-06 | **An agent can lift its own gates.** The agent process inherits `HOME` and `PATH` as the same OS user. The CLI does no actor or role check and does not refuse when `AX_RUN_ID` is set. So an agent can run `ax run approve`, `ax run kill-switch off`, `ax run budget --clear` or `ax agent run --accept-unenforced`. | `exec.rs:229-231,434-446`; `orch.rs` (no access check apart from `:1038`); `runs.rs:727` | **code** |

### High

| ID | Defect | Where | Evidence |
|---|---|---|---|
| OD-07 | Two writers to `.claude/agents/<id>.md`, each with its own ownership hash. Each store sees the other's file as a conflict, and `ax agent sync --force` overwrites a file that policy owns. | `crates/ax-orchestrator/src/sync.rs:94-133`; `crates/ax-policy/src/agent_export.rs` | **code** |
| OD-08 | "Run now" ignores the orchestration switch. With orchestration off, CLI `ax schedule trigger` and MCP `scheduleTrigger`, `runApprove`, `runRetry` and `workflowApprove` still queue work. | `orch.rs:997-1006`; `crates/ax-mcp/src/remote/orchestration.rs:271,341,350,479` | **live** S11c: with orchestration off, the CLI prints `run d59ecbde… is queued` |
| OD-09 | No graceful shutdown, and agent processes are orphaned. There is no SIGINT/SIGTERM handler. The child is in its own process group, so a terminal Ctrl-C never reaches it. Early-return paths drop only the direct child, leaving grandchildren running. | `exec.rs:450-452,520` | **code** |
| OD-10 | Fencing (D6) is missing on several worker writes: the snapshot and workdir UPDATE, `append_log`, the `Cancelled` transition, and the three statements in `retry`. | `exec.rs:419-427,486,601,629`; `runs.rs:746-756,960-972` | **code** |
| OD-11 | `ensure_schema` checks table **names** only. There is no version table and no ALTER path, so a database from the first build pass misses later columns and every query fails. It is not an ax-db numbered migration. | `crates/ax-orchestrator/src/schema.rs:222-238,444-460` | **code** |
| OD-12 | Cancel races normal exit: `Cancelling → Completed` is not an allowed edge. `finish` returns Err, the run sticks in `cancelling` and later becomes `unknown_outcome` although its output was stored. | `exec.rs:600-603`; `runs.rs:117-118` | **code** |
| OD-13 | Heartbeats share `.ax/ax.db` with the indexer. The lease is 30 s, but a write can wait the 180 s busy timeout. A long index transaction can therefore fence out a healthy run, and by OD-04 end the scheduler. | `exec.rs:221-222`; `crates/ax-db/src/lib.rs:174-200` | **code**; contention not measured under load |
| OD-14 | No heartbeat during `preparing`. Context build and worktree creation run without renewing the lease, and synchronous `git` calls block the async runtime. | `exec.rs:274-278,317-323,379,505-534`; `orch.rs:505-520` | **code** |
| OD-15 | Unknown cost counts as zero after approval. A `NeedsApproval` run gets no `reserved_usd`. `approve()` queues it without a budget re-check, and the ledger sums `COALESCE(cost_usd, reserved_usd, 0)`. This violates D13. | `crates/ax-orchestrator/src/runs.rs:505-515,690-698,727-731` | **code** |
| OD-16 | A project-admin key can rewrite or enable a **global** agent in `~/.ax/global.db` through remote MCP `agentSave`, `agentEnable` and `agentDisable`. That affects every project on the machine. | `remote/orchestration.rs:215-246`; `store.rs:561,690` | **code** |
| OD-17 | A read creates tables. Running `ax agent list` creates all 18 `orch_*` tables in `~/.ax/global.db`, even with orchestration off. | `store.rs:104-105,272` | **live** S2: 0 → 18 tables |

### Medium

| ID | Defect | Where | Evidence |
|---|---|---|---|
| OD-18 | A run with no vendor is left in `preparing` until its lease expires. `run_to_end` claims the run before it checks `runtime_for`. The error text also has a double space: `vendor  is not supported`. | `orch.rs:533-547` | **live** S6/S14: 2 runs in `preparing`; recovered to `interrupted` only by a later `serve --once` |
| OD-19 | Scheduled, event, workflow and replay runs of a safely configured agent always fail. Claude enforces only tools, `accept_unenforced` exists only on the manual CLI, and the templates' defaults restrict network, filesystem, git and deploy. | `exec.rs:69-75,162-182,371-378` | **live** S6b: `blocked: this runtime cannot enforce the network restriction, …` |
| OD-20 | `retry` is three statements with no transaction. A crash leaves the run in `retrying` forever, and Skip-overlap schedules then skip every later fire. It also skips the budget re-check and writes no audit row. | `runs.rs:746-758`; `schedule.rs:348` | **code** |
| OD-21 | A run is committed as `pending` before its state transition. A crash leaves it `pending` forever, because `recover_expired` ignores that state. | `runs.rs:698-724,864` | **code** |
| OD-22 | `recover_expired` is not atomic. Between its SELECT and its UPDATE it does not re-check the lease, so a renewed run can be fenced out. | `runs.rs:864-891` | **code** |
| OD-23 | `orchestration.enabled` is read once, at serve start, and `local_options` hard-codes `enabled: true`. Switching orchestration off does not stop a scheduler that is already running. | `orch.rs:524-529,1034` | **code** |
| OD-24 | Only one scheduler is meant to run, but nothing enforces it. There is no lock, so two `ax schedule serve` processes can both run. The Replica check fails open (`.ok().flatten()`). With `Overlap::Replace`, the second process cancels the first process's run for the same fire time. | `orch.rs:1038-1043`; `schedule.rs:364-387` | **code** |
| OD-25 | Event-triggered runs ignore the schedule's `overlap`, `start_at` and `end_at`. The schedule overlap check is a COUNT followed by an INSERT. | `events.rs:266-281`; `schedule.rs:345-379` | **code** |
| OD-26 | The kill switch only moves `running` and `paused` runs, so `preparing` runs still spawn. It is stored per project, but the button says "Stop everything" and the audit row says "installation". | `runs.rs:349-382` | **code** |
| OD-27 | A retry overwrites the earlier attempt's `cost_usd`, so retry spending leaves the ledger. The per-run `maxCostUsd` is checked only after a run completes. | `exec.rs:573-588` | **code** |
| OD-28 | Git worktrees in `.ax/runs/<id>` are never removed. Prune leaves them too. | `exec.rs:313-330`; `runs.rs:1050-1078` | **code** |
| OD-29 | Delete checks only parent references, so an agent that a schedule or workflow targets can still be deleted. This violates AO-1-08. | `store.rs:722-760` | **code** |
| OD-30 | Log sequence numbers race. `MAX(seq)+1` runs in autocommit from two reader tasks, and the error is dropped with `let _`, so log lines are lost silently. | `runs.rs:961-965`; `exec.rs:486` | **code** |
| OD-31 | The ax context is passed in **argv** (`claude -p "<prompt + project context>"`). It is visible in `ps` and limited by `ARG_MAX`. | `exec.rs:77-84` | **live** S7b: the fake claude prints `-p hi\n\n# Project context from ax …` |
| OD-32 | A `period_limits` flag that does not parse is treated as no limits (fail-open). | `runs.rs:474-477` | **code** |

### Low

| ID | Defect | Where |
|---|---|---|
| OD-33 | The remote MCP audit actor is the fixed string `"admin"`. | `crates/ax-mcp/src/remote/server.rs:1209` |
| OD-34 | Event causation is read from the `AX_RUN_ID` env var. An agent can unset it to get past the self-trigger and depth limits. | `orch.rs:1541`; `events.rs:231-240` |
| OD-35 | Debounce is a fixed time bucket, so a burst that crosses a bucket boundary fires twice. | `events.rs:254-259` |
| OD-36 | The `Paused` run state is unreachable, but it still counts toward concurrency. | `runs.rs:139-140,776,876-879` |
| OD-37 | Prune clears `snapshot` but keeps `snapshot_hash`. A replay is then accepted and fails later. | `runs.rs:1014-1018,1060-1066` |
| OD-38 | Workflow `Node` and `Workflow` accept unknown fields, so a typo such as `need:` silently drops an ordering. | `workflow.rs:39-41,55-56` |
| OD-39 | Orchestrator sync follows symlinks and never removes the files of disabled or deleted agents. | `sync.rs:111-113` |
| OD-40 | `claim()` ignores `not_before`, which skips the retry backoff. | `runs.rs:805-809` |
| OD-41 | Catch-up after more than about 7 days down picks stale fire times, because the scan stops at 10,000 iterations. | `schedule.rs:447` |
| OD-42 | On Windows, `taskkill /T` is used without a job object. On Unix, SIGKILL is sent with no SIGTERM grace period. | `exec.rs:252-268` |

### Frontend (`crates/ax-admin/web-ui/src`)

| ID | Defect | Where |
|---|---|---|
| OD-50 | **A failed tool call looks like an empty list.** `Listing` checks only `query.error`, while `useQuery` stores `isError` results with `error: null`. A refused call shows "No runs yet." | `pages/orchestration.tsx:90`; `store/queryStore.ts:119` |
| OD-51 | "New agent" (default id `my-agent`) and "New workflow" (default id `review-flow`) silently overwrite an existing definition. `agentSave` uses the server's current version, so concurrent edits are lost. | `pages/orchestrationEditors.tsx:43,240`; `remote/orchestration.rs:218-223` |
| OD-52 | Run and Start send no prompt or input, so runs and `{{input}}` are always empty. | `pages/orchestration.tsx:150,296` |
| OD-53 | No confirmation for "Stop everything", the kill switch, Cancel, Disable or Approve. No busy state, so a double-click creates two runs. | `pages/orchestration.tsx:68` |
| OD-54 | Statuses mislead: <ul><li>An agent with unknown cost shows `$0.00`.</li><li>There is always exactly one "local" worker, even when no scheduler runs.</li><li>Schedules show "active" while orchestration is off.</li><li>Isolation always says "git worktree".</li><li>The overview covers only 200 runs and does not say so.</li><li>Vendor evidence (`source`) is dropped.</li></ul> | `orchestrationModel.ts:34,127`; `remote/orchestration.rs:136,185,528-531` |
| OD-55 | A "once" schedule is converted with the browser's timezone, not the timezone chosen in the form. | `orchestrationModel.ts:212` |
| OD-56 | Two nav entries are both called "Agents" and point at the two stores. | `pages.ts:111,114` |
| OD-57 | <ul><li>Existing schedules cannot be edited.</li><li>Schedules and workflows cannot be deleted, in the UI or the backend.</li><li>`limits`, `limitsSet` and `events` are never called.</li><li>The Workers table is not inside `.orch-scroll`, so the page scrolls sideways at phone width.</li></ul> | `orchestrationEditors.tsx:183`; `orchestration.tsx:343` |
| OD-58 | Errors in the overview, NextTimes, RunDetail, the Logs tab and the editor render as nothing or as a false empty state. RunDetail polls the full log every 3 s forever. | `orchestration.tsx:99,177,233`; `orchestrationEditors.tsx:51,146` |

## 2. Architectural problems

| ID | Problem |
|---|---|
| OA-01 | SPEC-1B (approved) made agent definitions policy and said `ax-orchestrator` starts at runs. The commit that followed (`95842fb8`) kept a full registry in the orchestrator. That registry has inheritance, overrides, global scope and YAML, which SPEC-1B P2 and the D4 change had ruled out. The two stores, two export paths and two "Agents" pages all follow from this. |
| OA-02 | The service-crate rule (D1, AO-9-05) is broken. The scheduler loop and `AxContext` live in `ax-cli`. Overview metrics and the `agentSave` upsert live in `ax-mcp`. CLI and MCP each build their own `Registry` and `enabled()`. |
| OA-03 | The scheduler is hosted in `ax schedule serve`, a foreground CLI command, not in `ax server run` (D5). Remote `runStart` only queues, and nothing executes it unless someone keeps `serve` running on that machine. |
| OA-04 | Persistence is not owned by ax-db migrations (D3/R1). `ensure_schema` creates 18 tables lazily in **both** `.ax/ax.db` and `~/.ax/global.db`, and checks names only. |
| OA-05 | Run state shares the indexer's SQLite file and pool (3 connections, 180 s busy timeout). D3 required contention to be measured; it never was. |
| OA-06 | The orchestrator duplicates existing subsystems instead of reusing them. <ul><li>Redaction: a third implementation, next to ax-usage and ax-memory.</li><li>Budgets: `orch_flags.period_limits` instead of ax-usage budgets (D13).</li><li>Snapshot and replay: `orch_runs.snapshot` instead of `context_manifests` and `replay_runs` (D12).</li><li>Vendor catalog: a JSON file plus `find_on_path` instead of the `ax-installer` target catalog (D8).</li><li>Context: `ax_core::build_context` instead of the preflight engine (AO-5-01).</li></ul> |
| OA-07 | The adapter trait covers 5 of the 12 D8 operations. Execute, cancel and usage live in a separate `Runtime` trait, and there is only one runtime (`claude`), whose flags are not verified. |
| OA-08 | There is no single module switch. `orchestration.enabled` gates some entry points (OD-08, OD-23), and the crate does work (table creation) even with orchestration off (OD-17). The module is not optional at build time either: ax-cli always links it. |
| OA-09 | The security model rests on the agent not running `ax`. There is no separation between the identity of the agent's process and the identity of the operator (OD-06, OD-34). |
| OA-10 | PLAN.md's status tables in `../agent-orchestration/` contradict the code. Slice 13 is listed as "Not built", yet the editors, cron builder and calendar exist. No requirement box in the old SPEC is ticked, and none has evidence. |

## 3. Missing functionality (against the old master spec ids)

- **AO-1-08:** dependents of schedules and workflows.
- **AO-1-10, AO-3-15:** replication and Primary-only scheduling.
- **AO-2-01:** the full adapter trait.
- **AO-2-04, AO-2-06:** vendors other than Claude Code.
- **AO-3-03:** webhook, file and dependency triggers. Git, spec, plan and memory events are polled only while `serve` runs.
- **AO-3-05:** windows, blackouts, max per period, jitter, schedule timeout and conditions.
- **AO-3-13, AO-3-14:** graceful shutdown, worker registration and backpressure.
- **AO-4-05..07:** remote workers, worker capability report, automatic worker selection.
- **AO-5-01..03:** preflight reuse, token budget, the 17-field snapshot. **AO-5-06:** cross-vendor replay.
- **AO-6-02..04, AO-6-07:**
  - Node types for subworkflow, webhook, notification and bounded loop.
  - Typed variables.
  - A result schema.
  - Workflow budget and permissions.
- **AO-7-01, AO-7-04, AO-7-06, AO-7-08:** budget scopes, price catalog link, budget policies, budget-bound fallback.
- **AO-8-01:** roles and scopes on the CLI. **AO-8-04:** explicit grants for deploy and push. **AO-8-09:** leak tests.
- **AO-9-03:** local MCP tool. **AO-9-05:** call-site test.
- **AO-11-03:** use of the existing retention settings.
- **AO-14-02:** numbered migration and upgrade test.
- **Admin:**
  - schedule edit and delete
  - workflow delete
  - limits UI
  - events UI
  - component and e2e tests for the six orchestration pages

## 4. Existing functionality that must be preserved

| Capability | Covered by |
|---|---|
| Run state machine with allowed edges only | `tests/runs.rs::every_state_moves_only_along_the_allowed_edges` |
| Atomic claim with lease, fencing token and stale-worker refusal | `one_claim_wins_and_a_stale_worker_cannot_write` |
| Expired lease → `interrupted`/`unknown_outcome`, never back to `running` | same test; **live** S16: two runs recovered to `interrupted` |
| Budget reservation in the queuing transaction; concurrent runs cannot together pass a limit | `period_limits_reserve_before_a_run_starts`, `concurrent_runs_cannot_together_pass_a_limit` |
| Unknown cost under a cost limit needs approval | `an_agent_whose_cost_cannot_be_bounded_waits_for_approval_under_a_cost_limit` |
| Timeout kills the process group, then retries with backoff | `a_run_past_its_timeout_is_stopped_and_retried_within_its_limit`, `a_running_run_can_be_cancelled` |
| Off switch, kill switch, D11 block, approval wait | `nothing_runs_while_orchestration_is_off_or_the_kill_switch_is_on`, `a_restriction_the_runtime_cannot_enforce_blocks_the_run`, `an_agent_that_requires_approval_waits_for_a_person`; **live** S4b, S6b, S13 |
| Cron with timezone and DST (gap fires once, repeat fires once) | `cron.rs` unit tests |
| Schedule idempotency key per fire time; bounded catch-up | `a_schedule_fires_once_per_fire_time_…`, `missed_fire_times_follow_the_policy_…` |
| Events: versioned envelope, dedupe, self-trigger and depth limits, debounce, cooldown | all 10 tests in `tests/events.rs` |
| Worktree per writing run; replay never pushes or deploys; prune; log masking | `tests/events.rs` (named tests); **live** S8: 0 raw secrets in the logs |
| Workflow validation (cycles, dangling edges) and engine (order, approval, failure, cancel) | `tests/workflows.rs` |
| Registry narrowing, optimistic concurrency, revisions | 58 tests in `tests/registry.rs`, 3 proptests in `tests/properties.rs`. Keep the narrowing rules when definitions move. |
| Policy agents (SPEC-1B): `.agents/agents/*.md`, ownership-checked export to `.claude/agents/`, import, conflict report | about 30 tests in `ax-policy/src/agents.rs`; `ax-mcp/src/tools.rs` tests; `e2e/admin.spec.ts:598` |
| Remote tool behind the admin grant; unknown arguments refused | `ax-mcp/tests/remote_admin.rs:5269,5325` |
| Admin: action and argument names match the backend; sortable tables with `aria-sort`; schedule preview before save; new schedules paused; templates installed disabled with no permissions | `orchestrationModel.test.ts`, `pages.test.ts:139-144` |
| `ax agent economics` and `ax agent optimize` (Pi) | existing CLI |
| Zero orchestration cost in preflight | **live**: after `ax init` and five preflights, `.ax/ax.db` has no `orch_*` table |

## 5. Baseline measurements

The binary for every number below is `target-dev/debug/ax` (an **unoptimized debug build**, default features), on a 4 vCPU, 15 GB cloud container. A release or slim build will be faster. Use these numbers only for comparison with later runs of the same build profile, never as absolute figures. They were measured with `evidence/meas.py` (`getrusage` of children).

### Index (this repository)

| Metric | Value |
|---|---|
| `ax init .` (full index) | 505.5 s wall, 486 s user CPU, max RSS 376 MB |
| Graph | 23,955 nodes, 150,508 edges, 1,990 code files, 790 docs |
| `.ax/ax.db` | 129.6 MB, WAL mode |

### Preflight (`ax preflight --prompt "Audit the agent orchestration scheduler and worker lifecycle" --json`)

| Metric | Value |
|---|---|
| Wall time, 5 runs | 1.25, 1.16, 1.23, 1.11, 1.07 s (median 1.16 s) |
| Max RSS | 147.7–151.1 MB |
| JSON size | 193,004 bytes |
| `inject` text | 88,799 characters (about 22k tokens) |
| Syscalls (strace -c) | 9,781 total: 7,818 `pread64`, 77 `pwrite64`, 3 `fsync`, 536 `fcntl` (locks), 1,347 `openat` |
| Databases opened | `.ax/ax.db` (5 opens), `~/.ax/global.db` (3), `~/.ax/usage.db` (2) |
| Orchestration share | none: preflight touches no `orch_*` table, so the overhead is 0 |

### Orchestration CLI (small scratch project, 1 file)

| Metric | Value |
|---|---|
| `ax agent list` | 0.05 s, 66 MB RSS |
| `ax agent run … --accept-unenforced` (fake claude, includes the context build) | 0.11 s, 76.5 MB RSS |
| `ax schedule serve --once` (recover 2 runs, run 1 queued) | 0.07–0.09 s, 67–68 MB RSS |
| Idle `ax schedule serve` (5 s tick), 30 s | 16 `pwrite64`, 90 `pread64`, 0 `fsync` |
| Tables created as a side effect | 18 `orch_*` in `~/.ax/global.db` from one `ax agent list` (OD-17) |

### Not measured, needed before phase 05 changes behaviour

- Heartbeat and log write load with a busy run next to a running indexer (OD-13).
- Contention on `.ax/ax.db` under `ax sync` combined with `serve`.
- A release-build preflight.

### Baseline: tests

| Suite | Status |
|---|---|
| `cargo test -p ax-orchestrator` (tests: registry 58, runs, events 10, workflows 4, properties 3; cron unit tests) | **not run**: build needs the owner's yes (`slim-ax-only`) |
| `cargo test -p ax-policy` (agents) | **not run**, same reason |
| `cargo test -p ax-mcp --test remote_admin` | **not run**, same reason |
| `npm test` in `crates/ax-admin/web-ui` | **not run**: no `node_modules`, and installing is a build step |
| Live smoke ([evidence/smoke.log](evidence/smoke.log)) | **ran**, results above |

Coverage gaps (no test exists):
- the `serve` loop and how it handles errors
- cross-process double scheduling
- the Replace and Parallel overlap policies
- process-group kill of grandchildren
- graceful shutdown
- lease renewal during a long run
- contention with the indexer
- self-approval by an agent
- CLI and MCP enabled-gates
- redaction of `output` and `error`
- component and e2e tests for the six orchestration admin pages

## 6. Migration risks

| Risk | Why | Handling (phase) |
|---|---|---|
| Live `orch_agents` data on owners' machines | The commit has shipped since release 10.2.0, so installations may hold orchestrator agents, schedules and runs in `.ax/ax.db` and `~/.ax/global.db`. | Phase 02: a one-way, idempotent import into policy agents, with a report; old tables kept read-only for one release. |
| Partially-shaped `orch_*` tables | They were made by an earlier build with missing columns (OD-11). | Phase 02: a numbered migration that inspects columns and adds or rebuilds them. |
| Global agents | Policy agents are project-only (SPEC-1B P2). | Owner decision (SPEC open point Q2) before phase 02. |
| Inheritance and overrides in use | Policy agents have no inheritance. | Phase 02 flattens to the resolved agent at import, records the source, and keeps the narrowing rules. |
| `.claude/agents/*.md` owned by two stores | Ownership hashes disagree. | Phase 02: one owner (policy). Orchestrator ownership rows become policy `export_hash` when the content matches; otherwise the file is reported as a conflict. |
| Moving the scheduler into `ax server run` | Users who start `ax schedule serve` by hand. | Phase 05 keeps `serve` as a thin alias that refuses when a server-hosted scheduler holds the lease. |
| Turning on enforcement fixes | OD-08, OD-15 and OD-19 change outcomes: runs that queued before will now be refused or need approval. | Release note; the old/new behaviour table in the phase plan. |
| Shared SQLite file | Moving run state to its own file changes backup and replication. | Phase 12 decides on the measured contention (OD-13), not before. |

## 7. Recommended implementation sequence

1. **Phase 02: one definition source and real migrations.** OD-01, OD-07, OD-11, OD-17, OD-29, OA-01 and OA-04. Everything else depends on a single agent model.
2. **Phase 03: optional module and gates.** OD-08, OD-23, OD-26 and OA-08. Do this before any behaviour can be turned on by default.
3. **Phase 04: execution correctness.** OD-05, OD-09, OD-10, OD-12, OD-14, OD-18, OD-20 to OD-22, OD-28, OD-30, OD-31 and the low items OD-36, OD-37, OD-40 and OD-42.
4. **Phase 05: scheduler host and worker.** OD-02 to OD-04, OD-13, OD-24, OD-25, OD-35, OD-41 and OA-03.
5. **Phase 06: security.** OD-06, OD-16, OD-33, OD-34, OD-19 (an explicit grant model instead of `--accept-unenforced`) and OA-09.
6. **Phase 07: budgets.** OD-15, OD-27, OD-32 and OA-06 (budgets).
7. **Phase 08: context and replay.** OD-31 (the content side), OA-06 (context, snapshot) and AO-5-*.
8. **Phase 09: vendors.** OA-07, the flag verification, the ax-installer catalog and the capability evidence.
9. **Phase 10: interfaces.** OA-02, the call-site test, the local MCP tool and CLI/MCP parity.
10. **Phase 11: admin UI.** OD-50 to OD-58 and the merged Agents page.
11. **Phase 12: performance, migration tests, failure suite, docs, independent audit.** OA-05, OA-10.

Phases 04 and 05 can only be verified together for scheduler paths. Phase 06 must land before any document calls unattended runs safe.

## 8. Live check transcript summary

These are taken from [evidence/smoke.log](evidence/smoke.log).

| Step | Expectation | Result |
|---|---|---|
| S2 | `ax agent list` with orchestration off changes nothing | **fails**: 18 tables were created in `global.db` |
| S4b | A run with orchestration off is refused with a non-zero exit | **passes** (exit 1) |
| S6 | A missing vendor is refused before a claim | **fails**: the run is stuck in `preparing` |
| S6b | A restricted agent on claude is blocked, naming the controls | **passes** (D11) |
| S7b/S8 | No raw secret in any stored field | **fails** for `orch_runs.output`; passes for logs and snapshot |
| S9 | A policy agent can run | **fails**: not found |
| S11c | `schedule trigger` with orchestration off is refused | **fails**: the run is queued |
| S12b | `serve --once` with orchestration off refuses | **passes** |
| S13 | The kill switch blocks a new run | **passes** |
| S16 | Expired leases are recovered to `interrupted` | **passes** |
