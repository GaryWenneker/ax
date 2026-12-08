# Phase 12 inventory of open items (slice 12-A)

Every open item that phase 12 must account for, found by grep at HEAD `31b28ede`:
- unticked rows of PLAN-01 … PLAN-11 (`grep -n '^- \[ \]'`);
- the pink-gate items of EVIDENCE-10 and EVIDENCE-11;
- the draft revision notes: SPEC-09 D1–D9, SPEC-10 R1–R23, SPEC-11 R1–R26.

"Changes a requirement" means the row, once approved, changes or weakens what an approved spec or plan row says. A row that only adds a check, a bound or a field, or only records a fact, is "no". SPEC-12 V10 keeps the decision at "not ready" while a "yes" row is still open.

## Counts

| Group | Items |
|---|---|
| Unticked plan rows | 23 (22 open, 1 withdrawn) |
| Pink gate | 14 (EVIDENCE-10: 8, EVIDENCE-11: 6) |
| Revision notes | 58 (SPEC-09: 9, SPEC-10: 23, SPEC-11: 26) |
| Revision notes that change a requirement | 30 (SPEC-09: 3, SPEC-10: 9, SPEC-11: 18) |

Also open, outside the plans: the cross-cutting rows AOO-X-01 … AOO-X-06 of SPEC.md are unticked, and SPEC.md itself is still a draft (SPEC.md:3; that is AOO-01-12).

## 1. Unticked plan rows

PLAN-07, PLAN-08, PLAN-09 and PLAN-10 have no unticked row.

| Row | Plan line | Reason it is open |
|---|---|---|
| AOO-01-08 | PLAN-01:25 | Test suites not run in phase 01; blocked on the build approval (SPEC Q4). |
| AOO-01-11 | PLAN-01:32 | Spec and plans stored only in a disposable container's ax; `store-in-ax.sh` must be replayed on the owner's machine. |
| AOO-01-12 | PLAN-01:35 | The owner has not approved the master SPEC.md and PLAN-02 in recorded words. |
| AOO-02-15 | PLAN-02:43 | Cargo feature `orchestration` not built; moved to PLAN-12 (AOO-12-09). |
| AOO-03-13 | PLAN-03:39 | Windows process-tree stop implemented, never run on Windows. |
| AOO-03-14 | PLAN-03:41 | No restart of the service loop after a panic of the supervisor task itself. |
| AOO-04-01 | PLAN-04:13 | Replaced by SPEC-04 R14 (lazy, versioned schema; `ensure_schema` stays). The owner decides (EVIDENCE-04:77). |
| AOO-04-04 | PLAN-04:22 | Deviation: writes go through an injected `DefinitionWriter`, not an `ax-policy` dependency (EVIDENCE-04:80). |
| AOO-04-06 | PLAN-04:28 | Deviation: inheritance not flattened, because the owner kept it (Q3; EVIDENCE-04:82). |
| AOO-04-07 | PLAN-04:33 | Deviation: old-table writes refused with `Invalid`, not `Moved("policy")`; stops still reach old tables (EVIDENCE-04:83). |
| AOO-04-11 | PLAN-04:44 | Answered differently: Q2 kept global agents, so there is no doctor report (EVIDENCE-04:87). |
| AOO-04-14 | PLAN-04:55 | Partly verified: the 2026.3.0 fixture check is incomplete (EVIDENCE-04:90). |
| AOO-05-04 | PLAN-05:22 | Deviation: a gated-out stranded run is `cancelled` with `blocked:`; there is no `blocked` state (EVIDENCE-05:142). |
| AOO-05-09 | PLAN-05:33 | Unix only; the Windows job-object path is type-checked only (EVIDENCE-05:147). |
| AOO-05-20 | PLAN-05:84 | Partly verified: `fs-destructive` grant exists but no permission uses it (EVIDENCE-05:158). |
| AOO-05-23 | PLAN-05:99 | Partly verified: `AxContext` stays in ax-cli as the provider that calls the engine (EVIDENCE-05:161). |
| AOO-06-02 | PLAN-06:14 | Two deviations from the acceptance (Claude Code looked up on PATH; Codex without a version). The owner decides. |
| AOO-06-04 | PLAN-06:20 | No recorded real Claude Code run; cells stay `not_verified` (Q6-1; now AOO-12-03). |
| AOO-06-05 | PLAN-06:23 | Output fixtures written from the documented shape, not recorded (waits on the same real run). |
| AOO-11-10 | PLAN-11:38 | RSS measured on `ax mcp remote serve`, not `ax server run`; tick latency not beside `ax sync` (R26; now AOO-12-06). |
| AOO-11-11 | PLAN-11:41 | Previous binary only partly verified: library only, reads only, no global agents (R20; now AOO-12-02). |
| AOO-11-13 | PLAN-11:56 | No real Claude Code run; moved to AOO-12-03. |
| AOO-11-16 | PLAN-11:69 | Withdrawn: the independent verification is AOO-12-01. Nothing to do. |

