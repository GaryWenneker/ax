# Plan 08: Intelligence storage and caching

Status: **revision 1, 2026-11-29; in force with the spec approval of 2026-11-29.** Belongs to [SPEC.md](../SPEC.md) revision 2.

- Slice: A
- Depends on: [02 AX Intelligence core](PLAN-02-core.md)
- Spec scenarios: H1-H6
- Request phase: 08 (see [REQUEST.md](../REQUEST.md))

## Tasks

- [ ] Schema version table with up and down scripts; project tables in `ax.db`, user tables in `~/.ax/intelligence.db` (D4)
- [ ] Tables: providers, models, policies, requests, results, usage, jobs, schedules, evaluations, feedback, profiles, proposals, audit
- [ ] Cache identity hash of twelve parts
- [ ] Expiry, size cap, cleanup, statistics, provenance
- [ ] Negative entries
- [ ] `schema status|rollback`

## Acceptance

A box is checked only with a reference to the test or evidence line that shows it.

- [ ] H1: fault injection at each statement leaves no table
- [ ] H2: up and down rehearsal for every version
- [ ] H3: twelve single-field changes, twelve misses
- [ ] H4 to H6
- [ ] No existing table altered (schema diff test)

## History

| Revision | Date | Change |
|---|---|---|
| 1 | 2026-11-29 | First draft |
