# EVIDENCE: AX Intelligence

Spec: [SPEC.md](SPEC.md), approved 2026-11-29, revision 2, with revisions R1 to R14 recorded in it.
Spec approval: obtained ("Approve spec"). Revisions R5 to R14 were made without a separate approval, under the owner's instruction to build through without approval stops (R5); each is listed so the owner can object.
Source state: commit `ac089b8d` on `feat/ax-intelligence`, on top of `9969e024` (`feat/headless-replication`). Clean tree.
Toolchain: rustc 1.100.0, cargo 1.100.0, macOS arm64.
Tier: 3 (credentials, data leaving the machine, money, migrations, concurrency).

## Rerun

```bash
sh docs/specs/ax-intelligence/gauntlet.sh
python3 -I docs/specs/ax-intelligence/latency.py <folder with ax-with and ax-without>
rm -rf target-intelligence
```

The gauntlet reruns every layer below in one go and stops at the first that fails. It builds debug binaries into `target-intelligence`, about 14 GB; delete it afterwards.

## Final run: every layer passed

| Layer | Command (in `gauntlet.sh`) | Result |
|---|---|---|
| Old ax untouched | `git diff` of `crates/ax-web`, `crates/ax-desktop-client`, `crates/ax-reasoning`, the migration list and both replication whitelists against the merge base | none changed |
| A1 dependency tree | `cargo tree` of the headless CLI without and with the feature | no `ax-intelligence` without; present with |
| D14 dependencies | new `name =` lines in `Cargo.lock` against the merge base | none but `ax-intelligence` |
| C3 model names | grep of the crate source for model names, after a negative control that must match | none |
| J1 holdout | uses of `holdout_for_final` outside its definition | exactly one (`benchmark`) |
| Crate suite | `AX_INTELLIGENCE_STRESS_ROUNDS=100 cargo test -p ax-intelligence` | 208 passed, 0 failed |
| Clippy | `cargo clippy -p ax-intelligence --all-targets -- -D warnings`; `--no-deps -p ax-mcp --features intelligence` | clean |
| CLI with the feature | `cargo test -p ax-cli --no-default-features --features "minimal-grammars mimalloc replication intelligence" --test intelligence_cli` | 5 passed |
| D5 canary scan | `canary-scan.sh` on that binary | no canary in 596 lines of output or in any file under the test home and project |
| CLI without the feature | same test, without `intelligence` | 1 passed (the command is absent) |
| MCP with the feature | `new_tools_smoke`, `catalog_payload_size`, `remote_admin`, `remote_intelligence` | 1 + 3 + 35 + 4 passed |
| MCP without the feature | `new_tools_smoke`, `catalog_payload_size`, `remote_admin` | 1 + 3 + 35 passed |
| Mutants | `python3 docs/specs/ax-intelligence/mutants.py` | 123 / 123 killed |
| **Total** | | **296 tests passed, 0 failed** |

Crate suite by file: actions 7, assemble 4, budget 16, capabilities 5, context 9, core 29, credentials 11, dispatch 9, engine 17, evaluation 4, jobs 14, learning 3, memory 3, policy 17, providers 12, replay 7, router 6, runner 4, shared 2, specs 5, storage 18, transport 6.

Outside the gauntlet, run once in this session after the last change to the admin:

| Check | Result |
|---|---|
| Admin unit tests (`npm test` in `crates/ax-admin/web-ui`) | 377 passed, 0 failed |
| Admin type-check (`tsc` and `tsc -p tsconfig.tools.json`) | clean |
| Preflight tests of `ax-mcp` with the feature compiled in (`--lib preflight`) | 18 passed |

## Measurements

| What | Result | Source |
|---|---|---|
| Preflight, feature compiled in and off, against a build without it | median 647.0 ms against 646.3 ms (+0.1 %), 60 alternating runs each, debug | [BASELINE.md](BASELINE.md) |
| Memory retrieval (unchanged code) | recall@5 0.526, nDCG@10 0.632; same as the recorded baseline | [BASELINE.md](BASELINE.md) |
| Debug binary size | +4.0 % with the feature | [BASELINE.md](BASELINE.md) |
| Context plan, built-in dataset | 37.4 % (holdout) and 41.0 % (development) fewer tokens than delivering every block; completeness 1.0; every mandatory block kept | `evaluate`, `benchmark` actions |
| Replay, 200 generated sessions at three budgets | every identifier, revision, hash, mandatory rule text and must-keep entry preserved exactly | `tests/replay.rs` |
| Budget, 50 concurrent requests with room for 10 | exactly 10 reserved, in each of 100 rounds | `tests/budget.rs` |

The context dataset has 12 scenarios written by the same agent that wrote the capability. It shows that the measurement works; it is not independent evidence of quality, and the dataset says so in its output. The comparison against delivering every block reports "no measured difference" in ranking on both parts, because 6 examples per part are too few for the interval to exclude zero.

## Scenario mapping

