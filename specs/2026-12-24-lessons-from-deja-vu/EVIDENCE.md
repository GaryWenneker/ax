# Evidence: Phase 0, honest benchmarks (2026-12-24)

Every figure here is read from a file a run wrote. Percentages are of the questions named in the row.

## How it was measured

In a cloud sandbox (linux-x64, as root), on the branch `claude/awesome-bell-e88yp2`.

- Code: commit `2f27c6d`. Result file: `benchmarks/memory/results/2f27c6db9fc32158e5209a71e74fa27622477407.json`, `dirty: false`, written by `scripts/memory-bench.sh` with both sets (5 min 41 s, release build already compiled).
- LongMemEval-S: `longmemeval_s_cleaned.json`, sha256 `d6f21ea9d60a0d56f34a05b609c79c88a451d2ae03597821ea3d5a9678c3a442`, 500 questions.
- LoCoMo: `locomo10.json`, sha256 `79fa87e90f04081343b8c8debecb80a9a6842b76a7aa537dc9fdf651ea698ff4`, 10 conversations, 1,982 questions with evidence.
- The files are not in the repository (`benchmarks/memory/datasets/` is ignored) and were not changed.

## What Phase 0 asked and what is there

| Asked | State |
|---|---|
| `scripts/memory-bench.sh` builds with `--release` | Done |
| hit@1, hit@5, hit@10 and MRR per question type in the result file | Done (`hit_at_*`, `mrr_at_10`, `groups`) |
| A second scorer through `store::recall`, on LoCoMo and a fixed tenth of LongMemEval-S | Done (`recall_scorer`): 1,982 LoCoMo questions, 48 LongMemEval-S questions (one in ten by a hash of the id) |
| Constants of `text_stack` tuned on half of each set, the other half reported as `held_out` | Done (`splits`, `text_stack.constants`) |
| LoCoMo categories 1 and 3 get their own row | Done (`groups`, every category) |
| A set from the owner's own history | **Not done.** It needs his sessions, which are not in this sandbox, and his prompts may not be committed without asking (`measure-on-real-sessions`) |

## 1. The refactor did not move the old figures

The text stack now ranks over an index of the documents instead of tokenizing every document for every question. At the constants it had before, it gives the figures of the committed result `bc97fc1…json`:

| Set | Measure | Committed result | Indexed ranking, both halves combined |
|---|---|---|---|
| LongMemEval-S | recall@5 | 0.9435333333333336 | 0.9435333333333333 |
| LongMemEval-S | recall@10 | 0.9678 | 0.9678 |
| LongMemEval-S | nDCG@10 | 0.9157242708853409 | 0.9157242708853408 |
| LoCoMo | recall@5 | 0.5230173944329286 | 0.5230173944329282 |
| LoCoMo | recall@10 | 0.5847982985410235 | 0.5847982985410234 |
| LoCoMo | nDCG@10 | 0.46437393446784714 | 0.46437393446784836 |

The differences are in the sixteenth digit and come from adding the two halves separately. Before the index was wired in, a run with the new measures and the old ranking gave every old field of the committed result unchanged. A unit test compares the indexed ranking with the old one, which stays in the crate for tests only.

## 2. Constants chosen on one half

The search (`sweep_text_stack_constants`, 72 s, 234,600 rankings) starts from plain BM25 and maximizes recall@5 on the tune half, averaged over the two sets. It went from 0.71991 to 0.74250; the last change was in the third pass.

| Constant | Start | Before this change (chosen on both whole sets) | Chosen on the tune half, now locked |
|---|---|---|---|
| k1 | 1.2 | 1.8 | 0.9 |
| b | 0.75 | 0.2 | 0.1 |
| coverage | 0 | 1.0 | 0 |
| stem share of the mix | 0.5 | 0.6 | 0.6 |
| sibling weight | 0 | 0.04 | 0.02 |
| sibling cap | 0.35 | 0.35 | 0.5 |
| sibling rare share | 0.10 | 0.10 | 0.20 |
| sibling seeds | 2 | 2 | 1 |

