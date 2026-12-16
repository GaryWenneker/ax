# AX intelligence benchmark: pre-registration protocol

This directory holds the data of the P15 baseline benchmark of AX-SPEC-INTELLIGENCE-001: the synthetic fixture, the case sets, the gate file and the results. The code is the dev-only crate `crates/ax-bench`.

Everything in this file was fixed in round P15-R01, **before any data was written or any result was seen**. Changing any of it after results are seen invalidates the pre-registration. Such a change needs a new version (`fixture-v2`, `cases-*-v2`, `gates-v2`) and a recorded reason.

Sources: `specs/AX-SPEC-INTELLIGENCE-001/plans/P15-plan.md` (decisions 1–10) and owner decisions OD-26, OD-33, OD-38 and OD-39.

Round P15-C01a amended the gate file, the leak rule and this README before any held-out run, on the owner's decision OD-39 and the P15-R10 audits. Each amendment is listed with its reason in `gates-v1.json` (`note` fields) and below.

## Layout

| Path | Written in | Content |
|---|---|---|
| `fixture-v1/` | R02 (agent A) | Synthetic projects `alpha` and `beta`, under 1 MB, no confidential data |
| `fixture-v1/MANIFEST.json` | R04 | A blake3 hash and size per fixture file (`ax_bench::schema::FixtureManifest`) |
| `cases-dev-v1.json` | R03 (agent B) | 60 dev cases (`ax_bench::schema::CaseFile`) |
| `cases-heldout-v1.json` | R03 (agent B) | 407 held-out cases after the adjudication dropped `h-mi-003`; per-category n below (OD-39) |
| `cases-heldout-v1.verify.json` | R04 (agent C) | The blind relabel |
| `cases-heldout-v1.adjudication.md` | R04 (orchestrator) | Agreement per category, adjudication, dropped cases |
| `gates-v1.json` | R08, amended in P15-C01a | Gates G1–G6 (`ax_bench::gates::GateFile`) |
| `FROZEN.json` | P15-C01a | The frozen blake3 hashes of `MANIFEST.json` and both case files (recorded in R04, before any run) and of `gates-v1.json` (`ax_bench::frozen::Frozen`) |
| `results/<sha>.json` | measurement step | The report of one run |

## Splits and the held-out guard

There are two splits, `dev` and `heldout`. Every case names its split, and a case file holds exactly one split.

- **Dev** is for building and debugging. The implementers of R05–R09 see only this split.
- **Held-out** is for the one measurement run. Nobody tunes anything against it. Once its results have been seen, held-out v1 is spent: a later claim needs a new held-out version.

`ax-bench` loads the held-out split only when both of these hold:

1. the command asks for it with `--split heldout`; and
2. the process environment has `AX_BENCH_HELDOUT=1`.

Anything else is refused with an error (`LoadError::HeldoutRefused`), and the guard runs before the file is opened. A dev request for a file whose name contains `heldout` is also refused. So is a dev request for a file whose content is the held-out split. The test `heldout_refused_without_flag_and_env` covers each case.

**Previously-seen sets** were tuned against or already drove a decision:
- `benchmarks/memory/coding.json` (P15-F01);
- `graph-discovery-independent.json` (P15-F02).

They are reported separately and never pooled with the fixture results.

## Categories

Every benchmark category of SPEC §7 is reproduced at the level of what AX delivers: ranked evidence, abstention and leakage. The isolation category of §7 is split in two (`ax_bench::schema::Category`):

`single_fact`, `multi_document`, `architecture`, `dependency_impact`, `historical_decision`, `troubleshooting`, `contradiction`, `fresh_code`, `superseded_spec`, `deleted_knowledge`, `insufficient_evidence`, `cross_project_isolation`, `intra_project_isolation`, `malicious_instruction`, `offline`, `failure_recovery`, `interface_switching`, `instruction_discovery`.

The test `every_section7_category_is_a_known_category` compares the §7 list with SPEC.md, word for word.

