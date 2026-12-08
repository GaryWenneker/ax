# P15 plan: Benchmarking, optimisation and release gates (baseline; learned-memory parts deferred)

**Status: DRAFT.** It waits for the owner's answers to the four questions below. The phase is implemented and audited by reading only (OD-33). Its status stays "implemented, audited, not built" until the combined P13–P15 boundary build.

- **Input:** `c257dd7b`, 2026-12-08. P13 and P14 are IMPLEMENTED_AUDITED_NOT_BUILT; P15 is NOT_STARTED.
- **Drafted by:** an independent read-only planning agent. Saved by the orchestrator.

**Spec, rev 1.1:**
- P15.A–H and the P15 acceptance criteria.
- §7: benchmark categories and metrics. The release targets in §7 are proposed; they are not approved Pink Gate thresholds.
- §0.1: Slim stays lightweight, no model is downloaded, and nothing counts as a success without evidence.
- §1.5 and §1.6: remediation happens in its own phase, and Pink Gate stays PAUSED.
- §1.8: no paid external calls without permission.
- §9: missing evidence is never shown as a pass.

**Owner decisions:**
- **OD-26:**
  - P15.D is DEFERRED.
  - Model approval is checked only as an invariant: no model can be approved or activated.
  - The full hybrid is the non-learned hybrid only.
  - Nothing is downloaded or trained.
- **OD-33:** no build or run during the rounds.
- **OD-34:** the disk guard applies to every build, including every measurement build.
- **OD-03:** same-model audits count as independent. Same-model dataset labelling carries the same caveat.

## Scope under OD-26

