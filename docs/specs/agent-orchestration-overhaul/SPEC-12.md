# SPEC-12: final integration and production readiness

Master spec: [SPEC.md](SPEC.md) · Plan: [PLAN-12.md](PLAN-12.md) · Previous: [SPEC-11.md](SPEC-11.md)

Status: **approved by the owner on 2026-12-07**, with the recommended answer to every question Q12-1 … Q12-11. Steps the recommendations tie to a separate yes (the CI job and dispatch, installing the coverage and mutation tools, building the previous binary, the release build) are still asked each time. Written after phase 11 closed and its release build was recorded (`9b14a5a9`). Phase 12 follows the owner's cadence of 2026-12-06 (memories `pink-gate`, `aoo-cadence`):
- no in-phase review loop to wait on;
- real defects found during the phase are fixed in one batch after it;
- below-bar findings go to the pink gate (paused) in the evidence;
- the release build runs after the phase, and only after the owner's yes each time.

Everything is built in the headless ax (`ax-cli` with `--no-default-features`, `slim/`) and the headless admin (`crates/ax-admin`). `crates/ax-web` and `crates/ax-desktop-client` are never touched (CRITICAL rule `slim-ax-only`).

This draft was written in a Linux x86_64 cloud container with no machine of the owner attached, no Windows or macOS hardware and no paid model API key. The ax MCP server and an ax binary were not available (Mode: DEGRADED); every reference below was opened by hand.

## Audit (base `9b14a5a9`)

Path abbreviations:
- orch = `crates/ax-orchestrator/src`
- srv = `crates/ax-mcp/src/remote/orchestration.rs`
- ev = `docs/specs/agent-orchestration-overhaul/evidence`
- CI = `.github/workflows/ci.yml`

What already holds:
- **Module off at run time (N2, second half).** Phase 02 built the switch. The upgrade test checks that the module stays off and touches no `orch_*` table (EVIDENCE-11:15, R19).
- **Upgrade.** `crates/ax-mcp/tests/upgrade_2026_3_0.rs` upgrades a 2026.3.0 store and `~/.ax` (EVIDENCE-11:15). The previous build check is partly verified: only the orchestrator library of `7938f5bc`, reads only, no global agents (EVIDENCE-11:87, R20).
- **Failure suite.** `crates/ax-orchestrator/tests/failure_suite.rs` has 11 named tests f01–f11 (lines 7-20): killed host, SQLITE_BUSY, locked read, corrupt schedule, cancel race, full disk, clock jump, two hosts, missing runtime, lost lease, kill switch.
- **Gate.** `orch/gate.rs:35-55` lists 17 operations in `Operation::ALL`. `crates/ax-orchestrator/tests/gate.rs:98-135` checks every operation against every identity.
- **MCP map.** srv:312-338 maps each MCP action to a gate operation. The contract test (srv:1856-1937) pins the admin fixture and the access and gate of the workflow actions.
- **Replica.** A Replica never leads, and an unreadable role fails closed (orch/service.rs:252-254; `tests/service.rs:424` `l9_a_replica_never_leads_and_an_unreadable_role_fails_closed`).
- **Supervision.** A component step that fails, times out or panics is retried with a backoff (orch/service.rs:681-723).
- **Windows code.** The Windows stop path exists: `taskkill /T`, then the job is ended (orch/exec.rs:571-607).
- **Measurements.** The harness is `crates/ax-orchestrator/tests/measure.rs` plus `ev/11/measure.sh`. Every SPEC.md target was measured on Linux in a debug build (EVIDENCE-11:362-366).
- **Browser stories.** `crates/ax-admin/web-ui/e2e` has `orchestration-views`, `orchestration`, `modules`, `workflow-designer` and `admin.spec.ts`.
- **Property tests.** `proptest` is a dev-dependency of ax-orchestrator (`crates/ax-orchestrator/Cargo.toml:28`).
- **Real runtime script.** `ev/record-claude.sh` (lines 1-33) records 4 paid Claude Code calls, but only with `--yes` and only on the owner's machine.
- **CI** (checked with `gh run list` on 2026-12-07):
  - CI runs only on `workflow_dispatch` (CI:3-4).
  - The `test` job builds and tests the whole workspace with default features on ubuntu, windows and macos (CI:41-68).
  - `headless-check` only runs `cargo check` of the headless feature sets on the three systems (CI:117-135).
  - The admin job runs typecheck, unit tests and the build on ubuntu, with no browser stories (CI:137-158).
  - No CI run exists for this branch. In the five latest runs (2026-12-03), every job except change detection was skipped.
