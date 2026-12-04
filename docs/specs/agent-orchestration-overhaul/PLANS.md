# Agent orchestration overhaul: plans and handoff

Spec: [SPEC.md](SPEC.md) (`agent-orchestration-overhaul`, draft). Audit: [AUDIT.md](AUDIT.md).

## Plans

| Phase | Plan (ax id) | Subject | Depends on | State |
|---|---|---|---|---|
| 01 | [PLAN-01](PLAN-01.md) (`aoo-plan-01`) | Audit and specification | none | delivered for review; AOO-01-08, -11 and -12 open |
| 02 | [PLAN-02](PLAN-02.md) (`aoo-plan-02`) | Optional module, settings and gates | 01 | implemented; see [EVIDENCE-02](EVIDENCE-02.md); AOO-02-15 moved to phase 10 |
| 03 | [PLAN-03](PLAN-03.md) (`aoo-plan-03`) | Service lifecycle and scheduler | 02 | done after 4 review rounds (the last had no findings); see [EVIDENCE-03](EVIDENCE-03.md). AOO-03-13 (Windows test) and -14 (supervisor-task restart) open. |
| 04 | [PLAN-04](PLAN-04.md) (`aoo-plan-04`) | Unified agent registry | 03 | done, 6 rows open for the owner (see EVIDENCE-04) |
| 05 | [PLAN-05](PLAN-05.md) (`aoo-plan-05`) | Execution, context and security | 04 | done after 8 review rounds (the last had no findings); see [EVIDENCE-05](EVIDENCE-05.md). 4 rows open for the owner (04, 09, 20, 23), and one open Windows defect. |
| 06 | [PLAN-06](PLAN-06.md) (`aoo-plan-06`) | Vendor runtime integration | 04, 05 | built; 5 of 8 ticked, 3 open for the owner |
| 07 | [PLAN-07](PLAN-07.md) (`aoo-plan-07`) | Admin UI and dashboard | 03, 05 | built; 17 of 17 ticked (03 as C1, 11 as D7-3) |
| 08 | [PLAN-08](PLAN-08.md) (`aoo-plan-08`) | Structured agent editor | 04, 06, 07 | done; all 8 rows ticked (03 as narrowed by SPEC-08 U5, Q8-4) |
| 09 | [PLAN-09](PLAN-09.md) (`aoo-plan-09`) | Scheduling and event automation | 03, 05, 07 | in progress (SPEC-09 approved 2026-12-04) |
| 10 | [PLAN-10](PLAN-10.md) (`aoo-plan-10`) | Visual workflow designer | 03, 05, 07 | not started |
| 11 | [PLAN-11](PLAN-11.md) (`aoo-plan-11`) | Monitoring, budgets and performance | all earlier | not started |
| 12 | [PLAN-12](PLAN-12.md) (`aoo-plan-12`) | Final integration and production readiness | all | not started |

