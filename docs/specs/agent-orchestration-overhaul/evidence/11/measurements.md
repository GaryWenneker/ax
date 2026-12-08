# Phase 11 measurements (11-E)

SPEC-11 U9, AOO-11-09, 11-10 and 11-22. Raw numbers: [measurements.json](measurements.json) (the run below), [measurements-fix.json](measurements-fix.json) (the fix batch), [measurements-run-1.json](measurements-run-1.json) and [measurements-run-2.json](measurements-run-2.json) (two earlier full runs of the same driver, before the small-project and module-on steps were added).

## How they were taken

```bash
export CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 AX_SKIP_WEB_BUILD=1
cargo build -p ax-cli --no-default-features --features "minimal-grammars mimalloc replication" --target-dir target-dev
WORK=<empty scratch dir> AX_BIN=target-dev/debug/ax TARGET_DIR=target-dev \
  bash docs/specs/agent-orchestration-overhaul/evidence/11/measure.sh
```

- [measure.sh](measure.sh) copies HEAD (`git archive`) into `WORK`, indexes it, and runs every step with `HOME` and `AX_HOME_DIR` in `WORK`. No network call and no paid runtime: the agent run uses `evidence/fake-claude.sh`.
- The orchestration numbers come from `crates/ax-orchestrator/tests/measure.rs`. Its two tests are `#[ignore]`, so a plain `cargo test` does not run them. The driver runs them with `--ignored`.
- **Machine:** a Linux cloud container, 4 vCPU, 16 GB. Only Linux was measured.
- **Build:** commit `217ecc48` plus this slice's uncommitted test and evidence files, which change no product code. The binary is `ax 2026.3.0 (headless)`, dev profile (debug, unoptimized), slim features.
- **Baseline:** AUDIT §5. It used the same profile (debug) but default features, and the repository as it was then. The slim build was used here because the full build may not be built under `slim-ax-only`. So the before and after columns are the same profile, not the same binary or the same graph.
- Timing varies between runs. For example, the median preflight with the module off was 1.26 s in run 2 and 1.47 s here. Counts do not vary.

## Before and after (AOO-11-10, 11-22)

| Measure | AUDIT §5 (before) | 11-E (after) | Target (SPEC.md) | Verdict |
|---|---|---|---|---|
| Index of the repository (`ax init .`) | 505.5 s, 376 MB; 23,955 nodes, 150,508 edges | 662.0 s, 430 MB; 26,712 nodes, 186,456 edges, 148.2 MB store | none | for reference (the graph grew 12% in nodes, 24% in edges) |
| Preflight, module off, median of 5 | 1.16 s, 148–151 MB, 193,004 bytes | 1.47 s (run 2: 1.26 s), 175 MB, 194,902 bytes | at most 5% over the baseline median; 0 extra `orch_*` reads | 11-E: +27% (run 2: +9%), not like-for-like (graph and features differ). **Fix batch, like-for-like: met**: +3.5% at HEAD, −2.4% after the fix batch (see below). A profile shows no orchestrator code running with the module off. |
| Preflight, module on, median of 5 | none | 1.39 s, 172 MB | same as off; never reads orchestration tables | met for timing (within the spread of the off runs). No `orch_*` table existed before the first orchestration call. Reads were not traced. |
| 4 concurrent preflights, 3 rounds | none | median 1.89 s, max 2.05 s, 180 MB | none | recorded |
| `ax agent list`, 1 agent, 1-file project | 0.05 s, 66 MB | 0.07 s, 70 MB (median of 3) | none | recorded |
| `ax agent run` with the fake Claude, 1-file project | 0.11 s, 76.5 MB | 1.15 s, 140 MB (median of 3) | none | Fix batch: 0.94 s (HEAD 1.04 s). About 90% of the time builds the run context through the preflight engine (SPEC-05 X20, SPEC-08 C7), mostly the tokenizer start-up. The AUDIT run built no such context. By design; not changed. |
| `ax schedule serve --once`, 1-file project | 0.07–0.09 s, 67–68 MB | 0.08 s, 73 MB | none | unchanged |
| Idle `ax schedule serve`, 30 s, 1-file project | 16 `pwrite64`, 90 `pread64`, 0 `fsync` | 86 `pwrite64`, 1,067 `pread64`, 4 `fsync` | at most 1 write statement per tick with an empty queue | 11-E: **not met**, 5 write statements per tick (4 empty claims and 1 lease renewal). **Fix batch: met**, 1 per tick (see below). System calls stay at about 66 `pwrite64`. They belong to the lease renewal, which the AUDIT build did not have. |
| Idle, the repository with 101 agents | none | 88 `pwrite64`, 738 `pread64`, 4 `fsync` | as above | as above |
| `ax agent list`, 101 agents (repository) | none | 0.13 s median, 74 MB | none | recorded |
| Heartbeat write, two busy slots beside `ax sync` | not measured | p95 5.84 ms, max 536 ms | p95 under 250 ms with `ax sync` running | **met** (cadence differs, see below) |
| Scheduler tick while N runs execute | not measured | not measured | p95 under 1 s | **Fix batch: met**, p95 lateness 3 ms with 2 busy slots (see below). |
| Log writes batched | not measured | not measured here (`fence.rs` `logs_are_stored_whole_in_batches` checks no lost lines) | at most 1 transaction per 250 ms per run | Fix batch: **not met at HEAD** (50 transactions, 13–64 ms apart); **met after the fix** (5 transactions, 251–252 ms apart). |
| Orchestration RSS overhead of the host | not measured | not measured | under 30 MB with 2 idle slots | **Fix batch: met**, about +1.2 MB on `ax mcp remote serve` (see below). |

