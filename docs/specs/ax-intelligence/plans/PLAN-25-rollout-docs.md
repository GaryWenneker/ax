# Plan 25: Production rollout and documentation

Status: **revision 1, 2026-11-29; in force with the spec approval of 2026-11-29.** Belongs to [SPEC.md](../SPEC.md) revision 2.

- Slice: G
- Depends on: [24 Observability, testing and security audit](PLAN-24-observability-audit.md)
- Spec scenarios: Definition of done
- Request phase: 25 (see [REQUEST.md](../REQUEST.md))

## Tasks

- [ ] Guides: architecture, install, configuration, providers, BYOK, security, privacy, budget, scheduling, routing, evaluation, troubleshooting, enterprise, offline, container, upgrade, migration, rollback
- [ ] API, CLI and MCP reference
- [ ] Homepage and README, describing only what works
- [ ] Final implementation report

## Acceptance

A box is checked only with a reference to the test or evidence line that shows it.

- [ ] Every guide exists and names no unbuilt feature (checked against the deferred list)
- [ ] No per-version page
- [ ] Final report: every number has a command and a source state
- [ ] Rebuild of headless ax and ax-admin proposed to the owner

## History

| Revision | Date | Change |
|---|---|---|
| 1 | 2026-11-29 | First draft |
| 2 | 2026-11-29 | Guide, CLI and MCP reference, README row, evidence report done. The final report is EVIDENCE.md with STATE.md. Not done: the separate guides the request lists (enterprise, container, upgrade); the one guide page covers install, configuration, providers, keys, budget, privacy, scheduling, REST, storage and rollback |
