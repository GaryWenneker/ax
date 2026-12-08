# AX intelligence benchmark: pre-registration protocol

This directory holds the data of the P15 baseline benchmark of AX-SPEC-INTELLIGENCE-001: the synthetic fixture, the case sets, the gate file and the results. The code is the dev-only crate `crates/ax-bench`.

Everything in this file was fixed in round P15-R01, **before any data was written or any result was seen**. Changing any of it after results are seen invalidates the pre-registration. Such a change needs a new version (`fixture-v2`, `cases-*-v2`, `gates-v2`) and a recorded reason.

Sources: `specs/AX-SPEC-INTELLIGENCE-001/plans/P15-plan.md` (decisions 1–10) and owner decisions OD-26, OD-33 and OD-38.

## Layout

| Path | Written in | Content |
|---|---|---|
| `fixture-v1/` | R02 (agent A) | Synthetic projects `alpha` and `beta`, under 1 MB, no confidential data |
| `fixture-v1/MANIFEST.json` | R04 | A blake3 hash and size per fixture file (`ax_bench::schema::FixtureManifest`) |
| `cases-dev-v1.json` | R03 (agent B) | About 60 dev cases (`ax_bench::schema::CaseFile`) |
| `cases-heldout-v1.json` | R03 (agent B) | At least 300 held-out cases, at least 30 per main category |
| `cases-heldout-v1.verify.json` | R04 (agent C) | The blind relabel |
| `cases-heldout-v1.adjudication.md` | R04 (orchestrator) | Agreement per category, adjudication, dropped cases |
| `gates-v1.json` | R08 | Gates G1–G6 (`ax_bench::gates::GateFile`) |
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

- **Retrieval metrics** come from `ax_training::evaluation`: Recall@1/3/5/10, MRR, evidence coverage and abstention precision and recall.
- **Uncertainty:** each metric gets a bootstrap 95% CI, and the seed is recorded. Latency is taken over 5 repetitions and reported as P50/P95 with their spread.
- **Inconclusive:** a difference whose CI includes 0 is reported as `inconclusive`. Nothing is claimed or promoted on it.
- **Coverage** is always shown next to accuracy and abstention.
- **Executive-model metrics** are reported as NOT_MEASURED with a reason and are never imputed. These are factual correctness, unsupported claims, contradictions, executive tokens and total operating cost.
- **External spend** is $0.

## Gates

Gates G1–G6 are data in `gates-v1.json`, written before the run. A pure evaluator (`ax_bench::gates::evaluate`) judges them. It reads no file, and never reads `state.json`. The gate schema has no Pink Gate field, and a gate file with one is rejected.

- **Blocking gates** (binary): G1 contract, G2 seeding, G3 security, G4 functional non-regression and G6 model-approval invariant.
- **WATCH gate:** G5 holds the numeric §7 targets. It is report-only and never blocks.
- **Making a gate blocking:** a WATCH gate becomes blocking only with the owner's approval.

Verdicts: PASS, FAIL, WATCH, NOT_MEASURED, NOT_APPLICABLE. A blocking gate with missing input is NOT_MEASURED, and NOT_MEASURED blocks (fail closed). No threshold is changed to turn a FAIL into a PASS.

The gates run manually through `scripts/release-gates.sh` and `ax-bench gates`. No workflow runs them.

## Independence procedure (OD-38 answer 2)

1. **Agent A** writes the fixture (R02). Agent A does not write cases.
2. **Agent B** writes the dev and held-out cases and their labels against the fixture (R03).
3. **Agent C** relabels the held-out cases blind (R04). Agent C sees the fixture and the questions, but not agent B's labels.
4. **The orchestrator** records agreement per category and adjudicates each disagreement in `cases-heldout-v1.adjudication.md`. Cases that stay disputed are dropped and listed.
5. **Freeze:** `MANIFEST.json` gets a blake3 hash per file. The hash of the manifest and of the case files goes into `state.json` before any run.

## Limits of honesty

What this benchmark does not show:
- **The data is synthetic**, and the labels come from agents of one model family. Under OD-03 the same-model agents count as independent, with the same caveat as same-model audits. The report states this.
- **The fixture is small** (two projects), so per-category n is small. The report says "inconclusive" rather than stretching a claim.
- **No answer quality is measured.** The benchmark measures what AX delivers: evidence, abstention and leakage. It cannot measure what an executive model would answer.
- **Zero leakage in this suite is not proof that no leak exists** (SPEC §7).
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
  --fixture benchmarks/intelligence/fixture-v1 --out /tmp/dev.json
AX_BENCH_HELDOUT=1 ax-bench run --split heldout \
  --cases benchmarks/intelligence/cases-heldout-v1.json \
  --fixture benchmarks/intelligence/fixture-v1 --out /tmp/heldout.json
ax-bench gates --gates benchmarks/intelligence/gates-v1.json --inputs /tmp/gate-inputs.json
ax-bench report --results /tmp/heldout.json --json report.json --markdown REPORT.md
```
