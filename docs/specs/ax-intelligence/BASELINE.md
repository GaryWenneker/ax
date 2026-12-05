# Baseline (plan 01)

Measured on 2026-11-29 at commit `7471734b` (branch `feat/ax-intelligence`, on top of `9969e024`), macOS arm64, rustc 1.100.0. Debug builds.

## Memory retrieval (existing, unchanged by this work)

`AX_MEMORY_BENCH_OUT=<file> cargo test --offline -p ax-memory --test memory_bench -- --ignored write_coding_baseline`

| Measure | Value |
|---|---|
| Coding fixture questions | 19 (15 scored, 4 with no expected answer) |
| recall@5 | 0.526 over 19 (0.667 over the 15 scored) |
| nDCG@10 | 0.632 over the 15 scored |
| BM25 recall@5 | 0.526 over 19 |
| Abstained | 5 |

Same values as `docs/specs/bench-out/coding-baseline.json` (commit 85fa176). LoCoMo and LongMemEval were not run: their data files are not on this machine and the script does not download them.

## Preflight with and without the layer

`python3 -I docs/specs/ax-intelligence/latency.py <folder holding ax-with and ax-without>`

A 40-file Rust project, indexed once, then `ax preflight --prompt "fix the login session token handler" --json`, 60 runs per binary, alternating, after 4 warm-up runs. Process start is included.

| Binary | Median | p95 |
|---|---|---|
| Headless, without `intelligence` | 646.3 ms | 657.1 ms |
| Headless, with `intelligence`, switched off | 647.0 ms | 664.4 ms |
| Difference of medians | +0.1 % | |

Both answers have the same top-level fields; the build with the feature adds no `intelligence` field while it is off. The spec's limit is 5 percent.

## Binary size

| Binary (debug) | Bytes |
|---|---|
| Without `intelligence` | 172,611,104 |
| With `intelligence` | 179,525,504 (+4.0 %) |

The release-slim size is measured when the release build for the owner's test is made.
