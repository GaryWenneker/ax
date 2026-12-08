# Plan: agent orchestration

Spec: [SPEC.md](SPEC.md). Request: [REQUEST.md](REQUEST.md).

Status: **superseded.** This plan and its state tables below stopped being kept on 2026-11-29. The work goes on under the [agent orchestration overhaul](../agent-orchestration-overhaul/SPEC.md), with its plans in [PLANS.md](../agent-orchestration-overhaul/PLANS.md) (phases 01 to 12) and the requirement mapping in that spec's section *Earlier requirement ids mapped*. Read the state of the work there, not here. The tables *State after the build of 2026-11-29* and *State after the second build of 2026-11-29* are kept as the record of that day; several rows in them no longer hold (see *Where each slice went*).

The master spec was approved on 2026-11-29. No requirement box in [SPEC.md](SPEC.md) was ticked for slices 1 to 18; the ticked AO-0-01 to AO-0-06 rows are phase 0 documentation rows.

## Where each slice went

Corrected on 2026-12-06 from [PLANS.md](../agent-orchestration-overhaul/PLANS.md) and the evidence of each overhaul phase. A phase's state is the one PLANS.md gives; open rows are named in its evidence.

| # | Slice | Now |
|---|---|---|
| 1 | Service crate and agent registry | Overhaul phase 02 (module and settings) and phase 04 (one agent registry on policy, versioned orchestrator schema). The contention decision for D3 is master N14, measured in phase 11 (draft revision R1 of [SPEC-11-revision-note.md](../agent-orchestration-overhaul/SPEC-11-revision-note.md)). |
| 2 | Agent CLI and YAML | Phase 04. |
| 3 | Adapter trait, matrix, Claude Code adapter | Phase 06 (twelve adapter operations, a sourced matrix). Claude Code's runtime is still `not_verified`: no recorded real run (AOO-06-04/05, AOO-12-03). |
| 4 | Run records, state machine, local execution | Phase 03 (service, queue, lease, recovery) and phase 05 (execution, process groups, worktrees). |
| 5 | Context snapshot and replay | Phase 05 (context from the preflight engine, sealed manifest, replay); phase 11 adds replay to MCP and the admin. |
| 6 | Time scheduler | Phase 03 (the scheduler runs inside the service of `ax mcp remote serve` and `ax server run`) and phase 09 (schedules and triggers). |
| 7 | Budget scopes and reservations | Phase 11 (scoped limits in the budget settings, a ledger per attempt, reservation on approval and retry). |
| 8 | Permissions, approvals, kill switch, audit | Phase 05 (one gate, grants, run token); phase 11 adds audit rows for starts, retries, requeues and budget refusals. |
| 9 | Event table and event triggers | Phase 09. Webhook, file and push sources stay deferred. |
| 10 | Replication and remote workers | Deferred until after phase 12; in the follow-up draft [agent-orchestration-followup](../agent-orchestration-followup/SPEC.md). |
| 11 | Workflows | Phase 10 (designer, data flow, restart). New node kinds stay deferred (follow-up draft). |
| 12 | Remote MCP and local MCP tools | The remote `ax_orchestration` tool, phases 07 to 11. No local (stdio) tool. The call-site test is AOO-12-10. |
| 13 | Admin pages | Phases 07, 08, 10 and 11 in ax-admin. |
| 14 | Further vendor adapters | Deferred (follow-up draft). |
| 15 | Templates and the Website Maintainer | Phase 06 (templates as policy agents), phase 08 (install in the editor), phase 10 (the Website Maintainer workflow with stand-in runtimes). |
| 16 | Retention and history | Phase 11 (retention on by default; the audit never pruned automatically). |
| 17 | Failure and distributed tests, documentation | Phase 11 (failure suite, upgrade test, measurements, docs); phase 12 runs them again as final evidence. |
| 18 | Independent audit | Phase 12 (AOO-12-01, AOO-12-08). |

## How each slice runs

1. A detail spec `SPEC-<n>.md` in this folder: scenarios with concrete inputs and outputs, error cases, what must not change, new dependencies with a reason, files added by path.
2. Owner approval of that detail spec.
3. Red, green, refactor per behaviour; then the gauntlet (tests, clippy, changed-line coverage, mutants, a real run); then the review loop until a round has no findings.
4. `EVIDENCE-<n>.md` from one fresh run; only then are the requirement boxes in `SPEC.md` ticked.
5. Site and README updated in the same change when the slice adds a command, a tool or a page.

Work is done on a branch per slice, not on `main`.

## Slices, in dependency order

