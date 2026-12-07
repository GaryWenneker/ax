# Phase 12 measurements (12-G)

SPEC-12 V6, G8, AOO-12-06; closes the measurement part of AOO-11-10 and R26, and measures N14 again (SPEC-11 revision note R1). Raw numbers: [measurements.json](measurements.json) (the whole run) and [measurements-raw/](measurements-raw/) (the files the driver wrote, plus the two test outputs below). Only Linux was measured.

## How they were taken

```bash
export CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 AX_SKIP_WEB_BUILD=1
cargo build -p ax-cli --no-default-features --features "minimal-grammars mimalloc replication orchestration" --target-dir target-dev
git archive HEAD | tar -x -C <src>        # a clean copy of the commit, see "Build" below
WORK=<empty scratch dir> AX_BIN=target-dev/debug/ax SRC=<src> TARGET_DIR=<own target dir> \
  bash docs/specs/agent-orchestration-overhaul/evidence/12/measure.sh
# and, in <src>:
cargo test -p ax-orchestrator --test idle_writes --target-dir <own target dir> -- --nocapture
cargo test -p ax-orchestrator --test fence --target-dir <own target dir> -- --nocapture log_writes_are_at_most_one_transaction_per_250_ms
```

- [measure.sh](measure.sh) is the phase-11 driver ([../11/measure.sh](../11/measure.sh)) with the same steps, profile and inputs, plus three additions:
  1. **Tick latency beside `ax sync`.** After the contention run beside `ax sync`, the same `ax sync` loop keeps writing the indexed copy's `.ax/ax.db` while [measure_tick_store.rs](measure_tick_store.rs) runs the orchestration service on that same store for 120 s. That test is `measure_tick_latency` of `crates/ax-orchestrator/tests/measure.rs` with one change: it takes the project at `AX_MEASURE_PROJECT` instead of a new temporary store. The driver copies it into the test folder of the source copy for the run and removes it afterwards; it is not part of the crate. The phase-11 tick test (a new store, alone, 30 s) also runs again.
  2. **RSS on `ax server run`** (Q12-11 (a)). `ax server init --role primary` writes a local Primary config for the 1-file project in the scratch home. `ax server run --config … --bind 127.0.0.1:9170 --push-port 0` starts **without any peer**: no replica, no discovery, no network call. The module is off, then on, with `maxConcurrency` 2 and no queued run (2 idle slots), 3 alternating rounds. After 20 s idle, `VmRSS` and `VmHWM` are read from `/proc/<pid>/status`, and the server is stopped with SIGTERM. The log shows the service `Running` with the module on and `Stopped { reason: "agent orchestration is off on this machine" }` with it off. Fallback (b), `ax mcp remote serve`, was not needed.
  3. **Load average.** The 1-minute load average is sampled every 5 s for the whole run, because other work shared this machine (see below).
- `setorch` also writes `orchestration.maxConcurrency: 2` (phase 11 used the default for the preflight steps; with the module off it is not read).
- Every ax step runs with `HOME` and `AX_HOME_DIR` in the scratch dir. No network call, no paid runtime (`evidence/fake-claude.sh`).

### Machine and build

- Linux cloud container, 4 vCPU, 16 GB. Only Linux was measured.
- Binary: `ax 2026.3.0 (headless)`, dev profile (debug, unoptimized), slim features plus `orchestration` (the feature is explicit since 12-C).
- **Product code: commit `bf65d478`.** The binary was built from that tree. The orchestrator tests ran from a `git archive` of `2a305c6a`, and the indexed project is a `git archive` of `6e103736` (the HEAD when the run started). Those two later commits change only `.github/workflows/ci.yml` and a `cfg` line in `crates/ax-orchestrator/tests/service.rs`, so the product code is the same in all three. The JSON's `uncommittedFiles: 29` counts the working tree of the checkout, which held another task's uncommitted fix batch at the time. None of it is in the binary or in the source copy the tests were built from.
- **Other load.** During the browser pass and the first minutes of this run, another task in the same checkout built and tested in its own target directory, which kept the load at about 4–5. It had stopped before the timed steps below. The 1-minute load average over the run had a median of 1.5 and a maximum of 5.7. It was about 4 during the preflights (still the tail of the 9-minute index), 0.5 during the RSS rounds, 0.7 during the contention run beside `ax sync`, and 1.2 during the tick run.
- **Baseline:** AUDIT §5, same profile (debug) but default features and the repository as it was then. As in phase 11, before and after share the profile, not the binary or the graph (R22).