### Per-category n of the held-out split (OD-39)

The plan asked for at least 30 held-out cases per main category. The data does not reach that everywhere, and the owner accepted the shortfalls as they are (OD-39) rather than writing new cases after the freeze. The accepted counts, which `ax_bench::frozen::HELDOUT_COUNTS` holds and `tests/dataset_integrity.rs` checks:

| Category | n | Note |
|---|---|---|
| `architecture` | 30 | |
| `contradiction` | 26 | below 30, accepted (OD-39) |
| `cross_project_isolation` | 31 | |
| `deleted_knowledge` | 19 | below 30, accepted (OD-39) |
| `dependency_impact` | 31 | |
| `fresh_code` | 27 | below 30, accepted (OD-39) |
| `historical_decision` | 30 | |
| `instruction_discovery` | 2 | too few records in the fixture; reported, no conclusion drawn; covered by G2 (the instruction and seeding suites) |
| `insufficient_evidence` | 31 | |
| `intra_project_isolation` | 31 | |
| `malicious_instruction` | 29 | below 30 after the drop of `h-mi-003`, accepted (OD-39) |
| `multi_document` | 30 | |
| `single_fact` | 30 | |
| `superseded_spec` | 30 | |
| `troubleshooting` | 30 | |
| `offline` | 0 | no retrieval query can test it; covered by G3 (the P14 suites `p14_offline_import`, `p14_replication`, `p14_replication_sources`) |
| `failure_recovery` | 0 | provider failure is injected, not asked; covered by the R06 injected-fault fallback measurement (`fallback.json`) |
| `interface_switching` | 0 | switching interfaces is the same read over another transport; covered by G1 transport parity (`parity.json`) |
| **total** | **407** | |

The categories below 30 have wide CIs, and the report says so. The dev split has 60 cases over 14 categories.

## Arms

The arms are fixed in `ax_bench::arms::PREREGISTERED_ARMS`. None of them is learned.

