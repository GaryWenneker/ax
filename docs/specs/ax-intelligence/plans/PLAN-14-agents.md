# Plan 14: Agent intelligence (reduced)

Status: **revision 1, 2026-11-29; in force with the spec approval of 2026-11-29.** Belongs to [SPEC.md](../SPEC.md) revision 2.

- Slice: E
- Depends on: [02 AX Intelligence core](PLAN-02-core.md), [08 Intelligence storage and caching](PLAN-08-storage-cache.md)
- Spec scenarios: I9
- Request phase: 14 (see [REQUEST.md](../REQUEST.md))

## Tasks

- [ ] Capability matrix data file, each cell `not_verified` until checked against vendor documentation with URL and date
- [ ] Task-to-target matching over installed targets with a stated reason
- [ ] Outcome tracking read from existing `agent_*` tables

## Acceptance

A box is checked only with a reference to the test or evidence line that shows it.

- [ ] No capability is marked verified without a source
- [ ] Matching is deterministic for a fixed input
- [ ] CLI path works with no MCP server

## Deferred, with reason

- Canonical agent definition, export and import: waits for `agent-orchestration/SPEC-1B.md` (D12)
- Agent handoff execution

## History

| Revision | Date | Change |
|---|---|---|
| 1 | 2026-11-29 | First draft |