| # | Slice | Output | Requirements | Depends on |
|---|---|---|---|---|
| 1 | Service crate and agent registry | `crates/ax-orchestrator`; migration with agent tables in `ax.db` and `global.db`; model, revisions, scopes, precedence, validation, clone, archive, dependency tracking; `orchestration.enabled` setting; contention measurement for D3 | AO-1-01 to AO-1-08, AO-14-03 | none |
| 2 | Agent CLI and YAML | `ax agent list/create/show/update/delete/clone/validate/import/export/history` with `--json`; YAML round trip | AO-1-09, AO-9-01 (agents) | 1 |
| 3 | Adapter trait, matrix and Claude Code adapter | Trait in `ax-orchestrator`; matrix data file and its schema check; target catalog extension in `ax-installer`; Claude Code export, import, validate; ownership table; `ax agent sync` with dry run and diff; `ax vendor list/detect/capabilities/validate` | AO-2-01 to AO-2-05 (configuration half), AO-2-07 to AO-2-10, AO-2-12 | 2 |
| 4 | Run records, state machine and local execution | Run tables; sixteen-state machine; local worker; Claude Code headless execution behind the adapter; timeout and kill; log stream; worktree per run; mock runtime for tests; `ax agent run`, `ax run list/show/logs/cancel/retry` | AO-4-01 to AO-4-04, AO-4-08 to AO-4-11, AO-2-05 (runtime half), AO-2-11 | 3 |
| 5 | Context snapshot and replay | Agent inputs into the existing preflight and builder; sealed manifest per run; redaction; `ax run replay`; snapshot export | AO-5-01 to AO-5-09 | 4 |
| 6 | Time scheduler | Schedule entity; cron, interval, one-shot, startup, manual; timezone and daylight saving; overlap and missed-run policies; queue, claim, lease, fencing; recovery; scheduler loop in `ax server run`; `ax schedule ...` | AO-3-01, AO-3-02, AO-3-05 to AO-3-13, AO-3-17, AO-3-18 | 4 |
| 7 | Budget scopes and reservations | Scoped budgets; reservation ledger; policies; billing kinds; reports | AO-7-01 to AO-7-09 | 4 |
| 8 | Permissions, approvals, kill switch, audit | Scopes for the new operations; grants for deploy and push; approval state; kill switch; audit rows; leak tests | AO-8-01 to AO-8-09 | 4 |
| 9 | Event table and event triggers | Envelope table; sources (Git, file, spec, plan, memory, run, webhook); deduplication; loop protection | AO-3-03, AO-3-04, AO-3-10, AO-3-16 | 6 |
| 10 | Replication and remote workers | New datasets in protocol 3; received definitions pending review; Primary-only scheduling; worker registration and claim over HTTP; `ax worker list/status` | AO-1-10, AO-3-14, AO-3-15, AO-4-05 to AO-4-07 | 6, 8 |
| 11 | Workflows | Entity, validation, engine, approval node, resume; `ax workflow ...`; the request's example with mock runtimes | AO-6-01 to AO-6-10 | 6, 7, 8 |
| 12 | Remote MCP and local MCP tools | Tools over the service functions; parity test with CLI JSON | AO-9-02 to AO-9-05 | 2 to 11, as each lands |
| 13 | Admin pages | Agents, Schedules, Workflows, Runs, Workers, Vendors in `ax-admin` | AO-10-01 to AO-10-07 | 12 |
| 14 | Further vendor adapters | One slice per vendor, each starting with a verified format | AO-2-04, AO-2-06 | 3, 4 |
| 15 | Templates and the Website Maintainer | Fifteen templates; reference agent with schedule and triggers | AO-12-01 to AO-12-04 | 9, 11 |
| 16 | Retention and history | Stored items per run, links, retention | AO-11-01 to AO-11-03 | 4, 5 |
| 17 | Failure and distributed tests, documentation pass | The failure list; remaining guides | AO-13-01 to AO-13-05, AO-14-01, AO-14-02 | all |
| 18 | Independent audit | Fresh-context verification and the final report | AO-15-01, AO-15-02 | all |

Slices 1 to 6 give the first complete path: define an agent, export it to Claude Code, run it headless with Ax context, see the result, replay it, and schedule it. Slices 7 and 8 must land before `orchestration.enabled` is documented as usable for unattended runs.

## Checkpoint

