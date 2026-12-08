# Plan 01: Repository and architecture discovery

Status: **revision 1, 2026-11-29; in force with the spec approval of 2026-11-29.** Belongs to [SPEC.md](../SPEC.md) revision 2.

- Slice: pre
- Depends on: none
- Spec scenarios: AUDIT.md
- Request phase: 01 (see [REQUEST.md](../REQUEST.md))

## Tasks

- [x] Inventory crates and dependency map (AUDIT 1)
- [x] Storage, schemas, memory, graph, neural, retrieval, context (AUDIT 2-4)
- [x] Specs, plans, sessions, replay (AUDIT 6-7)
- [x] Interfaces, admin, replication, auth (AUDIT 9, 11)
- [x] Agents and scheduling (AUDIT 10)
- [x] Security assessment (AUDIT 12)
- [x] Reuse inventory, decision records, migration strategy (AUDIT 13, 15, 16)

## Acceptance

A box is checked only with a reference to the test or evidence line that shows it.

- [x] AUDIT.md exists and every claim names a file — evidence: [AUDIT.md](../AUDIT.md)
- [ ] Fresh baseline run: `scripts/memory-bench.sh` and `cargo test -p ax-neural -- --ignored`, numbers written to `BASELINE.md` with commit and tool versions (needs the owner's yes to build)
- [ ] Preflight latency baseline for a fixed prompt set, 50 runs, median and p95, in `BASELINE.md`
- [ ] Headless binary size before the feature, in `BASELINE.md`

## History

| Revision | Date | Change |
|---|---|---|
| 1 | 2026-11-29 | First draft |
