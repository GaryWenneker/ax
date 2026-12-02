# Agent orchestration overhaul: plans and handoff

Spec: [SPEC.md](SPEC.md) (`agent-orchestration-overhaul`, draft). Audit: [AUDIT.md](AUDIT.md).

## Plans

| Phase | Plan (ax id) | Subject | Depends on | State |
|---|---|---|---|---|
| 01 | [PLAN-01](PLAN-01.md) (`aoo-plan-01`) | Audit and specification | none | delivered for review; AOO-01-08, -11 and -12 open |
| 02 | [PLAN-02](PLAN-02.md) (`aoo-plan-02`) | Optional module, settings and gates | 01 | implemented; see [EVIDENCE-02](EVIDENCE-02.md); AOO-02-15 moved to phase 10 |
| 03 | [PLAN-03](PLAN-03.md) (`aoo-plan-03`) | Single definition store, real migrations, service supervision hand-over | 02, Q1–Q3 | not started |
| 04 | [PLAN-04](PLAN-04.md) (`aoo-plan-04`) | Execution engine correctness | 03 | not started |
| 05 | [PLAN-05](PLAN-05.md) (`aoo-plan-05`) | Scheduler host and workers | 04 | not started |
| 06 | [PLAN-06](PLAN-06.md) (`aoo-plan-06`) | Security | 03, 04 | not started |
| 07 | [PLAN-07](PLAN-07.md) (`aoo-plan-07`) | Budgets and cost | 04, 06 | not started |
| 08 | [PLAN-08](PLAN-08.md) (`aoo-plan-08`) | Context, snapshot, replay | 04 | not started |
| 09 | [PLAN-09](PLAN-09.md) (`aoo-plan-09`) | Vendor integration | 02, 04 | not started |
| 10 | [PLAN-10](PLAN-10.md) (`aoo-plan-10`) | Interfaces and service-crate consolidation | 02–09 | not started |
| 11 | [PLAN-11](PLAN-11.md) (`aoo-plan-11`) | Admin UI | 03, 10 | not started |
| 12 | [PLAN-12](PLAN-12.md) (`aoo-plan-12`) | Performance, migration tests, failure suite, docs, independent audit | all | not started |

Phases 06, 07 and 08 can run in parallel after phase 04. Phase 05 must land before any unattended run is called usable. Phase 06 must land before any document says unattended runs are safe.

## How each phase runs

1. Write a detail spec `SPEC-<nn>.md` in this folder. It holds concrete scenarios, error cases, what must not change, and new dependencies with a reason. The owner approves it.
2. Ask the owner before each build (`slim-ax-only`).
3. Follow the old-coder steps: RED (a test that fails on `7938f5bc` for each `OD-*`), GREEN, REFACTOR, gauntlet, then the review loop until a round has no findings.
4. Write `EVIDENCE-<nn>.md` from one fresh run. Only then tick the boxes in `PLAN-<nn>.md`.
5. Update the site and README in the same change.
6. Use one branch per phase, not `main`.

## Resume in a new session

1. Run preflight (`ax_preflight`, or `ax preflight` in CLI-only mode).
2. Fetch the handoff memory: `ax_recall` with `cue: "aoo-handoff"` (CLI: `ax recall --cue aoo-handoff`).
3. Read this file's Checkpoint table, then `SPEC.md` "Points the owner must decide", then the plan of the next phase.
4. If `ax spec agent-orchestration-overhaul` finds nothing, the ax database is not the one where phase 01 stored it. Run [store-in-ax.sh](store-in-ax.sh) from the repository root to store the spec, the 12 plans and the memories.

## Checkpoint

| Date | State |
|---|---|
| 2026-12-02 | Phase 01 done in a cloud session, in DEGRADED mode (no ax MCP). Audit, spec and 12 plans were written and stored as drafts in that session's ax. Not done: the test-suite baseline, because the owner's yes is needed for builds. Not done either: the owner's approval of SPEC.md and PLAN-02. Phase 02 not started. |
| 2026-12-02 | Phase 02 done: optional module, settings, gates and admin navigation, after 5 review rounds (the last one had no defects). Evidence: [EVIDENCE-02](EVIDENCE-02.md). The owner's phase numbering from here on: 03 service lifecycle and scheduler, 04 unified agent registry, 05 execution, context and security, 06 vendor runtime integration. The plans are renumbered with phase 03 ([SPEC-03](SPEC-03.md)). |
