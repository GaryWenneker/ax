# AX Resilient Memory: performance (Phase H.6)

Measured 2026-12-03 on the machine of [BASELINE.md](BASELINE.md): Apple M4
Pro, 48 GB, macOS (aarch64). **Debug profile** (`cargo test`, unoptimized):
release numbers are not measured and will be lower. Method:
`crates/ax-usage/tests/offline_perf.rs`, in process against a temporary
project with its own SQLite database; times from `Instant`, RSS from `ps`
(a snapshot, not a peak). Run it with
`cargo test -p ax-usage --test offline_perf -- --ignored --nocapture`.

## Before and after the Phase H fix

An idle preflight wrote `sync-state.json` (fsynced) on every turn. Since the
fix, an idle run is recorded only when it ends a failure streak.

| PERF-001: preflight sync, empty spool (500 runs) | Median | p95 | p99 | Max |
|---|---|---|---|---|
| Before | 10.97 ms | 13.03 ms | 16.98 ms | 37.0 ms |
| After | **0.42 ms** | **0.50 ms** | 0.56 ms | 32.0 ms (first, cold) |

Target p95 below 10 ms: **met** after the fix, in debug. For scale, the whole
`ax preflight` command takes 861 ms median in BASELINE.md, so the offline
check adds well under 0.1%.

## Measurements after the fix

| Id | What | Samples | Median | p95 | p99 | Max | Other |
|---|---|---|---|---|---|---|---|
| PERF-001 | preflight sync, empty spool | 500 | 0.42 ms | 0.50 ms | 0.56 ms | 32.0 ms | RSS 15.0 MB |
| PERF-002 | `status`, empty spool | 200 | 0.47 ms | 0.52 ms | 0.58 ms | 0.79 ms | |
| PERF-003 | publish one event (agent side) | 2000 | 14.1 ms | 18.0 ms | 19.9 ms | 28.1 ms | spool 1.0 MB for 2000 events |
| PERF-004 | `status`, 2000 queued | 50 | 134 ms | 145 ms | 154 ms | 154 ms | RSS 21.2 MB |
| PERF-005 | filtered listing, 2000 queued | 20 | 74 ms | 77 ms | 77 ms | 77 ms | |
| PERF-006 | preflight sync, 2000 queued | 1 | 83 ms | | | | budget 50 ms / 25 events; stopped after 3 (`budget_exhausted`) |
| PERF-007 | full import of the rest | 1 | 48.8 s | | | | 1997 events, **41 events/s** |
| PERF-008 | preflight sync, drained (2000 synced) | 200 | 0.45 ms | 0.54 ms | 0.63 ms | 0.67 ms | RSS 23.6 MB |

## PERF criteria (REQUEST.md section 15)

| Criterion | Status | Evidence |
|---|---|---|
| Negligible empty-queue overhead | MEASURED, met | PERF-001, PERF-008 |
| p95 below 10 ms on documented hardware | MEASURED, met (debug) | PERF-001 |
| Configurable preflight budget | TESTED | `preflight_budget_ms`, `preflight_max_events` (Phase F config tests); PERF-006 stops on it |
| Large queues never block preflight | MEASURED, met with a caveat | PERF-006: 83 ms with 2000 queued; it can overrun the budget by one import |
| Bounded batches and memory | MEASURED | `max_batch_size` 100; RSS 15 → 24 MB across 2000 events |
| Bounded retries | TESTED | receipt `attempts`, Phase C/D engine tests |
| No full-queue loading | TESTED | discovery bounded by the batch size; listings read at most 5000 files |
| Corruption-free concurrent publication | TESTED | `ten_agents_publish_concurrently`, `two_importers_and_online_writes_together_import_each_event_once` |
| No log floods | TESTED | `metrics::tests` (1, 2, 4, 8… repeats) |
| Before and after latency | MEASURED | the table above |
| Targets backed by measurements | MEASURED | this file |
| Full report fields | PARTIAL | median, p95, p99, max, throughput, disk, queue size, platform and method are here; peak memory and CPU are not measured |
