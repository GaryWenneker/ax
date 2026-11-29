# Plan 22: CLI, MCP and REST integration

Status: **revision 1, 2026-11-29; in force with the spec approval of 2026-11-29.** Belongs to [SPEC.md](../SPEC.md) revision 2.

- Slice: B
- Depends on: [02 AX Intelligence core](PLAN-02-core.md), [03 Universal model gateway](PLAN-03-gateway.md), [04 BYOK and credential management](PLAN-04-credentials.md), [05 Security, privacy and governance](PLAN-05-policy-privacy.md), [06 Intelligent model router](PLAN-06-router.md), [07 Budget and cost management](PLAN-07-budget.md), [08 Intelligence storage and caching](PLAN-08-storage-cache.md)
- Spec scenarios: K1-K3
- Request phase: 22 (see [REQUEST.md](../REQUEST.md))

## Tasks

- [ ] `dispatch.rs` action table
- [ ] `ax intelligence` command group
- [ ] `ax_intelligence` tool, tool classes, server fact
- [ ] REST routes and OpenAPI file (D3)
- [ ] Help text; docs pages; README table

## Acceptance

A box is checked only with a reference to the test or evidence line that shows it.

- [ ] K1 for every command
- [ ] K2 including the listing size test
- [ ] K3 including the route-coverage test
- [ ] Every command has a copy-pasteable example in `reference/cli.md`
- [ ] CLI-only workflow documented in the `ax-cli` skill

## Deferred, with reason

- Shell completion (ax has none)

## History

| Revision | Date | Change |
|---|---|---|
| 1 | 2026-11-29 | First draft |
