# Agent orchestration overhaul: final report

Spec: [SPEC.md](SPEC.md) · Plans: [PLANS.md](PLANS.md) · Phase 12: [SPEC-12.md](SPEC-12.md), [PLAN-12.md](PLAN-12.md), [EVIDENCE-12.md](EVIDENCE-12.md)

Status: **draft** (2026-12-07), written while slice 12-H is still running. Placeholders marked TODO are filled when it ends. AOO-12-08, SPEC-12 V10.

## Decision

**Not ready for production.**

No release, publish or deploy was made in phase 12, and none is implied by this report. The release build follows only after the owner's yes.

SPEC-12 V10 keeps the decision at "not ready" while a critical defect, an unverified execution path (AOO-12-03, AOO-12-05) or an unapproved revision that changes a requirement remains. These hold today:

1. **AOO-12-03 is not verified.** No run with a real supported vendor runtime exists. Every end-to-end run used a stand-in `claude` script ([evidence/12/record-e2e-stand-in.log](evidence/12/record-e2e-stand-in.log)). The vendor matrix cells for Claude Code stay `not_verified` (AOO-06-04, AOO-06-05).
2. **AOO-12-05 is partly verified.** The orchestration crates build and their tests pass on Windows, macOS and Linux CI runners (run 47832147107, [evidence/12/windows-ci.md](evidence/12/windows-ci.md)). No vendor runtime ran on any of them, and the lifecycle script ran on Linux only.
3. **AOO-12-07 is open.** The ledger and fence mutation groups (TODO(12-H ledger), TODO(12-H fence)) and the final gate run (TODO(gates)) are not done. The fix for RD-7, a real redaction defect, is not committed.
4. **The scripted checks have not run since the fix batch.** `lifecycle.log` still shows step 2 FAIL (RD-1) and the stand-in log still shows step 11 UNEXPECTED (RD-5). Both defects are fixed and tested by named tests, but the scripts were not run again. The RD-3 browser story has not passed against a build with its fix.
5. **The owner's approvals are not recorded in the documents.** The owner agreed in the session on 2026-12-07 to the phase 12 plan and to the revision notes as written (SPEC-09 D1 to D9, SPEC-10 R1 to R23, SPEC-11 R1 to R26). The note files still read "Draft, not approved", and the master [SPEC.md](SPEC.md) is still a draft (AOO-01-12).

No critical defect is known to be open in the code. RD-7 (a secret could reach storage unredacted in three header and query shapes) is fixed in the working tree and becomes closed when its commit lands.

## What must happen for "ready"

Each item names who does it. All must hold.

1. **Fix the owner's script first.** `evidence/12/record-e2e.sh` step 11 runs `ax run replay` without `--accept-unenforced` (line 416). After RD-5, a replay without that acceptance is still blocked on a runtime that cannot enforce the restrictions, as Claude Code cannot. Add the flag, then run the script against the stand-in again until it shows 11 of 11. (Session.)
2. **The real run (AOO-12-03).** The owner runs `bash docs/specs/agent-orchestration-overhaul/evidence/12/record-e2e.sh --yes` on their own machine, with the default cap of USD 5 (an installation money limit per calendar month, a per-run `maxCostUsd` of at most 0.25 and 30 runs per day). The owner sends back the redacted log. The 11 steps (create, sync, manual, scheduled, event, parallel workflow, approval, budget, cancel, timeout, replay) must each end as expected, with their run ids. From that log the Claude Code cells of the vendor matrix are updated (AOO-06-04, AOO-06-05) and AOO-11-13 is closed. (Owner, paid.)
3. **Run the lifecycle script again** on the build with the fix batch: 9 of 9 steps on Linux. (Session.)
4. **Finish 12-H.** Kill or explain every surviving mutant of the ledger and limit functions (TODO(12-H ledger)) and of the workflow fence (TODO(12-H fence)). Commit RD-7, the gate tests and `redact_mutants.rs` (commit: TODO). (Session.)
5. **One final gate run** with the working tree unchanged across it: fmt and clippy on every headless crate including ax-cli, the Rust unit, integration and property tests, npm, typecheck, every admin browser spec (including the RD-3 story), and the E2E script against the stand-in. TODO(gates). (Session.)
6. **One CI run on the final commit** that includes the 12-H tests and the `headless-check` jobs with the no-orchestration entry. That entry was skipped in run 47832147107. Dispatching CI needs the owner's yes. (Session, after the owner's yes.)
7. **Record the owner's approvals** in the documents: the revision notes (approved in the session on 2026-12-07), the master SPEC.md and PLAN-02 (AOO-01-12), and the decision on each open row of earlier plans (listed below). Only then are the PLAN-12 boxes ticked, each with the evidence that EVIDENCE-12 names. (Owner, then session.)
8. **State the platforms as they are**, or extend them. Without more logs, the report says: execution verified on Linux with stand-ins; Windows and macOS builds and tests on CI runners only. A claim beyond that needs a log from the owner's machine on that platform (Q12-4 (b)). (Owner.)
9. **The release build**, after the owner's yes. (Owner's yes, then session.)