| Scenarios | Evidence |
|---|---|
| A1 | `gauntlet.sh` A1 step; `intelligence_cli.rs` without the feature; `remote_admin.rs` and `new_tools_smoke.rs` without the feature |
| A2 | `core.rs` a2_*; `dispatch.rs` a2_*; `intelligence_cli.rs` a2_*; `runner.rs` a2_* |
| A3 | `intelligence_hook::tests::a3_while_off_nothing_changes`; preflight tests with the feature; the latency run (same fields, no `intelligence` field) |
| A4, A5, A6 | `core.rs`, `engine.rs`, `policy.rs`, `assemble.rs` |
| B1 to B5 | `core.rs`, `engine.rs` |
| C1 to C7 | `providers.rs`, `transport.rs` |
| D1 to D8 | `credentials.rs`, `core.rs` (D4), `intelligence_cli.rs` (D2, D4), `canary-scan.sh` (D5), `actions.rs` (D6) |
| E1 to E14 | `policy.rs`, `engine.rs`, `storage.rs` (E13 cache), `memory.rs` (E12), `remote_intelligence.rs` (E2 over REST) |
| F1 to F7 | `router.rs`, `engine.rs`, `context.rs` (F2) |
| G1 to G10 | `budget.rs`, `engine.rs` (G8), `dispatch.rs` (G9, G10) |
| H1 to H6 | `storage.rs`, `engine.rs` (H6 audit) |
| I1, I2 | `context.rs`, `intelligence_hook` tests |
| I3 | not met: see "Not done" |
| I4 | `memory.rs` |
| I5 | `specs.rs`, `actions.rs` |
| I6 | `replay.rs` |
| I7, I8, I9 | `capabilities.rs` |
| I10 | `jobs.rs`, `runner.rs` |
| I11 | `learning.rs` |
| I12 | `shared.rs` |
| J1 to J4 | `evaluation.rs`, `actions.rs`, the J1 grep gate |
| K1 | `intelligence_cli.rs`, `dispatch.rs`, `actions.rs` |
| K2 | `catalog_payload_size.rs`, `new_tools_smoke.rs`, `remote_admin.rs` |
| K3 | `remote_intelligence.rs` |
| K4 | `pages.test.ts`, `intelligenceModel.test.ts`; not rendered: see "Not done" |
| K5 | `shared.rs` (replica quota), `runner.rs` (no jobs on a Replica), `jobs.rs` |
| L | audit rows in `engine.rs`; no telemetry field was added (no file of `ax-telemetry` changed) |

## Must-not clauses

| Clause | Evidence |
|---|---|
| No change while off | A3 row above |
| No old ax written, no dependency on it | the old-ax gate; `cargo tree` |
| A credential only in the OS credential store | `credentials.rs`; canary scan; config refuses literal keys |
| No existing table altered; replication whitelists unchanged | `storage.rs` `h2_every_version_drops_exactly_the_tables_it_creates`; the old-ax gate covers both whitelist files |
| No model suggestion applied without a person | `memory.rs`, `learning.rs`, `proposals` tests; no code path applies a proposal |
| Nothing sent to telemetry | `ax-telemetry` unchanged |
| No per-version docs page | the guide describes current behaviour only |
| No existing test weakened | two existing test files were extended with the new tool's name (`remote_admin.rs` admin list, `pages.test.ts` tool list); no assertion was removed or loosened |

## Found and fixed while building

| What | How it was found | Fix |
|---|---|---|
| Two first uses of a new installation at the same moment could fail with "database is locked" | A REST test failed once in four runs | `storage::migrate` applies each version in an immediate transaction and skips a version another process applied; `storage::open_user` retries while the new file is locked. Test: 40 rounds of 8 concurrent openers, which fails against either fix removed |
| An unknown job waited in the queue far in the future | Review of the runner | Such a job now fails at once (`jobs::give_up`) |
| The preflight answer of a remote server gained a field | An existing remote test fixes that answer exactly | The field was removed; the admin learns about the feature from the tool list instead |
| The canary scan could not find its binary | It failed on the first full run | Path made absolute before changing directory |
| Four test gaps | Surviving mutants | A test for each |

## Not done

- **No real provider was called.** The six adapters are checked against the request and response shapes in the providers' documentation (`PROVIDERS.md`), through a recording transport and a local listener. A run with a real key needs the owner's key reference and a spending cap.
- **The model-assisted paths are not reachable from a command.** `context::plan_assisted` and the engine are tested with mock providers. The `context_analyse` action and the preflight hook use the deterministic plan.
- **I3, neural reranking:** not built. No reranker sits behind `ax_neural::recovery::select_context`, and no benchmark arm compares one. Production ranking defaults are untouched.
- **The admin section was opened only by hand.** On 2026-11-30 the installed ax-admin, connected to the installed headless ax, showed all 17 Intelligence pages with live data and no error message. Nothing was changed through them. There is no Playwright story and no contrast measurement.
- **Jobs that need data from other crates** (memory quality, spec drift, cost report) are not run by the runner; such a job fails with that reason.
- **Agent definitions and export, Bedrock, Vertex AI, streaming, replicated intelligence data, daylight-saving-aware schedules:** deferred, with reasons in SPEC.md.
- **Release-slim size** is measured with the release build for the owner's test.

## Review

The owner's review is the test of the rebuilt headless ax and ax-admin. No independent verifier was run.