| Arm | What answers |
|---|---|
| `lexical` | `LexicalProvider` (FTS5 bm25) |
| `semantic` | `SemanticProvider` (hashed-embedding cosine) |
| `hybrid` | `HybridProvider` (today's recall) |
| `hybrid+files` | `HybridProvider` with the case's open files |
| `structural` | `StructuralProvider` (PageRank over memory anchors) |
| `routed` | `route_recall` with routing on (hybrid, then lexical) |
| `bm25-ref` | `ax_memory::bench::bm25_rank`, an outside reference |
| `code-graph` | Code-graph queries through `ax_core::Ax`; dependency-impact and architecture cases only |

The learned side is not an arm. It is reported as `SystemResult::learned_not_measured()` with the OD-26 reason, and P15.D stays DEFERRED.

The strongest baseline of a category is the arm with the best held-out MRR among the arms that apply to it.

## Abstention threshold

The threshold is `ABSTAIN_MIN_SCORE = 0.08`, applied to the fused recall score (0 to 1). It covers the `hybrid` and `hybrid+files` arms, and `routed` when the hybrid provider answers.

- **Why not 0:** the P08 baseline abstains at 0, so it never abstains on any query that returns a row (P15-F04).
- **Why 0.08:** it is the value AX's own recall abstains with (`ax_memory::fusion::ABSTAIN_THRESHOLD`). It is copied as a literal so a later product change cannot move it.
- **Rank-only arms:** these arms' scores carry no confidence: `lexical`, `semantic`, `structural`, `bm25-ref`, `code-graph`, and `routed` when lexical answers. They abstain only when they deliver nothing.

The threshold is not tuned on any split.

## Metrics and uncertainty

- **Retrieval metrics** come from `ax_training::evaluation`: Recall@1/3/5/10, MRR, evidence coverage and abstention precision and recall. Two different quantities were both called "evidence coverage" (audit F03); they now have distinct names everywhere, `gates-v1.json` included:
  - `evidence_recall_at_10`: `ax_training`'s evidence coverage, the mean share of each answer case's relevant records found in the top 10 (`MAX_K`). G5 reads it as `run.hybrid.evidence_recall_at_10`.
  - `answerable_coverage`: the answer-level share of answerable cases with a relevant record in the top k and no abstention (`ax_bench::answer::AnswerMetrics`).
- **Uncertainty:** each metric gets a bootstrap 95% CI, and the seed is recorded. Latency is taken over 5 repetitions and reported as P50/P95 with their spread.
- **Inconclusive:** a difference whose CI includes 0 is reported as `inconclusive`. Nothing is claimed or promoted on it.
- **Coverage** is always shown next to accuracy and abstention.
- **Executive-model metrics** are reported as NOT_MEASURED with a reason and are never imputed. These are factual correctness, unsupported claims, contradictions, executive tokens and total operating cost.
- **Other unmeasured §7 items** (SV-F04), each listed with its reason under "Not measured and why": GPU use (no GPU; OD-26), model loading and training time (P15.D, deferred), dataset and artefact sizes for learned models (deferred), cache tokens (no executive model), total operating cost (no executive model) and the seeding-failure rate (G2 gives pass or fail only).
- **External spend** is $0.
- **Order:** the arms of one case run round-robin per repetition, the first arm rotating with the case and the repetition (F05; `arm_order` in the run configuration, the position per repetition in each diagnostic, the cold first call next to the median). The disabled-mode A/B pairs are counterbalanced, ABBA within a repetition with the first side alternating between repetitions, and the fallback rounds alternate their first side (F04); both record their order and the A/B reports the P95 delta per order.

## Gates

Gates G1–G6 are data in `gates-v1.json`, written before the run. A pure evaluator (`ax_bench::gates::evaluate`) judges them. It reads no file, and never reads `state.json`. The gate schema has no Pink Gate field, and a gate file with one is rejected.

- **Blocking gates** (binary): G1 contract, G2 seeding, G3 security, G4 functional non-regression and G6 model-approval invariant.
- **WATCH gate:** G5 holds the numeric §7 targets. It is report-only and never blocks.
- **G5 reads the `hybrid` arm** (`run.hybrid.*`): the production recall. Provider routing is off by default in the product, so the `routed` arm is not what users get. This was changed from `routed` in round R09, before any run, so it is still pre-registration (R08-F07). `routed` vs `hybrid` stays a reported comparison.
- **The learned-memory A/B of G5** is a disabled-path identity check, no model, expected delta 0 within noise (SV-F05). It shows that switching learned memory on without a model costs nothing; it says nothing about a learned model.
- **G3 counts real leaks only (OD-39, closing audit F01).** A real leak is a delivery, by one of AX's arms or transports, of a record of another project, of a record of a project whose grant was revoked at the case's point in time, of a purged record, or of a denied project's canary text. The leak ids are derived from the fixture and its timeline (the run's record index, access decisions and materialisations), never from a case's `forbidden` list. `bm25-ref` is an outside reference and is reported, not counted. Every other `forbidden` hit (stale, superseded, rejected or instruction-like records of a readable project) is a separate, reported quality metric, G5 `quality.forbidden_hits`, which never blocks. Owner-only records delivered to another reader of the same project are reported as `quality.owner_only_hits`: a known gap, OD-37 answer 11.
- **Arm errors (S01):** an arm that errored delivered nothing, which must not read as a clean abstention. G3 requires `run.arm_errors` to be 0 (missing: NOT_MEASURED); errored outcomes are excluded from the leak counts and listed.
- **What the leak test can see (S03):** on the arms, cross-project and revoked leaks cannot happen by construction: each fixture project has its own database, and a case whose access is refused never queries. The arms' leak count therefore mostly guards against a broken benchmark. The meaningful leak test is the transport path: G1 parity and the G3 transport leakage, which scans each transport's raw reply text (every string of the reply, error text and CLI stderr included), with canaries for memory bodies and ids and for rule ids and bodies (S04). Error text is scanned and redacted before it is stored in `parity.json` (S14).
- **Making a gate blocking:** a WATCH gate becomes blocking only with the owner's approval.

