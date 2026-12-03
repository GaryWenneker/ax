# Plan 07: Budget and cost management

Status: **revision 1, 2026-11-29; in force with the spec approval of 2026-11-29.** Belongs to [SPEC.md](../SPEC.md) revision 2.

- Slice: A
- Depends on: [02 AX Intelligence core](PLAN-02-core.md), [08 Intelligence storage and caching](PLAN-08-storage-cache.md)
- Spec scenarios: G1-G10
- Request phase: 07 (see [REQUEST.md](../REQUEST.md))

## Tasks

- [x] Estimate from token counts and a price
- [ ] Prices read from the `ax-usage` catalog and `pricing.toml` (plan 22, where models are listed)
- [x] Budgets per user, project, provider, model, capability, task, day, month
- [x] Atomic reservation across all applicable budgets
- [x] Reconcile, crash recovery
- [x] Unknown price and missing exchange rate rules
- [x] Simulation (function; command in plan 22)
- [x] Usage export (rows and CSV; command in plan 22)

## Acceptance

A box is checked only with a reference to the test or evidence line that shows it.

- [x] G1 to G10 — evidence: `tests/budget.rs` (16), mutants 87/87; G8 in `tests/engine.rs`
- [x] G2 stress repeated 100 times with zero overspend (`AX_INTELLIGENCE_STRESS_ROUNDS=100`)
- [x] Property: spend plus reservations never exceeds a hard limit, for any interleaving the test generates
- [x] Default monthly budget EUR 10, changeable

## Deferred, with reason

- Provider billing reconciliation: no provider billing API is called; the report states estimated and provider-reported usage apart
- Organisation budgets (no organisation identity)

## History

| Revision | Date | Change |
|---|---|---|
| 1 | 2026-11-29 | First draft |
| 2 | 2026-11-29 | Ledger done and checked |
