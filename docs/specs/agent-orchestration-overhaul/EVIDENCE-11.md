# EVIDENCE-11: monitoring, budgets and performance

Spec: [SPEC-11.md](SPEC-11.md) · Plan: [PLAN-11.md](PLAN-11.md)

Status: **in progress.** Slices are added as they land. Under the owner's cadence of 2026-12-06 (`aoo-cadence`, `pink-gate`), there is no in-phase review loop; real defects found during the phase are fixed in one batch after it; the release build follows after the owner's yes. PLAN-11 boxes are ticked only when the phase closes, with the evidence named here.

## Slices

| Slice | Commit | Content |
|---|---|---|
| 11-A ledger and reservation | (this commit) | `orch_budget_ledger`, one row per attempt (schema step 16, migrated from runs that were queued); spend is the ledger sum, reported else reserved. `perRunDefaultUsd` on the limits. Approve re-checks and reserves in its transaction; retry and requeue re-check and reserve a new row; `run.retry` and `run.approve_refused` are audited. Limits that cannot be parsed fail closed and are shown with their raw value and error. `runs::budget_report` gives `kind`, `used` and `remaining` per limit and the cost per agent as `unknown (N runs)`. The per-run cap is listed as `cost cap (post-hoc)` in `unenforced()` and the preview. `ax run budget --json` and `--per-run-default`; MCP `limits`; the admin Budgets page "Limit use" and "Cost per agent". |
| 11-B scoped limits | (this commit) | Orchestration limits in the ax-usage budget settings (`orchestrationLimits`; `ax-usage::budget_limits`): scopes project, agent, schedule, workflow, vendor (in `ax.json`) and installation (in `~/.ax/config.json`), UTC periods day, ISO week and calendar month, `maxRuns`, `maxCostUsd`, `perRunDefaultUsd`. Every applying limit binds a run in the insert, approve and requeue transactions; the narrowest refusing one is named with its numbers. Reserve: the agent's cap, else the most specific applying limit's `perRunDefaultUsd`, else the machine default. Unparsable entries fail closed. One-time migration of `orch_flags.period_limits` and `orchestration.monthlyLimitUsd` (Q11-5). `ax budget` lists the limits with their use and opens no orchestrator database while the module is off. `ax run budget --scope/--target/--period/--max-runs/--max-cost/--remove`; MCP `limits`/`limitsSet` scoped; the admin Budgets page lists, adds, changes and removes limits. |

## Tests per slice