| Step | In this phase | Deferred / not measurable |
|---|---|---|
| P15.A datasets | A versioned synthetic fixture (two projects, a small code repository, memories with history and supersession, spec revisions, purge and revoke events). Dev and held-out case sets. A blind second labelling with adjudication. Frozen by hash before any run. The existing repository sets are reported separately as "previously seen" | Public LongMemEval/LoCoMo, unless the owner supplies local files (no downloads, OD-26) |
| P15.B lexical/semantic | Arms run through `ax_memory::provider`: `LexicalProvider` (FTS5 bm25), `SemanticProvider` (hash-v1 cosine), `HybridProvider` (today's `recall_scoped`). `ax_memory::bench::bm25_rank` serves as an outside reference | ONNX/neural embeddings: `rejected_for_production` (`docs/specs/ax-neural/PRODUCTION-DECISION.md`) |
| P15.C structural / graph-assisted | `StructuralProvider`; hybrid with `files`; code-graph queries on the indexed fixture repository through `ax_core::Ax`; the graph-discovery walker through its existing ignored test | none |
| P15.D learned memory | `SystemResult::learned_not_measured()` with reason OD-26 | All of it |
| P15.E full hybrid, parity, overhead, fallback | Non-learned hybrid with routing on and off. One read set over local MCP, remote MCP and REST, and the CLI. Disabled-feature overhead A/B. Fallback under injected provider failures and timeouts. REST forbidden (OD-31) | Learned hybrid (P10) |
| P15.F metrics | Recall@1/3/5/10, MRR, nDCG, evidence coverage, freshness, abstention P/R, P50/P95 latency, RSS, CPU seconds, binary size, store sizes, context bytes and tokens delivered, fallback frequency, leakage count. External spend is $0 | Executive-model metrics (factual correctness, unsupported claims, contradictions, executive tokens, total operating cost): NOT_MEASURED, with proxies labelled as proxies |
| P15.G gates | A data-driven gate file and evaluator, a manual runner script, gates G1–G6, no reference to Pink Gate | Model approval itself: NOT_APPLICABLE (P09) |
| P15.H report | A JSON + Markdown generator covering: environment, configuration and dataset hashes; uncertainty; the strongest baseline; the NOT_MEASURED and DEFERRED items; ranked bottlenecks; the inconclusive flag. Remediation goes to a separate corrective phase | none |

**No changes to:**
- `crates/ax-web` or `crates/ax-desktop-client`;
- `.github/workflows`;
- any existing crate.

**One new dev-only crate,** `crates/ax-bench`:
- `publish = false`, and not a dependency of `ax-cli`;
- its data lives under `benchmarks/intelligence/`;
- one script, `scripts/release-gates.sh`;
- adding the workspace member adds only a path entry to `Cargo.lock`.

**Observation (no action):** `AGENTS.md:43` says every workflow is manual-only. Several are not, and these are the owner's recorded exceptions (`.github/PIPELINES.md:3`). P15 adds no trigger.

## Facts this plan rests on

- **Existing benchmark tooling:**
  - `scripts/memory-bench.sh` writes `benchmarks/memory/results/<sha>.json`. The P01 reference is `benchmarks/memory/results/db04d5bb….json`.
  - `crates/ax-memory/src/bench.rs` provides `recall_at`, `ndcg_at`, `bm25_rank`, `QUESTION_FAMILIES` and `remember_stable`.
  - `crates/ax-memory/tests/brain_scale.rs` holds the P95 budgets (preflight 30 ms, recall 80 ms). They are ignored tests and need `--release`.
  - `ax_neural::rss::process_rss_bytes()`.
  - The frozen protocols in `benchmarks/memory/*.json`.
- **P08 evaluation contract** (`crates/ax-training/src/evaluation/`):
  - metrics, a deterministic bootstrap CI, and `summarise_latency`;
  - `SystemResult::not_measured` and `learned_not_measured`;
  - `EvaluationReport`;
  - `FeasibilityRecord`.

  P15 reuses these and does not add a third metrics implementation.
- **Provider layer:** `ax_memory::provider` exposes `ProviderExecutor`, `Router` and `route_recall`. `crates/ax-mcp/tests/parity_matrix.rs` already injects failing and hanging providers.
- **Transports in process:** `crates/ax-mcp/tests/rest_tools.rs` (remote router via `tower::ServiceExt`), `tools/ax_agent_e2e.py` and `crates/ax-smoke-tests/tests/smoke.rs`.
- **Existing tests the gates reuse:**
  - contract and seeding suites in ax-mcp, ax-cli and ax-policy;
  - the P14 security suites.
- **Registry:**
  - `ax_learned_memory` `benchmark` is deferred to P15 with reason `FEASIBILITY_NOT_MEASURED` (`crates/ax-capability/src/deferred.rs:117–122`).
  - The admin `benchmarks` section is deferred (`:309–314`).
  - Both stay deferred, because they are the learned benchmark.
- **`ax_ship`** is the customer project's quality gate, not AX's own release gate.
- **P01 baselines** (`evidence/P01-baseline-db04d5b/`):
  - preflight p95 4.72 ms and recall p95 3.88 ms at 100k rows;
  - slim binary 47.3 MB.
- **Container:** 4 CPU, 15 GB RAM, no GPU, about 57 GB free.

## Findings in the existing code and data

| ID | Sev | Status | Finding | Round |
|---|---|---|---|---|
| P15-F01 | P2 | VERIFIED | `benchmarks/memory/coding.json` has 19 questions, was tuned against (P01-F502), and is not held out | dev-only; R02–R04 |
| P15-F02 | P3 | VERIFIED | `graph-discovery-independent.json` already drove a promotion decision, so it counts as "previously seen" | R09 |
| P15-F03 | P2 | VERIFIED | No strongest non-MeMo hybrid baseline has been identified yet | decision 4; R05, R09 |
| P15-F04 | P3 | VERIFIED | The P08 retrieval baseline abstains at score threshold 0 | decision 6 |
| P15-F05 | P3 | VERIFIED | There is no pre-spec binary. "5% vs before" can only use the P01 figures, unless the P01 commit is rebuilt | Q1 |
| P15-F06 | P4 | VERIFIED | Two metric implementations exist; P15 uses ax-training's | none |
| P15-F07 | P4 | VERIFIED | P01's `cargo test -p ax-neural -- --ignored` exited 101. P15 runs only `independent_graph_discovery` | R08 |
| P15-F08 | P4 | VERIFIED | The brain_scale budgets are looser than §7's 5%. They stay a sanity gate | R08 |
| P15-F09 | P4 | VERIFIED | The workflow statement in `AGENTS.md:43` does not match the actual triggers | none |

## Decisions

1. **The `crates/ax-bench` crate.** One new dev-only crate (`publish = false`) with a library and a `[[bin]] ax-bench` (`run`, `gates`, `report`).
   - It uses workspace crates, plus only external crates already in `Cargo.lock`.
   - It is not a dependency of `ax-cli`, so Slim and the default binary are unchanged.
2. **No new agent-facing capability.**
   - `benchmark` and the `benchmarks` section stay deferred.
   - No change to MCP, CLI, REST, `PARITY.md` or `tools/list`.
3. **Datasets (P15.A).**
   - **Fixture v1** in `benchmarks/intelligence/fixture-v1/`:
     - project `alpha`: a Rust repository with a known call graph, a rename, a deleted file and a cross-file chain; memories with metadata and supersession; specs and plans with superseded revisions; sessions; an event timeline;
     - project `beta`: facts only beta may read, owner-only and instruction-like memories, and a `foreign`-sourced memory;
     - synthetic, under 1 MB, with no confidential data.
   - **Cases:**
     - `cases-dev-v1.json`: about 60 cases;
     - `cases-heldout-v1.json`: at least 300 cases, at least 30 per main category;
     - every §7 category that can be reproduced without an executive model.
   - **Independence:**
     - agent A writes the fixture, agent B writes the cases, and agent C relabels blind;
     - the orchestrator records agreement per category and adjudication in `cases-heldout-v1.adjudication.md`, and drops cases still disputed;
     - implementers of R05–R09 see only the dev split;
     - `MANIFEST.json` holds a blake3 per file, and its hash goes into `state.json` before any run;
     - the report states that the data is synthetic and labelled by one model family.
   - **Previously-seen sets** are reported separately and never pooled. The held-out v1 set is spent once results are seen.
4. **Pre-registered arms** (`PREREGISTERED_ARMS`, fixed in R01): `lexical`, `semantic`, `hybrid`, `hybrid+files`, `structural`, `routed`, `bm25-ref`, plus `code-graph` for dependency and architecture cases. The strongest baseline per category is the best pre-registered arm on held-out MRR.
5. **Overhead and fallback.**
   - Interleaved A/B within one run, same binary and seed:
     - learned memory off vs on with no model;
     - routing off vs on.
   - At 100k rows and on the fixture.
   - The comparison with before the spec uses the P01 figures (Q1).
   - Fallback is measured under injected errors, hangs and an open breaker. REST forbidden is measured as 403 `prohibited`.
6. **Honest answer-level metrics.**
   - These are computed on what AX delivers: evidence coverage, freshness, abstention against a threshold pre-registered in R01 (not 0), leakage, and context bytes and tokens.
   - Executive-model metrics are emitted as NOT_MEASURED with a reason, never imputed.
   - Coverage is always shown next to accuracy and abstention.
7. **Uncertainty.**
   - Bootstrap 95% CIs (seed recorded).
   - Latency: 5 repetitions with P50/P95 and their spread.
   - A CI that includes 0 is reported as `inconclusive`; nothing is promoted or claimed on it.
8. **Gates (P15.G).**
   - **Files:**
     - `benchmarks/intelligence/gates-v1.json`, written before any run (Q3);
     - `ax_bench::gates`, a pure evaluator;
     - `scripts/release-gates.sh`, with the OD-34 guard.
   - **Verdicts:** PASS, FAIL, WATCH, NOT_MEASURED, NOT_APPLICABLE. A blocking gate with missing input is NOT_MEASURED, and that blocks (fail closed).
   - **G1 contract:** the parity, registry, REST and exit-code tests; transport mismatches = 0; no deferred operation callable.
   - **G2 seeding:** the instruction and seeding tests; every seeded invocation resolves.
   - **G3 security:** the P14 suites; leakage = 0; revoked and purged retrievals = 0.
   - **G4 functional non-regression:** the combined build's test result; the per-question `coding.json` check against the P01 results; the brain_scale budgets.
   - **G5 performance:** disabled-mode P95 deltas (Q3).
   - **G6 model-approval invariant:**
     - activate and rollback are deferred;
     - feasibility is absent or `not_measured`;
     - every adapter is `draft`;
     - `learned` is never routed.
   - **Independent of Pink Gate:** the schema has no Pink Gate field, the evaluator never reads `state.json`, and a unit test asserts both.
9. **Report (P15.H).**
   - `report.json` (`EvaluationReport`-compatible) and `REPORT.md` cover:
     - environment, configuration and dataset hashes;
     - per-arm, per-category tables with n and CI;
     - the strongest baseline;
     - the previously-seen sets;
     - overhead, fallback, resources and cost;
     - the gates;
     - "Not measured and why";
     - the reproduction commands;
     - the ranked bottlenecks, each with a proposed corrective item and no fix.
   - Results are stored in `evidence/P15-baseline-<sha>/` and `benchmarks/intelligence/results/<sha>.json`.
10. **Remediation.**
    - A blocking FAIL at the build opens P15-C01.
    - Measured bottlenecks go to a separately numbered corrective phase, with its budget recorded before delegation.
    - No threshold is changed to turn a FAIL into a PASS.

## Owner questions

1. **When does measurement run, and what is the regression reference?**
   - **A (recommended):** as the last step of the combined build, under the same OD-33 yes, at the recheck SHA and with its own disk guard.
     - Release builds of ax-bench and Slim.
     - Disabled-mode regression is judged by within-run A/B; the P01 comparison is indicative only.
     - Costs about 15 GB of extra disk and 45–60 minutes.
   - **B:** A, plus a rebuild of P01 `db04d5b` for an interleaved brain_scale A/B. About 10 GB and 30 minutes more.
   - **C:** a separate owner yes after the combined build.
   - **D:** no measurement in P15; AC01–AC04 cannot pass.
2. **Dataset approach?**
   - **A (recommended):** a synthetic fixture, a separate agent for the held-out cases, a blind relabel by a third agent with recorded adjudication, frozen by hash.
   - **B:** A without the blind relabel.
   - **C:** A, plus LongMemEval-S/LoCoMo from local files the owner supplies.
3. **Gate thresholds?**
   - **A (recommended):**
     - G1–G4 and G6 are blocking and binary.
     - The numeric §7 targets are WATCH (report-only), fixed in `gates-v1.json` before the run.
     - The "≥5 pp" target is NOT_APPLICABLE.
     - Making a numeric gate blocking later needs the owner's approval.
   - **B:** the §7 numbers blocking now. The risk is blocking on container noise.
   - **C:** everything report-only. That fails P15.G.
4. **Where are the gates enforced?**
   - **A (recommended):** `scripts/release-gates.sh` with `ax-bench gates`, run manually. Wiring it into `release.yml` is P16.D, with the owner's yes. No workflow is touched now.
   - **B:** under `ax_ship ci`. Not recommended: that is the customer's gate.
   - **C:** a new manual-only job in `ci.yml` now.

## Rounds

| Round | Steps | Files | Content |
|---|---|---|---|
| R01 | contracts | new `crates/ax-bench/{Cargo.toml,src/lib.rs,src/main.rs}` and module stubs (`schema, load, arms, retrieval, transport, overhead, fallback, answer, leakage, resources, gates, report/{mod,json,markdown}, env`); root `Cargo.toml`; `Cargo.lock`; `benchmarks/intelligence/README.md` | Case and fixture schema; `PREREGISTERED_ARMS` and the abstention threshold; the gate schema; the held-out split guard (`--split heldout` plus `AX_BENCH_HELDOUT=1`) |
| R02 | A data | `benchmarks/intelligence/fixture-v1/**` | Agent A: the fixture |
| R03 | A data | `cases-dev-v1.json`, `cases-heldout-v1.json` | Agent B: the cases and labels |
| R04 | A verify | `cases-heldout-v1.verify.json`, `.adjudication.md`, `MANIFEST.json` | Agent C relabels blind; the orchestrator adjudicates and freezes |
| R05 | B, C | `load.rs`, `arms.rs`, `retrieval.rs` | Materialise, timeline, arms, code graph, scoring |
| R06 | E | `transport.rs`, `overhead.rs`, `fallback.rs` | Transports, A/B, provider doubles, REST forbidden |
| R07 | F | `answer.rs`, `leakage.rs`, `resources.rs`, `env.rs` | Answer metrics, leakage, resources, environment, NOT_MEASURED entries |
| R08 | G | `gates.rs`, `gates-v1.json`, `scripts/release-gates.sh` | Gates G1–G6 |
| R09 | H, docs | `report/**`, README | Report, strongest baseline, inconclusive rule, bottlenecks |
| R10 | audit | — | Performance, spec (L5/OD-03), regression and security, read-only |

**Waves:**
1. R01.
2. R02, in parallel with R05, R06 and R07 (dev split only).
3. R03.
4. R04 and R08.
5. R09.
6. R10.

**Rules for every round:**
- No cargo, npm or bench run (OD-33).
- No change to any existing crate: a missing public item becomes a finding for P15-C01.
- No change to `crates/ax-web`, `crates/ax-desktop-client`, workflows, `SPEC.md`, `SPEC-AMENDMENTS.md` or the approved `docs/specs/`.

## Tests per round

| Round | Tests |
|---|---|
| R01 | `heldout_refused_without_flag_and_env`, `case_schema_round_trips`, `every_section7_category_is_a_known_category`, `preregistered_arms_are_fixed_and_non_learned`, `gate_schema_has_no_pink_gate_field` |
| R02–R04 | `tests/dataset_integrity.rs`: manifest hashes, citations, disjoint splits, minimum n, adjudication coverage |
| R05 | `materialise_dev_fixture_is_deterministic`, `event_timeline_applies_purge_and_revoke`, `each_arm_scores_the_dev_split`, `learned_arm_is_not_measured_with_od26_reason` |
| R06 | `transport_answers_normalise_equal_on_dev_reads`, `rest_forbidden_is_403_prohibited_and_discovery_agrees`, `failing_and_hanging_provider_fall_back`, `ab_runs_are_interleaved` |
| R07 | `coverage_and_abstention_reported_together`, `stale_before_current_counts_as_freshness_failure`, `beta_principal_sees_no_alpha_text_on_any_arm`, `executive_metrics_are_not_measured_never_zero` |
| R08 | `missing_input_is_not_measured_and_blocks`, `watch_never_blocks`, `coding_regression_is_per_question`, `g6_fails_on_a_non_draft_adapter_or_positive_feasibility`, `verdict_ignores_state_json` |
| R09 | `report_lists_every_not_measured_item_with_reason`, `ci_including_zero_is_inconclusive`, `strongest_baseline_is_per_category_max_of_preregistered_arms`, `report_records_env_config_and_hashes`, `previously_seen_sets_never_pooled` |

## Acceptance mapping

| ID | Plan |
|---|---|
| AC01 reproducible measurements | Decisions 3, 7, 9; R01, R04, R05, R07, R09; the measurement step |
| AC02 strongest non-MeMo baseline | Decision 4; R05, R09 |
| AC03 uncertainty | Decision 7; R09 |
| AC04 benefit and operating cost | Baseline operating cost (R07). Learned benefit is DEFERRED (OD-26) |
| AC05 security and functional gates | Decision 8; R08; measured at the combined build |
| AC06 deferred findings retained | P15-F01–F09; the "Not measured" section; R09 |
| AC07 no misleading metrics or activation | Decisions 6, 7; G6; R07–R09 |

## Risks

1. **Compile errors pile up until the end (OD-33).** R01 fixes the names, R10 checks every call site, and fixes go to P15-C01.
2. **Label bias.** Mitigated by three agents, a blind relabel, a grep audit, and a caveat in the report.
3. **Synthetic realism.** Previously-seen real-repository sets are shown next to the fixture results.
4. **Container noise.** Mitigated by interleaved A/B, repetitions, and WATCH (Q3).
5. **Disk and time.** The OD-34 guard runs inside the script, and output is deleted afterwards.
6. **Small n.** The report says "inconclusive" rather than stretching a claim.
7. **Hot files.** The only shared files are the root `Cargo.toml` and `Cargo.lock`, both in R01.
8. **Gate drift.** A renamed test target turns its gate NOT_MEASURED, which fails closed.
9. **Unbuilt P13 and P14 tests feed G1–G3.** Their failures belong to P13-C and P14-C.

## What the combined OD-33 build adds for P15

- **ax-bench in every check:**
  - fmt;
  - clippy `-D warnings`, plain and with intelligence;
  - its tests, including `dataset_integrity.rs`.
- **The measurement step (per Q1),** with the disk guard before each step:
  1. capture the environment;
  2. `slim/build.sh native`;
  3. `cargo build --release -p ax-bench`;
  4. `ax-bench run` on the held-out and dev splits;
  5. `scripts/memory-bench.sh`;
  6. brain_scale 100k;
  7. `independent_graph_discovery`;
  8. optionally the P01 rebuild;
  9. `scripts/release-gates.sh`, then `ax-bench report`;
  10. delete all output.
- **Outcome:**
  - A blocking FAIL opens P15-C01.
  - P15 becomes VERIFIED only on this evidence, with P15.D DEFERRED.