## What was built, by phase

| Phase | Subject | State (from [PLANS.md](PLANS.md) and the evidence) |
|---|---|---|
| 01 | Audit and specification | Delivered. AOO-01-08, 11 and 12 open. |
| 02 | Optional module, settings and gates | Implemented ([EVIDENCE-02](EVIDENCE-02.md)). AOO-02-15 moved to AOO-12-09, now built. |
| 03 | Service lifecycle and scheduler | Done ([EVIDENCE-03](EVIDENCE-03.md)). AOO-03-14 now has evidence (12-D l14); AOO-03-13 (Windows) see below. |
| 04 | Unified agent registry | Done; 6 rows open for the owner ([EVIDENCE-04](EVIDENCE-04.md)). |
| 05 | Execution, context and security | Done; 4 rows open for the owner ([EVIDENCE-05](EVIDENCE-05.md)). |
| 06 | Vendor runtime integration | Built; 5 of 8 ticked; 02, 04, 05 open ([EVIDENCE-06](EVIDENCE-06.md)). |
| 07 | Admin UI and dashboard | Built; 17 of 17 ticked ([EVIDENCE-07](EVIDENCE-07.md)). |
| 08 | Structured agent editor | Done; 8 of 8 ticked ([EVIDENCE-08](EVIDENCE-08.md)). |
| 09 | Scheduling and event automation | Done; 7 of 7 ticked ([EVIDENCE-09](EVIDENCE-09.md)). |
| 10 | Visual workflow designer | Done; 7 of 7 ticked; pink gate P1 to P8 ([EVIDENCE-10](EVIDENCE-10.md)). |
| 11 | Monitoring, budgets and performance | Done; 18 of 21 ticked; 10, 11 and 13 open ([EVIDENCE-11](EVIDENCE-11.md)). Phase 12 met 10 and 11. |
| 12 | Final integration and production readiness | Slices 12-A to 12-G and the fix batch committed; 12-H running ([EVIDENCE-12](EVIDENCE-12.md)). |

Phase 12 in short:
- an independent review (3 real defects, 7 pink items) and an inventory of every open item;
- a call-site table for MCP (63 actions) and the CLI (78 commands), with the gate taken from the table only and no SQL in the interfaces;
- the `orchestration` cargo feature: a build without it links no orchestration crate;
- the supervisor restarts its service loop after its own panic;
- a lifecycle script, a check of the previous binary on an upgraded store, and a failure and security suite with a map from each scenario to its tests;
- the owner's real-runtime script with a hard cap, run against a stand-in;
- a CI job for the orchestration crates on three systems;
- a full browser pass with new screenshots, and the final measurements;
- line coverage and mutation testing of the safety-critical code;
- a fix batch: RD-1 to RD-5, D1, the Windows stop path (W2, W3), and RD-7 (pending commit).

## Verified, per platform

| Platform | What is verified | Log | Not verified |
|---|---|---|---|
| Linux x86_64 (cloud container) | Builds (slim debug) and all tests; lifecycle script 8 of 9 (step 2 found RD-1, fixed, not re-run); previous binary on an upgraded store; failure and security suite; browser pass; measurements (every SPEC.md target met; N14 below its threshold); stand-in E2E 10 of 11 (step 11 found RD-5, fixed, not re-run); Replica refusal (tests) | [EVIDENCE-12](EVIDENCE-12.md) and [evidence/12/](evidence/12/) | a real vendor runtime; a release build |
| Linux (`ubuntu-latest` CI runner) | Build of the orchestration crates; 2644 tests passed, 0 failed, 5 ignored | CI run 47832147107, job 146673547159 | a real vendor runtime; the lifecycle script |
| macOS (`macos-latest` CI runner) | Build of the orchestration crates; 2644 tests passed, 0 failed, 5 ignored | CI run 47832147107, job 146673546759 | a real vendor runtime; the lifecycle script; any run outside CI |
| Windows (`windows-latest` CI runner) | Build of the orchestration crates; `ax version` "(headless)"; 2577 tests passed, 0 failed, 5 ignored (67 Unix-only tests do not run); the stop path ran in `module.rs` s11 and `runs.rs` timeout with a `sh` stand-in | CI run 47832147107, job 146673547210 | a real vendor runtime; the lifecycle script; `tests/service.rs` (Unix only); a stop of a runtime with a window |

