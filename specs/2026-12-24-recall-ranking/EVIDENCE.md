# Evidence: recall ranking (2026-12-24)

Every figure here is read from a file a run wrote. Percentages are of the questions named in the row. recall@5 is the share of all evidence documents in the first five results; hit@k is the share of questions with at least one evidence document in the first k.

## How it was measured

In a cloud sandbox (linux-x64, as root), on the branch `claude/awesome-bell-e88yp2`.

- Old: commit `a144d16` (`store.rs` and `embed.rs` of that commit). New: the commit that adds this file.
- Runner: the ignored test `recall_probe` in `crates/ax-memory/tests/memory_bench.rs`, release build. It writes every evidence document as one `note` memory in a temporary vault, one vault per corpus, and asks `store::recall` for 10 results per question.
- LongMemEval-S: `longmemeval_s_cleaned.json`, sha256 `d6f21ea9d60a0d56f34a05b609c79c88a451d2ae03597821ea3d5a9678c3a442`. LoCoMo: `locomo10.json`, sha256 `79fa87e90f04081343b8c8debecb80a9a6842b76a7aa537dc9fdf651ea698ff4`.
- The halves are those of Phase 0 (`tune_half`, by a hash of the corpus name). Every choice below was made on the tune halves: all 1,130 LoCoMo tune questions and 126 LongMemEval-S tune questions (every second one). The held-out halves (852 LoCoMo questions, all 250 LongMemEval-S questions) were run once, after the code was final, old and new.
- Times are wall time of the `recall` calls, with two to four runs side by side on one machine. They compare old with new in the same conditions and are not a benchmark of the machine.

## 1. Old against new

### Held-out halves

| Measure | LoCoMo old | LoCoMo new | LongMemEval-S old | LongMemEval-S new |
|---|---|---|---|---|
| Questions | 852 | 852 | 250 | 250 |
| recall@5 | 25.27% | 44.57% | 64.96% | 80.69% |
| recall@10 | 27.17% | 45.25% | 65.63% | 80.69% |
| hit@1 | 18.66% | 34.27% | 70.00% | 90.80% |
| hit@5 | 27.00% | 47.89% | 82.40% | 96.80% |
| hit@10 | 28.99% | 48.59% | 82.80% | 96.80% |
| MRR@10 | 0.2199 | 0.4015 | 0.7575 | 0.9309 |
| Results per question | 3.43 | 2.80 | 2.30 | 1.89 |
| Results that are evidence | 8.5% | 17.7% | 51.9% | 74.4% |
| Questions with no result | 11 | 6 | 0 | 0 |
| Time for all recalls | 118 s | 21 s | 5 s | 11 s |
| Plain BM25, recall@5 / hit@5 | 41.52% / 43.78% | same | 91.05% / 97.20% | same |

The time per recall on LongMemEval-S went from 20 ms to 44 ms. Every other row is better or equal.

New recall@5 on LongMemEval-S (80.69%) is under plain BM25 (91.05%) because recall returns 1.9 results per question and BM25 is scored on five. With the floor off the new ranking finds 94.27% on the tune questions (section 3).

### Tune halves

| Measure | LoCoMo old | LoCoMo new | LongMemEval-S old | LongMemEval-S new |
|---|---|---|---|---|
| Questions | 1,130 | 1,130 | 126 | 126 |
| recall@5 | 29.07% | 45.32% | 70.91% | 84.48% |
| recall@10 | 30.08% | 46.39% | 71.71% | 84.64% |
| hit@1 | 24.69% | 35.58% | 80.16% | 88.89% |
| hit@5 | 31.77% | 50.00% | 89.68% | 96.83% |
| hit@10 | 33.01% | 51.42% | 90.48% | 96.83% |
| MRR@10 | 0.2764 | 0.4181 | 0.8479 | 0.9216 |
| Results per question | 3.03 | 2.80 | 2.00 | 1.91 |
| Results that are evidence | 11.1% | 19.0% | 61.9% | 78.0% |
| Questions with no result | 11 | 9 | 0 | 0 |
| Time for all recalls | 197 s | 33 s | 3 s | 6 s |
| Plain BM25, recall@5 / hit@5 | 46.00% / 50.44% | same | 92.29% / 97.62% | same |

## 2. Where the old recall lost

Three LoCoMo tune conversations, 695 questions; plain BM25 finds 45.08% (recall@5).

| Variant of the old recall | recall@5 | hit@1 | Results per question |
|---|---|---|---|
| As shipped | 28.40% | 23.45% | 3.22 |
| Floor off | 34.93% | 19.86% | 10 |
| Vector leg out, floor on | 29.22% | 27.05% | 3.18 |
| Vector leg out, floor off | 49.95% | 29.06% | 10 |

With the floor off, the less the vector leg weighed against the text leg, the more was found: 38.88% at 0.3 to 0.5, 40.43% at 0.2 to 0.6, 47.11% at 0.1 to 0.8, 50.21% at 0.02 to 1.

## 3. The steps, floor off

LoCoMo tune half (1,130 questions) and LongMemEval-S tune questions (126), recall@5.

| Step | LoCoMo | LongMemEval-S |
|---|---|---|
| Old recall as shipped (floor on) | 29.07% | 70.91% |
| Text leg first, vector leg as a tie-break | 50.35% | 92.14% |
| Text ranking orders the candidates, words counted among them | 53.46% | 94.27% |
| The same, words counted over the whole index | 52.47% | 94.27% |
| The query also asks for the stem | 54.82% | 94.27% |
| Plain BM25 | 46.00% | 92.29% |