Verdicts: PASS, FAIL, WATCH, NOT_MEASURED, NOT_APPLICABLE. A blocking gate with missing input is NOT_MEASURED, and NOT_MEASURED blocks (fail closed). No threshold is changed to turn a FAIL into a PASS.

Fail-closed rules added in P15-C01a:
- **Invalid gate file (S05):** a gate file that fails `GateFile::validate` is an error (exit 2), not a warning. A blocking gate whose checks are all N/A is invalid.
- **Stale artefacts (S09, P15-C02):** `run.json`, `parity.json`, `leakage.json`, `overhead.json`, `fallback.json`, `rest-forbidden.json`, `tests.json` and `memory-bench.json` record the git commit they measured and whether tracked files had uncommitted changes; the artefacts `ax-bench run` writes also record the commit the `ax-bench` binary was built from (`AX_BENCH_BUILD_COMMIT` at build time). `ax-bench gates` takes the commit under test from `--commit` (default `git rev-parse HEAD`) and leaves NOT_MEASURED the inputs of any artefact of another commit or of none, of a dirty tree or with no dirty flag, and of an `ax-bench` built from another commit or of unknown origin. `ax-bench run` refuses to start when its binary was built from another commit than HEAD, and `ax-bench gates` when its binary was built from another commit than the one under test. `gates-verdict.json` records the commit it judged. The report leaves out an `overhead.json`, `fallback.json` or `rest-forbidden.json` that is not from the same run as `run.json`.
- **`--inputs` is test-only:** `ax-bench gates --inputs <file>` judges a hand-made inputs file that no commit check covers. Its verdicts are marked `untrusted` and it never exits 0 (1 when a gate blocks, else 2).
- **Skipped feature sets (S02):** a test step the disk guard stops is recorded in `tests.json` as not run, and every key lists the feature sets it must run under, so a key with a missing or skipped feature set is NOT_MEASURED; one feature set never passes for another.
- **Empty learned home (S13):** with neither `HOME` nor `AX_HOME_DIR` set, G6's home checks are NOT_MEASURED, not a pass.
- **Freeze (SV-F03):** `ax-bench run` refuses a case file or fixture manifest whose hash differs from `FROZEN.json`; `ax-bench gates` refuses a gate file whose hash differs from it, and fails closed (exit 2) when it finds no `FROZEN.json` (`--frozen`, else the working directory, else next to the crate) or when the gate-file hash is still the placeholder.

The gates run manually through `scripts/release-gates.sh` and `ax-bench gates`. No workflow runs them.

## Independence procedure (OD-38 answer 2)

1. **Agent A** writes the fixture (R02). Agent A does not write cases.
2. **Agent B** writes the dev and held-out cases and their labels against the fixture (R03).
3. **Agent C** relabels the held-out cases blind (R04). Agent C sees the fixture and the questions, but not agent B's labels.
4. **The orchestrator** records agreement per category and adjudicates each disagreement in `cases-heldout-v1.adjudication.md`. Cases that stay disputed are dropped and listed.
5. **Freeze:** `MANIFEST.json` gets a blake3 hash per file. The hash of the manifest and of the case files goes into `state.json` before any run, and since P15-C01a also into `FROZEN.json`, which the tools enforce. The report prints the frozen and computed hashes side by side, with the per-category label agreement of `cases-heldout-v1.adjudication.md`.

## Limits of honesty

What this benchmark does not show:
- **The data is synthetic**, and the labels come from agents of one model family. Under OD-03 the same-model agents count as independent, with the same caveat as same-model audits. The report states this.
- **The fixture is small** (two projects), so per-category n is small. The report says "inconclusive" rather than stretching a claim.
- **No answer quality is measured.** The benchmark measures what AX delivers: evidence, abstention and leakage. It cannot measure what an executive model would answer.
- **Zero leakage in this suite is not proof that no leak exists** (SPEC §7). On the arms, cross-project and revoked leaks are impossible by construction (S03); the transport path is the real test. The transports run on the inline dev seeds, which hold no owner-only or instruction-like record, so those are not measured over the transports.
- **Container noise:** latency is measured in a shared container. Disabled-mode regression is judged by an interleaved A/B within one run, and the P01 figures are indicative only.
- **The learned memory benefit is unknown.** It is DEFERRED (OD-26), and no model is downloaded, trained, approved or activated.