## 2. Pink gate

All paused. SPEC-12 Q12-1 (approved recommendation): fix 11-P3 and 11-P4; test 11-P5 with a write-wait test and fix it if red; list the rest in FINAL-REPORT as known limits.

| Item | Source | One line | Q12-1 outcome |
|---|---|---|---|
| 10-P1 | EVIDENCE-10:122 | A problem on the rest of an unreadable workflow node often names no field. | Paused, listed. |
| 10-P2 | EVIDENCE-10:123 | An impossible mapping is not reported while the node's ancestry is unknown. | Paused, listed. |
| 10-P3 | EVIDENCE-10:124 | The arrowhead looks blunt on wide edge lines. | Paused, listed. |
| 10-P4 | EVIDENCE-10:125 | After a rename, focus after Close falls back to New workflow. | Paused, listed. |
| 10-P5 | EVIDENCE-10:126 | The focus keeper's removed-control path acts only on the next DOM change. | Paused, listed. |
| 10-P6 | EVIDENCE-10:127 | A `tabindex=-1` can stay on a holder that is hidden later. | Paused, listed. |
| 10-P7 | EVIDENCE-10:128 | The pressed style also applies to agent Compare, the connection form button and an agents page toggle. | Paused, listed. |
| 10-P8 | EVIDENCE-10:129 | A personal first name is used as an actor name in older tests. | Paused, listed. |
| 11-P1 | EVIDENCE-11:394 | Escape closes the Add connection form while it saves; a later save failure is not shown. | Paused, listed. |
| 11-P2 | EVIDENCE-11:395 | An operations reload can join a status read that started before the operation ended. | Paused, listed. |
| 11-P3 | EVIDENCE-11:396 | `ax run budget --help` names a slice in user-facing text. | Fix in phase 12. |
| 11-P4 | EVIDENCE-11:397 | 3 clippy errors in `ax-cli`, which the gate does not lint. | Fix in phase 12 (blocks V7). |
| 11-P5 | EVIDENCE-11:398 | ax-memory deferred transactions read before they write. | Test; fix if red. |
| 11-P6 | EVIDENCE-11:399 | `ax sync` waits 86–160 s beside a writer that holds the lock. | Paused, listed. |

The 12-A review adds 3 real defects and 7 pink-gate items of its own: see [review.md](review.md).

## 3. Draft revision notes

### SPEC-09 D1–D9 (SPEC-09.md:134-148)

| # | One line | Changes a requirement |
|---|---|---|
| D1 | Events are claimed with a lease, not by `processed_at` in the outcome transaction (U9). | Yes |
| D2 | Every "Not firing" reason uses one form with its own advice. | No |
| D3 | A *finished* status, `nextFire`, `nextFireError` and `unplanned` added. | No |
| D4 | A `once` outside its own bounds is refused on save; a passed once is overdue. | No |
| D5 | Schema step 11 adds `orch_event_bursts`. | No |
| D6 | A person's event has no run cause; an `Ax-Run:` trailer counts only for a stored run. | No |
| D7 | `catchUpLimit` 0 means none; a fire less than 90 s late fires whatever the missed policy. | Yes |
| D8 | Overlap `replace`: a run waiting for approval cancels nothing until approved. | Yes |
| D9 | A policy field the admin form hides goes back as stored. | No |

### SPEC-10 R1–R23 (SPEC-10-revision-note.md:11-34)

