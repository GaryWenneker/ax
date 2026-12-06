# SPEC-11: monitoring, budgets and performance

Master spec: [SPEC.md](SPEC.md) · Plan: [PLAN-11.md](PLAN-11.md) · Previous: [SPEC-10.md](SPEC-10.md)

Status: **approved by the owner on 2026-12-06**, with the recommended answer to every question Q11-1 … Q11-13. U1-U11 stand as written. Written on 2026-12-06 after phase 10 closed. The owner's instruction was "Fix and continue afterwards with 11". Everything is built in the headless ax and the headless admin; `crates/ax-web` and `crates/ax-desktop-client` are not touched. Phase 11 follows the owner's cadence of 2026-12-06 (memories `pink-gate`, `aoo-cadence`):
- no in-phase review loop to wait on;
- real defects found during the phase are fixed in one batch after it, and below-bar findings are paused in the evidence;
- the release build runs after the phase, and only after the owner's yes.

## Audit (base `35cb7ea4`)

A reader new to the code wrote this audit. Every reference was opened at `35cb7ea4`.

Path abbreviations:
- orch = `crates/ax-orchestrator/src`
- srv = `crates/ax-mcp/src/remote/orchestration.rs`
- cli = `crates/ax-cli/src/commands/orch.rs`
- UI = `crates/ax-admin/web-ui/src`
- guide = `site/src/content/docs/guides/agent-orchestration.md`

What already holds:

**Budgets**
- Period limits are per project only. They are stored in `orch_flags` under `period_limits`: `maxRunsPerDay`, `maxCostPerDayUsd` and `maxCostPer30DaysUsd`. A set is validated as above 0 and audited as `budget.set` (runs.rs:655-700).
- The budget check runs in the same transaction as the run insert, so two runs cannot both take the last of a limit. Spend is `TOTAL(COALESCE(cost_usd, reserved_usd, 0.0))` (runs.rs:712-782).
- A run that fits stores `reserved_usd`. The amount is the agent's `budget.maxCostUsd`, or else the machine `defaultMaxCostUsd` (runs.rs:1188-1221).
- With a money limit set and no bound on the agent, a run needs approval (runs.rs:758-764).
- The machine settings live in `~/.ax/config.json` under `orchestration` (settings.rs:32-48, 335-345).
- A workflow node is blocked while a period budget is used up, without storing a run (runs.rs:1228-1256).
- The per-run `maxCostUsd` is checked after the run: a completed run over its cap becomes `BudgetExceeded` (exec.rs:1285-1297). `cost_kind` is `reported` or `unknown` (runs.rs:1141-1148).
- Unknown cost is shown as unknown:
  - the admin `cost()` and the Overview's `unknown (N runs)` (UI/orchestrationModel.ts:33-37; UI/orchestrationPagesModel.ts:14-20);
  - MCP `overview` and `agents` (`knownCostUsd`, `runsWithUnknownCost`; srv:614-615, 665-666);
  - `ax run list`, which prints `cost unknown` (cli:2217-2220).
- The orchestrator does not use ax-usage. The ax-usage `BudgetSettings` is one monthly budget, global with a project override (`crates/ax-usage/src/budget.rs:23-45`). `ax budget` knows no orchestration scope.

**Health**
- `orch_service_lease` holds the owner, host, fencing token, expiry, heartbeat and a `health` JSON (schema.rs:246-255), renewed every 2 s tick (service.rs:84-89, 215-230).
- `Health` holds the service state, slots, busy and per-component counters (service.rs:97-137).
- MCP `overview` gives module, kill switch, service readiness from the live lease, runtimes (cached for 60 s) and run counts (srv:585-627). `workers` gives the lease holder's health and active claims (srv:1620-1655).

**Runs page** (UI/pages/orchestration.tsx:286-432)
- Search on agent and reason; filters on agent, state, trigger and vendor; duration, attempt, cost and reason columns; Approve, Cancel (single and bulk) and Retry.
- RunDetail shows state transitions and reads the log incrementally with `afterSeq`, until the run has finished.
- The backend `logs(after_seq)` is at runs.rs:2301-2320, tested in `crates/ax-mcp/tests/orchestration_actions.rs:255-286`.
- MCP `runSnapshot` exists. Replay exists only on the CLI (`ax run replay`).

