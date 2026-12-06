# EVIDENCE-11: monitoring, budgets and performance

Spec: [SPEC-11.md](SPEC-11.md) · Plan: [PLAN-11.md](PLAN-11.md)

Status: **in progress.** Slices are added as they land. Under the owner's cadence of 2026-12-06 (`aoo-cadence`, `pink-gate`), there is no in-phase review loop; real defects found during the phase are fixed in one batch after it; the release build follows after the owner's yes. PLAN-11 boxes are ticked only when the phase closes, with the evidence named here.

## Slices

| Slice | Commit | Content |
|---|---|---|
| 11-A ledger and reservation | (this commit) | `orch_budget_ledger`, one row per attempt (schema step 16, migrated from runs that were queued); spend is the ledger sum, reported else reserved. `perRunDefaultUsd` on the limits. Approve re-checks and reserves in its transaction; retry and requeue re-check and reserve a new row; `run.retry` and `run.approve_refused` are audited. Limits that cannot be parsed fail closed and are shown with their raw value and error. `runs::budget_report` gives `kind`, `used` and `remaining` per limit and the cost per agent as `unknown (N runs)`. The per-run cap is listed as `cost cap (post-hoc)` in `unenforced()` and the preview. `ax run budget --json` and `--per-run-default`; MCP `limits`; the admin Budgets page "Limit use" and "Cost per agent". |

## Tests per slice

**11-A.** Each was seen failing before its fix (logs in the session scratchpad), except where noted:
- `crates/ax-orchestrator/tests/budget_ledger.rs` (12): scenarios 1 (reservation on approval, refusal without a bound, per-run default wins, approve over a limit), 2 (three attempts, three rows, `used = 3`), 3 (a retry over the limit becomes `budget_exceeded`; a retry that fits reserves a new row), 4 (unparsable limits wait for approval, are shown, `--clear` works) and 6 (post-hoc cap in `unenforced()`). Scenarios 7, 8 and the machine-source test were red only as compile failures against the new API.
- `crates/ax-orchestrator/tests/schema.rs` s14: migration from the 2026.3.0 fixture writes ledger rows (red with the migration's insert disabled).
- `crates/ax-mcp/tests/budget_actions.rs` (3); `crates/ax-cli/tests/orchestration_parity.rs` `run_budget_reports_kind_used_and_remaining_and_fails_closed_as_in_mcp`.
- Web unit tests in `orchestrationModel.test.ts` and `orchestrationPagesModel.test.ts`; e2e story "11-A: Budgets …" in `orchestration-views.spec.ts`.
- Found by the gate run, not by the slice's own tests: the larger futures overflowed the 2 MB debug test-thread stack in `ax-mcp` `orchestration_actions` (`events_are_emitted_filtered_detailed_and_typed`), aborting all 26 tests of that target. Fixed by boxing the `ax_orchestration` action future and `eventEmit`'s call. The gate script now names a test target that aborts.

Gates on 11-A: fmt, clippy (0), Rust 1618 passed with the known root-only failure, parity 23, npm 647, typecheck, e2e 80, 30, 3 and 60.

## Deviations (for a SPEC-11 revision note)

- **11-A D1, spend counting.** Rows of skipped runs are left out; a run refused before reserving has no row. Attempts that ran on a run that later became `budget_exceeded` now count. The period is filtered on the ledger row's time, not the run's creation time.
- **11-A D2.** A run waiting for approval holds no reservation; it reserves when approved.
- **11-A D3.** New column `orch_runs.cost_bound_usd` (the agent's cap resolved at creation), so approve and retry can reserve without resolving the agent again.
- **11-A D4.** The ledger has no `scope` column yet (U1 names one); scopes come with 11-B.
- **11-A D5.** An approval that would pass a limit ends the run `budget_exceeded` instead of leaving it waiting; with nothing to reserve, the approval is refused and the run keeps waiting.
- **11-A D6.** `ax run budget` prints text by default now; `--json` gives the report.

## For the after-phase fix batch

- MCP `agents` computes cost from the latest 500 runs (latest attempt) while `limits.agents`, the CLI and the Budgets page read the ledger over all attempts, so the two can differ for runs with several attempts.
- AOO-11-06 "the report says so": the export report does not yet name the post-hoc cap.

## Pink gate (paused)

None yet.
