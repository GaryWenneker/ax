# Plan 07: Budget and cost management

Status: **revision 1, 2026-11-29; in force with the spec approval of 2026-11-29.** Belongs to [SPEC.md](../SPEC.md) revision 2.

- Slice: A
- Depends on: [02 AX Intelligence core](PLAN-02-core.md), [08 Intelligence storage and caching](PLAN-08-storage-cache.md)
- Spec scenarios: G1-G10
- Request phase: 07 (see [REQUEST.md](../REQUEST.md))

## Tasks

- [ ] Estimate from counted tokens and `ax-usage` pricing
- [ ] Budgets per user, project, provider, model, capability, task, day, month
- [ ] Atomic reservation across all applicable budgets
- [ ] Reconcile, crash recovery
- [ ] Unknown price and missing exchange rate rules
- [ ] Simulation command
- [ ] Usage export

## Acceptance

A box is checked only with a reference to the test or evidence line that shows it.

- [ ] G1 to G10
- [ ] G2 stress repeated 100 times with zero overspend
- [ ] Property: spend plus reservations never exceeds a hard limit, for any interleaving the test generates
- [ ] Default monthly budget EUR 10, changeable

## Deferred, with reason

- Provider billing reconciliation: no provider billing API is called; the report states estimated and provider-reported usage apart
- Organisation budgets (no organisation identity)

## History

| Revision | Date | Change |
|---|---|---|
| 1 | 2026-11-29 | First draft |