## Against the SPEC.md targets

"EVIDENCE-11" is the value after the phase-11 fix batch where there is one ([../11/measurements.md](../11/measurements.md)), otherwise the 11-E run.

| Target (SPEC.md) | AUDIT §5 | EVIDENCE-11 | Phase 12 | Verdict |
|---|---|---|---|---|
| **Preflight, module off:** no regression over 5% median wall time; 0 extra `orch_*` reads | 1.16 s median, 148–151 MB, 193,004 bytes | 11-E 1.47 s (not like-for-like); fix batch like-for-like against the AUDIT commit: −2.4% | **1.17 s** median of 5 (1.07–1.24 s), 179 MB, 194,927 bytes; **0** `orch_*` tables after it | **met**: +0.9% against the AUDIT median. Not like-for-like (graph +12% nodes, slim features); the like-for-like comparison against the AUDIT binary was not repeated (it needs the build of `7938f5bc`, a separate yes). |
| **Preflight, module on:** same as off; never reads orchestration tables | not measured | 1.39 s, 172 MB | **1.04 s** median of 5 (0.93–1.10 s), 182 MB; **0** `orch_*` tables before the first orchestration call | **met** (within the spread of the off runs; reads were not traced, as in phase 11) |
| **Scheduler tick while N runs execute:** p95 under 1 s for N up to the slots, never blocked | not measured | p95 lateness 2–5 ms per component, 2 busy slots, new store, 30 s; not beside `ax sync` | Alone (new store, 30 s): p95 2–4 ms, max 5 ms. **Beside `ax sync` on the same store** (120 s, 2 busy slots the whole time, 7 sync passes in the window): p95 scheduler 4, events 15, workflows 3, maintenance 6, lease renewal 21 ms; max 634 ms (one lease renewal); slowest single step 14 ms | **met**, also beside `ax sync` (closes the open part of AOO-11-10) |
| **Heartbeat:** p95 write under 250 ms with `ax sync` running | not measured | p95 5.84 ms, max 536 ms | **p95 8.83 ms**, max 431 ms (464 samples beside `ax sync`); alone p95 2.08 ms | **met** (cadence 500 ms and lease 30 s, as in phase 11: R22, C4) |
| **Log writes:** at most 1 transaction per 250 ms per run; no lost lines | not measured | after the fix: 5 transactions, 251–252 ms apart | 5 transactions, gaps 250–252 ms; every line kept (`fence.rs` `log_writes_are_at_most_one_transaction_per_250_ms`, [raw](measurements-raw/log-batching-test.txt)) | **met** |
| **Idle host:** at most 1 write statement per tick with an empty queue (target 0) | 16 `pwrite64`, 90 `pread64`, 0 `fsync` in 30 s (no lease) | 4 write statements in 4 ticks (all lease renewals); about 66 `pwrite64` in 30 s | **4 write statements in 4 ticks**, all `UPDATE orch_service_lease` (`idle_writes.rs`, [raw](measurements-raw/idle-writes-test.txt)). System calls in 30 s: 1-file project 86 `pwrite64`, 1,045 `pread64`, 5 `fsync`; repository copy with 101 agents 160 `pwrite64`, 2,036 `pread64`, 8 `fsync` | **met** (1 per tick, the lease renewal; target 0 not reached, as in phase 11). See the note on system calls below. |
| **Memory:** orchestration RSS overhead of the host under 30 MB with 2 idle slots, measured against `ax server run` without the module | not measured | about +1.2 MB median VmRSS (+3 MB high-water mark) on `ax mcp remote serve` | **On `ax server run`:** off 144.1 / 146.4 / 153.5 MB, on 162.4 / 156.6 / 163.9 MB VmRSS. Median difference **+15.7 MB** VmRSS, **+6.2 MB** VmHWM | **met** (under 30 MB), on the host SPEC.md names (closes R26) |

No target was missed, so this run adds no defect.

### Notes on the table

