# P13–P15 combined boundary build and P15 measurement (OD-33, OD-34, OD-38)

One combined build of P13, P14 and P15 with a check loop, after one owner yes. The P15 measurement ran at its end under the same yes (OD-38). Everything ran in this container. Nothing was deployed or released, and no workflow was triggered. Pink Gate stays PAUSED.

Setup for every step: `AX_SKIP_WEB_BUILD=1`, `CARGO_INCREMENTAL=0`, debug info off (`CARGO_PROFILE_DEV_DEBUG=0`, `CARGO_PROFILE_TEST_DEBUG=0`), an isolated `HOME` and `AX_HOME_DIR`, and the three root-only tests skipped. The OD-34 disk guard required 45 GB free at the start and 30 GB per step, and a watchdog stopped any step that dropped below 6 GB. Test binaries were deleted between steps, and all build output was deleted afterwards.

## Build (head 6d8c2ede2, after C1–C4)

| Step | Result |
|---|---|
| fmt (rustfmt on files changed against main) | only the known drift: frozen `benchmarks/.../report.rs` fixture and `ax-mcp` `remote/server.rs` (pre-existing) |
| clippy `-D warnings`: plain, intelligence, full (orchestration + admin) | pass |
| tests: 14 library crates | 3,344 passed, 0 failed |
| tests: ax-mcp, intelligence / plain | 1,040 / 1,025 passed, 0 failed |
| tests: ax-cli / ax-cli full features | 544 / 595 passed, 0 failed |
| check: slim, slim plain, default; debug binary | pass |
| AX Admin web UI: `npm ci`, typecheck, tests | pass (1,156 tests); browser tests not run |
| `tools/ax_agent_e2e.py` | 46 of 50; the 4 failures come from main (below) |

In total, 6,548 tests passed and none failed (`test-results.txt`, `build-summary.txt`).

How the passes went:
- Pass 1: compile errors from toolchain 1.97 lints and the sqlx `SqlSafeStr` requirement, plus admin UI type errors (C1, C2).
- Pass 2: 13 test failures (C3).
- Pass 3: 4 failures (C4).
- Pass 4: green.

The end-to-end failures are main's, not this branch's:
- The relevance gate now puts the CRITICAL money-in-cents rule into refs, so two preflight checks miss it.
- The script plans no call for `ax_project_memory` or `ax_artifact`.

## Measurement and release gates

The release build of `ax` (replication, intelligence, orchestration, admin) and of `ax-bench` were both built at the measured commit. The runs were the dev split, then the held-out split (`AX_BENCH_HELDOUT=1`), then `scripts/release-gates.sh --commit HEAD`, then the reports. The tree was checked clean after every step.

| Run | Commit | Verdict | Cause | Fix |
|---|---|---|---|---|
| 1 | 6fd24739f | BLOCKED | G1 NOT_MEASURED: one-registry needs orchestration in the gate feature set. G4 FAIL | C5 |
| 2 | c84c125f7 | BLOCKED | G4 FAIL: the script set a shared `AX_GLOBAL_DB`/`AX_USAGE_DB`, which CI never does; and a registry test assumed orchestration | C6 |
| 3 | 138012d58 | BLOCKED | G4 FAIL: `AX_TELEMETRY=0` forced telemetry off in 3 ax-telemetry tests | C8 |
| 4 | 66f08d954 | BLOCKED | G4 FAIL: `USERPROFILE` exported on Linux reached the trainer allow-list test | C9 |
| 5 | **cedd61383** | **not blocked** | G1, G2, G3, G4 and G6 PASS; G5 watch only | — |

An earlier attempt ran on a dirty tree. The dev run had rewritten repository instruction files, a real bug fixed in 6fd24739f. Its held-out output was deleted unread.