**11-A.** Each was seen failing before its fix (logs in the session scratchpad), except where noted:
- `crates/ax-orchestrator/tests/budget_ledger.rs` (12): scenarios 1 (reservation on approval, refusal without a bound, per-run default wins, approve over a limit), 2 (three attempts, three rows, `used = 3`), 3 (a retry over the limit becomes `budget_exceeded`; a retry that fits reserves a new row), 4 (unparsable limits wait for approval, are shown, `--clear` works) and 6 (post-hoc cap in `unenforced()`). Scenarios 7, 8 and the machine-source test were red only as compile failures against the new API.
- `crates/ax-orchestrator/tests/schema.rs` s14: migration from the 2026.3.0 fixture writes ledger rows (red with the migration's insert disabled).
- `crates/ax-mcp/tests/budget_actions.rs` (3); `crates/ax-cli/tests/orchestration_parity.rs` `run_budget_reports_kind_used_and_remaining_and_fails_closed_as_in_mcp`.
- Web unit tests in `orchestrationModel.test.ts` and `orchestrationPagesModel.test.ts`; e2e story "11-A: Budgets …" in `orchestration-views.spec.ts`.
- Found by the gate run, not by the slice's own tests: the larger futures overflowed the 2 MB debug test-thread stack in `ax-mcp` `orchestration_actions` (`events_are_emitted_filtered_detailed_and_typed`), aborting all 26 tests of that target. Fixed by boxing the `ax_orchestration` action future and `eventEmit`'s call. The gate script now names a test target that aborts.

Gates on 11-A: fmt, clippy (0), Rust 1618 passed with the known root-only failure, parity 23, npm 647, typecheck, e2e 80, 30, 3 and 60.

**11-B.** Each was seen failing first; where the implementation was written with the test, by a mutation of the implementation (logs in the session scratchpad):
- `crates/ax-usage/tests/orchestration_limits.rs` (9): parsing, the monthly ax-usage budget unchanged, errors, day/ISO week/month windows (year end, month end, leap year), save/replace/remove, clear, machine migration idempotent. Red as a compile failure.
- `crates/ax-orchestrator/tests/budget_scopes.rs` (12): scenario 5 (an agent's weekly limit binds that agent's run, not another's), a binding test per scope kind (schedule, workflow, vendor, installation), every applying limit binds and the narrowest is named, the most specific per-run default is reserved, period boundaries (day, week, month), approval re-checks, unreadable limits fail closed and can be cleared, migration once, unparsable old limits are not moved. Red by mutations: targets ignored (6 failing), no calendar window (1), fail open (2), widest first (3), no migration (1), no legacy binding (1). The installation test was red only as a compile failure.
- `crates/ax-mcp/tests/budget_scopes.rs` (4): scoped set, list, change, refusals and remove; a body without scope sets the project limits; `limits` migrates once and keeps the old key; with the module off the budget section opens no database. Red by mutations (reads while off, scope ignored, no migration).
- `crates/ax-cli/tests/orchestration_parity.rs`: the CLI and MCP write the same limit and report, and `ax budget` lists it; with the module off `ax budget` opens no orchestrator database (red by mutation).
- Web unit tests in `orchestrationPagesModel.test.ts` (red on the missing exports); e2e story "a-11-B: Budgets adds, changes and removes …" in `orchestration-views.spec.ts` (its first run failed on a wrong dialog title in the test itself, not on the page); the 11-A story, the `populated at` stories and `07-11: Budgets` in `orchestration.spec.ts` were changed to the new form.

Gates on 11-B (the full gate run, `ax-usage` now included): fmt, clippy (0), Rust 2237 passed with the known root-only failure (no test target aborted), parity 25, npm 647, typecheck, e2e `orchestration-views` 81, `modules` 3, `workflow-designer` 60. `orchestration` failed once at "07-05: Delete asks first" (the deleted workflow's Delete button was still shown; 14 later stories did not run), then passed 30/30 in two reruns with the gates' settings: recorded as a flake. Not seen red: the installation-scope binding test (compile failure only), `a_body_without_a_scope_sets_the_project_limits`, the CLI scoped-limit parity test and the "a-11-B" story.

## Deviations (for a SPEC-11 revision note)

- **11-A D1, spend counting.** Rows of skipped runs are left out; a run refused before reserving has no row. Attempts that ran on a run that later became `budget_exceeded` now count. The period is filtered on the ledger row's time, not the run's creation time.
- **11-A D2.** A run waiting for approval holds no reservation; it reserves when approved.
- **11-A D3.** New column `orch_runs.cost_bound_usd` (the agent's cap resolved at creation), so approve and retry can reserve without resolving the agent again.
- **11-A D4.** The ledger has no `scope` column yet (U1 names one); scopes come with 11-B.
- **11-A D5.** An approval that would pass a limit ends the run `budget_exceeded` instead of leaving it waiting; with nothing to reserve, the approval is refused and the run keeps waiting.
- **11-A D6.** `ax run budget` prints text by default now; `--json` gives the report.

- **11-B D1.** The ledger still has no scope column: spend per scope filters `orch_runs` by agent, vendor, schedule and workflow run (joined to the workflow id).
- **11-B D2.** An installation limit is defined machine-wide but counted over the ledger of the project it is checked in; there is no sum across projects.
- **11-B D3.** Installation limits are stored only in `~/.ax/config.json`, the other scopes only in the project's `ax.json`; a limit in the other file is an error and fails closed.
- **11-B D4 (Q11-5 old key).** After the move, `orch_flags.period_limits` is left in place (older binaries still read it) and is no longer read or written by ax; the move is recorded by the flag `period_limits_migrated`. `orchestration.monthlyLimitUsd` is removed from `config.json` in the same write that adds the installation limit.
- **11-B D5.** Until moved, the old limits still bind, read as scoped limits. The move runs from MCP `limits`/`limitsSet`, `ax run budget` and `ax budget` while the module is on; the service host does not run it.
- **11-B D6.** Every applying limit binds: a project's limits no longer replace the machine's monthly limit (`module.rs` s16 changed).
- **11-B D7.** The report's flattened 11-A fields (`maxRunsPerDay`, …) are replaced by `limits`; `source` is `settings`, `none` or `unreadable`, and `errors` lists each unreadable file.
- **11-B D8.** `--max-cost-per-30-days` and `maxCostPer30DaysUsd` stay as aliases of the calendar month. MCP `limitsSet` without a scope replaces the project's limits (as 11-A); `ax run budget` without `--scope` changes only the flags given.
- **11-B D9.** Clearing the project scope also ends old limits that cannot be read. The settings tool can still write `orchestration.monthlyLimitUsd`; it is read as an installation limit and moved on the next read.
- **11-B D11.** `ax-orchestrator` now depends on `ax-usage` (for the settings), which brings `reqwest` and `tiktoken-rs` into its build. The slim binary already linked `ax-usage`.
- **11-B D10.** The refusal texts changed: cost reads *<limit>: <period> cost $used used + $reserve reserve passes $max*, runs *<limit>: <period> runs: N started, the limit is M*.
## For the after-phase fix batch

- MCP `agents` computes cost from the latest 500 runs (latest attempt) while `limits.agents`, the CLI and the Budgets page read the ledger over all attempts, so the two can differ for runs with several attempts.
- AOO-11-06 "the report says so": the export report does not yet name the post-hoc cap.

- Scheduled and workflow runs refused by a scoped limit are tested in the orchestrator only, not end to end through the scheduler and the service.
- The flake "07-05: Delete asks first" (1 in 3 runs).

## Pink gate (paused)

None yet.
