# PLAN-03: single definition store and real migrations

Spec: [SPEC.md](SPEC.md) (N1, N13) · Previous: [PLAN-02](PLAN-02.md) · Next: [PLAN-04](PLAN-04.md)

Plan id in ax: `aoo-plan-03`. Depends on: PLAN-02, plus the owner's answers to Q1, Q2 and Q3.

Numbering: drafted in phase 01 as PLAN-02. It became phase 03 when the owner made "optional module and settings" phase 02 (see [SPEC-02](SPEC-02.md)).

Fixes: OD-01, OD-07, OD-11, OD-17 (the table half), OD-29, OD-39, OA-01, OA-04.

Crates: `ax-db` (migrations), `ax-policy` (agents), `ax-orchestrator` (store facade, schema removal).

## Requirements

- [ ] **AOO-03-01** Every `orch_*` table is created by numbered ax-db migrations in `.ax/ax.db`, and `ensure_schema` is removed.
  - *Acceptance:* `CURRENT_SCHEMA_VERSION` is incremented.
  - *Acceptance:* `grep -rn "ensure_schema" crates/ax-orchestrator/src` returns nothing.
  - *Acceptance:* a migration test opens a fresh database and finds all tables.
- [ ] **AOO-03-02** A migration repairs databases written by the first build pass.
  - *Acceptance:* a fixture of the 2026.3.0 `orch_runs`, with a column missing (for example `replay_of`), migrates. After that, `create_run` succeeds and existing rows are kept, verified by counting rows before and after.
- [ ] **AOO-03-03** Policy agents carry the fields the runtime needs: vendor, model, fallbacks, tools allow and deny, permissions, budget, execution policy, grants (placeholder for PLAN-06) and skills, rules, specs and plans references.
  - *Acceptance:* round trip through `.agents/agents/<name>.md` frontmatter keeps every field (property test).
  - *Acceptance:* unknown keys are kept, as SPEC-1B P1 requires.
- [ ] **AOO-03-04** The orchestrator reads definitions only from policy.
  - *Acceptance:* `ax-orchestrator` depends on `ax-policy`.
  - *Acceptance:* `Registry::get` and `Registry::resolve` read `policy_agents`.
  - *Acceptance:* a policy agent saved through `ax_policy_manage kind=agent` runs with `ax agent run <name>`. This is the integration test for OD-01: RED on `7938f5bc`, GREEN after.
- [ ] **AOO-03-05** The narrowing rules move to policy save: permissions and budgets can only narrow against the project baseline.
  - *Acceptance:* the 58 `tests/registry.rs` narrowing cases are ported or kept green against the facade, and each widening case is refused.
- [ ] **AOO-03-06** `orch_agents`, `orch_agent_revisions` and `orch_agent_overrides` are imported once into policy agents.
  - *Acceptance:* the import runs idempotently: a second run changes 0 rows.
  - *Acceptance:* each imported agent records `importedFrom: orch:<id>@<version>`.
  - *Acceptance:* inheritance and overrides are flattened, with the resolved content hash recorded (Q3).
  - *Acceptance:* a JSON report lists imported, skipped and conflicting agents.
- [ ] **AOO-03-07** Old definition tables become read-only after the import.
  - *Acceptance:* a write through the old `Registry::create`, `update` or `delete` returns `Error::Moved("policy")`.
  - *Acceptance:* the CLI `ax agent create`, `update` and `delete` call the policy store (same flags, same `--json` shape).
- [ ] **AOO-03-08** One writer for `.claude/agents/<name>.md`: policy export.
  - *Acceptance:* `orch_vendor_files` rows whose hash matches the file become policy `export_hash`.
  - *Acceptance:* `ax agent sync` calls policy export.
  - *Acceptance:* a test with a file owned by the old store and one hand-edited file shows 1 adopted and 1 conflict, with 0 bytes changed in the hand-edited file.
- [ ] **AOO-03-09** Delete is refused while a schedule, workflow node or event trigger references the agent.
  - *Acceptance:* a test deletes an agent that a paused schedule targets: refused, listing the schedule id.
- [ ] **AOO-03-10** Vendor file writes never follow a symlink, and files of disabled or deleted agents are removed when Ax owns them.
  - *Acceptance:* a test with a symlink at the target path gives a conflict, and the link target is unchanged.
- [ ] **AOO-03-11** Global agents follow the owner's answer to Q2. If they are dropped, `~/.ax/global.db` `orch_*` tables are reported by `ax agent doctor` and never written.
  - *Acceptance:* a test with a global agent in a fixture `global.db` gives a doctor report and no write.

### Service supervision (hand-over from phase 02)

The owner's phase 02 instruction says: "Complete automatic service supervision in Phase 03." Phase 02 delivered the interface (`ModuleSource`, `transition`, `ModuleWatch`, `stop_for_disable`, `cancel_stale_queued`). These rows finish it.

- [ ] **AOO-03-12** `ax server run` hosts the orchestration service through one service function. It starts the service when the module is on and `orchestration.autoStart` is true, and on `Transition::Enabled` while running when `autoStart` is set.
  - *Acceptance:* an integration test with `autoStart` on: after `ax_settings set orchestration.enabled=true`, the host is running within one tick. With `autoStart` off it stays absent.
- [ ] **AOO-03-13** On `Transition::Disabled` the host applies `stop_for_disable` at once, for every project it serves, and stops claiming. Waiting runs no longer depend on a later claim (PLAN-02 dependency 2).
  - *Acceptance:* a test where queued runs are cancelled within one tick of switching off, with no `ax schedule serve` running.
- [ ] **AOO-03-14** The supervisor restarts a crashed service loop with backoff (1 s doubling to 60 s), records each restart, and stops trying while the module is off.
  - *Acceptance:* a fault-injection test that panics inside a tick: the loop restarts, the restart is in the log, and the module status shows `restarts: 1`.
- [ ] **AOO-03-15** Module status reports the host: `host: running | absent | restarting`, its owner and its start time. ax-admin Settings > Optional modules and the Workers page show it instead of an assumed local worker (OD-54 part).
  - *Acceptance:* the `module` action of `ax_orchestration` returns `host`, plus a model test in the admin.
- [ ] **AOO-03-16** `ax schedule serve` becomes a foreground alias of the same service function and refuses while a supervised host holds the project (master spec Q5).
  - *Acceptance:* a two-process test: the second instance exits with "service held by …".

## Old and new behaviour

| Action | Before | After |
|---|---|---|
| Run a policy agent | not found | runs |
| `ax agent create` | writes `orch_agents` | writes `policy_agents` and `.agents/agents/<name>.md` |
| `ax agent sync --force` on a policy-owned file | overwrites | the same owner, so no conflict |
| Global agent | stored in `global.db` | per Q2 |
