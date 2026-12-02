# PLAN-07: budgets and cost

Spec: [SPEC.md](SPEC.md) (N10) · Previous: [PLAN-06](PLAN-06.md) · Next: [PLAN-08](PLAN-08.md)

Plan id in ax: `aoo-plan-07`. Depends on: PLAN-04, PLAN-06.

Fixes: OD-15, OD-27, OD-32, OA-06 (budgets). Old ids: AO-7-*.

## Requirements

- [ ] **AOO-07-01** An approved run under a monetary limit reserves an amount:
  - `budget.maxCostUsd`, when the agent sets it;
  - otherwise the limit's `perRunDefaultUsd`;
  - otherwise nothing: approval is refused with the reason.
  - *Acceptance:* approve, finish with unknown cost, then `used` includes the reservation. RED on `7938f5bc`.
- [ ] **AOO-07-02** Each attempt is a ledger row: run id, attempt, reserved, reported, kind. Retries add rows and never overwrite one.
  - *Acceptance:* 3 attempts at $1 each give `used = 3`.
- [ ] **AOO-07-03** Retry re-checks the budget in the same transaction as the requeue.
  - *Acceptance:* a retry that would pass the limit becomes `budget_exceeded`.
- [ ] **AOO-07-04** A limit that cannot be parsed fails closed: runs under it need approval, and `ax run budget` shows the parse error.
  - *Acceptance:* test.
- [ ] **AOO-07-05** Budgets live in ax-usage budget settings with scopes: project, agent, schedule, workflow, vendor, installation. Periods: day, week, month. The orchestrator ledger reads those settings.
  - *Acceptance:* `ax budget` shows orchestration scopes, and an agent-scope limit binds a run.
- [ ] **AOO-07-06** The per-run `maxCostUsd` is enforced where the runtime reports cost during a run (stream parse). Otherwise it is listed in `unenforced()` as `cost cap (post-hoc)`, and the report says so.
  - *Acceptance:* the fake vendor streams cost and is stopped at the cap, or the agent shows `post-hoc` in validation.
- [ ] **AOO-07-07** Unknown cost is shown as "unknown" everywhere: CLI, MCP and admin per-agent totals.
  - *Acceptance:* an agent with 2 unknown-cost runs shows `unknown (2 runs)`, never `$0.00` (OD-54).
- [ ] **AOO-07-08** Reports label each limit as `hard` (enforced before or during the run) or `estimate` (post-hoc or reported).
  - *Acceptance:* `ax run budget --json` has a `kind` per limit.