**Audit trail**
- `orch_audit` is its own table with redacted detail (schema.rs:190-197), written at about 33 call sites: budget, retention, grants, approve, cancel, replay, accept-unenforced, schedule and workflow actions, module, kill switch and `gate.refused`.
- It is read by MCP `audit`, `ax audit` and the admin Audit page.
- Run state changes and output live in `orch_run_events` and `orch_run_logs`, apart from the audit.

**Database**
- `SCHEMA_VERSION` 15, with repair, tested from the 2026.3.0 fixture (tests/schema.rs).
- Indexes: `orch_runs_state` and `orch_workflow_runs_schedule`.
- Retention: `ax run prune` and `retention_days` remove the logs, snapshots, output and manifests of finished runs, old processed events and worktrees. Run rows, run events and the audit stay (runs.rs:539-571, 2401-2486).

**Failure tests that exist**
- A killed host (tests/service.rs l6, r1, r3).
- A held write lock (service.rs l12; registry.rs `contention_with_a_busy_writer`).
- A corrupt schedule (l10).
- Cancel racing completion (fence.rs `cancel_wins_when_it_came_first`).
- A log store that fails (fence.rs).
- Two hosts (l5, `two_processes.rs`).
- Daylight-saving changes (reads.rs) and a controlled clock for `wait`.

**Tooling**
- `ax agent migrate`, with dry run and rollback.
- `evidence/meas.py` and the AUDIT §5 baseline, both on a debug build.

| # | Gap | Where | Rows |
|---|---|---|---|
| G1 | Approval reserves nothing (OD-15): a `NeedsApproval` run stores no `reserved_usd`, and `approve()` queues it without a budget re-check, so an approved run of unknown cost counts as $0. No `perRunDefaultUsd` on a limit. | runs.rs:1205-1214, 1594-1596, 766-772 | 01 |
| G2 | No ledger: one `reserved_usd` and one `cost_usd` per run; each attempt overwrites `cost_usd` (OD-27). SPEC-06 Q6-3 approved "orch_runs is the ledger". | runs.rs:1141-1148; SPEC-06 | 02 |
| G3 | Retry and requeue do not re-check the budget (`attempt + 1` only); `retry_run` is not audited. | runs.rs:1573-1590, 1669-1731 | 03, 20 |
| G4 | Fail-open (OD-32): `period_limits` that cannot be parsed bind nothing at run time, while `ax run budget` errors on them, so even `--clear` fails. | runs.rs:668-679, 723-731; cli:2308-2331 | 04 |
| G5 | No scopes (agent, schedule, workflow, vendor, installation) and no week or calendar month. The limits are not in ax-usage settings. The admin Budgets page says "not available yet". | runs.rs:655-666; budget.rs:23-45; UI/pages/orchestration.tsx:647-651 | 05 |
| G6 | The cost cap is post-hoc and is not listed in `unenforced()`, the preview or the report. Claude runs use `--output-format json`, which has no stream. | exec.rs:122-155, 1285-1297 | 06 |
| G7 | No per-agent cost total in the admin or the CLI; `agentRows` drops `runsWithUnknownCost`. | UI/orchestrationModel.ts:39-46 | 07 |
| G8 | No `kind` (`hard` or `estimate`) per limit. `ax run budget` has no `--json` and no used or remaining amounts. | cli:420-430, 2308-2331 | 08 |
| G9 | No contention numbers: p50/p95 claim and heartbeat latency, lost leases, busy errors. Busy timeout 180 s, run lease 30 s (OD-13). PLAN-11 names "EVIDENCE-10" (read: EVIDENCE-11); master N14 says phase 12. | ax-db/src/lib.rs:29-36; exec.rs:275, 495-510 | 09 |
| G10 | The performance targets were not measured again since AUDIT §5. The service lease is 30 s where the master spec says 60 s (SPEC-03 S3). | AUDIT §5; service.rs:84-89 | 10, 22 |
| G11 | The upgrade test covers the orchestrator schema only. Not covered: `~/.ax` with global agents, "the module stays off", "the previous binary still opens the database". | tests/schema.rs; one_registry.rs | 11 |
| G12 | Failure tests are scattered and not named per scenario. No real SQLITE_BUSY injection (only a held lock). No wall-clock jump forward and back. | tests/service.rs, fence.rs, reads.rs | 12 |
| G13 | No recorded real Claude Code run (AOO-06-04/05 also open). No machine of the owner is attached to this session. | `evidence/record-claude.sh` | 13 |
| G14 | The guide says "there is no separate ledger" and "budgets per agent … not yet". Health, retention and upgrade notes are missing. | guide:237-246; README.md:104, 225 | 14 |
| G15 | The old `docs/specs/agent-orchestration/PLAN.md` status tables are stale and do not point to this spec. | that file:54-108 | 15 |
| G16 | No follow-up spec draft for the deferred items. | `docs/specs/` | 17 |
| G17 | Health is not from runtime evidence: HTTP `/health` is the constant `{"ready":true}`; queued, running and blocked are counted from the latest 200 runs, not the queue; no database health (busy errors, schema version, WAL size); worker heartbeats per run are not exposed; there is no single model shared by CLI, MCP and admin. | `crates/ax-mcp/src/remote/server.rs:305`; srv:588-620 | 18 |
| G18 | Runs page: search and filters run on the client over the latest 100 runs; no server filter on state, trigger, date or text; agent revision, model, snapshot, trigger reference and blocking reason are not shown; no Replay on MCP or the admin; `logs()` has no limit. | UI/pages/orchestration.tsx:286-363; srv:1127-1140; runs.rs:2301-2309 | 19 |
| G19 | Admin traffic pollutes project activity: every remote tool call records an MCP call row in usage.db and a session event, and with verbose logging appends to the project log. The admin polls every 3-15 s. Run executions and budget refusals are not audit rows. | `crates/ax-mcp/src/server.rs:631-670`; remote/server.rs:2328-2330 | 20 |
| G20 | Database: `ensure_schema` runs 2 queries on each of about 58 calls. Missing indexes on `orch_runs (created_at)`, `(agent_id, created_at)`, `schedule_id`, `workflow_run_id`, and `orch_events (processed_at)`. The `(?1 IS NULL OR col = ?1)` pattern defeats indexes. The budget SUM scans by `created_at`. Retention is off by default; run rows and run events are never bounded. | schema.rs:361-384; runs.rs:2133-2137, 539-547 | 21 |
| G21 | No measurement harness for N agents, large history, event volume or concurrent preflights. | `evidence/` | 22 |