- **Tools and disk.** The container has no `cargo-llvm-cov`, `cargo-mutants` or `cargo-tarpaulin`. About 50 GB of disk is free (it was about 3 GB in phase 11, Q11-8).

Left open by earlier phases and moved here:
- AOO-11-10. RSS was measured on `ax mcp remote serve`, not on `ax server run` (SPEC.md:138; R26). Tick latency was not measured beside `ax sync` (EVIDENCE-11:364).
- AOO-11-11. The previous binary is partly verified (R20).
- AOO-11-13 is now AOO-12-03. There is no real Claude Code run, and AOO-06-04/05 are also open (PLAN-06:20-23).
- N14 / R1. Phase 12 measures contention again, and a crossing reopens `.ax/orchestration.db`.
- AOO-02-15 is now AOO-12-09 (PLAN-02:43-44; SPEC-10 C3). AO-9-03/05 are now AOO-12-10 (SPEC-10 C1).
- Pink gate, EVIDENCE-10 P1–P8 (EVIDENCE-10:116-129), all paused:
  - P1–P2 are server problem-report details;
  - P3–P7 are admin focus and style details;
  - P8 is a personal first name used as an actor name in older tests.
- Pink gate, EVIDENCE-11 P1–P6 (EVIDENCE-11:390-399), all paused:
  - P1: the connection form closes while it saves;
  - P2: an operations reload can join an older read;
  - P3: a slice name appears in `ax run budget --help`;
  - P4: 3 clippy errors in `ax-cli`, which the gate does not lint;
  - P5: ax-memory transactions read before they write;
  - P6: `ax sync` now waits 86–160 s beside a busy writer.
- Draft revision notes waiting for the owner:
  - SPEC-09 D1–D9 (SPEC-09.md:134);
  - SPEC-10 R1–R23;
  - SPEC-11 R1–R26.
- Open rows of earlier plans:
  - AOO-01-08, 11, 12 (the master SPEC.md is still a draft, PLANS.md:3);
  - AOO-03-13 (Windows) and AOO-03-14 (PLAN-03:39-42);
  - AOO-04-01, 04, 06, 07, 11, 14;
  - AOO-05-04, 09, 20, 23;
  - AOO-06-02, 04, 05.
- In every phase, one Rust test fails only because the container runs as root: `ax-policy a_policy_file_that_cannot_be_removed_is_named`.

## Gaps

| # | Gap | Evidence | Closed by |
|---|---|---|---|
| G1 | No independent review since the cadence change. Phase 10 closed on round 24 without a round of zero findings, and phase 11 had no review loop. | EVIDENCE-10:107-114; EVIDENCE-11:5 | V1 |
| G2 | No scripted lifecycle run from a fresh install to recovery. `ev/smoke-03.sh` covers only the service, with a fake `claude`. A panic of the supervisor task itself is not restarted (AOO-03-14). | ev/smoke-03.sh:1-3; orch/service.rs:384, 470; PLAN-03:41-42 | V2 |
| G3 | The previous build check is partial: library only, reads only, no global agents. | R20; ev/11/previous-binary.txt | V2 |
| G4 | No run with a real runtime. The recording script covers 4 adapter calls, not the AOO-12-03 list (create, sync, manual, scheduled, event, workflow, approval, budget, cancel, timeout, replay). | ev/record-claude.sh:1-33; PLAN-06:20-23 | V3 |
| G5 | Security scenarios and duplicate-execution prevention are not in the failure suite. They are spread over phase 05 and phase 09 test files. | failure_suite.rs:7-20 | V4 |
| G6 | Linux only. No CI run exists for this branch. The headless set is only type-checked on Windows and macOS. The Windows stop and run-detection paths have never run on Windows. | CI:3-4, 117-135; EVIDENCE-05:126; orch/exec.rs:571-607 | V5 |
| G7 | The final browser pass is missing: `admin.spec.ts` has not run since phase 08, and the `ev/10` screenshots predate review rounds 11–24. | EVIDENCE-10:144-175 | V6 |
| G8 | The final measurements are incomplete: RSS was not measured on `ax server run`, tick latency was not measured beside `ax sync`, and N14 needs a second measurement. | R1, R26; SPEC.md:138 | V6 |
| G9 | No coverage or mutation figures and no tool for them. The clippy gate leaves out `ax-cli`, which has 3 errors (P4). | ~/.cargo/bin; EVIDENCE-11:397 | V7 |
| G10 | There is no cargo feature `orchestration`. ax-orchestrator is a required dependency of ax-cli and ax-mcp, and ax-admin depends on ax-mcp. | `crates/ax-cli/Cargo.toml:11-28, 57`; `crates/ax-mcp/Cargo.toml:19, 55-59`; `crates/ax-admin/Cargo.toml:28`; SPEC.md:72 | V8 |
| G11 | No call-site test. The MCP map ends in `_ => Operation::Read`, so a new write action without an entry is gated as a read. Only the workflow actions are pinned by a test. | srv:312-338 (default at 337), 1892-1916 | V9 |
| G12 | There is no `FINAL-REPORT.md`. Many owner decisions are open: the revision notes, the pink gate and the earlier open rows. | this audit | V10 |

