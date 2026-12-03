# Plan 08: Intelligence storage and caching

Status: **revision 1, 2026-11-29; in force with the spec approval of 2026-11-29.** Belongs to [SPEC.md](../SPEC.md) revision 2.

- Slice: A
- Depends on: [02 AX Intelligence core](PLAN-02-core.md)
- Spec scenarios: H1-H6
- Request phase: 08 (see [REQUEST.md](../REQUEST.md))

## Tasks

- [x] Schema version table with up and down scripts; project tables in `ax.db`, user tables in `~/.ax/intelligence.db` (D4) 
- [x] Tables: providers, models, policies, requests, results, usage, jobs, schedules, evaluations, feedback, profiles, proposals, audit 
- [x] Cache identity hash of twelve parts 
- [x] Expiry, size cap, cleanup on write, statistics, provenance
- [ ] Scheduled cleanup job (plan 17) and in-memory layer (only if plan 09 measures a need)
- [x] Negative entries 
- [ ] `schema status|rollback` commands (plan 22; the functions `storage::version` and `storage::rollback` exist and are tested)

## Acceptance

A box is checked only with a reference to the test or evidence line that shows it.

- [x] H1: fault injection at each statement leaves no table — evidence: `crates/ax-intelligence/tests/storage.rs` (16 tests), mutants 44/44
- [x] H2: up and down rehearsal for every version — evidence: `crates/ax-intelligence/tests/storage.rs` (16 tests), mutants 44/44
- [x] H3: twelve single-field changes, twelve misses — evidence: `crates/ax-intelligence/tests/storage.rs` (16 tests), mutants 44/44
- [x] H4 to H6 — evidence: `crates/ax-intelligence/tests/storage.rs` (16 tests), mutants 44/44. H6 "still writes an audit row" is checked in plan 05, where the audit row is written
- [x] No existing table altered (schema diff test) — evidence: `crates/ax-intelligence/tests/storage.rs` (16 tests), mutants 44/44

## History

| Revision | Date | Change |
|---|---|---|
| 1 | 2026-11-29 | First draft |
| 2 | 2026-11-29 | Schema and cache done and checked. Commands wait for plan 22, the cleanup job for plan 17 |
