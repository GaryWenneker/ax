# PLAN-03: optional module activation and gates

Spec: [SPEC.md](SPEC.md) (N2, N3) · Previous: [PLAN-02](PLAN-02.md) · Next: [PLAN-04](PLAN-04.md)

Plan id in ax: `aoo-plan-03`. Depends on: PLAN-02.

Fixes: OD-08, OD-17 (the read half), OD-23, OD-26, OA-08.

## Requirements

- [ ] **AOO-03-01** Cargo feature `orchestration` on `ax-cli` and `ax-mcp`, included in the slim build, which can be excluded from a build.
  - *Acceptance:* `cargo check -p ax-cli --no-default-features --features "<slim set>"` passes both with and without `orchestration`.
  - *Acceptance:* without it, the commands `schedule`, `workflow`, `run`, `vendor` and `worker` answer "this build has no orchestration module", and `ax agent economics` and `optimize` still work.
- [ ] **AOO-03-02** Run-time module state is one function `module_state(root) -> On | Off(reason)`. It reads the machine config (`true`) and the project (`not false`), with no caching across operations.
  - *Acceptance:* the unit matrix of the 9 combinations (machine unset, true or false, times project unset, true or false) matches the spec table.
- [ ] **AOO-03-03** With the module off, no `orch_*` table is created or read by any command, tool or preflight.
  - *Acceptance:* `tests/module_off.rs` runs every orchestration CLI command and every `ax_orchestration` action against fresh databases, then asserts 0 `orch_*` tables in `.ax/ax.db` and `~/.ax/global.db`. This is RED on `7938f5bc` for `agent list` (S2).
- [ ] **AOO-03-04** One `gate(ctx, Operation)` function is called by every entry point. It covers: module state, kill switch (for run-starting operations), run identity (PLAN-06 adds the operator class) and role or scope (PLAN-06).
  - *Acceptance:* `Operation` is an enum with one variant per CLI subcommand and MCP action.
  - *Acceptance:* a test walks the enum and calls each handler with the module off: every mutating or run-starting handler refuses with `ModuleOff`.
- [ ] **AOO-03-05** `schedule trigger`, `run retry`, `run approve`, `workflow approve`, `event emit`, and MCP `scheduleTrigger`, `runApprove`, `runRetry` and `workflowApprove` refuse while the module is off.
  - *Acceptance:* a test per entry point. S11c becomes refused.
- [ ] **AOO-03-06** A running host re-reads module state every tick. When it turns off, the host stops claiming, lets running runs finish or cancels them (setting `orchestration.offBehaviour`: `drain` by default, or `cancel`), and logs one line.
  - *Acceptance:* an integration test turns the module off during a run and observes no new claim, and the run reaches a terminal state.
- [ ] **AOO-03-07** The kill switch covers `queued`, `preparing`, `running` and `cancelling` runs.
  - *Acceptance:* preparing runs are fenced out before spawn (test with a context provider that blocks until released).
  - *Acceptance:* the label and the audit row say "project", or "machine" if a machine-level switch is added. The UI text matches.
- [ ] **AOO-03-08** Module state is visible.
  - *Acceptance:* `ax agent status --json` and the MCP `overview` return `{module: on|off, reason, killSwitch, host: running|absent, schedulerLeaseOwner}`.
  - *Acceptance:* the admin can show one off-state from it (PLAN-11).

## Old and new behaviour

| Action | Before | After |
|---|---|---|
| `ax agent list` with the module off | creates 18 tables in `global.db` | "module off", no write |
| `ax schedule trigger` with the module off | queues a run | refused |
| Module turned off while serving | keeps running | drains |