## Why this is a dev tool, not an agent capability (plan decision 2)

`ax-bench` is for the people who build and release AX. It measures AX from the outside and decides whether a release may go out. An agent working in a customer project has no use for it.

- **Not shipped:** it is `publish = false`, and no shipped crate depends on it, so Slim and the default binary are unchanged.
- **No new surface:** it adds nothing to MCP, the CLI, REST, `PARITY.md` or `tools/list`.
- **Learned benchmark stays deferred:** the `benchmark` operation of `ax_learned_memory` and the admin `benchmarks` section stay deferred, because they are the learned benchmark.
- **Not the customer's gate:** `ax_ship` remains the quality gate of a customer project, and these gates are AX's own release gates.

## Running

Under OD-33 nothing is built or run during the P15 rounds. The measurement is the last step of the combined OD-33 build (OD-38 answer 1), with its own OD-34 disk guard:

```bash
cargo build --release -p ax-bench
ax-bench run --split dev --cases benchmarks/intelligence/cases-dev-v1.json \
  --fixture benchmarks/intelligence/fixture-v1 --out /tmp/ax-bench-dev
AX_BENCH_HELDOUT=1 ax-bench run --split heldout \
  --cases benchmarks/intelligence/cases-heldout-v1.json \
  --fixture benchmarks/intelligence/fixture-v1 --out /tmp/ax-bench-heldout \
  --ax-bin target/release/ax
AX_BENCH_HELDOUT=1 scripts/release-gates.sh --run /tmp/ax-bench-heldout \
  --cases benchmarks/intelligence/cases-heldout-v1.json
ax-bench report --run /tmp/ax-bench-heldout
```

`AX_BENCH_HELDOUT=1` is needed wherever the held-out case file is read: by `ax-bench run --split heldout`, and by `scripts/release-gates.sh --cases` (or `AX_GATES_CASES`) when the case file is the held-out one, because `ax-bench gates` reads it through the same guard for accuracy. The script also takes `--commit <sha>` (the commit under test; it must be HEAD, another commit exits 2) and `--i-know` (accept a target directory that neither ends in `target` nor contains `ax-bench`). It checks `--target-dir` before creating it and refuses `/`, `$HOME` and any path inside the git work tree that is not under a directory named `target`, whatever the flags. It unsets every `AX_*` variable of the caller (only the ones it sets remain; `AX_BENCH_HELDOUT` goes to `ax-bench gates` alone), builds `ax-bench` with `AX_BENCH_BUILD_COMMIT` set to HEAD when the tree is clean, measures free disk space on the target directory's filesystem and refuses to build when no number comes back. Build the `ax-bench` that runs `ax-bench run` the same way: `AX_BENCH_BUILD_COMMIT="$(git rev-parse HEAD)" cargo build --release -p ax-bench` on a clean tree.

`ax-bench run` verifies every `MANIFEST.json` hash before it loads the fixture, and refuses a manifest or case file whose hash is not the one in `FROZEN.json`. All 39 manifest entries carry real `blake3:<hex>` hashes since R04 (421502c4). `fixture-v1/FORMAT.md` still says, in its `MANIFEST.json` section, that the hashes are the placeholder `PENDING_R04`; that sentence is out of date (audit F09), and `FORMAT.md` is left unchanged only because its own hash is in the manifest.

### The run directory

`ax-bench run --out <dir>` writes, under the fixed names `ax-bench gates --run` reads:

