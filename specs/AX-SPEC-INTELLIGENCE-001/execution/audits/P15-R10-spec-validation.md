# P15-R10 independent specification validation

- **Validator:** an independent read-only spec-validator agent (L5 under OD-03).
- **Head:** `2ecc9350`, rounds P15-R01 to R09.
- **Build:** nothing was compiled or run (OD-33). The validator used read, grep and glob only, with no shell.
- **Saved by:** the orchestrator, from the validator's report.

**Verdict: PASS, on reading only.** P15 stays "implemented, audited, not built". It becomes VERIFIED only on the evidence of the combined OD-33 build, with P15.D DEFERRED.

| | P0 | P1 | P2 | P3 | P4 | P5 |
|---|---|---|---|---|---|---|
| VERIFIED | 0 | 0 | 0 | 3 | 2 | 1 |
| SUSPECTED | – | – | – | 0 | 1 | – |

## Coverage limits

Items not read are **unverified**, not cleared.

**Read** (in full or the relevant part):
- `SPEC.md`: P15 (446–459), §7 (680–694) and §9. §0.1 and §1.5–§1.8 were read only partly.
- OD-03, OD-26, OD-33, OD-34 and OD-38; `plans/P15-plan.md`.
- Round records R03, R04 and R09 in full; R01 and R05–R08 by grep.
- `gates.rs` (1–1250), `gates-v1.json`, `scripts/release-gates.sh` and `benchmarks/intelligence/README.md`.
- `cases-heldout-v1.adjudication.md`.
- `arms.rs` (1–170), `report/mod.rs` (715–945) and `crates/ax-bench/Cargo.toml`.
- The `ax-bench` entry in `Cargo.lock`, the root `Cargo.toml`, and `state.json` `P15.dataset_freeze`.

**Unverified:**
- **Module bodies:** `load.rs`, `retrieval.rs`, `transport.rs`, `fallback.rs`, `overhead.rs`, `answer.rs`, `leakage.rs`, `resources.rs` and `main.rs`. Only signatures, doc headers and test names were checked.
- **The rest of `report/*`, and the tests in `gates.rs`.**
- **The fixture:** `FORMAT.md`, `MANIFEST.json` and the fixture content.
- **Case files:** the held-out labels, rationale, verify and adjudication JSON were not read, as instructed. Neither was `cases-dev-v1.json`.
- **Hash recomputation.** The hashes in `state.json` and in the adjudication file do agree with each other.
- **The scope guards** were checked by grep only; nothing was diffed.
- **Build results:** compilation, clippy and every test result.

## Steps

| Step | Verdict | Evidence |
|---|---|---|
| P15.A datasets | PARTIAL | The independence procedure is as OD-38 approved: A wrote the fixture, B the cases, two C agents relabelled blind, and a fourth agent adjudicated with the orchestrator recording it (`P15-R03.json:1-12`, `adjudication.md:1-14`). Frozen in R04 before any run (`state.json` `frozen_before_any_run: true`). The fresh, historical, multi-document and denied-access categories exist. Previously-seen sets are kept apart (`README.md:36-40`). Gaps: SV-F01, SV-F02, SV-F03 |
| P15.B lexical/semantic | PASS (reading) | Pre-registered arms (`arms.rs:162-`, `README.md:50-67`). Configuration, environment and hashes in the report (`report/mod.rs:247`, `1300-1357`) |
| P15.C structural/graph | PASS (reading) | `structural`, `hybrid+files` and `code-graph` (the last limited to dependency and architecture cases) (`arms.rs:98-134`). Caveat: dev cases have empty `files` |
| P15.D learned memory | DEFERRED (OD-26) | `learned_not_measured()` (`retrieval.rs:216-219`, test `:856-869`). Reported as DEFERRED (`report/mod.rs:728-735`). No learned arm (`arms.rs:143-144`) |
| P15.E hybrid, transports, overhead, fallback | PASS (reading), caveat SV-F05 | Four transports (`transport.rs:58-79`, `867-876`). REST forbidden (`:1183`). Interleaved A/B, 20 pairs × 5 repetitions (`overhead.rs:541`). Fallback under failure and hang (`fallback.rs:403`) |
| P15.F metrics | PARTIAL | Recall@k, MRR, coverage, abstention, freshness, latency, RSS, CPU, sizes, tokens (proxy), fallback and leakage are covered. The executive metrics are NOT_MEASURED with a reason (`answer.rs:37-53`, `197-206`). Gap: SV-F04 |
| P15.G gates | PASS (reading) | G1–G4 and G6 are blocking and G5 is WATCH (`gates-v1.json`). `validate` rejects a changed kind (`gates.rs:181-202`). Fail-closed (`:275-304`, `372-382`, `784-786`). Independent of Pink Gate (`deny_unknown_fields`; tests at `:1307-1337`, `1479-1481`, `1764-1796`). G6 calls the real APIs (`:1071-1136`, `1177-1240`). Manual script with the OD-34 guard (`release-gates.sh:81-102`). All 20 test targets exist. Model approval is NOT_APPLICABLE |
| P15.H report | PASS (reading) | Environment, configuration, hashes, CIs, strongest baseline, the inconclusive rule, previously-seen sets, "not measured", bottlenecks without fixes, caveats (`report/mod.rs:727-945`). Remediation goes to a separate phase (plan decision 10) |