## Decisions (proposed)

Each acceptance criterion can be checked in this container. Where it cannot, the criterion names who supplies the evidence. Builds and tests follow `slim-ax-only` and AOO-X-06: debug builds in `target-dev`, cleaned up afterwards. A release build is made only after the phase, and only after the owner's yes.

| # | Decision | Acceptance |
|---|---|---|
| V1 | **Independent review (12-01).** One read-only review with fresh context covers Settings, Policy agents, the registry, the services, CLI, MCP, vendors and the admin orchestration pages (Q12-5). Findings are sorted by the pink-gate bar. Real defects go to the fix batch; below-bar findings go to the pink gate. | `ev/12/review.md` lists each finding with its file, its class and where it went. Each real defect has a test that fails before its fix. |
| V2 | **Lifecycle (12-02).** One script, `ev/12/lifecycle.sh`, takes the slim debug build and a stand-in runtime through these steps: fresh install, upgrade from the 2026.3.0 fixture, migration, default off, activation, automatic start under `ax mcp remote serve`, deactivation, shutdown, restart and recovery after `kill -9`. It uses no hand-edited file and no manual scheduler. The supervisor task restarts the service loop after a panic of its own (AOO-03-14). The previous build check follows Q12-10. | The script's log in `ev/12/`, Linux x86_64 only. A test injects a supervisor panic and sees the loop come back (red first). Other platforms follow V5. |
| V3 | **Real runtime (12-03).** `ev/12/record-e2e.sh` runs the AOO-12-03 list against a real Claude Code install. It refuses to start without `--yes` and without a hard cost cap: a per-run `maxCostUsd` plus an installation limit. Here it is run in full against the stand-in runtime only. | Here: a stand-in log with every step. The real run ids come only from the owner's run (Q12-3). Until then, AOO-12-03 is "not verified" and readiness is "not ready". |
| V4 | **Failure and security suite (12-04).** The failure suite is run again. Security scenarios are added as named tests or as named links to existing tests. These are: the gate per identity, a run token used on another run, redaction at the storage boundary, the child environment allowlist, grants for push and deploy, the kill switch, and duplicate execution (two hosts, two advancers, an event storm). | Results of one run in EVIDENCE-12, with a list from each scenario to its test. Each new test is red first or red by a named mutation. |
| V5 | **Platforms (12-05).** A platform is claimed only from a CI log or a log from the owner's machine for that platform (Q12-4). Primary-only execution and the Replica check are tested on Linux. | EVIDENCE-12 has a row per platform with its log, or "not verified". Windows and macOS rows stay "not verified" until such a log exists. |
| V6 | **Browser pass and final performance (12-06).** Every admin spec runs, including `admin.spec.ts`. Screenshots are retaken at 390, 768 and 1280 px. The phase-11 harness runs again with the same profile, and adds tick latency beside `ax sync`, RSS on `ax server run` (Q12-11) and contention for N14. | Story counts and screenshots in `ev/12/`. A table against AUDIT §5 and EVIDENCE-11. A missed target is a defect. |
| V7 | **Quality gates (12-07).** The gates are fmt and clippy on every headless crate (including `ax-cli`), Rust unit, integration and property tests, npm, typecheck, the browser stories and the E2E script. Coverage and mutation testing follow Q12-6. | Gate output of one fresh run, with the working tree unchanged across it. Each surviving mutant in scope is killed or explained. |
| V8 | **Compile-time exclusion (12-09).** A cargo feature `orchestration` is added to ax-mcp and ax-cli. It is on by default and on in `slim/build.sh`. Without it, no orchestration crate is linked, the CLI has no orchestration commands, MCP lists no `ax_orchestration`, and the admin says the module is not built in (Q12-8). | `cargo tree` of the build without the feature shows no `ax-orchestrator`. A smoke test of that binary passes. CI `headless-check` gains that feature set. |
| V9 | **Interfaces (12-10).** A table maps each MCP action and each CLI orchestration command to its access, its gate operation and the one service function it calls. The `_ => Read` default is removed. | A test fails on an action or command that is missing from the table (red first). A source check finds no SQL in srv or in `crates/ax-cli/src/commands/orch.rs`. |
| V10 | **Final report (12-08).** `FINAL-REPORT.md` states per platform and per runtime what is verified, what is not, the open owner decisions, and the decision. | The decision is "not ready" while any critical defect, unverified execution path (12-03, 12-05) or unapproved revision that changes a requirement remains. No release or deploy without the owner. |