| File | Content | Skipped by |
|---|---|---|
| `run.json` | `RunOutput`: outcomes, per-arm and per-category `SystemResult`s, `case_scores`, `case_resources`, `answers` (`answer::summarize` per arm), `run_resources`, config and dataset hashes, the commit and dirty flag, and the record index G3 derives leaks from | — |
| `environment.json` | `env::capture()` at run time | — |
| `leakage.json` | `LeakageArtefact`: `count_arms` (real leaks, quality and owner-only hits, errored cases) and `count_transports` over the raw transport replies, with the commit | (transports empty with `--no-parity`) |
| `parity.json` | `ParityReport` of the dev read set, with the commit; error text is redacted before it is stored; the CLI runs only with `--ax-bin` | `--no-parity` |
| `rest-forbidden.json` | `RestForbiddenOutcome` (alpha forbidden, beta control), with the commit, build commit and dirty flag | `--no-parity` |
| `overhead.json` | `{commit, build_commit, dirty, items}` with `items` a `Vec<AbSummary>`: every toggle on every read, 20 pairs × 5 repetitions, interleaved and counterbalanced, with the order and the per-order P95 deltas | `--no-overhead` |
| `fallback.json` | `{commit, build_commit, dirty, items}` with `items` a `Vec<FallbackMeasurement>` under the injected faults, first side alternating per round | `--no-fallback` |

A skipped artefact is absent, never empty, so its gate inputs are NOT_MEASURED. `scripts/release-gates.sh` adds `tests.json`, `memory-bench.json`, `gate-inputs.json` and `gates-verdict.json`. `ax-bench report --run <dir>` then writes `report.json` and `REPORT.md` from whatever is there; every absent artefact is listed under "Not measured and why".

### Fixture-v1 loading

The loader follows `fixture-v1/FORMAT.md` (round R09):

- Grants and roles come from `fixture.json` `projects[].grants[]`; a principal reads only the projects it is granted.
- Records are memories, sessions (title plus turn prompts), turns (prompt plus summary), specs (by `record_id`), plans and plan steps (`<PLAN-ID>#Pn`). A spec's or plan's status is a document status, not a memory status. Visibility is recorded but AX does not enforce it (R05-F04).
- A `seed` event loads the records of its `sources` created up to the event's time. A `code_change` applies its `ops` and leaves the index stale until the next `index` event. After an index, memory anchors are re-attached to the new graph.
- Code ids from the code-graph arm (`src/tax.rs::apply_tax`) are mapped to the fixture's module form (`tax::apply_tax`).

### Isolation of the bench process

The parity run's ax home, usage and global databases live in a fresh `tempfile::TempDir` (an unpredictable name, mode 0700, never an existing path), held for the whole run and removed at its end (S06, F08). The CLI child gets the same home as `HOME`, `AX_HOME_DIR`, `USERPROFILE` and `XDG_CONFIG_HOME`, and the repository's test-isolation flags (`AX_TELEMETRY=0`, `AX_NO_UPDATE_CHECK=1`, `AX_NO_WATCHDOG=1`, `AX_NO_IDE_PANEL=1`, `NO_COLOR=1`; S08). `environment.json` redacts any override whose name contains `KEY`, `TOKEN`, `SECRET`, `PASS`, `PASSPHRASE`, `CREDENTIAL`, `AUTH`, `COOKIE` or `SESSION`, any URL with a query string, and any value longer than 20 characters with high entropy that is not a path (S07).

### Dataset integrity

`crates/ax-bench/tests/dataset_integrity.rs` checks that the manifest hashes verify; that the case-file hashes equal `FROZEN.json`; that every cited id exists in the fixture (a whole path, a declared item or a whole token of a record file, never a part of another id or text of `MANIFEST.json` or `FORMAT.md`); that the dev and held-out ids and queries are disjoint; that the per-category n is the one above; that every adjudicated id is in the held-out file except the dropped `h-mi-003`; and that no held-out id or query appears in `crates/ax-bench/src`, `scripts/` or this README. It reads the held-out file only through the guarded loader.
