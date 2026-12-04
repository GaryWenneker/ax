# Phase A baselines (A.7)

Measured on 2026-12-03 on this machine: Apple M4 Pro, 48 GB, macOS (Darwin
27.0.0), arm64. Binary: `~/.local/bin/ax`, `ax 2026.1.0 (headless)`. Project:
this repository (25,255 nodes, 127,474 edges, 2,081 code files, index up to
date). Method: Python `subprocess.run` wall time per process, stdout and stderr
discarded, runs back to back, no warm-up run discarded. p95 is the value at
rank `0.95 * (n - 1)` of the sorted list.

| Command | Runs | Median ms | p95 ms | Max ms |
|---|---|---|---|---|
| `ax version` (process start) | 20 | 569.1 | 776.9 | 825.8 |
| `ax preflight --prompt "baseline offline memory" --json` | 15 | 861.0 | 1028.7 | 1061.0 |
| `ax status` | 10 | 425.9 | 622.2 | 624.3 |

AC-A.7.1 and AC-A.7.2 are recorded above. These are whole-process CLI numbers;
MCP preflight inside a running server does not pay process start. The offline
check that Phase D adds to preflight is measured in-process (PERF-001/002),
against an empty spool, so it is compared with zero rather than with these
totals.

AC-A.7.3, existing persistence behaviour with no transport: an agent that can
reach neither MCP nor CLI has no ax-readable place to write; its decisions
exist only in its own transcript. Observed in the templates listed in
[AUDIT.md](AUDIT.md) A.1.

AC-A.7.4, regression baseline: the crates this work touches (`ax-offline` new;
later `ax-memory`, `ax-usage`, `ax-policy`, `ax-cli`, `ax-mcp`, `ax-admin`)
have their own test suites. Their pass counts are recorded the first time a
local build of each is approved, before the change that touches them.
