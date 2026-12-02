# PLAN-08: context, snapshot, replay

Spec: [SPEC.md](SPEC.md) · Previous: [PLAN-07](PLAN-07.md) · Next: [PLAN-09](PLAN-09.md)

Plan id in ax: `aoo-plan-08`. Depends on: PLAN-04.

Fixes: OA-06 (context, snapshot). Old ids: AO-5-*.

## Requirements

- [ ] **AOO-08-01** A run's context comes from the shared preflight engine (the same function as `ax preflight` and `ax_preflight`). Its inputs are the agent's skills, rules, specs, plans and memory selectors, with a token budget (`context.maxTokens`, default 8,000).
  - *Acceptance:* `AxContext` in `ax-cli` is removed.
  - *Acceptance:* a test asserts that the snapshot lists the matched rule ids for an agent that names a rule.
- [ ] **AOO-08-02** A context build failure is recorded, not swallowed. The run continues without context only if `context.required` is false; otherwise it fails with the error.
  - *Acceptance:* both paths are tested.
- [ ] **AOO-08-03** The snapshot is a sealed `context_manifests` row with a content hash, linked from `orch_runs.manifest_id`, and holds the 17 fields of the original request.
  - *Acceptance:* `ax run snapshot <id> --json` returns the 17 keys, and the hash re-computes.
- [ ] **AOO-08-04** Replay uses `replay_runs` in three modes: `original` context, `latest` context, and another vendor that the matrix marks compatible. Replay never has push, deploy or network grants unless a person grants them for that replay.
  - *Acceptance:* the existing replay test stays green, and a cross-vendor replay is refused when the matrix cell is not `supported`.
- [ ] **AOO-08-05** Reports say "context reproducible", never "output reproducible".
  - *Acceptance:* text check in the CLI and MCP output.
- [ ] **AOO-08-06** Preflight cost is unchanged: building a run's context does not write to the preflight caches of the interactive session.
  - *Acceptance:* preflight baseline before and after 10 runs (same numbers ±5%).