Other choices on the LoCoMo tune half, floor off, before the query asked for stems:

- Vector leg added to the text rank at weight 0, 0.02, 0.05, 0.1: recall@5 53.57%, 53.46%, 53.25%, 51.94%; hit@1 36.19%, 35.93%, 33.45%, 31.33%. On LongMemEval-S hit@1 88.89%, 88.10%, 85.71%, 85.71%. So a memory the text leg found takes nothing from the vector leg.
- Candidates read by the text ranking, 60, 100, 200, 400: recall@5 53.06%, 53.57%, 54.43%, 54.72%; time for all recalls 33 s, 37 s, 44 s, 50 s. 100 is kept.

## 4. The floor

On the ranking of section 3 before the query stems. "Score" drops a hit under the given share of the best hit's text score. "Weighted words" drops a hit that holds under the given share of the best hit's query words, each word weighed by how rare it is.

| Floor | LoCoMo recall@5 | Results per question | Results that are evidence | LongMemEval-S recall@5 | Results per question | Results that are evidence |
|---|---|---|---|---|---|---|
| None | 53.46% | 10 | | 94.27% | 10 | 18.7% |
| Old rule (0.85 of the words held) | 30.18% | 2.90 | 11.7% | 71.71% | 2.00 | 61.9% |
| Score 0.3 | 52.94% | 8.10 | | | | |
| Score 0.4 | | | | 92.46% | 3.48 | 50.7% |
| Score 0.5 | 51.48% | 5.31 | 12.2% | 91.04% | 2.83 | 60.2% |
| Score 0.6 | 49.08% | 4.03 | 14.8% | 88.06% | 2.27 | 70.6% |
| Score 0.7 | 45.16% | 2.93 | 17.9% | 84.48% | 1.91 | 78.0% |
| Weighted words 0.4 | 51.74% | 6.84 | | | | |
| Weighted words 0.6 | 47.62% | 4.50 | | | | |
| Weighted words 0.8 | 38.95% | 2.48 | | | | |

An empty cell was not run.

- The old rule on the new order finds hardly more than the old recall did (30.18% against 29.07%): the order was not what held it back there, the floor was.
- At about the same number of results the score finds more than the weighted words: 49.08% at 4.03 results against 47.62% at 4.50.
- 0.7 is the loosest value tried that returns no more results per question than the old recall on both sets (2.93 against 3.03, 1.91 against 2.00). With the final code it gives the tune rows of section 1.

## 5. Checks

- The coding fixture (`benchmarks/memory/coding.json`, 19 questions) gives the same answers as in `benchmarks/memory/results/2f27c6db9fc32158e5209a71e74fa27622477407.json`, question for question.
- `crates/ax-neural/tests/bench_flags.rs` pins recall figures of that fixture under the experiment flags (floor off, identifier rules). They are unchanged. A first version, with the vector leg at weight 0.02, failed them in some runs: vector-only hits then fell in one score bucket and were ordered by their random id. At 0.5 they are ordered by the vector rank again.
- A stem match was dropped by the gate that returns nothing ("paintings" against a memory that says "painted"): the gate counted words by substring. It now also counts a word the text ranking found in another form; `tests/recall_ranking.rs` holds the case.
- The full-text query of explicit recall returns the same rows in the same order before and after its change: the probe gave the same figures to the last digit (28.40% and 50.21% on the three conversations) with 60 ms against 0.85 ms per query.

## 6. The result file

`scripts/memory-bench.sh` on the clean tree of commit `cb181fe` wrote `benchmarks/memory/results/cb181feab2cf4ef327987121addf98967936234b.json` (`dirty: false`, 2 min 29 s). `recall_scorer` in it, next to the same block of the Phase 0 file `2f27c6d…json`:

| Measure | LoCoMo, all 1,982 questions, old | new | LongMemEval-S, 48 questions (one in ten), old | new |
|---|---|---|---|---|
| recall@5 | 27.44% | 45.00% | 68.09% | 80.94% |
| recall@10 | 28.83% | 45.90% | 68.09% | 80.94% |
| hit@1 | 22.10% | 35.02% | 81.25% | 89.58% |
| hit@5 | 29.72% | 49.09% | 85.42% | 89.58% |
| hit@10 | 31.28% | 50.20% | 85.42% | 89.58% |
| MRR@10 | 0.2521 | 0.4109 | 0.8333 | 0.8958 |
| Results per question | 3.20 | 2.80 | 1.98 | 1.75 |
| Results that are evidence | not recorded | 18.4% | not recorded | 79.8% |
| Questions with no result | 22 | 15 | 0 | 0 |
| Plain BM25, recall@5 / hit@5 | 44.07% / 47.58% | same | 86.74% / 91.67% | same |

The `text_stack` block and the coding fixture in the new file are equal to those of the Phase 0 file, field for field: moving the ranking into `text_rank.rs` changed no figure of the benchmark's own scorer.

## 7. Not measured

- A replay of real sessions through the hook, MCP and the CLI, old build against new (`measure-on-real-sessions`). The owner's sessions and vault are not in this sandbox.
- The gates of `docs/specs/memory-delivery-EVIDENCE.md` on the live vault.
- Preflight (`recall_for_prompt`) on its own.
- The full-text query on a vault with a large archive.
- The site build.