The owner runs the phases in order. Phase 05 must land before any document says unattended runs are safe.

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
| 2026-12-02 | Phase 03 done: one orchestration service per project, hosted by `ax mcp remote serve` and `ax server run`, with a lease, recovery, bounded workers and graceful shutdown. It took 4 independent review rounds (16, 4, 3, 0 findings). 157 orchestrator tests and 547 ax-mcp tests pass, and the smoke run of real processes P1–P7 passed. Evidence: [EVIDENCE-03](EVIDENCE-03.md). Open: AOO-03-13 (Windows) and AOO-03-14. Next: phase 04, unified agent registry. |
| 2026-12-03 | Phase 04 done: one agent registry. Policy agents are the one definition store for Policy and Orchestration, with versions, `basedOn` conflicts, narrowing on both interfaces, a delete reference check, project overrides of global agents, one export writer with adoption, `ax agent migrate` with dry run, backup and rollback, and a versioned orchestrator schema with repair. It took 9 independent review rounds (8, 5, 5, 3, 4, 2, 1, 1, 0 findings). 1279 tests pass, with 1 known root-only failure. Evidence: [EVIDENCE-04](EVIDENCE-04.md). Ticked: AOO-04-02, 03, 05, 08, 09, 10, 12, 13, 15. Open for the owner: 01, 04, 06, 11 (built differently, see SPEC-04 R4 and R14); 07 and 14 are partly verified. Next: phase 05, execution, context and security. |
| 2026-12-03 | Phase 05 done: execution, context and security. One redactor at the storage boundary, fenced worker writes, the prompt on stdin, the process group stopped on every way out, a run token and one gate for every interface, grants on the agent, an allowlisted child environment, run context from the preflight engine, a sealed manifest and replay modes. It took 8 independent review rounds (9, 3, 1, 2, 1, 4, 3, 0 findings). 1863 tests pass, with 1 known root-only failure. Evidence: [EVIDENCE-05](EVIDENCE-05.md). Ticked: 24 of 28 rows. Open for the owner: 04 (no `blocked` state), 09 (Windows never run), 20 (`fs-destructive` unused), 23 (`AxContext` stays); the Windows cross-project run gap (round 7); push and deploy now need grants. Not production-ready. Next: phase 06, vendor runtime integration. |
| 2026-12-03 | Phase 06 built: vendor runtime integration. One adapter trait with twelve operations; detection through the installer catalog with documented version commands only, bounded and stoppable (process groups, Ctrl-C, server shutdown); a matrix schema that refuses unsourced claims, with Claude Code's cells lowered to `not_verified` and its tool restriction labelled `claimed, not verified`; JSON output normalized into result, cost, turns and session; an export report that names every dropped property; templates install as disabled policy agents. It took 6 independent review rounds (5, 2, 4, 3, 1, 0 findings). 1986 tests pass, with 1 known root-only failure. Evidence: [EVIDENCE-06](EVIDENCE-06.md). Ticked: AOO-06-01, 03, 06, 07, 08. Open for the owner: 02 (D6-1, D6-2), 04 and 05 (run `evidence/record-claude.sh --yes` on a machine with Claude Code; 4 short paid calls), Windows untested, the `disallowedTools` writer mismatch. Not production-ready. Next: phase 07, admin UI and dashboard. |
| 2026-12-04 | Phase 07 done: admin UI and dashboard. Error and state foundation (a failed request is never empty), one Agents page under Policy with run tabs, one table component, the Overview, Events, Budgets and Audit pages, editors with `create` and `basedOn` (reload and compare), truthful statuses, the schedule's timezone, incremental run logs, reads that say the module is off (MCP and CLI), and browser stories at 390, 768 and 1280 px with axe. It took 15 independent review rounds (the last one had no findings). npm test 477/477; views spec 20/20; modules + orchestration specs 32/32; admin.spec at its baseline; ax-orchestrator + ax-mcp 801 passed. Evidence: [EVIDENCE-07](EVIDENCE-07.md). Ticked: all 17 rows (03 as approved in C1; 11 with the stories in their own files, D7-3). Open: vendor source links shown only from a mocked matrix; per-agent `successRate` counts blocked runs (not shown); the 4 older admin.spec failures. Not production-ready. Next: phase 08, structured agent editor. |
| 2026-12-04 | Phase 08 done: structured agent editor. A sectioned editor in a drawer (the U2 sections, Scheduling opening the schedule editor), context pickers with search, filters and inheritance and a preview equal to what a run seals, `context.matching` off by default, vendor readiness without an authentication probe or model catalog (Q8-4), restrictive new-agent defaults with enforcement per runtime, templates with install-as, duplicate and customize, YAML/JSON source mode that keeps unknown keys, `create`/`basedOn` on every save and restore, and a run dialog with preview, validation, acceptance and the run state. It took 8 server and 7 admin review rounds (server 7, 8, 4, 4, 5, 4, 1, 0; admin 8, 7, 6, 5, 6, 2, 0 real). Fresh run on `5d1edc81`: 1278 passed with 1 known root-only failure; parity 5/5; npm test 511/511; views 45/45, orchestration 29/29, modules 3/3; admin.spec 24/24 without the four known flaky stories. Evidence: [EVIDENCE-08](EVIDENCE-08.md). Ticked: all 8 rows (03 as narrowed by U5). Open: no model catalog and no authentication probe (by decision), the flaky admin.spec stories, the root-only test, the ax-cli `server_http.rs` clippy error, phase 07's open items. Not production-ready. Next: phase 09, scheduling and event automation. |