## Acceptance criteria

| Criterion | Verdict | Evidence |
|---|---|---|
| AC01 reproducible measurements | PASS by reading, not run | `arms.rs:28`, `162`; `README.md:79-83`, `128-142` |
| AC02 strongest non-MeMo baseline | PASS by reading | Per-category max MRR, ties broken by pre-registered order, and a paired bootstrap lead. Indicative on dev (`report/mod.rs:792-800`) |
| AC03 uncertainty | PASS by reading | Bootstrap CI with a seed; latency spread; `ci_including_zero_is_inconclusive` |
| AC04 benefit and cost | PARTIAL, as planned | Baseline cost is covered. The learned benefit is DEFERRED and total operating cost is NOT_MEASURED. Gap: SV-F04 |
| AC05 security and functional gates | PASS by reading; the outcome is known only at the build | `gates.rs:275-298`, `881-954` |
| AC06 deferred findings retained | PASS | `P15-plan.md:84-94`; `report/mod.rs:727-945`; `P15-R03.json:91-135` |
| AC07 no misleading metrics or activation | PASS by reading | `answer.rs:171-206`; abstention threshold 0.08 (`arms.rs:18-28`); G6 (`gates.rs:1099-1136`) |

## Specific checks

| Check | Result |
|---|---|
| Every §7 category is covered, a proxy, or NOT_MEASURED | PARTIAL. `offline`, `failure_recovery` and `interface_switching` have 0 cases, and `instruction_discovery` has 2. The report gives a generic reason (SV-F06) |
| Every §7 metric is covered, a proxy, or NOT_MEASURED | PARTIAL (SV-F04) |
| Independently verified, in the OD-38 sense | MET, with the same-model caveat. Quality caveat: SV-F03 |
| Frozen before any run | MET |
| No threshold changed after results | MET. There are no results. The G5 arm change is recorded before any run (`README.md:94`, `P15-R09.json:57`) |
| Gates blocking and WATCH as decided, fail-closed, no Pink Gate | MET |
| P15.D and model approval DEFERRED | MET |
| Remediation in a separate phase | MET |
| ax-web, ax-desktop-client and workflows untouched | MET by grep. The orchestrator's `git diff --stat` follows below |

## Deviations from the plan

1. The held-out n per category is below 30 for:
   - contradiction (26), fresh_code (27), deleted_knowledge (19) and malicious_instruction (29);
   - instruction_discovery (2);
   - three side categories (0).

   The shortfalls are disclosed but not approved.
2. `crates/ax-bench/tests/dataset_integrity.rs` does not exist.
3. A fourth agent adjudicated, with the orchestrator recording it. This is consistent with OD-38.

## Findings

| id | sev | status | statement | fix |
|---|---|---|---|---|
| SV-F01 | P3 | VERIFIED | The held-out per-category minimum is not met, and the "at least 30" wording in the plan and `README.md:16` was not amended. The report names the small categories only through a generic caveat | Amend the README with a documented note, and name the shortfalls in the report caveats, or have the owner accept them. Do not edit the frozen files |
| SV-F02 | P3 | VERIFIED | The planned `dataset_integrity.rs` test is missing. The R03 and R04 checks were one-off Python scripts | Add the test in P15-C01, or record the substitution |
| SV-F03 | P3 | VERIFIED | The freeze is recorded but not enforced. `main.rs:288` checks only the fixture manifest; the case-file hash is reported (`main.rs:318-325`) but never compared with `state.json`. The hash of `gates-v1` is not frozen. 380 cases rest on B's labels, with low exact agreement in some categories | Refuse a case-file hash mismatch, or print the frozen hashes next to the computed ones. Put the per-category label agreement in the report |
| SV-F04 | P3 | VERIFIED | Several §7 metrics are neither measured nor listed: GPU, loading and training time, dataset and artefact sizes, cache tokens, total operating cost and the seeding-failure rate | Add them to `not_measured_items`, each with its reason |
| SV-F05 | P4 | SUSPECTED | The learned-memory A/B probably compares identical paths, because the router strips `learned` | Label it "disabled-path identity check, no model, expected delta 0" |
| SV-F06 | P4 | VERIFIED | The reason given for empty categories is generic (`report/mod.rs:801-809`) | Give the real reason per category and the gate that covers it (G3 offline, G1 interface switching, R06 fallback) |
| SV-F07 | P5 | VERIFIED | `release-gates.sh` has no `--cases` flag; only `AX_GATES_CASES` sets it. This affects only a WATCH input | Document it in the measurement step, with `AX_BENCH_HELDOUT=1` |

## Scope check by the orchestrator (git)

`git diff --stat 8598ec6d 2ecc9350 -- . ':!crates/ax-bench' ':!benchmarks/intelligence' ':!specs' ':!scripts/release-gates.sh'` lists only `Cargo.toml` and `Cargo.lock`. The output is recorded at integration.
