# P01.F: baseline fixtures and measurement protocol

Task: AX-SPEC-INTELLIGENCE-001/P01/F, round P01-R01. Role: performance analyst (orchestrator-prepared; measurement itself is boundary-only). Base commit `a7a5a83`. Date 2026-12-06.

## Existing fixtures and harness (reused, not duplicated)

| Asset | What it measures | Source |
|---|---|---|
| `scripts/memory-bench.sh` | Runs `cargo test -p ax-memory --test memory_bench --offline -- --ignored --test-threads=1 write_coding_baseline`; writes `benchmarks/memory/results/<commit>.json` with a `dirty` flag. | script lines 1–24 |
| `benchmarks/memory/coding.json` | 13 inserted memories and 19 questions in families such as `named_trigger`, `decision_why`, `dutch_to_english`, supersession (`wal-old`/`wal-new`, `asof-*`), multi-hop (`hop-writer`/`hop-hook`), archive and forbidden-result checks. | result file `85fa176a….json` |
| Per-question metrics | `recall_at_5`, `recall_at_10`, `ndcg_at_10`, `abstained`, `forbidden_absent`, `latest_first`, `block_bytes`, plus a BM25 comparison (`bm25`, `bm25_recall_at_5`). | same |
| `benchmarks/memory/paraphrase-held-out.json` | Held-out paraphrases written after the lexical synonym table. | `benchmarks/memory/README.md` |
| `benchmarks/memory/{code-retrieval-frozen,graph-discovery-independent,doc-comment-frozen}.json` + `freeze-*.py` | Frozen inputs for ax-neural `#[ignore]` measurement tests (`cargo test -p ax-neural -- --ignored`). | README |
| `benchmarks/memory/samples/` | Shape checks for LongMemEval / LoCoMo adapters only; real datasets via `AX_LONGMEMEVAL_PATH` / `AX_LOCOMO_PATH`, never downloaded. | README |
| `docs/specs/ax-neural/` (77 files) | Prior neural retrieval designs, results and decisions, e.g. `CODE-AWARE-RETRIEVAL-RESULTS.json`, `BASELINE-PRESERVING-RERANKER.md`. | directory listing |
| `benchmarks/context-efficiency/` | Agent token/context efficiency runs (baseline vs ax). | directory listing |

The only stored memory result is `benchmarks/memory/results/85fa176a9b4b6ce5e33687bee268767d87731c60.json`. The object exists (2026-11-14, v9.0.3), but this checkout is shallow, so whether it is an ancestor of `HEAD` is UNVERIFIED (P01-F706). Either way it predates current code, so it is not used as the P01 baseline.

## Gaps against spec section 7

| Spec metric / category | Present? | Plan |
|---|---|---|
| Recall@5/10, nDCG@10, abstention | yes | reuse |
| MRR, Recall@3 | no | derive from the ranked lists already in the result file (no new run needed) at the boundary |
| P50/P95 retrieval latency | yes, partly: `crates/ax-memory/tests/brain_scale.rs` has P95 budgets (preflight 30 ms, recall 80 ms) and a p95 helper; `crates/ax-neural/src/speed.rs` has a same-work timing harness (P01-F701) | run them at the boundary |
| CPU/RAM, binary size (slim) | RSS: `crates/ax-neural/src/rss.rs`; binary size: no | RSS via the existing sampler; size from the slim build |
| Strongest non-MeMo hybrid baseline | partly (ax vs BM25; neural reranker docs) | identify the strongest current configuration from `docs/specs/ax-neural/` decisions in P02; record it as the comparison arm |
| Cross-project / denied-access leakage | `forbidden_absent` only within the fixture | new fixtures in P14/P15 |
| Multi-document reasoning with an executive model | no | P08/P15 (needs executive-model budget approval) |
| Fixture size | 19 questions: too small for statistical claims | report per-question results and bootstrap intervals; no significance claims from 19 items |

## Boundary measurement protocol

Run against the frozen P01 candidate commit, after the owner approves the build ([[slim-ax-only]] L1):

1. Record `git rev-parse HEAD`, `git status --porcelain` (must be empty), `rustc -Vv`, `cargo -V`, OS, CPU model, core count and RAM.
2. `scripts/memory-bench.sh`, which writes `benchmarks/memory/results/<sha>.json`.
3. `cargo test -p ax-memory --test brain_scale` (P95 budgets) and the `ax-neural` speed/RSS tests.
4. `cargo test -p ax-neural -- --ignored` with `AX_BENCH_OUT_DIR` set to a scratch directory. Do not set `AX_BENCH_RECORD`.
5. Slim binary size: `slim/build.sh native`, then `stat` of the produced binary. This is the owner's local build path (macOS arm64 per the rule). On another host, record the target triple next to the size.
6. Capture exit codes and full stdout/stderr paths; compute MRR/Recall@3 from the stored ranked lists.
7. Clean the build output as `slim-ax-only` requires and record freed space.

## Status

- Fixture inventory and protocol: IMPLEMENTED (this document).
- Build-dependent measurement: **BLOCKED** on the owner's build approval (L1) and on running on the owner's machine (the rule forbids cloud builds used to get a binary to run or test). No baseline numbers are claimed.

## Findings

| ID | Path | Finding | Proposed class | Confidence | Blocking |
|---|---|---|---|---|---|
| P01-F501 | `benchmarks/memory/results/` | The only stored result is for an older commit (not in this shallow clone), so there is no baseline for the current revision. | P2 | high | blocks P01-AC04 (baselines captured) |
| P01-F502 | `benchmarks/memory/coding.json` | 19 questions are too few for the spec's "≥5 pp improvement with uncertainty" target. | P2 | high | no (affects P08/P15) |
| P01-F503 | harness | Latency and RSS tooling exists (P01-F701); binary-size measurement and a combined latency report do not. | P3 | high | no |