- **Memory: +15.7 MB here against +1.2 MB in phase 11.** Different host (`ax server run` with a replication config, against `ax mcp remote serve`). The spread within one mode is about 9 MB (144–153 MB off), so with 3 rounds the difference is only roughly known. Its order of magnitude fits a running service with its tokio tasks, two SQLite pools, the worker pool and the lease loop. The high-water mark moves less (+6.2 MB). Both are well under the 30 MB target.
- **Idle system calls.** The 160 `pwrite64` / 8 `fsync` on the repository copy came from the first service start after 100 agents had just been created; the `fsync` count points to WAL checkpoints of those writes. A second 30 s idle run on the same copy, traced per file (`strace -y`), counted 78 `pwrite64`: 41 to `ax.db-wal`, 14 to `usage.db-wal`, 8 to each `-shm` file and 3 to `ax.db`. That is the phase-11 picture (88). The target counts write statements, and the statement test above shows one per tick.
- **Tick beside `ax sync`.** The 634 ms maximum is one gap between two stored lease heartbeats (that is, one renewal finished 634 ms late), while a sync pass held the write lock. Both runs were running 0.5 s after the service started, so the contention run's lease was not in the way. 58–59 intervals were measured per component in 120 s (one every 2 s), so no step was skipped.

## Contention again (N14, R1)

Same harness and settings as phase 11: two slots on the indexed copy's `.ax/ax.db` with ax-db's connect options (WAL, 180 s busy timeout), 120 s each, a heartbeat every 500 ms, a 30 s run lease, and the service lease renewed every 2 s. "Beside `ax sync`" means a loop that appends a comment line to 40 source files and runs `ax sync`, writing the same store.

| | Alone | Beside `ax sync` | Phase 11 beside `ax sync` (3 runs) |
|---|---|---|---|
| Runs completed | 118 | 116 | 118 |
| `create_run` p50 / p95 / max | 28.4 / 42.0 / 71.8 ms | 27.5 / 39.4 / 64.3 ms | 32.2 / 46.9 / 77.7 ms |
| Claim p50 / p95 / max | 1.81 / 6.31 / 10.8 ms | **1.47 / 4.28 / 14.9 ms** | p95 at most 4.77 ms |
| Heartbeat p50 / p95 / max (samples) | 0.89 / 2.08 / 13.8 ms (472) | **0.72 / 8.83 / 431 ms (464)** | p95 at most 6.90 ms, max 536 ms |
| Service lease renewal p50 / p95 / max | 0.99 / 1.34 / 3.2 ms | 0.85 / 4.03 / 79.9 ms | p95 1.89 ms, max 331 ms |
| Lost leases | 0 | **0** | 0 |
| SQLITE_BUSY in the orchestrator | 0 | 0 | 0 |
| Other errors | 0 | 0 | 0 |
| `ax sync` passes in the window | none | 7, 18.6–20.8 s each, all exit 0 | 5–7 per run |
| `ax sync` refused with *the index is busy* | | 0 of 13 passes in the whole run | 1 in run 1 (fixed in the fix batch) |

**N14 verdict: below the threshold.** R1's threshold is p95 claim over 250 ms, p95 heartbeat over 250 ms, or any lost lease while `ax sync` runs. Phase 12 measured p95 claim 4.28 ms, p95 heartbeat 8.83 ms and no lost lease. Single heartbeats of up to 431 ms still occur, as in phase 11 (536 ms), and stay far inside the 30 s lease. **Run state stays in `.ax/ax.db`**; nothing reopens the move to `.ax/orchestration.db`. R1 can be decided by the owner on these numbers (Q12-2). The limits of phase 11 still apply: a debug build in this container, sync passes of 40 changed files (not a full re-index), two slots, 120 s, a 500 ms heartbeat cadence.

## Other numbers of the phase-11 harness (no target)

| Measure | AUDIT §5 | EVIDENCE-11 | Phase 12 |
|---|---|---|---|
| Index of the repository (`ax init .`) | 505.5 s, 376 MB; 23,955 nodes, 150,508 edges | 662.0 s, 430 MB; 26,712 nodes, 186,456 edges, 148.2 MB store | 564.7 s, 428 MB; 26,949 nodes, 188,578 edges, 149.7 MB store |
| 4 concurrent preflights, 3 rounds | none | median 1.89 s, max 2.05 s, 180 MB | median 1.29 s, max 1.42 s, 184 MB |
| `ax agent list`, 1 agent, 1-file project | 0.05 s, 66 MB | 0.07 s, 70 MB | 0.08 s median of 3, 76 MB |
| `ax agent run` with the fake Claude, 1-file project | 0.11 s, 76.5 MB | 0.94 s (fix batch) | 1.00 s median of 3 (0.84, 1.00, 2.19 s), 142 MB |
| `ax schedule serve --once`, 1-file project | 0.07–0.09 s, 67–68 MB | 0.08 s, 73 MB | 0.08 s median of 3, 76 MB |
| `ax agent list`, 101 agents (repository) | none | 0.13 s, 74 MB | 0.10 s median of 5, 77 MB |
| Large history (200 agents, 100,000 runs, 10,000 events): p95 agent list / first page / one agent / state filter / text query / run counts / budget report / health read / event emit | none | 8.9 / 6.3 / 6.2 / 85.7 / 421 / 50.1 / 419 / 50.9 / 1.00 ms | 7.1 / 4.8 / 4.3 / 56.9 / 302 / 38.5 / 366 / 55.0 / 1.02 ms |
| Handling 10,000 events (50 passes) | none | 70.0 s | 55.3 s |

