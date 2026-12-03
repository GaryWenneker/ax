# PLAN-04: unified agent registry

Spec: [SPEC.md](SPEC.md) (N1, N13) · Previous: [PLAN-03](PLAN-03.md) · Next: [PLAN-05](PLAN-05.md)

Plan id in ax: `aoo-plan-04`. Depends on: PLAN-03.

Numbering: phase 01 drafted this as PLAN-02, and phase 02 renumbered it PLAN-03. It became phase 04 with the owner's phase 04 instruction, "Unified Agent Registry".

Fixes: OD-01, OD-07, OD-11, OD-17 (the table half), OD-29, OD-39, OA-01, OA-04.

## Requirements

- [ ] **AOO-04-01** Every `orch_*` table is created by numbered ax-db migrations in `.ax/ax.db`, and `ensure_schema` is removed.
  - *Acceptance:* `CURRENT_SCHEMA_VERSION` is incremented.
  - *Acceptance:* `grep -rn "ensure_schema" crates/ax-orchestrator/src` returns nothing.
  - *Acceptance:* a migration test opens a fresh database and finds all tables.
- [x] **AOO-04-02** A migration repairs databases written by the first build pass.
  - *Acceptance:* a fixture of the 2026.3.0 `orch_runs`, with a column missing (for example `replay_of`), migrates. After that, `create_run` succeeds and existing rows are kept, verified by counting rows before and after.
- [x] **AOO-04-03** Policy agents carry the fields the runtime needs: vendor, model, fallbacks, tools allow and deny, permissions, budget, execution policy, grants (placeholder for PLAN-06) and skills, rules, specs and plans references.
  - *Acceptance:* round trip through `.agents/agents/<name>.md` frontmatter keeps every field (property test).
  - *Acceptance:* unknown keys are kept, as SPEC-1B P1 requires.
- [ ] **AOO-04-04** The orchestrator reads definitions only from policy.
  - *Acceptance:* `ax-orchestrator` depends on `ax-policy`.
  - *Acceptance:* `Registry::get` and `Registry::resolve` read `policy_agents`.
  - *Acceptance:* a policy agent saved through `ax_policy_manage kind=agent` runs with `ax agent run <name>`. This is the integration test for OD-01: RED on `7938f5bc`, GREEN after.
- [x] **AOO-04-05** The narrowing rules move to policy save: permissions and budgets can only narrow against the project baseline.
  - *Acceptance:* the 58 `tests/registry.rs` narrowing cases are ported or kept green against the facade, and each widening case is refused.
- [ ] **AOO-04-06** `orch_agents`, `orch_agent_revisions` and `orch_agent_overrides` are imported once into policy agents.
  - *Acceptance:* the import runs idempotently: a second run changes 0 rows.
  - *Acceptance:* each imported agent records `importedFrom: orch:<id>@<version>`.
  - *Acceptance:* inheritance and overrides are flattened, with the resolved content hash recorded (Q3).
  - *Acceptance:* a JSON report lists imported, skipped and conflicting agents.
- [ ] **AOO-04-07** Old definition tables become read-only after the import.
  - *Acceptance:* a write through the old `Registry::create`, `update` or `delete` returns `Error::Moved("policy")`.
  - *Acceptance:* the CLI `ax agent create`, `update` and `delete` call the policy store (same flags, same `--json` shape).
- [x] **AOO-04-08** One writer for `.claude/agents/<name>.md`: policy export.
  - *Acceptance:* `orch_vendor_files` rows whose hash matches the file become policy `export_hash`.
  - *Acceptance:* `ax agent sync` calls policy export.
  - *Acceptance:* a test with a file owned by the old store and one hand-edited file shows 1 adopted and 1 conflict, with 0 bytes changed in the hand-edited file.
- [x] **AOO-04-09** Delete is refused while a schedule, workflow node or event trigger references the agent.
  - *Acceptance:* a test deletes an agent that a paused schedule targets: refused, listing the schedule id.
- [x] **AOO-04-10** Vendor file writes never follow a symlink, and files of disabled or deleted agents are removed when Ax owns them.
  - *Acceptance:* a test with a symlink at the target path gives a conflict, and the link target is unchanged.
- [ ] **AOO-04-11** Global agents follow the owner's answer to Q2. If they are dropped, `~/.ax/global.db` `orch_*` tables are reported by `ax agent doctor` and never written.
  - *Acceptance:* a test with a global agent in a fixture `global.db` gives a doctor report and no write.

### Added by the owner's phase 04 instruction (2026-12-02)

The owner's phase 04 asks for global and project agents, inheritance, project overrides and vendor-specific overrides. That answers master-spec Q2 and Q3: keep them, do not flatten.

- [x] **AOO-04-12** One canonical agent definition serves both Policy (agents as files and as policy) and Orchestration (runs).
  - *Acceptance:* a change made through either interface is visible in the other at once. Integration test: save through `ax_policy_manage`, read through `ax_orchestration agent`, and the reverse.
- [x] **AOO-04-13** Scope and inheritance: global and project agents, a parent chain, project overrides and vendor overrides. A child never widens an inherited restriction.
  - *Acceptance:* the existing narrowing tests (58) pass against the canonical store, and the effective and resolved configuration is shown by `ax agent show --resolved` and the remote `agent` action.
- [ ] **AOO-04-14** Migration preview and rollback.
  - *Acceptance:* `ax agent migrate --dry-run` lists every agent with its outcome (imported, merged, conflict).
  - *Acceptance:* `ax agent migrate --rollback` restores the state before the migration, from a recorded backup.
  - *Acceptance:* ids, revision history, schedule and workflow references, and vendor files are kept (test with a fixture from 2026.3.0).
- [x] **AOO-04-15** Synchronization keeps vendor-file ownership and conflict detection. A manually maintained file is never overwritten without `--force`.
  - *Acceptance:* the conflict tests of both former stores pass against the one writer.

## State after phase 04 (2026-12-03)

Rows are ticked only where [EVIDENCE-04](EVIDENCE-04.md) holds a test for them: 02, 03, 05, 08, 09, 10, 12, 13 and 15. The rows still open, and why:
- **01:** replaced by SPEC-04 R14, a lazy versioned schema. The acceptance as written would create `orch_*` tables while the module is off. The owner decides.
- **04:** writes go through an injected `DefinitionWriter`, not through a dependency on `ax-policy`. Every other acceptance is met. The owner decides.
- **06:** no flattening, per Q3 as the owner answered it. The import is otherwise tested. The owner decides.
- **07:** the refusal is `Error::Invalid("… run ax agent migrate first")`, not `Error::Moved("policy")`.
- **11:** Q2 was answered "keep global agents", so there is no doctor report of dropped tables. The owner decides.
- **14:** tested with data written to the old tables by this build's code, not with a 2026.3.0 data fixture.

## Old and new behaviour

| Action | Before | After |
|---|---|---|
| Run a policy agent | not found | runs |
| `ax agent create` | writes `orch_agents` | writes `policy_agents` and `.agents/agents/<name>.md` |
| `ax agent sync --force` on a policy-owned file | overwrites | the same owner, so no conflict |
| Global agent | stored in `global.db` | per Q2 |
