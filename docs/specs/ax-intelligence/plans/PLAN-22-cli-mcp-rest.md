# Plan 22: CLI, MCP and REST integration

Status: **revision 1, 2026-11-29; in force with the spec approval of 2026-11-29.** Belongs to [SPEC.md](../SPEC.md) revision 2.

- Slice: B
- Depends on: [02 AX Intelligence core](PLAN-02-core.md), [03 Universal model gateway](PLAN-03-gateway.md), [04 BYOK and credential management](PLAN-04-credentials.md), [05 Security, privacy and governance](PLAN-05-policy-privacy.md), [06 Intelligent model router](PLAN-06-router.md), [07 Budget and cost management](PLAN-07-budget.md), [08 Intelligence storage and caching](PLAN-08-storage-cache.md)
- Spec scenarios: K1-K3
- Request phase: 22 (see [REQUEST.md](../REQUEST.md))

## Tasks

- [x] `dispatch.rs` action table (`dispatch.rs` and `actions.rs`)
- [x] `ax intelligence` command group (`crates/ax-cli/src/commands/intelligence.rs`)
- [x] `ax_intelligence` tool, tool classes (admin, R9). No server fact: an existing test fixes the exact status JSON, and the admin hides the section when the tool is not listed
- [x] REST routes and OpenAPI file (D3): `GET|POST /v1/projects/{project}/intelligence/{action}`, `GET /v1/openapi/intelligence.json`
- [x] Help text; guide page, CLI and MCP reference, sidebar, README row

## Acceptance

A box is checked only with a reference to the test or evidence line that shows it.

- [x] K1: readable and JSON output, exit codes, no terminal needed — evidence: `crates/ax-cli/tests/intelligence_cli.rs` (5 with the feature, 1 without), `tests/dispatch.rs`, `tests/actions.rs`
- [ ] K2 including the listing size test
- [x] K3 including the route-coverage test — evidence: `crates/ax-mcp/tests/remote_intelligence.rs`
- [x] Copy-pasteable examples in `reference/cli.md` and the guide
- [ ] CLI-only workflow documented in the `ax-cli` skill

## Deferred, with reason

- Shell completion (ax has none)

## History

| Revision | Date | Change |
|---|---|---|
| 1 | 2026-11-29 | First draft |
| 3 | 2026-11-29 | REST routes and OpenAPI done: `crates/ax-mcp/src/remote/intelligence_rest.rs`, `tests/remote_intelligence.rs` (4). Found and fixed while testing them: two first uses of a new installation at the same moment could fail with "database is locked" (`storage::migrate`, `storage::open_user`) |
| 2 | 2026-11-29 | CLI and MCP tool done; A1 checked (command absent and dependency tree clean without the feature). Open: REST routes with OpenAPI, K2 listing-size test result, the CLI-only skill text, feature in `slim/build.sh` (R13) |