## Slices (build order)

| Slice | Content | Rows | Tests first |
|---|---|---|---|
| 12-A | Review and inventory: V1 report; inventory of open rows, pink-gate items and revision notes. | 01, 08 | Read-only; no code. |
| 12-B | Call-site table, explicit gate map, no SQL in the interfaces. | 10 | The missing-entry test red first. |
| 12-C | The `orchestration` cargo feature, the smoke test and the CI check line. | 09 | The `cargo tree` check and smoke test fail before the feature exists. |
| 12-D | Lifecycle script; supervisor restart; previous build check; failure and security suite. | 02, 04 | Supervisor panic test red; new security tests red or mutated. |
| 12-E | Real-runtime script with a cost cap, run against the stand-in; hand-over to the owner. | 03 | The script's own checks fail on a missing cap or a missing `--yes`. |
| 12-F | Platforms: CI job lines and a dispatch after the owner's yes; logs collected. | 05 | n/a (evidence). |
| 12-G | Browser pass, screenshots, final measurements, N14 again. | 06 | A story per gap found. |
| 12-H | Gates, coverage and mutation testing; EVIDENCE-12. | 07 | Mutants listed. |
| 12-I | FINAL-REPORT; the after-phase fix batch; the release build only after the owner's yes. | 08 | Each fix red first. |

## What must not change

- With the module off, nothing reads or writes orchestration state (N1).
- Refusals are decided before a run is stored; the budget check stays in the insert transaction.
- Unknown cost is never shown as $0.00.
- Redaction happens at the storage boundary.
- No paid runtime runs in any automated test.

## Questions for the owner

- **Q12-1 (pink gate).** What to do with EVIDENCE-10 P1–P8 and EVIDENCE-11 P1–P6. Options:
  - (a) decide each now;
  - (b) keep all paused and list them in FINAL-REPORT;
  - (c) fix all in phase 12.
  
  **Recommended:**
  - fix 11-P3 (a slice name in user help) and 11-P4 (`ax-cli` clippy, which blocks V7);
  - test 11-P5 with a write-wait test as in fix batch D1, and fix it if the test is red;
  - keep the rest paused and listed in FINAL-REPORT as known limits.
- **Q12-2 (revision notes).** SPEC-09 D1–D9, SPEC-10 R1–R23 and SPEC-11 R1–R26 wait for the owner. Options:
  - (a) approve all as written;
  - (b) review row by row;
  - (c) leave them open.
  
  **Recommended:** (b) before slice 12-I. Approve R1 (N14) only after the phase-12 contention measurement. Any row left open is listed in FINAL-REPORT and keeps the decision at "not ready" if it changes a requirement.
