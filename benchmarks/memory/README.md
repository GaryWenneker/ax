# Memory benchmark

`scripts/memory-bench.sh` scores the coding fixture in `coding.json` and writes `results/<commit>.json`. The default test suite runs the same fixture and does not write that file.

`samples/` is a shape check for the LongMemEval and LoCoMo adapters. Those files are not the public datasets, and their scores are stored separately from a real dataset run. Set `AX_LONGMEMEVAL_PATH` or `AX_LOCOMO_PATH` to a local file to score one. The script does not download either set. A missing file is `skipped`.

The script builds in release. With both public sets a debug build had not finished LongMemEval-S after 15 minutes; the release build takes six to nine minutes on a cloud sandbox, most of it the `recall` scorer below.

## What a public set is scored with

A public set gets two scores, and they answer different questions.

- **`text_stack`** (the fields at the top of the set) is ax's text ranking (`crates/ax-memory/src/text_rank.rs`, the code `ax recall` orders its candidates with) over a whole corpus in memory: a stemmed and a raw BM25 leg, mixed, and a sibling boost. It does not open a vault and does not run `ax recall`: no candidate search, no vector leg, no floor. It says what the ranking can do on the set when nothing is left out.
- **`recall_scorer`** is `ax recall` itself. Every evidence document becomes one `note` memory in a temporary vault, one vault per corpus, and every question goes through `store::recall` with the candidate search, the text ranking, the vector leg and the floor that drops weak matches. It says what a user of ax gets. LoCoMo runs whole (10 conversations, 1,982 questions). LongMemEval-S gives every question its own 48 sessions, so one question in ten runs, chosen by a hash of the question id (`sample` names it). `unanswered` counts the questions `recall` returned nothing for, `results_per_question` how many of the 10 asked for came back, and `precision` the share of all returned results that are evidence. The sets mark few documents per question as evidence, so `precision` is low for any ranking; it compares two runs and says what a floor costs or saves. `splits` gives the same figures for the `tune` and the `held_out` half: the floor's threshold was chosen on `tune`.

Both are scored next to plain BM25 on the same questions (`bm25_*`).

## The measures

- `recall_at_5`, `recall_at_10`: the share of a question's evidence documents in the top 5 or 10, averaged over the questions. A question with three evidence documents and one of them in the top 5 scores a third.
- `hit_at_1`, `hit_at_5`, `hit_at_10`: the share of questions with at least one evidence document in the top 1, 5 or 10. Other tools often print this as "R@5"; it is never lower than `recall_at_5`, and the two are not to be compared.
- `mrr_at_10`: one over the place of the first evidence document in the top 10, averaged.
- `ndcg_at_10`: as before.
- `groups`: the same measures per question type (LongMemEval-S) or per category (LoCoMo, `category_1` to `category_5`).

LongMemEval-S is scored per session and LoCoMo per turn. A LoCoMo score per session is a different and much higher number; this harness does not produce it.

## The constants of `text_stack` and the two halves

The constants of `text_stack` (`text_stack.constants` in the result file) are chosen on half of each set and reported on both halves (`splits`: `tune` and `held_out`). Only `held_out` says how the ranking does on questions it was not fitted to.

- The halves are split by corpus, not by question: a LongMemEval-S question with its sessions, a LoCoMo conversation with all its questions. No held-out question is ranked over documents a tune question was ranked over. The corpora are ordered by a hash of their name and the first half is the tune half, so the split is the same on every run.
- The search is a coordinate descent over a fixed grid that starts from plain BM25 and maximizes `recall_at_5` on the tune half, averaged over the two sets (`crates/ax-memory/src/bench/tune.rs`).
- `TEXT_STACK_LOCKED` in `crates/ax-memory/src/bench/text_stack.rs` is set by hand to what the search gives. The ignored test `sweep_text_stack_constants` repeats the search, prints both halves for the start, the outcome and the locked constants, and fails when the outcome is not what is locked:

```bash
AX_LONGMEMEVAL_PATH=<file> AX_LOCOMO_PATH=<file> \
  cargo test -p ax-memory --release --test memory_bench -- --ignored sweep_text_stack_constants --nocapture
```

The shape of the stack (which legs and boosts exist) was designed earlier with both whole sets in view. The held-out half is held out from the constants, not from that design.

`paraphrase-held-out.json` holds paraphrase questions over the `coding.json` memories that were written after the lexical challenger's synonym table and use none of its words. ax-neural measures challenger admission on `coding.json` with its paraphrase question replaced by these. Do not edit the synonym table to fit them.

Mechanism probes are not part of this harness.

## Ignored measurement tests

The ax-neural measurement tests are `#[ignore]`d and run only on request, for example `cargo test -p ax-neural -- --ignored`. They read frozen inputs (`code-retrieval-frozen.json`, `graph-discovery-independent.json`, `doc-comment-frozen.json`), so an edit to the live source tree does not move their figures. Each freeze script (`freeze-*.py`) rebuilds its input from one git snapshot.

Reports go to `AX_BENCH_OUT_DIR`, or to an `ax-bench` folder in the system temporary directory when it is not set; each test prints the path. `independent_graph_discovery` overwrites the checked-in `docs/specs/ax-neural/GRAPH-DISCOVERY-RESULTS.json` only when `AX_BENCH_RECORD=1` is set. The LoCoMo measurement needs `datasets/locomo10.json`, which is not checked in.