## Conflicts with approved decisions

- **C1 (SPEC-06 Q6-3).** "orch_runs is the ledger" was approved. AOO-11-02 asks for a ledger row per attempt. Proposed: a ledger table, recorded as a revision of Q6-3 (Q11-3).
- **C2 (master N14).** N14 places the contention decision in phase 12; PLAN-11-09 places it here and cites EVIDENCE-10. Proposed: measure and decide in phase 11, record it in EVIDENCE-11, and revise N14 (Q11-7).
- **C3 (PLAN-12 overlap).** AOO-12-02 (upgrade), 12-03 (real runtime), 12-04 (failure suite) and 12-06 (final performance) overlap 11-11, 11-13, 11-12 and 11-10/22. Proposed: phase 11 builds the tests and takes the first measurement; phase 12 runs them again as the final evidence (Q11-9).
- **C4 (master lease 60 s vs built 30 s).** Proposed: keep 30 s and measure it (G10); a change only follows from the numbers.

## Decisions (proposed)

| # | Decision |
|---|---|
| U1 | **Reservation and ledger (11-01..03).** A limit gains `perRunDefaultUsd`. An approved run reserves the agent's `budget.maxCostUsd`, else the limit's `perRunDefaultUsd`, else the machine `defaultMaxCostUsd`. If none applies, approval is refused with the reason. A new table `orch_budget_ledger (run_id, attempt, reserved_usd, reported_usd, kind, scope, at)` gets one row per attempt and never overwrites one. Spend is the sum over the ledger: reported where known, else reserved. Approval, retry and requeue re-check the budget in the same transaction as the state change; a retry that would pass the limit becomes `budget_exceeded`. Schema step 16 migrates existing runs into one row each. |
| U2 | **Fail closed (11-04).** Limits that cannot be parsed make every run under them need approval. `ax run budget`, MCP `limits` and the admin show the parse error and the raw value, and `--clear` and a new set still work. |
| U3 | **Scopes and periods (11-05).** Limits live in the ax-usage budget settings, in `~/.ax/config.json` and the project `ax.json`. The scopes are project, agent, schedule, workflow, vendor and installation, each with a period of day, ISO week or calendar month (UTC) and with `maxRuns`, `maxCostUsd` and `perRunDefaultUsd`. The reservation ledger stays in the orchestrator database (Q11-2). The existing `orch_flags.period_limits` are migrated once: the day stays a day, and 30 days becomes a calendar month, with a release note (Q11-5). Every limit that applies to a run binds it; the narrowest refusal is named. `ax budget` shows the orchestration scopes. The admin Budgets page edits them. With the module off, nothing reads the orchestrator database. |
| U4 | **Cost cap and labels (11-06..08).** The per-run cap stays post-hoc for every runtime. `unenforced()`, the agent preview and the report list it as `cost cap (post-hoc)`. Each limit in `ax run budget --json`, MCP `limits` and the admin has a `kind`: `hard` if it is checked before the run, `estimate` if it is checked after the run or relies on a reported cost. Used and remaining amounts are shown per limit. Per-agent totals show `unknown (N runs)` and never `$0.00`. |
| U5 | **Health (11-18).** There is one health model, read by MCP `overview`/`health`, `ax orch health` and the admin. It covers: the module; the service state from the live lease; scheduler and worker heartbeats with their age; runtime readiness; database health (schema version, busy errors since start, WAL size, the last integrity incident); queue depth and active and blocked counts from SQL counts, not a window of 200 runs. Each field is traced to its source in a test. HTTP `/health` reports the same readiness instead of a constant. |
| U6 | **Runs page (11-19).** Server-side filters on state, trigger, agent, vendor, date range and text, with a cursor page. The detail shows agent revision, runtime and model, trigger and its reference, the blocking reason, snapshot, cost with its kind, and incremental logs (`logs(after_seq, limit)`). Replay gets an MCP action and a button, with its gate and audit. |
| U7 | **Audit and admin traffic (11-20).** These are audited too: a person's run start, a retry, a requeue, and a budget refusal. Read calls made with the admin key do not write MCP call rows to usage.db, session events, or the project verbose log (Q11-11). Tests check which store each action writes to. |
| U8 | **Database (11-21).** The schema version is checked once per connection or pool, not on every call. Indexes are added for the hot reads named in G20, and the `IS NULL OR` filters are rewritten into index-using forms. EXPLAIN output goes into the evidence. Retention defaults to 90 days for logs, snapshots and output, and 365 days for run rows and run events; the audit is never pruned automatically (Q11-12). |
| U9 | **Measurements (11-09, 10, 22).** A harness in `evidence/11/` measures, on a pinned commit with the same build profile as AUDIT §5: disabled, idle, 1 agent, N agents, large history, contention (2 busy slots beside `ax sync`, with p50/p95 claim and heartbeat latency, lost leases and busy errors), high event volume, and concurrent preflights. The results go into EVIDENCE-11 as before-and-after tables. A target that is missed is listed as a defect. The N14 decision is recorded as a spec revision. |
| U10 | **Upgrade and failure suite (11-11, 12).** An upgrade test starts from a 2026.3.0 database and `~/.ax` with agents, schedules, runs and global agents. It checks the migration report, that runs and schedules are kept, and that the module stays off. "The previous binary opens the database" follows Q11-10. The failure suite is one test file with a named test per scenario: killed host, injected SQLITE_BUSY, corrupt schedule, cancel racing completion, full disk on the log, clock jump forward and back, and two hosts. Each test asserts the expected terminal states. |
| U11 | **Docs and cleanup (11-14, 15, 17).** The docs updated are the guide, the CLI reference, the admin pages, the security model, the module switch, the upgrade notes, the site and the README, with no per-version pages and memory still named as a primary capability. The old PLAN.md status tables are corrected and point to this spec. A follow-up spec draft covers the deferred items, without starting them. |