| # | One line | Changes a requirement |
|---|---|---|
| R1 | No per-workflow-run lease; fenced compare-and-set steps instead (U6). | Yes |
| R2 | Retry epoch in schema step 14; steps 12–14 where the spec names 12. | No |
| R3 | `ax workflow history` now lists revisions; `ax workflow runs` lists runs. | Yes |
| R4 | `workflowStart` still takes `prompt` as an alias of `input`. | No |
| R5 | Bounds: reject reason 2000 characters, approval timeout 30 days, 32 inputs. | No |
| R6 | An agent node needs a non-empty prompt. | No |
| R7 | A second cancel of a `cancelling` run leaves it to its worker, for every run. | Yes |
| R8 | A cancelled node run whose worker was lost ends the node `cancelled`. | Yes |
| R9 | A graceful service stop ends a node run as lease recovery does, not `cancelled`. | Yes |
| R10 | `workflowSave` refuses an `id` that differs from the body's id. | No |
| R11 | `runRetry` of a node's run is refused; a person's retry reopens cancelled dependants. | Yes |
| R12 | A workflow that a schedule starts cannot be deleted. | No |
| R13 | Workflow targets: no queue, self-trigger guard, no required input without a default. | Yes |
| R14 | Website Maintainer template adds `website-deployer` and two paused schedules. | No |
| R15 | Only declared output fields are stored; `{{input}}` is fenced, which changes old prompt text. | Yes |
| R16 | A "Started by" section instead of trigger badges on the canvas (U2). | Yes |
| R17 | Stand-in runtime markers for e2e stories. | No (test only) |
| R18 | Schema step 15 adds an index; `scheduleHistory` returns `workflowRuns`. | No |
| R19 | CLI `--limit` held to 1..500, as MCP. | No |
| R20 | A save cannot switch a schedule between agent and workflow; preview runs the save's checks. | No |
| R21 | An unreadable node is reported per part, and the rest is still checked. | No |
| R22 | The focus keeper and the pressed style apply app-wide. | No |
| R23 | Phase 10 closed without a round of zero findings (owner decision). | No (note) |

### SPEC-11 R1–R26 (SPEC-11-revision-note.md:11-36)

| # | One line | Changes a requirement |
|---|---|---|
| R1 | N14: run state stays in `.ax/ax.db`; phase 12 measures again. | Yes (master N14; approve only after the phase-12 measurement, Q12-2) |
| R2 | Spend counting rules for skipped, refused and over-budget runs, by ledger time. | Yes |
| R3 | `orch_budget_ledger` has no `scope` column (U1 names one). | Yes |
| R4 | An approval over a limit ends the run `budget_exceeded`. | Yes |
| R5 | `ax run budget` text by default; report shape and aliases changed. | Yes |
| R6 | An `installation` limit is counted per project, not across projects. | Yes |
| R7 | `installation` limits only in `config.json`, others only in `ax.json`. | Yes |
| R8 | The old limits move once from the read and set paths, not from the host. | No |
| R9 | `ax-orchestrator` depends on `ax-usage` ("None proposed" in SPEC-11). | Yes |
| R10 | The health command is `ax worker health`, not `ax orch health`. | Yes |
| R11 | HTTP `/health` keeps `ready: true` and adds an `orchestration` summary. | No |
| R12 | The busy count is per process, not per project. | No |
| R13 | Pruning a run removes its ledger rows; the cost per agent forgets pruned runs. | Yes |
| R14 | Overview counts from SQL; rates over the latest 200. | No |
| R15 | "Reads with the admin key" read narrowly (ax-admin client, read tools only). | Yes |
| R16 | Runs filter semantics (text, state, dates) defined. | No |
| R17 | `ax run show --json` prints the detail object. | Yes |
| R18 | `run.start` audited for a person's manual run only. | No |
| R19 | "The module stays off" read narrowly in the upgrade test. | Yes |
| R20 | Previous binary check partly verified (library, reads only). | Yes |
| R21 | The clock-jump test moves only the tick's `now`. | Yes |
| R22 | Measurements used the slim debug build against a default-feature baseline. | Yes |
| R23 | Tick latency, log batching and RSS not measured at the close; moved on. | Yes |
| R24 | The real Claude Code run moves to AOO-12-03 (owner approved Q11-1). | No (note) |
| R25 | The export report names the post-hoc cost cap (fixed in fix batch part 1, EVIDENCE-11:182-186). | No (fixed) |
| R26 | RSS measured on `ax mcp remote serve`, not `ax server run`. | Yes |