## Contention (AOO-11-09)

Two slots on the indexed copy's `.ax/ax.db`, opened with ax-db's connect options (WAL, 180 s busy timeout), for 120 s each.

- Each slot runs a loop. It creates a run, claims it, writes `running`, sends a heartbeat every 500 ms for 2 s, and finishes the run.
- The service lease is renewed every 2 s.
- "Beside `ax sync`" means that during the same 120 s a loop appends a comment line to 40 source files and runs `ax sync`.
- These are the production functions (`create_run`, `claim_next_within`, `heartbeat`, `renew_lease`, `finish`). The loop around them is the harness's own, not the service's.
- The heartbeat cadence is 500 ms instead of the production `lease / 3` (10 s), to get more samples.
- The run lease is 30 s, the production default. The master spec's 60 s is C4.

| | Alone | Beside `ax sync` |
|---|---|---|
| Runs completed | 118 | 118 |
| `create_run` p50 / p95 / max | 29.3 / 37.1 / 46.4 ms | 32.2 / 46.9 / 77.7 ms |
| Claim p50 / p95 / max | 1.30 / 3.48 / 9.7 ms | 1.33 / 4.77 / 35.9 ms |
| Heartbeat p50 / p95 / max (samples) | 0.75 / 1.71 / 13.8 ms (472) | 0.72 / 5.84 / 536 ms (468) |
| Service lease renewal p50 / p95 / max | 0.79 / 1.46 / 4.1 ms | 0.79 / 1.89 / 331 ms |
| Lost leases | 0 | 0 |
| Busy errors (SQLITE_BUSY) in the orchestrator | 0 | 0 |
| Other errors | 0 | 0 |
| `ax sync` passes in the window | none | 5, 24.6–28.0 s each, all exit 0 |

The two earlier runs agree:
- run 1: claim p95 3.09 ms, heartbeat p95 3.76 ms, 0 lost, 0 busy;
- run 2: claim p95 2.83 ms, heartbeat p95 6.90 ms, 0 lost, 0 busy.

**One sync was refused in run 1.** One of its 7 `ax sync` passes failed after 0.93 s with *The index is busy: another process is writing to it*, which is SQLite's *database is locked*. It came back well inside ax-db's 180 s busy timeout, which suggests a lock error that does not wait, such as a read transaction that is turned into a write. The cause was not investigated. This is contention on the indexer's side, not the orchestrator's, and N14's threshold does not count it. It is listed for the fix batch. Run 2 and this run saw none (6 and 5 passes). The fix batch found the cause and fixed it (see below).

### N14 decision (measured)

The N14 threshold has three parts: p95 claim latency over 250 ms, p95 heartbeat latency over 250 ms, or any lost lease, while `ax sync` runs. In three runs of 120 s, none was crossed:
- p95 claim was at most 4.77 ms;
- p95 heartbeat was at most 6.90 ms;
- no lease was lost.

**Decision: run state stays in `.ax/ax.db`.** It does not move to `.ax/orchestration.db`.

Limits of this evidence:
- a debug build in this container;
- sync passes of 40 changed files, not a full re-index;
- two slots;
- 120 s per run;
- single heartbeats of up to 536 ms were seen.

The decision is recorded as a draft revision of N14 in [../../SPEC-11-revision-note.md](../../SPEC-11-revision-note.md) (C2, Q11-7), for the owner's approval. Phase 12 runs the harness again as the final evidence (C3, Q11-9).

## Fix batch (after 11-E)

Raw numbers: [measurements-fix.json](measurements-fix.json). Same machine, profile and slim features as above. "Before" is HEAD 03b745a5 and "after" is that commit plus the fix batch. Only Linux was measured.

```bash
export CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 AX_SKIP_WEB_BUILD=1
cargo build -p ax-cli --no-default-features --features "minimal-grammars mimalloc replication" --target-dir target-dev
cargo test -p ax-orchestrator --test idle_writes --target-dir target-dev
cargo test -p ax-orchestrator --test fence --target-dir target-dev -- --nocapture log_writes_are_at_most_one_transaction_per_250_ms
AX_MEASURE_SECS=30 cargo test -p ax-orchestrator --test measure --target-dir target-dev -- --ignored --exact measure_tick_latency --nocapture
```

**`ax sync` refused with *the index is busy*.** The cause was two deferred transactions in the indexer that read before they write. In WAL mode, SQLite cannot upgrade a transaction that holds a read snapshot while another process writes. It returns *database is locked* at once and ignores the busy timeout.
- ax-db's node, edge and file writes began with a plain `BEGIN`. Their first `INSERT INTO nodes` fires the FTS5 triggers, and FTS5 first reads its own tables.
- The policy import reads the stored rules and then writes.

