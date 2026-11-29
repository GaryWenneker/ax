# Plan 17: Scheduling intelligence

Status: **revision 1, 2026-11-29; in force with the spec approval of 2026-11-29.** Belongs to [SPEC.md](../SPEC.md) revision 2.

- Slice: E
- Depends on: [05 Security, privacy and governance](PLAN-05-policy-privacy.md), [07 Budget and cost management](PLAN-07-budget.md), [08 Intelligence storage and caching](PLAN-08-storage-cache.md)
- Spec scenarios: I10
- Request phase: 17 (see [REQUEST.md](../REQUEST.md))

## Tasks

- [ ] Job and schedule tables, history, state
- [ ] Five-field cron parser with timezone; interval; one-time
- [ ] Event triggers
- [ ] Lease with fencing counter; idempotency key
- [ ] Retry, missed-run policy, concurrency and budget limits, cancel
- [x] Runner in `ax mcp remote serve`, once a minute per registered project; Primary or unreplicated nodes only (`runner.rs`, `tests/runner.rs`)
- [x] Built-in jobs: `cache_cleanup`, `budget_recover`, `evaluate`
- [ ] Memory quality, spec drift and cost report jobs: they need data from the memory, spec and usage crates, which the runner does not read yet. Such a job fails at once with a clear state instead of waiting

## Acceptance

A box is checked only with a reference to the test or evidence line that shows it.

- [ ] Two runners on one database never run a job twice (200 ticks)
- [ ] Crash mid-run is recovered once
- [ ] Cron parser property tests (next time is after now, matches fields, DST cases)
- [ ] A scheduled job is refused by the same policy and budget as an interactive one
- [ ] Cancel stops a running job within its deadline

## Deferred, with reason

- Notifications beyond a row in the admin and a log line

## History

| Revision | Date | Change |
|---|---|---|
| 1 | 2026-11-29 | First draft |
| 2 | 2026-11-29 | Jobs, schedules, lease and the runner done |