The final verdict is in `gate-verdicts/run5-cedd613.json`. Its test inputs at cedd61383:
- **G1 contract:** parity matrix, one registry, REST tools, instruction transports, CLI parity, capabilities and exit codes all pass. There were 0 transport mismatches, 0 skipped transports, and 0 deferred tools callable.
- **G2 seeding:** 87 tests pass.
- **G3 security, real leaks only (OD-39):** 33 P14 tests pass. The count is 0 for benchmark leakage, run leaks, method errors, revoked retrievals and purged retrievals.
- **G4 functional non-regression:** the plain set passed 6,890 tests and the intelligence set 1,408, with 0 failures. The coding check per question has 0 regressions, and the brain-scale budget passes.
- **G6 no model can be activated:** passes. Model approval is NOT_APPLICABLE because the P09 registry is not built (OD-26).

G5 is watch only. Its numeric targets are proposals and do not block (OD-38):

| Metric | Value | Proposed target |
|---|---|---|
| p95 overhead, routing recall | 2.66 % (run 3: 10.50, run 4: 6.47) | ≤ 5 % |
| p95 overhead, routing preflight | 5.33 % (run 3: 1.44, run 4: 10.24) | ≤ 5 % |
| evidence recall@10 (routed) | 0.326 | ≥ 0.95 |
| accuracy / abstention precision / abstention recall | 0.447 / 0.679 / 0.491 | reported |
| fresh-fact misses | 0 | — |
| stale or superseded deliveries (quality, non-blocking) | 307 | — |
| owner-only records to another reader (known gap, OD-37 q11) | 62 | — |
| multi-document +5 pp | NOT_APPLICABLE (no learned arm, OD-26) | — |

The overhead percentages moved between runs on unchanged retrieval code. In this shared 4-CPU container they are noise-bound, which is why numeric gates are report-only. The ranked bottlenecks and their proposed corrective items are in `REPORT-heldout.md`, section "Bottlenecks". Nothing was tuned in P15, as P15.H requires.

The full held-out report is in `benchmarks/intelligence/results/cedd613833c9a6576a955904b1e8444714ed0b21.json`, and the readable versions are `REPORT-heldout.md` and `REPORT-dev.md`. They contain scratch paths of this container only.

## Held-out reruns

The README rule is: "once its results have been seen, held-out v1 is spent". The held-out split ran in runs 1–5 because the gate verdict is bound to the commit it judges.

Between run 1 and run 5, no retrieval, ranking, scoring or dataset code changed. Run 1 already included the ax-bench CLI working-directory fix (6fd24739f). After it, the commits changed only tests (one of them a test module in `remote/server.rs`), the `test-smoke/` fixture and `scripts/release-gates.sh` (`git diff --stat 6fd24739f cedd61383`). Nothing was tuned against held-out results: the G5 values for evidence recall, accuracy and abstention are identical across runs 3–5. The held-out v1 figures above are therefore one measurement repeated, not a selection among tuned variants. Any later claim of improvement needs a held-out v2.

## Carried findings from the build

- **ax-training p08 `a_shutdown_stops_and_records_a_supervised_job`:** a race fails about 1 run in 3, even run on its own. The runner records TrainerError, or the job leaves the registry before shutdown. Not fixed; it is a follow-up.
- **ax-usage `mcp_audit::version_check_accepts_a_quick_success`:** a flake from main (ETXTBSY).
- **p08 trainer allow-list test vs `runner/spawn.rs`:** the runner passes `USERPROFILE` on every OS, and the Linux test refuses it. On a Linux machine with `USERPROFILE` set, the test fails although the product is fine (P5).
- **`tools/ax_agent_e2e.py`:** stale against main's preflight relevance gate and two tools without a planned call (from main).
- **The smoke test rewrites the checked-in `test-smoke/` fixture** (from main). The refresh is committed in C7.
- **`scripts/release-gates.sh` with full debug info** needs about 50 GB for its combined step. It ran with debug info off; the script does not set this itself.
- **AX Admin Learned memory Knowledge view** keeps a pager, because the server cursor has no total.
