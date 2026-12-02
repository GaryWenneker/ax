# PLAN-10: interfaces and service-crate consolidation

Spec: [SPEC.md](SPEC.md) (N3) · Previous: [PLAN-09](PLAN-09.md) · Next: [PLAN-11](PLAN-11.md)

Plan id in ax: `aoo-plan-10`. Depends on: PLAN-02 to PLAN-09, as each lands.

Fixes: OA-02. Old ids: AO-9-*.

## Requirements

- [ ] **AOO-10-01** No orchestration logic in `ax-cli` or `ax-mcp`. The following move into `ax-orchestrator`, behind one function each:
  - the raw SQL (`orch.rs:1182-1193`);
  - the overview metrics;
  - the `agentSave` upsert.
  - *Acceptance:* a call-site test parses `crates/ax-cli/src/commands/orch.rs` and `crates/ax-mcp/src/remote/orchestration.rs` and fails on `sqlx::` or `Registry::new` outside one shared constructor.
- [ ] **AOO-10-02** CLI and MCP parity: every CLI `--json` output and the matching MCP action return the same field names and shapes.
  - *Acceptance:* a parity test runs each pair on a fixture and diffs the keys.
- [ ] **AOO-10-03** Optimistic concurrency on every save: `agentSave`, `scheduleSave` and `workflowSave` require `basedOn` (the version the editor loaded). A mismatch returns `conflict` with the current version. A create with an existing id returns `exists`.
  - *Acceptance:* tests for both. These are the backend half of OD-51.
- [ ] **AOO-10-04** Delete for schedules and workflows, in the backend and the CLI, refused while a run is active.
  - *Acceptance:* tests.
- [ ] **AOO-10-05** Run and start accept a prompt and input in CLI and MCP. The MCP schema documents them.
  - *Acceptance:* `runStart{id,prompt}` and `workflowStart{id,input}` reach the vendor (fake vendor asserts it).
- [ ] **AOO-10-06** Local MCP tool `ax_orchestration` (read actions plus `runStart` for an operator), under the same gate.
  - *Acceptance:* stdio MCP test.
- [ ] **AOO-10-07** A full run, from definition to result, works with MCP not installed (old AO-9-04).
  - *Acceptance:* CLI-only e2e script in CI.
- [ ] **AOO-10-08** Help and the CLI reference are updated (`docs-with-features`). The `ax agent` help separates definition, run and Pi economics commands.
  - *Acceptance:* doc diff.