The CI run was on `7b56b817`. The later 12-H tests and RD-7 have not run in CI.

## Verified, per runtime

| Runtime | State |
|---|---|
| Claude Code | **Not verified.** Detection, export and the adapter are tested with fixtures written from the documented output shape (AOO-06-05). No recorded real run. The owner's script is ready, after the step 11 fix above. |
| Other vendor runtimes in the matrix | Not verified by any run. Codex is detected without a version (AOO-06-02). |
| Stand-in runtimes (`sh` scripts, fake `claude`) | Verified: every automated test, the lifecycle script and the stand-in E2E run use them. No paid runtime runs in any automated test or CI. |

## Open decisions for the owner

- **Revision notes.** Approved by the owner in the session on 2026-12-07, as written. R1 (N14) is decided by the phase-12 numbers: claim p95 4.28 ms, heartbeat p95 8.83 ms, 0 lost leases beside `ax sync` ([evidence/12/measurements.md](evidence/12/measurements.md)); run state stays in `.ax/ax.db`. The note files still say draft and need the approval recorded.
- **Master SPEC.md and PLAN-02** (AOO-01-12): still a draft. AOO-01-11 (store the spec and plans in the owner's ax with `store-in-ax.sh`) is also open.
- **Open rows of earlier plans** ([evidence/12/inventory.md](evidence/12/inventory.md)):
  - AOO-01-08, 11, 12;
  - AOO-03-13 and AOO-05-09 (Windows stop path; CI tests now ran it with a stand-in, owner decides if that is enough);
  - AOO-04-01, 04, 06, 07, 11, 14 (built differently or partly verified);
  - AOO-05-04, 20, 23;
  - AOO-06-02; AOO-06-04, 05 and AOO-11-13 (wait on AOO-12-03);
  - AOO-03-14, AOO-11-10, AOO-11-11 (phase 12 evidence exists; ticks need the owner's yes on the earlier plans).
- **RD-1 rule.** Reads while off read a private copy of an older store; SPEC-12's "nothing reads" is stricter than AOO-02-04 (PG-7).
- **RD-5 rule.** A replay on a runtime that cannot enforce its restrictions runs when the person who asks accepts, and then passes the agent's `env:` variables; push and deploy stay off.
- **Downgrade.** After the previous build has run on an upgraded store, its runs have no ledger row (previous-binary observation 1, partly met by RD-4).
- **Pink gate.** Every paused item is listed in [EVIDENCE-12](EVIDENCE-12.md) *Pink gate*: EVIDENCE-10 P1 to P8, EVIDENCE-11 P1, P2, P5 and P6 (P3 and P4 fixed in 12-B), and the phase-12 items (PG-2 to PG-7, FB-P1 to FB-P5, 12-P1, 12-P2, F1, the 390 px layout, the worker pool restart, the 12-E items, the previous-binary observations). Q12-1 asked for a write-wait test of 11-P5; none was written.
- **Scope.** Replication of definitions and remote workers stay out of scope (Q12-7). They are in the follow-up draft [../agent-orchestration-followup/SPEC.md](../agent-orchestration-followup/SPEC.md).

## Known limits

- Measurements are of a debug build in a 4-vCPU container, relative to AUDIT §5 with another feature set (R22), on the product code of `bf65d478`, before the fix batch.
- Idle host: one write statement per tick (the lease renewal); the target 0 is not reached, the limit of 1 is met.
- `ax agent run` takes about 1.0 s against 0.11 s at the AUDIT; phase 11 found it is by design.
- Unknown cost is shown as unknown, never as $0.00; a run that never started counts its reservation as unknown spend (FB-P1).
- The release-slim size without the module was not measured (dev profile: −9.6%).

## What was not done in phase 12

- No release build, publish or deploy.
- No paid model call.
- No change to `crates/ax-web`, `crates/ax-desktop-client` or the old ax.
- No run on a machine of the owner.