Both now use `BEGIN IMMEDIATE`. The test ran 15 `ax sync` passes of 40 changed files while another process ran short write transactions on the same store (held 0–30 ms, 1 ms apart). HEAD refused 14 of 15 passes. After the fix, 0 of 15 were refused, but each pass took 86–160 s because the other writer held the lock almost all the time. The orchestrator's own transactions were audited and all write first. They now start with `BEGIN IMMEDIATE` as well.

**Idle writes.** Every 500 ms the worker pool ran the claim `UPDATE` in a write transaction, even with nothing queued. That made 5 write statements per 2 s tick, the lease renewal included. The claim now first checks whether a run is waiting. After the fix, `idle_writes.rs` counts 4 write statements in 4 ticks, all lease renewals; HEAD had 20.

In 30 s idle the system calls hardly change: 67 `pwrite64` before, 66 after. The empty claims matched no row, so they wrote no WAL frame. The remaining writes are:
- 38 to `ax.db-wal`, 2 for each committed lease renewal;
- the start-up writes to `usage.db` and the `-shm` files.

**Log batching.** A run's log lines were stored as soon as 200 lines were buffered. 10,000 lines in bursts took 50 transactions, 13–64 ms apart. Stores are now at least 250 ms apart, with a batch of up to 5,000 lines. The same input takes 5 transactions, 251–252 ms apart, and every line is kept in order.

**Scheduler tick.** Production timing: a 2 s tick, and each component every 2 s. 2 slots were busy with runs for the whole 30 s window. Lateness is how much later than its interval a step ended. 15 samples per component:

| Component | p50 | p95 | max |
|---|---|---|---|
| Scheduler | 2 ms | 3 ms | 3 ms |
| Events | 3 ms | 5 ms | 5 ms |
| Workflows | 2 ms | 2 ms | 3 ms |
| Maintenance | 3 ms | 4 ms | 4 ms |
| Lease renewal | 2 ms | 3 ms | 3 ms |

The slowest single step took 9 ms. This was not measured beside `ax sync`.

**Host RSS.** Measured on `ax mcp remote serve` for the 1-file project, with 2 slots, idle for 20 s, 3 runs each. `ax server run` needs a replication config, so it was not used.
- Module off: 156–161 MB.
- Module on: 151–163 MB.
- The median difference is about +1.2 MB, and the high-water mark about +3 MB.

**Preflight with the module off, like-for-like.** Both binaries were slim debug builds made with the same command:
- the AUDIT commit 7938f5bc;
- this tree.

Each ran on its own indexed copy of one snapshot (`git archive HEAD`), with the same home and the module off. Each had 1 warm-up, then 9 alternating rounds. The output was the same size (195,042 bytes).

| Comparison | Baseline median | Compared median | Difference |
|---|---|---|---|
| Baseline against HEAD | 1.15 s | 1.19 s | +3.5% |
| Baseline against the fix batch | 1.24 s | 1.21 s | −2.4% |

A callgrind profile with the module off shows no orchestrator function running. Building the CLI's orchestration subcommands and reading its settings cost under 0.05% of the instructions. The earlier +27% came from comparing different graphs and features.

**`ax agent run`, 1-file project.** It took 0.93–1.07 s at HEAD and 0.93–0.96 s after the fix batch. About 90% of the instructions build the run context through the preflight engine, and the o200k tokenizer start-up is the largest part of that. A plain `ax preflight` on the same project also takes about 1.0 s. The AUDIT run built no context, so this cost comes from the design, not from a defect. It was not changed. The cost in a release build was not measured.

## Large history and event volume (AOO-11-22)

A new store with:
- 200 agents;
- 100,000 finished runs over one year, each with one ledger row (written in one transaction);
- 10,000 events of one custom type, which one debounced event schedule listens to.

Each read was timed 20 times.

| Read | p50 | p95 | max |
|---|---|---|---|
| Agent list (200) | 7.9 ms | 8.9 ms | 9.2 ms |
| Runs, first page of 100 | 5.0 ms | 6.3 ms | 6.7 ms |
| Runs, one agent | 5.6 ms | 6.2 ms | 6.3 ms |
| Runs, one state (`failed`) | 71.1 ms | 85.7 ms | 89.2 ms |
| Runs, text query (`instr` over id, agent, reason) | 358 ms | 421 ms | 424 ms |
| Run counts (health) | 40.6 ms | 50.1 ms | 50.2 ms |
| Budget report | 331 ms | 419 ms | 459 ms |
| Health model read | 43.6 ms | 50.9 ms | 62.4 ms |
| Event emit (10,000) | 0.72 ms | 1.00 ms | 20.4 ms |

Handling the 10,000 events took 70.0 s in 50 passes of the events engine, about 7 ms per event. Writing the history took 14.9 s and creating the agents 3.6 s. The store was 55.6 MB.

No spec target names these reads (checked again in the fix batch). They are recorded for phase 12. The text query, the budget report and event handling are the slowest at this size.