| Date | State |
|---|---|
| 2026-11-29 | Phase 0 done: architecture read, request stored, master spec and this plan written as drafts. Nothing implemented. Waiting for the owner's decisions listed in the spec. |
| 2026-11-29 | Master spec approved by the owner (revision 2 in Ax). `SPEC-1.md` written as a draft for slice 1, with one proposed revision to D3 (R1). Nothing implemented. Waiting for approval of `SPEC-1.md`. |
| 2026-11-29 | The owner asked for agent definitions to be part of policy, managed on the Policy page ("Yes, third kind"). `SPEC-1B.md` written as a draft: it proposes to replace `SPEC-1.md` and slices 1, 2 and the configuration half of 3, and lists the master spec rows it changes. The master spec is not edited. Nothing implemented. Waiting for approval of `SPEC-1B.md`. |
| 2026-11-29 | The owner approved `SPEC-1B.md` with the recommended options P1 to P6 ("Yes, approve SPEC-1B"). It replaces `SPEC-1.md` and slices 1, 2 and the configuration half of 3. Implementation started in the working tree, uncommitted; the branch `feat/policy-agents` is made when the owner asks for a commit. |
| 2026-11-29 | SPEC-1B implemented in the working tree (uncommitted). Tests, clippy, the browser story and a real run in the owner's admin pass; see `EVIDENCE-1B.md`. Not done: changed-line coverage, mutants on the ownership check, the review loop, a commit. |
| 2026-11-29 | SPEC-1B review loop done: five rounds, the fifth with no findings; 23 mutants killed; migration 49 added. The installed `ax` and `ax-admin` predate the review fixes; rebuild, browser story and a commit are open. See `EVIDENCE-1B.md`. |

To resume in a new session: read `SPEC.md`, then this table, then the newest `EVIDENCE-<n>.md`.

## State after the build of 2026-11-29

The owner asked to continue without the ax workflow and without the gauntlet, and to test later. From that point the slices below were built in one pass with unit and integration tests only: no mutation run, no coverage gate, no review loop, no independent verification, no per-slice detail spec. `tools/gauntlet-agent-orchestration-1.sh` describes slice 1 alone and no longer passes as written (the crate now starts processes, and files outside slice 1 changed).

| Slice | State |
|---|---|
| 1 Registry | Built. Full gauntlet was run in parts; the final mutation rerun and the independent verification were stopped. |
| 2 Agent CLI and YAML | Built. |
| 3 Adapter trait, matrix, Claude Code adapter, sync | Built. Only the Claude Code file format is verified; its runtime flags are not. |
| 4 Runs, state machine, local execution | Built. No Git worktree per run. `--accept-unenforced` was added for manual runs and is not in the approved spec. |
| 5 Context snapshot and replay | Partly: the snapshot holds the resolved agent, prompt, trigger and repository revision. No ax context, no replay. |
| 6 Time scheduler | Built as `ax schedule serve`, not inside `ax server run`. |
| 7 Budgets | Partly: period limits for the project with reservation. No per-vendor or per-schedule limits, no price catalog link. |
| 8 Permissions, approvals, kill switch, audit | Partly: approvals, kill switch, audit rows. No role or scope check on the commands. |
| 9 Events | Not built. |
| 10 Replication and remote workers | Not built. |
| 11 Workflows | Built with agent, approval and wait nodes. No subworkflow, webhook, notification, bounded loop, typed variables or workflow budget. |
| 12 MCP tools | Not built. |
| 13 Admin pages | Not built. |
| 14 Further vendors | Not built. |
| 15 Templates | Built: fifteen templates and the reference schedule. Event triggers for the Website Maintainer are not there. |
| 16 Retention | Not built. |
| 17 Failure tests and documentation | Guide, CLI reference and README rows written. Failure tests only where named above. |
| 18 Audit | Not done. |

No requirement box in `SPEC.md` was ticked for these slices: none has the evidence the spec asks for.

## State after the second build of 2026-11-29

Built after the table above, again with tests only and without the gauntlet:

- Slice 4: a Git worktree per writing run; secret masking in logs and snapshots.
- Slice 5: ax context (code graph, memory, policy) in the prompt and the snapshot; replay in `original` and `latest` mode without push or deployment; `ax run diff`.
- Slice 9: the event table with a versioned envelope, event triggers, deduplication, and loop protection (own-agent, depth, cooldown, debounce). Events are recorded by `ax event emit` and by ax for finished runs; Git, file, spec, plan and memory changes do not emit by themselves.
- Slice 12: the remote MCP tool `ax_orchestration` behind the admin grant. No local stdio tool.
- Slice 13: six ax-admin pages with sortable tables and the switches. No definition editors, cron builder, calendar or visual workflow editor.
- Slice 16: `ax run prune`. No automatic retention.

Still not built: slice 10 (replication, remote workers, Primary-only scheduling), slice 14 (other vendors), role and scope checks on the local CLI, the failure test suite of slice 17, and the audit of slice 18.