## Scenarios (each becomes a test, RED first)

1. An agent with no cost bound is approved under a money limit with `perRunDefaultUsd` 2 and finishes with unknown cost: `used` is 2.
2. Three attempts reporting $1 each give `used = 3` and three ledger rows.
3. A retry that would pass the limit becomes `budget_exceeded` and starts nothing.
4. A garbled limit puts the next run in `waiting_for_approval`; `ax run budget` shows the parse error; `--clear` works.
5. An agent-scope weekly limit binds that agent's run and not another agent's run; `ax budget` lists it.
6. An agent with `maxCostUsd` shows `cost cap (post-hoc)` in the preview and in `unenforced()`.
7. An agent with two unknown-cost runs shows `unknown (2 runs)` in the CLI, MCP and admin.
8. `ax run budget --json` has `kind`, `used` and `remaining` per limit.
9. The health fields each match their source: lease, heartbeat age, an SQL queue count, the schema version and the busy count.
10. Runs page: a server filter by state and date finds a run outside the newest 100, its detail shows revision, trigger and blocking reason, and Replay starts a replay (browser story).
11. Admin-key reads write no usage.db call row and no session event; a person's retry writes an audit row.
12. A query of each hot read uses its index (EXPLAIN), and retention prunes logs older than the default while the audit stays.
13. Upgrade from the 2026.3.0 fixture with `~/.ax` and global agents: report correct, data kept, module off.
14. The failure suite: each scenario ends in its expected terminal states.