The one slow `ax agent run` (2.19 s) is a single sample; the other two were 0.84 and 1.00 s.

## Not measured

- **A like-for-like preflight against the AUDIT binary** (`7938f5bc`). Phase 11's fix batch did this; repeating it needs that build, which needs the owner's yes (Q12-10). The table compares with the AUDIT figure instead, as phase 11's first run did.
- **Reads of `orch_*` tables during a preflight.** As in phase 11, the check is that no `orch_*` table exists before the first orchestration call, not a trace of reads.
- **Windows and macOS.** Linux only (V5).
- **A release build.** Debug only, as the baseline.

## Run again after the fix batch

The fix batch (`7b56b817`, `0c706d84`) changed read and ledger queries (RD-1, RD-4) and ax-memory transactions (RD-8), so the whole driver ran again on the product code of `f65a69b6` (the binary of the final gate run; `3ff0bb00` to `f65a69b6` add only tests and docs). Same machine and profile, same command as above with `SRC` the repository; the one uncommitted file was a test (`tests/service.rs`, the l14 change of `70a9e28b`). Load: 1-minute load average median 1.0, max 1.8; nothing else ran. Raw numbers: [measurements-after-fixes.json](measurements-after-fixes.json).

| Target (SPEC.md) | First run (`bf65d478`) | After the fix batch (`f65a69b6`) | Verdict |
|---|---|---|---|
| Preflight, module off (≤ 5% over AUDIT 1.16 s; 0 `orch_*` reads) | 1.17 s | **0.99 s** median of 5 (0.94–1.06 s), 184 MB, 195,002 bytes | met |
| Preflight, module on | 1.04 s | **1.05 s** median of 5 (0.97–1.11 s), 184 MB | met |
| Scheduler tick, p95 under 1 s | alone p95 2–4 ms; beside `ax sync` p95 3–21 ms, max 634 ms | alone p95 2–5 ms, max 6 ms; **beside `ax sync`** (120 s, 2 busy slots, 59 intervals per component): p95 scheduler 2, events 11, workflows 2, maintenance 4, lease renewal **231** ms; max 532 ms (lease renewal); slowest single step 26 ms; 0 lease read errors | met |
| Heartbeat, p95 write under 250 ms beside `ax sync` | p95 8.83 ms, max 431 ms | **p95 42.82 ms**, max 732 ms (458 samples); alone p95 1.78 ms | met |
| Log writes | 5 transactions, 250–252 ms apart | not run again (no change to the log path) | met (first run) |
| Idle host | 4 statements in 4 ticks | not run again as a test; system calls in 30 s with 101 agents: 158 `pwrite64`, 2,059 `pread64`, 5 `fsync` | met (first run) |
| Memory, RSS overhead under 30 MB on `ax server run` | +15.7 MB VmRSS, +6.2 MB VmHWM | off 145.8 / 153.6 / 159.6 MB, on 158.5 / 154.6 / 149.9 MB: median difference **+1.0 MB** VmRSS, **+2.9 MB** VmHWM | met |

Contention (N14), beside `ax sync`, against the first run: claim p95 6.28 ms (4.28), create p95 43.63 ms (39.42), max 449.78 ms (64.26); service lease renewal p95 19.06 ms (4.03), max 530.2 ms (79.94). Every run kept its lease.

Notes:

- The spread beside `ax sync` is wider than in the first run (heartbeat p95 42.8 against 8.8 ms, lease renewal p95 231 against 21 ms in the tick run). Every value is still under its target. The fix batch did not touch the heartbeat, lease or claim statements; a sync pass holding the write lock is the cause the first run also showed. Whether the wider spread is the fix batch or run-to-run variance is not known from two runs (pink gate, 12-P7).
- The memory difference moved from +15.7 to +1.0 MB. With about 9–14 MB spread within one mode over 3 rounds, both runs say only that the overhead is well under 30 MB.
