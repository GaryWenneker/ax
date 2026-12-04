# Plan 15: Predictive context intelligence

Status: **revision 1, 2026-11-29; in force with the spec approval of 2026-11-29.** Belongs to [SPEC.md](../SPEC.md) revision 2.

- Slice: E
- Depends on: [09 Context intelligence](PLAN-09-context.md), [17 Scheduling intelligence](PLAN-17-scheduling.md)
- Spec scenarios: I8
- Request phase: 15 (see [REQUEST.md](../REQUEST.md))

## Tasks

- [ ] Next-file, symbol, rule, skill and memory prediction from session history and graph neighbors
- [ ] Prefetch into the cache within a resource limit
- [ ] Hit and miss recording; suppression of repeated misses

## Acceptance

A box is checked only with a reference to the test or evidence line that shows it.

- [ ] Delivered payload size is unchanged by prediction (test)
- [ ] Measured: hit rate, latency change, repeated-request change; reported
- [ ] Off by default; resource limit enforced

## History

| Revision | Date | Change |
|---|---|---|
| 1 | 2026-11-29 | First draft |