## What must not change

- With the module off, nothing reads or writes orchestration state and no orchestration call is made (master N1).
- Refusals are decided before a run is stored (SPEC-05 X5), and the budget check stays in the insert transaction.
- Unknown cost is never shown as $0.00.
- Redaction at the storage boundary (N12); the audit keeps redacted detail only.
- No paid runtime in any test, and no external deployment.
- `crates/ax-web` and `crates/ax-desktop-client` are not touched.

## Slices

| Slice | Content | Rows |
|---|---|---|
| 11-A | Ledger and reservation: schema step 16, approval reserve, retry and requeue re-check, fail closed, post-hoc label, unknown per agent, `kind`/`used`/`remaining`. | 01-04, 06-08 |
| 11-B | Scopes and periods in ax-usage settings with migration; `ax budget`, MCP and the admin Budgets page. | 05 |
| 11-C | Health model and `/health`; database: schema check once, indexes, retention defaults, EXPLAIN. | 18, 21 |
| 11-D | Runs page with server filters, detail fields, replay; audit additions; admin traffic. | 19, 20 |
| 11-E | Upgrade test, failure suite, measurement harness and tables, N14 decision. | 09-12, 22 |
| 11-F | Docs, old PLAN.md, follow-up spec draft, EVIDENCE-11; after the phase: the fix batch and the release build after the owner's yes. | 13-15, 17 |

## Error cases

- A failed read of budgets, health or runs is said where the content would be, never shown empty.
- A refused approval or retry names the limit, its scope and period, and what to do.
- Settings that cannot be parsed are shown with the raw value and the parse error, and fail closed.

## New dependencies

None proposed.

## Questions for the owner

- **Q11-1 (11-13, real Claude Code run).** Recommended: record it as "not verified, moved to AOO-12-03", since no machine of the owner is attached to this session and paid calls need the owner's yes. Alternatives: the owner runs `evidence/record-claude.sh --yes` during phase 11; or mark it not verified with no move.
- **Q11-2 (11-05, where limits live).** Recommended: limits in ax-usage settings, the reservation ledger in the orchestrator database. Alternatives: move everything into ax-usage; or keep `orch_flags` and have `ax budget` only read it.
- **Q11-3 (C1, ledger).** Recommended: a new `orch_budget_ledger` table, recorded as a revision of SPEC-06 Q6-3. Alternatives: an attempts table; cumulative columns on `orch_runs`.
- **Q11-4 (per-run default).** Recommended: the limit's own `perRunDefaultUsd`, which wins over the machine `defaultMaxCostUsd`. Alternative: only the machine key.
- **Q11-5 (periods).** Recommended: calendar UTC day, ISO week and calendar month; today's rolling 30 days is migrated to a month, with a release note. Alternatives: rolling windows; or both.
- **Q11-6 (11-06, mid-run cap).** Recommended: post-hoc for every runtime, labelled as such. Alternative: parse Claude's stream output (an unverified flag, and more work).
- **Q11-7 (C2, N14).** Recommended: measure and decide in phase 11, and revise N14.
- **Q11-8 (where to measure).** Recommended: debug-profile relative numbers in this container on a pinned commit, the same profile as AUDIT §5. Any release-build figure goes to the owner's machine. Disk here is about 3 GB free, too little for a release build beside the dev build.
- **Q11-9 (C3, overlap with phase 12).** Recommended: phase 11 builds and first measures; phase 12 runs again as final evidence.
- **Q11-10 (11-11, previous binary).** Recommended: build `7938f5bc` in a separate target directory after a disk cleanup. If the disk does not allow it, an SQL-level compatibility check, marked partly verified.
- **Q11-11 (11-20, admin traffic).** Recommended: admin-key reads leave out usage.db call rows, session events and the verbose log. Alternatives: keep them tagged `transport=admin`; or leave out all admin calls, writes included.
- **Q11-12 (11-21, retention).** Recommended: 90 days for logs, snapshots and output; 365 days for run rows and run events; the audit never pruned automatically. Alternatives: off by default, as today; or one configurable value with no default.
- **Q11-13 (11-19, runs search).** Recommended: server-side filters with a cursor. Alternative: keep client filters over a larger window.