- **Q12-3 (AOO-12-03, real runtime, paid).** Options:
  - (a) the owner runs `ev/12/record-e2e.sh --yes` on their machine with a cap and sends back the redacted log;
  - (b) the owner attaches a machine to a session through Remote Control and approves the run there;
  - (c) declare it not verified.
  
  **Recommended:** (a), with a total cap of USD 5 enforced by an installation limit and a per-run `maxCostUsd`, on the cheapest model the owner chooses. Until the log arrives, AOO-12-03 is "not verified" and readiness is "not ready".
- **Q12-4 (AOO-12-05, Windows and macOS).** Options:
  - (a) after the owner's yes, add a CI job that tests the headless orchestration crates (`ax-orchestrator`, `ax-mcp`, `ax-policy`, `ax-usage`) on the three systems, push, and dispatch CI;
  - (b) logs from the owner's machines;
  - (c) declare Linux only.
  
  **Recommended:** (a) for builds and tests, plus (b) for the Windows process-tree stop if CI cannot show it. Anything without a log stays "not verified", and FINAL-REPORT says Linux only.
- **Q12-5 (AOO-12-01, review scope).** Options:
  - (a) one read-only review with fresh context over the PLAN-12 areas, sorted by the pink-gate bar;
  - (b) a review loop until a round has zero findings;
  - (c) one reviewer per area.
  
  **Recommended:** (a), with a checklist: module off (N1), the gate on every action (G11), write-first transactions, redaction, unknown cost, the Replica check. Add one more read-only pass over the fix-batch diff only.
- **Q12-6 (AOO-12-07, coverage and mutation).** Options:
  - (a) report only, with no thresholds;
  - (b) a coverage threshold plus mutation testing on safety-critical code;
  - (c) neither.
  
  **Recommended:** (b). Install `cargo-llvm-cov` and `cargo-mutants` in the container as dev tools, with the owner's yes; they are not product dependencies. Set line coverage of at least 75% for `ax-orchestrator`, reported for `ax-mcp` remote orchestration. Run mutation testing on `gate.rs`, the ledger and limit functions in `runs.rs`, the workflow fence and the redaction call sites, and kill or explain every surviving mutant. No threshold for the web UI; its unit and story counts are reported.
- **Q12-7 (scope).** Do replication of definitions and remote workers stay out of scope? Options:
  - (a) yes;
  - (b) add them to phase 12.
  
  **Recommended:** (a). They stay in the follow-up spec (`../agent-orchestration-followup/SPEC.md`), and FINAL-REPORT says so.
- **Q12-8 (AOO-12-09, feature shape).** Options:
  - (a) a feature `orchestration` in ax-mcp and ax-cli, on by default and in slim;
  - (b) keep only the runtime switch and revise N2.
  
  **Recommended:** (a). ax-admin keeps building with ax-mcp's default features, and its pages say "not built in" when MCP has no `ax_orchestration`.
- **Q12-9 (AOO-12-10, call-site test).** Options:
  - (a) a table plus a test, refactoring only where an interface calls more than one service function;
  - (b) a new `ax_orchestrator::api` facade that both interfaces call.
  
  **Recommended:** (a).
- **Q12-10 (previous build, R20).** Options:
  - (a) build the slim binary of `7938f5bc` in a separate target directory (the disk now allows it) and run reads, global agents and one write on an upgraded store;
  - (b) accept "partly verified".
  
  **Recommended:** (a), after the owner's yes for that build, with the target directory removed afterwards.
- **Q12-11 (RSS host, R26).** Options:
  - (a) measure on `ax server run` with a local Primary config in a scratch home;
  - (b) accept `ax mcp remote serve`.
  
  **Recommended:** (a) if it starts without a network peer; otherwise (b), recorded as such.

## Out of scope

- Replication of definitions, remote workers and new node kinds (follow-up spec).
- Any change to `crates/ax-web`, `crates/ax-desktop-client` or the old ax.

## Forbidden

- No release, publish or deploy. A release build is made only after the phase and the owner's yes.
- No ticked box without the evidence named in EVIDENCE-12. No platform or runtime claim without a log.
- No edits to the old ax, `crates/ax-web` or `crates/ax-desktop-client`.
- No bypassing gates: no `--no-verify`, no skipped or ignored failing tests, no lowered thresholds after the fact.
- No paid call without the owner's yes and a hard cap. No paid runtime in automated tests or CI.
- No edit to an approved spec because code drifted. Deviations go to a draft revision note.