recall@5 on each half:

| Set, half | Questions | Start | Earlier constants | Locked constants | Plain BM25 (harness baseline) |
|---|---|---|---|---|---|
| LongMemEval-S, tune | 250 | 91.68% | 94.01% | 94.63% | 90.57% |
| LongMemEval-S, held out | 250 | 93.50% | 94.70% | 95.43% | 91.05% |
| LoCoMo, tune | 1,130 | 52.30% | 52.83% | 53.87% | 46.00% |
| LoCoMo, held out | 852 | 49.46% | 51.61% | 51.95% | 41.52% |

- The held-out half does not score below the tune half on LongMemEval-S, and 1.9 points below it on LoCoMo, where plain BM25 is 4.5 points lower on that half as well. The constants were not fitted to the tune questions in a way that fails elsewhere.
- The start column is the stack with nothing switched on: its stemmed and raw BM25 legs at `k1=1.2`, `b=0.75`, mixed evenly, stop words removed. The last column is the harness baseline, one raw BM25 leg with stop words kept. They are not the same ranking.
- The stack's shape was designed earlier with both whole sets in view. The held-out half is held out from the constants only.

## 3. The text stack on the whole sets

| Set | Scorer | recall@5 | recall@10 | hit@1 | hit@5 | hit@10 | MRR@10 |
|---|---|---|---|---|---|---|---|
| LongMemEval-S (500) | text_stack | 95.03% | 97.16% | 88.80% | 98.40% | 99.40% | 0.9292 |
| LongMemEval-S (500) | plain BM25 | 90.81% | 94.72% | 86.40% | 97.00% | 98.20% | 0.9074 |
| LoCoMo (1,982) | text_stack | 53.05% | 58.57% | 35.82% | 57.92% | 64.03% | 0.4515 |
| LoCoMo (1,982) | plain BM25 | 44.07% | 52.04% | 26.24% | 47.58% | 56.21% | 0.3540 |

Per LongMemEval-S question type, recall@5 (text_stack, plain BM25): knowledge-update 99.36%, 97.44%; multi-session 93.82%, 82.71%; single-session-assistant 100%, 100%; single-session-preference 93.33%, 86.67%; single-session-user 98.57%, 98.57%; temporal-reasoning 90.13%, 88.02%.

Per LoCoMo category (per turn):

| Category | Questions | text_stack recall@5 | text_stack hit@5 | BM25 recall@5 | BM25 hit@5 |
|---|---|---|---|---|---|
| 1 | 282 | 22.97% | 45.04% | 11.94% | 26.24% |
| 2 | 321 | 61.58% | 64.17% | 48.83% | 51.40% |
| 3 | 92 | 22.62% | 33.70% | 15.55% | 23.91% |
| 4 | 841 | 58.64% | 60.05% | 51.11% | 52.32% |
| 5 | 446 | 61.66% | 62.56% | 53.59% | 54.26% |

## 4. `ax recall` itself

This is the figure Phase 0 was for. The same questions through `store::recall`, every evidence document one `note` memory in a temporary vault:

| Set | Scorer | recall@5 | recall@10 | hit@1 | hit@5 | hit@10 | MRR@10 |
|---|---|---|---|---|---|---|---|
| LoCoMo (1,982, per turn) | `ax recall` | 27.44% | 28.83% | 22.10% | 29.72% | 31.28% | 0.2521 |
| LoCoMo (1,982, per turn) | plain BM25 | 44.07% | 52.04% | 26.24% | 47.58% | 56.21% | 0.3540 |
| LongMemEval-S (48 of 500) | `ax recall` | 68.09% | 68.09% | 81.25% | 85.42% | 85.42% | 0.8333 |
| LongMemEval-S (48 of 500) | plain BM25 | 86.74% | 87.95% | 83.33% | 91.67% | 91.67% | 0.8611 |

