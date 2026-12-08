# Plan 23: Server, replication and distributed intelligence

Status: **revision 1, 2026-11-29; in force with the spec approval of 2026-11-29.** Belongs to [SPEC.md](../SPEC.md) revision 2.

- Slice: F
- Depends on: [07 Budget and cost management](PLAN-07-budget.md), [17 Scheduling intelligence](PLAN-17-scheduling.md)
- Spec scenarios: K5
- Request phase: 23 (see [REQUEST.md](../REQUEST.md))

## Tasks

- [ ] Node role detection
- [ ] Offline quota
- [ ] Refusal and local fallback on a Replica
- [ ] Mixed-version behavior: a node without the feature ignores intelligence entirely

## Acceptance

A box is checked only with a reference to the test or evidence line that shows it.

- [ ] A Replica without quota makes zero external calls
- [ ] Two nodes cannot spend one budget twice
- [ ] Reconnection settles reservations
- [ ] Replication of existing data is unchanged (existing replication suite green)

## Deferred, with reason

- Replicated intelligence configuration and results (D13)

## History

| Revision | Date | Change |
|---|---|---|
| 1 | 2026-11-29 | First draft |
