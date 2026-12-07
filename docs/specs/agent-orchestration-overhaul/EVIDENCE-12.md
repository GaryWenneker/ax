# EVIDENCE-12: final integration and production readiness

Spec: [SPEC-12.md](SPEC-12.md) · Plan: [PLAN-12.md](PLAN-12.md) · Final report: [FINAL-REPORT.md](FINAL-REPORT.md) · Evidence folder: [evidence/12/](evidence/12/)

Status: **complete for the session's part, pending CI** (2026-12-07). Slices 12-A to 12-H are committed, and so is the after-phase fix batch, parts 1 to 3 (`7b56b817`, `0c706d84`), with the fence group and the final gate run in `3ff0bb00`. Open: the full CI run on `3ff0bb00` and AOO-12-03, which needs the owner's run with a real Claude Code install.

The ax MCP server could not be reached in this phase (connect timeout), so every slice ran in DEGRADED mode and every reference was opened by hand. All builds were Linux x86_64 debug builds of the slim set, in a cloud container. No machine of the owner was attached and no paid model call was made.

## Slices

| Slice | Commit | Content |
|---|---|---|
| 12-A review and inventory | `0ffe2505` | One read-only review with fresh context at `31b28ede` (Q12-5 (a)), with the checklist of Q12-5. 3 real defects (RD-1 reads while off upgrade the store, RD-2 a Replica executes CLI runs, RD-3 a failed read of an agent's text shows "No text.") and 7 pink-gate items (PG-1 to PG-7): [evidence/12/review.md](evidence/12/review.md). Inventory of the 23 unticked plan rows, the 14 earlier pink-gate items and the 58 revision-note rows (30 change a requirement): [evidence/12/inventory.md](evidence/12/inventory.md). |
| 12-B call sites | `e9b13ac8` | `CALL_SITES` in `crates/ax-mcp/src/remote/orchestration.rs` (63 actions) and `CLI_CALL_SITES` in `crates/ax-cli/src/commands/orch.rs` (78 commands): each action or command names its module access, its gate operation and the one service function it calls. The `_ => Operation::Read` and `_ => Access::Read` defaults are gone; an action without a row is refused. Multi-call actions now call one ax-orchestrator or host function. No SQL in the two interface files. Pink-gate 11-P3 (slice name in `ax run budget --help`) and 11-P4 (`ax-cli` clippy errors) fixed. [evidence/12/call-sites.md](evidence/12/call-sites.md). |
| 12-C cargo feature | `003464e5` | Feature `orchestration` in ax-mcp and ax-cli, on by default and in the slim build, Dockerfile, release workflow and gauntlet tools. Without it no `ax-orchestrator` is linked, the CLI has no orchestration commands, MCP lists no `ax_orchestration`, `/health` answers `{"ready":true}`, and the admin says "Not built in". CI `headless-build` gains an `ubuntu-latest / without` entry. [evidence/12/feature.md](evidence/12/feature.md), `feature-check.sh`, `feature-smoke.sh`. |
| 12-D lifecycle, previous binary, failure and security suite | `451bea2a`, `003464e5` | The supervisor restarts the service loop after a panic of its own (AOO-03-14). `lifecycle.sh`: the first run had 8 of 9 steps (step 2 found RD-1); the run on `0c706d84` ([evidence/12/lifecycle.log](evidence/12/lifecycle.log), recorded 2026-12-07T19:33:39Z) has 9 of 9. The slim binary of `7938f5bc` opens, reads and writes an upgraded store (Q12-10 (a), [evidence/12/previous-binary.md](evidence/12/previous-binary.md)). Failure suite run again; `security_suite.rs` s02 and s05 added; a map from each V4 scenario to its tests ([evidence/12/security-suite.md](evidence/12/security-suite.md)). |
| 12-E real-runtime script | `757e5152` | `record-e2e.sh`: the AOO-12-03 list (11 steps) against a real Claude Code install, refused without `--yes`, with an installation money limit (USD 5 at most), a per-run `maxCostUsd` (cap / 10, at most 0.25) and 30 runs per day. Run here against the stand-in only: [evidence/12/record-e2e-stand-in.log](evidence/12/record-e2e-stand-in.log), 10 of 11 steps as expected; step 11 (replay) found RD-5. |
| 12-F platforms | `05977159`, `bf65d478`, `2a305c6a`, `6e103736`, `be69e4e6` | CI job `orchestration-<os>` behind the `only_orchestration` dispatch input; `tests/service.rs` is Unix only. CI run 47808751804 (`6e103736`): Linux and macOS green, Windows 7 tests red (W1 to W7). CI run 47832147107 (`7b56b817`): green on all three runners. [evidence/12/windows-ci.md](evidence/12/windows-ci.md). |
| 12-G browser pass and measurements | `7b56b817` | Every admin spec run once on the build of `bf65d478` (206 stories of that build, 205 passed, 1 failed: D1); 46 screenshots at 390, 768 and 1280 px ([evidence/12/browser-pass.md](evidence/12/browser-pass.md), [evidence/12/screens/](evidence/12/screens/)). The phase-11 harness again, plus tick latency beside `ax sync`, RSS on `ax server run` and contention for N14: every SPEC.md target met ([evidence/12/measurements.md](evidence/12/measurements.md)). |
| 12-H coverage and mutation | `a3ee7e83`, `786666c0`, `38d59f92`, `0c706d84`, `3ff0bb00` | Line coverage: ax-orchestrator 88.61% (threshold 75%, Q12-6); ax-mcp `remote/orchestration.rs` 93.48%, `orchestration_host.rs` 81.25% (reported, no threshold) ([evidence/12/coverage/](evidence/12/coverage/)). Redaction call sites: 13 of 22 survived, 10 new tests, then 19 caught and 3 equivalent ([evidence/12/mutation/redaction-sites.md](evidence/12/mutation/redaction-sites.md)). Redactor and gate mutants: see *Tests per slice*. Ledger and limits: 41 missed of 112, all killed, no defect. Fence and other survivors: 14 not caught by the full suite, all killed by `fence_mutants.rs`, 2 timeouts are hangs; no defect. |
| 12-I fix batch | `7b56b817`, `0c706d84` | Part 1: RD-1 to RD-5 (RD-6 is not a defect). Part 2: D1 (browser pass) and the Windows CI failures W1 to W7. Part 3 (`0c706d84`): RD-7 (found by 12-H) and RD-8 (the 11-P5 write wait in ax-memory). [evidence/12/fix-batch.md](evidence/12/fix-batch.md). |

## Tests per slice

**12-A.** Read-only. No build, no test. Each finding was checked by reading the code at `31b28ede`; items without a concrete scenario were dropped.

**12-B.** Red first on HEAD's code (logs in [evidence/12/call-sites.md](evidence/12/call-sites.md)):
- `ax-mcp` `contract::every_action_has_one_call_site`: red, 33 read actions had no row (gated only by the `_ =>` defaults). Also `contract::the_gate_comes_from_the_table_only`, `contract::each_workflow_action_has_its_access_and_gate`, `contract::the_interface_holds_no_sql` (with `the_sql_check_finds_sql`).
- `ax-cli` `call_sites::every_command_has_a_call_site`: red, 20 commands gated only through `_ =>` arms. `call_sites::orchestration_help_names_no_slice`: red on "ax run budget: 11-B" (11-P3). Also `call_sites::each_row_is_the_gate_its_command_asks` and `call_sites::the_cli_holds_no_sql`.

Gates on 12-B: fmt, clippy (0), Rust 2298 passed with the known root-only failure, parity 28, npm 655, typecheck, vite build, `ax version` "(headless)", e2e `orchestration-views` 83 (seeded), `orchestration` 30, `modules` 3. `workflow-designer` stopped once at "10-01 scenario 1" (a drag moved the node instead of connecting it); 12-B changed no web file; two reruns passed 62 of 62. Recorded as flake 12-P1.

**12-C.** `feature-check.sh` and `feature-smoke.sh` were written first and failed on HEAD: `ax-orchestrator` linked without the feature, and 12 smoke checks failed (commands present, `ax_orchestration` listed, no `builtIn:false`). Green after the change; the binary with the feature fails the same smoke test, as it should. Admin unit test in `modulesModel.test.ts`. Gates ([evidence/12/feature.md](evidence/12/feature.md)): fmt clean; clippy clean on ax-mcp and ax-cli with and without the feature, on ax-admin and on ax-mcp with default features (with `-A clippy::drop-non-drop` for `crates/ax-neural/src/predict.rs:145`, a crate this phase does not touch); `cargo test -p ax-mcp` 671 passed; ax-cli `--bin ax` 310 passed; parity 28; `cargo check -p ax-web -p ax-agent` compiles; npm 656, typecheck clean. Size (dev profile): 184,745,840 bytes with the feature, 166,944,024 without (−9.6%).

**12-D.**
- `ax-orchestrator/tests/service.rs` `l14_a_panic_of_the_supervisor_task_restarts_the_service_loop`: red on the base with the test-only hook `ServiceOptions::supervisor_fault` (the loop never ran again after the first panic), green after the fix.
- `ax-orchestrator/tests/security_suite.rs` `s02_a_run_token_used_on_another_run_names_only_its_own_run` and `s05_push_and_deploy_each_need_their_own_grant`: both passed on the current code (the behaviour existed). Red by named mutations: `gate::detect_local` reading `AX_RUN_ID` before the token (s02), and the `git` line of `exec::unenforced_controls` dropped (s05). Reverted; `git diff` empty afterwards.
- Failure suite: `cargo test --no-fail-fast -p ax-orchestrator`: 60 test binaries, 590 passed, 0 failed, 4 ignored; `failure_suite.rs` 11 of 11.
- Lifecycle: the first run (recorded 2026-12-07T10:07:40Z, before the fix batch) had steps 1 and 3 to 9 PASS and step 2 (upgrade) FAIL: with the module off, `ax run list` showed 0 of 2 stored runs after a sqlx worker panic and exited 0, and a schema step was recorded while off. This is RD-1. The run on `0c706d84` ([evidence/12/lifecycle.log](evidence/12/lifecycle.log), recorded 2026-12-07T19:33:39Z) passes all 9 steps; step 2 now reads: off, run refused, the 2 stored runs listed, no table added, no schema step; on, rows kept, schema step 17. Step 2 uses a fixture built by python with project agents and runs only, no global agents.
- Previous binary ([evidence/12/previous-binary.md](evidence/12/previous-binary.md)): 18 commands of the slim `7938f5bc` binary on a store upgraded at `0ffe2505` (reads, global agents, the override, schedule pause and resume, runs approved and served); every command exited 0. Four observations; observation 1 (ledger drift after a downgrade) led to RD-4.

**12-E.** The first stand-in run (recorded 2026-12-07T09:04:58Z, on `757e5152`) had steps 1 to 10 as expected and step 11 (replay) `failed` against `completed`: RD-5. After the fix batch, with step 11 passing `--accept-unenforced`, the run on `0c706d84` ([evidence/12/record-e2e-stand-in.log](evidence/12/record-e2e-stand-in.log), recorded 2026-12-07T19:36:41Z) has 11 of 11 steps as expected: create, sync, manual, scheduled, event, a parallel workflow with both nodes running at once, approval, budget, cancel, timeout, replay. Totals: 10 runs, USD 0.0084 reported over 7 runs (stand-in figures), 3 runs of unknown cost. The stand-in that run used is kept as [evidence/12/record-e2e-stand-in.sh](evidence/12/record-e2e-stand-in.sh); the one of the first run was not kept. The script's refusals were run once each ([evidence/12/record-e2e-refusals.log](evidence/12/record-e2e-refusals.log)): no `--yes`, a cap above 5, below 1 or not a number, a binary that is not headless, no ax binary, a stand-in that is not a file, and no `claude` on PATH. Each exits 2 before anything is created.

**12-F.** See [evidence/12/windows-ci.md](evidence/12/windows-ci.md). Red: CI run 47808751804, job 146593401713 (`windows-latest`), 7 tests in 5 test binaries. Green: CI run 47832147107 on `7b56b817`: `orchestration-windows-latest` 2577 passed, 0 failed, 5 ignored (job 146673547210, `ax version` "ax 2026.3.0 (headless)"); `orchestration-macos-latest` 2644 passed, 0 failed, 5 ignored (job 146673546759); `orchestration-ubuntu-latest` 2644 passed, 0 failed, 5 ignored (job 146673547159). Windows runs 67 tests fewer (the Unix-only tests); they were not matched one by one. In that run every other job, including `headless-check` and its no-orchestration entry, was skipped. A macOS run timed `ax-mcp` `remote::auth::key_refresh::unknown_key_ids_do_not_wait_long_for_a_slow_key_fetch` at 1.84 s (12-P2, timing, not orchestration).

**12-G.** Browser pass on binaries built from `bf65d478` ([evidence/12/browser-pass.md](evidence/12/browser-pass.md)):

| Spec | Stories | Passed | Failed |
|---|---|---|---|
| `admin.spec.ts` | 28 | 27 | 1 (D1) |
| `modules.spec.ts` | 3 | 3 | 0 |
| `orchestration.spec.ts` | 30 | 30 | 0 |
| `orchestration-views.spec.ts` (seeded) | 84 | 83 | 1 (the RD-3 story of the concurrent fix batch, not in the binary) |
| `workflow-designer.spec.ts` (seeded) | 62 | 62 | 0 |

`admin.spec.ts` ran for the first time since phase 08: two stale assertions fixed in the test (T1 nested plans, T2 the Owner box), one product defect (D1), one flake (F1, "A6, E9"). Measurements ([evidence/12/measurements.md](evidence/12/measurements.md)), product code of `bf65d478`, debug build: every SPEC.md target met (table under AOO-12-06 below).

**12-H.**
- Coverage: `cargo llvm-cov` on ax-orchestrator: 88.61% lines (84.30% regions). Lowest files by lines: `sync.rs` 0.00% (123 lines), `store.rs` 71.11%, `policy_view.rs` 81.11%, `service.rs` 82.24%, `gate.rs` 82.72%, `runs.rs` 84.63%. ax-mcp lib plus 16 orchestration integration tests: `remote/orchestration.rs` 93.48%, `orchestration_host.rs` 81.25%.
- Redaction call sites (`38d59f92`): `redaction-sites.sh` replaced each of the 22 `redact` / `redact_json` calls in `crates/ax-orchestrator/src` with an identity. Before: 9 caught, 13 survived. `crates/ax-orchestrator/tests/redaction_sites.rs` adds 10 tests. After: 19 caught; the 3 survivors (`workflow.rs:1965`, `:2130`, `:2431`) are explained as equivalent. No production code changed.
- The redactor (`crates/ax-utils/src/redact.rs`, cargo-mutants): 103 mutants, 27 missed. `crates/ax-utils/tests/redact_mutants.rs` (17 tests) kills 26. 1 is equivalent (`redact.rs:296:16`). 1 timed out: the mutant at `redact.rs:291:29` makes the redactor hang. The triage found RD-7 (below). Commit `0c706d84`.
- The gate (`crates/ax-orchestrator/src/gate.rs`, cargo-mutants): 59 mutants, 9 missed. 4 new tests in `crates/ax-orchestrator/tests/gate.rs` kill all 9. No defect. Commit `0c706d84`.
- Ledger and limit functions in `runs.rs`: 112 mutants plus a re-run of 34 after the 2-hour stop, 41 missed. 15 new tests in `crates/ax-orchestrator/tests/budget_mutants.rs` and the existing ax-mcp suites kill all 41. No defect. A reservation exactly at a money limit fits (the spec is silent; code and test agree). `PeriodLimits::limits_money` has no caller (dead code, pink). Commit `0c706d84`.
- Workflow fence and the other ax-orchestrator survivors (`events.rs` `fence_parts`, `runs.rs` ledger view, replay, prune and note, `workflow.rs` website schedule, workflow agent runs and `step_fenced`; cargo-mutants): 72 mutants, 35 missed and 2 timed out. 6 of the 35 (`runs.rs:1410`, `1414`, `3653`, `3654`, `4187`, `4218`) are also in the ledger group and are counted there. Each of the other 29 was run alone against the full ax-orchestrator suite (all built in at once behind a runtime switch, the clean suite green with no switch set): 15 were already caught; 14 were not. 9 new tests in `crates/ax-orchestrator/tests/fence_mutants.rs` kill all 14 (each kill checked, and `events.rs:823` checked again red then green in the main tree). The 2 timeouts at `workflow.rs:2047` (`step_fenced` returning `Ok(true)` or `Ok(false)`) make `advance` repeat a step forever or never move a node; a hang is a detection, not an equivalence. No defect. Commit `3ff0bb00`.

**12-I.** See [evidence/12/fix-batch.md](evidence/12/fix-batch.md) and *Defects found in phase 12* below.

## Gates

- Fix batch, part 1 (`--target-dir target-fix`, slim set): fmt clean; clippy (0) on ax-orchestrator, ax-mcp, ax-policy, ax-usage, and on ax-cli with and without `orchestration`; `cargo test --no-fail-fast -p ax-orchestrator -p ax-mcp -p ax-policy -p ax-usage` 2305 passed, 1 failed (the known root-only `ax-policy agents::tests::a_policy_file_that_cannot_be_removed_is_named`), 5 ignored, 99 targets; ax-cli `--bin ax` 310, `orchestration_parity` 28, `orchestration_fixes` 5; npm 657; typecheck clean. No e2e and no `vite build`.
- Fix batch, part 2: fmt clean; clippy (0) on ax-orchestrator and ax-mcp; `cargo test -p ax-orchestrator -p ax-mcp` 1264 passed, 0 failed, 1 ignored (89 targets); npm 658; typecheck clean (app and e2e); `admin.spec.ts` 29 of 29 in 4 full runs (one more run stopped at flake F1). A Windows `cargo check` was not possible in the container (the C build scripts need MSVC).
- CI: run 47832147107 on `7b56b817`, green on three runners (12-F).
- Final gate run of the phase (`3ff0bb00`, the tree of `ff349f41` plus `fence_mutants.rs`; record in [evidence/12/fix-batch.md](evidence/12/fix-batch.md), *Final gate run*): fmt and clippy clean on every headless crate including ax-cli with and without orchestration; Rust 2343 passed, 1 failed (`ax-policy` `a_policy_file_that_cannot_be_removed_is_named`, root only); npm 658 passed; typecheck and vite clean; `ax version` ends in `(headless)`; browser specs orchestration 30, modules 3, workflow-designer 62 passed; orchestration-views 83 of 84 and admin stopped at 1 failure, each file run again twice: orchestration-views 84 of 84 twice, admin 1 failure (another story) then 29 of 29. The three failing stories are flakes 12-P4 to 12-P6 (pink gate). feature-check and feature-smoke 0. ax-utils and ax-memory pass except `folder_sync s7` (root only). The E2E script against the stand-in ran on `0c706d84` (11 of 11); `3ff0bb00` adds only a test file. The code under test did not change during the run.

## Requirements and their evidence

Test files are in `crates/ax-orchestrator/tests` unless another crate is named. Verified means a named test, script log or gate checks the requirement on the commit named. Partly verified means part of the acceptance has such a check and part has none. Not verified means no such check exists. PLAN-12 is not edited by this draft, so the last column says whether the evidence would allow the tick, not that it was made.

| Requirement | Commit | Test, log or gate | Status | Tick allowed |
|---|---|---|---|---|
| AOO-12-01 independent review | `0ffe2505`, `7b56b817` | [review.md](evidence/12/review.md): one review with fresh context, the Q12-5 checklist, 3 real defects and 7 pink items; RD-1 to RD-3 fixed in the fix batch, each with a red-first test (RD-3: unit test red first; its browser story was not run against a build with the fix). The fix batch's RD-1 rule was revised after a review of that slice. The RD-7 fix has had no review pass | verified (review and fixes); the RD-3 story passed in the gate runs on `0c706d84` and `3ff0bb00` | yes |
| AOO-12-02 lifecycle | `003464e5`, `451bea2a`, `7b56b817`, `0c706d84` | [lifecycle.log](evidence/12/lifecycle.log): 9 of 9 steps on Linux on `0c706d84` (the first run, before the fix, failed step 2: RD-1). RD-1 is also covered by tests (`ax-mcp/tests/upgrade_2026_3_0.rs`, `ax-cli/tests/orchestration_fixes.rs` `rd1_…` (2), `schema.rs` `rd1_…`). Supervisor restart: `service.rs` l14, red first. Previous binary: [previous-binary.md](evidence/12/previous-binary.md), met (Linux). Scripted run on other platforms: none | verified on Linux; no scripted run on Windows or macOS | no |
| AOO-12-03 real runtime end to end | `757e5152`, `0c706d84` | [record-e2e-stand-in.log](evidence/12/record-e2e-stand-in.log): stand-in only, 11 of 11 on `0c706d84` (step 11 replay passes `--accept-unenforced` since `0c706d84`); refusals in [record-e2e-refusals.log](evidence/12/record-e2e-refusals.log). No run ids from a real Claude Code install | **not verified** | no |
| AOO-12-04 failure and security suite | `003464e5`, `38d59f92`, `0c706d84` | [security-suite.md](evidence/12/security-suite.md): failure suite 11 of 11, ax-orchestrator 590 passed; each V4 scenario mapped to named tests; s02, s05 red by mutation. Redaction call sites 19 of 22 caught, 3 equivalent. Redactor mutants found RD-7 (three under-redactions), fixed in `0c706d84` with the gates green | verified | yes |
| AOO-12-05 platforms | `be69e4e6` (records run 47832147107 on `7b56b817`) | [windows-ci.md](evidence/12/windows-ci.md): the orchestration crates build and their tests pass on `windows-latest`, `macos-latest` and `ubuntu-latest` CI runners. W2 and W3 (the Windows stop path) were product defects, fixed, green on Windows. Primary-only execution and the Replica check: Linux tests (`service.rs` l9, `ax-cli/tests/orchestration_fixes.rs` `rd2_…`). `tests/service.rs` does not run on Windows. No real vendor runtime ran on any platform; the lifecycle script ran on Linux only | partly verified (CI builds and tests on three runners; no runtime) | no |
| AOO-12-06 browser pass and final performance | `7b56b817`, `3ff0bb00`, `f65a69b6` | [browser-pass.md](evidence/12/browser-pass.md): every admin spec, 205 of 206 stories of the build under test, 46 screenshots, on `bf65d478`. On the final code every spec ran again in the final gate run (orchestration-views 84, orchestration 30, modules 3, admin 29, workflow-designer 62 stories passed, with the flakes 12-P4 to 12-P6 passing when run again); the screenshots were not taken again (the fix batch changed the Definition tab error state (RD-3) and list navigation (D1), both covered by stories). [measurements.md](evidence/12/measurements.md): every SPEC.md target met on `bf65d478` and again on `f65a69b6` after the fix batch (*Run again after the fix batch*); N14 below its threshold | verified | yes |
| AOO-12-07 quality gates | `a3ee7e83`, `786666c0`, `38d59f92`, `0c706d84`, `3ff0bb00` | Coverage 88.61% (≥ 75%). Mutation: redaction sites 19 of 22 caught, 3 equivalent; redactor 26 of 27 survivors killed, 1 equivalent, 1 hang; gate 9 of 9 killed; ledger and limits 41 of 41 killed; fence group 14 of 14 killed, 2 hangs. Final gate run green apart from the root-only tests and three browser flakes that passed when run again (12-P4 to 12-P6). 11-P4 (`ax-cli` clippy) fixed in `e9b13ac8`. The full CI run on `3ff0bb00` (run 47913111695) is still running | verified on Linux; CI on all platforms pending | after the CI run is green |
| AOO-12-08 final report | this draft | [FINAL-REPORT.md](FINAL-REPORT.md), decision **not ready** | drafted, for the owner | after the owner reads it |
| AOO-12-09 compile-time exclusion | `003464e5` | `feature-check.sh` (`cargo tree` without the feature has no `ax-orchestrator`) and `feature-smoke.sh`, both red first and green on Linux. The CI line (`headless-check-ubuntu-latest-no-orchestration`) exists in `ci.yml` but was skipped in run 47832147107; no CI log of it | verified (Linux); CI line not seen run | yes, with the CI note |
| AOO-12-10 interfaces | `e9b13ac8` | `contract::every_action_has_one_call_site`, `call_sites::every_command_has_a_call_site` (both red first), the gate and no-SQL tests; [call-sites.md](evidence/12/call-sites.md); 12-B gates | verified | yes |

Earlier rows that phase 12 provides evidence for (PLAN-03, PLAN-11 and PLAN-02 are not edited here):
- AOO-03-14 (supervisor restart): `service.rs` l14, red first (`003464e5`).
- AOO-11-10 (performance targets): every target met in [measurements.md](evidence/12/measurements.md), RSS on `ax server run` (R26), tick latency beside `ax sync`. Debug build, Linux, relative to AUDIT §5 (R22).
- AOO-11-11 (previous binary): met, [previous-binary.md](evidence/12/previous-binary.md) (the slim binary, reads, global agents and writes).
- AOO-02-15: is AOO-12-09 above.
- AOO-11-13, AOO-06-04, AOO-06-05: wait on AOO-12-03.
- AOO-03-13 and AOO-05-09 (Windows stop path): the Windows CI tests `module.rs` s11 and `runs.rs` timeout ran that path with a `sh` stand-in and passed after W2/W3. This is a CI test log, not a run with a vendor runtime; whether it is enough to tick those rows is the owner's call.

## Defects found in phase 12

Real defects (each with a test that failed before its fix):

| # | Found by | What | Fix commit |
|---|---|---|---|
| RD-1 | 12-A review; 12-D lifecycle step 2 | A read while the module is off ran the schema steps on an older store (tables, columns, step 3 row moves). A `SELECT *` prepared on the old columns made a sqlx worker panic, and `ax run list` answered empty with exit 0; also on the first read with the module on. Fix: reads while off go through a read-only `stored_view`; named column lists replace `SELECT *` | `7b56b817` |
| RD-2 | 12-A review | `ax agent run` and `ax run replay` without `--no-wait` executed a run on a Replica or with an unreadable role. Fix: `service::require_primary` in `exec::start`, `exec::work_once` and `run_once` | `7b56b817` |
| RD-3 | 12-A review | The agent Definition tab showed "No text." when the read of the text failed. Fix: `QueryView` with the error and Try again | `7b56b817` |
| RD-4 | 12-D previous binary, 12-E | An ended run whose ledger row stayed `reserved` counted its reservation as spend. Fix: an ended reserved row is settled from the run when the ledger is read | `7b56b817` |
| RD-5 | 12-E stand-in step 11 | A replay could never run on Claude Code (forced enforcement, no `--accept-unenforced`, no env). Fix: `ax run replay --accept-unenforced`, MCP `acceptUnenforced`; push and deploy stay off | `7b56b817` |
| D1 | 12-G browser pass | Leaving a list page while its list loaded sent the user back to it. Fix: `firstRowAddress` reads the live address | `7b56b817` |
| W2, W3 | 12-F CI on Windows | Every stop on Windows waited the full 10 s grace because `taskkill` without `/F` asks a console program nothing. Fix: the grace is waited only when `taskkill` was accepted | `7b56b817` |
| RD-7 | 12-H redactor mutants | Three under-redactions in `crates/ax-utils/src/redact.rs`: a quoted `Authorization: Basic` header; credential query parameters other than `password`, `token` and `api_key`; `Authorization:Bearer` without a space (the scheme was masked and the token kept). Query values are now redacted per parameter; a closing quote after a masked value is kept. Tests in `redact.rs` and `crates/ax-utils/tests/redact_mutants.rs`; docs `guides/memory.md`, `guides/mcp-quality.md` | `0c706d84` |
| RD-8 | 11-P5 follow-up (Q12-1) | ax-memory writes that read first (`brain.rs` `capture_graph_episodes`, `turns.rs` `prune_turns` and `link_turn_conversations`, whose UPDATE fires the FTS trigger) ran in a deferred transaction and failed at once with `database is locked` beside another writer. Fix: `BEGIN IMMEDIATE` (also `store.rs` `delete_with_dependents`). Tests `crates/ax-memory/tests/write_wait.rs` (7; 3 red in 3 of 3 runs before) | `0c706d84` |

Not a defect: RD-6 (`ax agent run` exits 0 for a run that ended badly; no spec sets that exit code), kept as FB-P2.

Test defects fixed: T1 and T2 (stale `admin.spec.ts` assertions), T3 and T4 (focus lap story: the gradient colour and Ctrl+K during load), W1 (fixture compared with CRLF), W4 (a 9 KB script argument on Windows; cause not confirmed), W5 to W7 (`ps -eo` on Windows), 12-P3 (focus lap story measured a field before it settled).

## Deviations (for a SPEC-12 revision note, if the owner wants one)

- **RD-1 rule.** While the module is off, a read of an older store reads a private in-memory copy brought to step 17; nothing is created or changed. Stopping work still upgrades the store first. This follows AOO-02-04, not the stricter SPEC-12 wording "nothing reads" (PG-7).
- **RD-5 rule.** A replay may run on a runtime that cannot enforce the agent's restrictions when the person who asks for it accepts that (`--accept-unenforced`); then the agent's `env:` variables pass too. Push and deploy stay off.
- **12-C.** ax-admin keeps ax-mcp's default features for its tests only; the workspace takes ax-mcp without default features so each member chooses.
- **12-D lifecycle.** Linux only; the upgrade step uses a fixture built by the script (project agents and runs, no global agents).
- **12-G.** Debug build of `bf65d478`; the preflight is not like-for-like (the AUDIT binary was not rebuilt); RSS by 3 rounds only, with a spread of about 9 MB in one mode.

## Pink gate (paused)

Below the bar; not fixed, accepted or dropped; for the owner.

Carried over:
- EVIDENCE-10 P1 to P8: unchanged ([EVIDENCE-10.md](EVIDENCE-10.md)).
- EVIDENCE-11 P1, P2, P5, P6: unchanged. P3 and P4 are fixed in `e9b13ac8`. Q12-1 asked for a write-wait test of P5 (ax-memory transactions that read before they write); no such test was written in this phase.

New in phase 12:
- PG-2 to PG-7 from [review.md](evidence/12/review.md) (PG-1 is closed by 12-B): `limits` gated as a read migrates old limits; stored texts ax writes itself not passed through `redact` (schedule fire reasons, event outcome reasons, the lease `health` JSON); deferred transactions outside the orchestrator; an unreadable `ax.json` read as no file; the kill switch read before the insert transaction; the SPEC-12 wording "nothing reads" against AOO-02-04.
- FB-P1: a run that never started counts its reservation as unknown spend until its period ends.
- FB-P2: `ax agent run` / `ax run replay` exit 0 for a run that ended failed, blocked, `budget_exceeded` or `timed_out`.
- FB-P3: the Replica refusal is an `Error::Disabled` and reads "orchestration is off: this node is a Replica…".
- FB-P4: a read while off copies an older store's `orch_*` tables into memory once per command or call.
- FB-P5: a palette Enter in `admin.spec.ts` "F1-F3, modes" reached another element in 3 of about 15 runs; cause not found; the step presses Enter on the field.
- 12-P1: `workflow-designer` "10-01 scenario 1" drag moved the node once.
- 12-P2: macOS CI timing of `key_refresh::unknown_key_ids_do_not_wait_long_for_a_slow_key_fetch` (1.84 s).
- 12-P4, 12-P5, 12-P6: final gate run flakes (`admin.spec.ts` "links" click timeout; `orchestration-views.spec.ts` "08 scenario 10" header named the previous connection; `admin.spec.ts` "focus lap" box moved 14 px after it was stable), each 1 in 3 runs of its file. See [evidence/12/fix-batch.md](evidence/12/fix-batch.md).
- 12-P7: beside `ax sync`, the heartbeat and lease-renewal spread was wider in the measurement run after the fix batch (heartbeat p95 42.8 against 8.8 ms), still under every target; two runs do not tell variance from a change ([evidence/12/measurements.md](evidence/12/measurements.md)).
- F1: `admin.spec.ts` "A6, E9" typed after the discovered address (1 in 5 runs).
- Screenshots: at 390 px the run detail drawer cuts off the snapshot hash and "claimed by" line, and the Workers card has no inner padding and a cut-off column header.
- 12-D: the worker pool task is not restarted after a panic (only the supervisor, as AOO-03-14 asks).
- 12-E: Claude Code login reaches a run only through an `env:` grant; every Claude run needs all five unenforced grants accepted; a two-node parallel workflow needs a join node; no "due now" schedule trigger; `maxConcurrency` defaults to 1.
- Previous binary observations 2 to 4: the previous binary does not see policy-file agents, reads its budget from the old `period_limits` flag, and its `schedule serve --once` picks up carried-over queued runs. Observation 1 (ledger rows the previous binary does not write) is partly met by RD-4; the old binary's own runs still get no ledger row.
- 12-C: `ax settings --help` names `orchestration.enabled=true` in a build without the module; older spec scripts now build without orchestration.
- The redactor stores an operation's actor as is (`orch_audit.actor`); a client that names itself with a secret-shaped string has it stored.

## What is not verified

- AOO-12-03: no run with a real supported runtime. Only the stand-in log exists (11 of 11 on `0c706d84`). The owner must run `evidence/12/record-e2e.sh --yes` on their own machine (USD 5 cap).
- The screenshots of the browser pass are of `bf65d478`, before the fix batch; the stories and measurements ran again on the final code.
- Windows and macOS: builds and tests on CI runners only. No lifecycle script and no vendor runtime there. `tests/service.rs` does not run on Windows.
- The CI no-orchestration job and `headless-check` were skipped in the green run.
- The 12-H tests (`redaction_sites.rs`, the gate tests, `redact_mutants.rs`, `budget_mutants.rs`), RD-7 and RD-8 came after the green CI run on `7b56b817` and have not run in CI.
- A release build: not made; it follows only after the owner's yes.