- **`ax recall` scores below plain BM25 on both sets**, on every measure. The in-memory text stack scores above it. The two were never the same ranking, and until now only the text stack was measured on these sets.
- `ax recall` returns few results. Asked for 10, it gave 3.2 per question on LoCoMo and 2.0 on LongMemEval-S; 22 LoCoMo questions got none. That is the floor that drops weak matches, which exists so preflight injects nothing rather than noise. It is why recall@10 hardly exceeds recall@5.
- The floor is not the whole gap. One extra LoCoMo run with the floor switched off (`AX_MEMORY_BENCH_RAW=1`, not in the result file): 10 results per question, recall@5 33.82%, recall@10 39.56%, hit@1 19.48%, hit@5 36.53%, hit@10 43.09%. That is still 10 points of recall@5 below plain BM25, so most of the gap is the ranking: FTS weights, the fusion with the vector leg, and the coarse score buckets.
- The LongMemEval-S sample is 48 questions; a single question is 2 points. Its per-type rows hold 4 to 12 questions and say little.
- `crates/ax-neural/tests/bench_flags.rs` measured LoCoMo through `recall_for_prompt` earlier (MRR 0.2877). The figure here (0.2521, through `recall`) agrees in size.

Per LoCoMo category, `ax recall` and plain BM25, recall@5: category 1 5.99%, 11.94%; category 2 30.37%, 48.83%; category 3 6.31%, 15.55%; category 4 32.01%, 51.11%; category 5 34.64%, 53.59%.

## 5. Beside deja-vu

deja-vu's figures are its own (read at `ffc23fe`, not run). It reports hit rates on LongMemEval-S per session through its production search: hit@5 97.2%, hit@10 98.6%, and 91.0% of all evidence sessions in the top 5.

| LongMemEval-S | hit@5 | hit@10 | recall@5 |
|---|---|---|---|
| deja-vu, own figure, production search, 500 questions | 97.2% | 98.6% | 91.0% |
| ax text stack, in memory, 500 questions | 98.40% | 99.40% | 95.03% |
| ax text stack, held-out half, 250 questions | 99.20% | 99.60% | 95.43% |
| `ax recall`, 48 questions | 85.42% | 85.42% | 68.09% |
| plain BM25, 500 questions | 97.00% | 98.20% | 90.81% |

The row that compares like with like is `ax recall` against deja-vu's production search, and there ax is behind. The text stack is ahead, and it is not what ax serves. Plain BM25 reaches 97.0% hit@5 on this set, so the set separates the tools by little.

deja-vu's LoCoMo figures are per session (hit@5 91.4%). This harness scores LoCoMo per turn, a different and lower number; a per-session count is not in the result file.

## 6. Checks that were run

| Check | Result |
|---|---|
| `cargo fmt -p ax-memory -- --check` | Clean |
| `cargo clippy -p ax-memory --all-targets -- -D warnings` | Clean |
| `cargo test -p ax-memory --release --no-fail-fast` | 418 passed, 1 failed, 5 ignored |
| `cargo check -p ax-neural --tests` (the other user of `ax_memory::bench`) | Compiles |
| `sweep_text_stack_constants` with both sets | Passed: its outcome is the locked constants |
| `scripts/memory-bench.sh` with both sets, clean tree | Passed, wrote the result file |

The one failure is `folder_sync::s7_unreadable_files_and_folders_keep_their_memories`. It makes a file unreadable with mode 000 and expects the read to fail; this sandbox runs as root, which reads it anyway. The change does not touch folder sync.

Not run: the site's tests and build (the guide change replaces one paragraph's text and adds no picture), the ax-neural ignored measurements, and any other crate's tests.

## What follows from this

- The text stack's lead over BM25 holds on the half it was not fitted to. It is a ranking idea that works on these sets.
- `ax recall` does not have that lead; it is behind BM25. A later change to recall is judged on `recall_scorer`, on LoCoMo categories 1 and 3, and on the held-out half, as the spec says.
- Whether to bring the text stack's ranking into `store::recall` is not in any phase of this spec. It is the obvious question these figures raise, and it is the owner's to decide.
