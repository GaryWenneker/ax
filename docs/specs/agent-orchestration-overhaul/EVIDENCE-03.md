# EVIDENCE-03: the orchestration service

Spec: [SPEC-03.md](SPEC-03.md) · Plan: [PLAN-03.md](PLAN-03.md)

Base: `a4302e29` (end of phase 02). Builds in this cloud container under the owner's "Allow all". The slim `ax-cli` is the headless build (`--no-default-features --features "minimal-grammars mimalloc replication"`).

## Tests

| Suite | Result |
|---|---|
| `cargo test -p ax-orchestrator` | **157 passed**, 0 failed, 1 ignored (pre-existing), after the review-round fixes. |
| `tests/service.rs` | **20 of 20**: l1–l13 (see PLAN-03 for which requirement each proves), r1–r4 from review round 1, r5 from round 2, r6–r7 from round 3. Two consecutive full runs green. |
| `cargo test -p ax-mcp --no-fail-fast` | **547 passed**, 0 failed (rerun after the review-round fixes) |
| `cargo clippy --no-deps -D warnings` (ax-orchestrator all targets, ax-mcp, headless ax-cli) | clean |

Assertions changed (none weakened):
- `registry.rs`: the table count is 19 instead of 18, because of the new `orch_service_lease` table.
- `module.rs` s1 and s4 and `settings_tool` m2: `autoStart` now defaults to on (SPEC-03 S2). s3 and m2 now set it to off to prove the value is read.

### Found by the tests while building

- **SQLITE_BUSY in `retry`.** The new single-transaction `retry` read before it wrote. Under a parallel run the read-to-write upgrade failed with `database is locked` (code 5), which the busy handler does not retry. The transaction now takes the write lock with its first statement, as `transition` already did. Seen RED once in six runs, then four green full runs.
- **`fire_startup` and one broken schedule.** `fire_startup` failed for every schedule when one schedule row did not parse, which blocked the whole scheduler component (`l10` RED). It now skips that row, and `tick` pauses and names it.
- **Orphans after a crash.** When a host process died, its agents kept running, because `kill_on_drop` stops only the direct child (`l6` RED). Fix: the executor records each run's process group with the host's identity. Recovery on the same host stops that group, after checking on Linux that the group leader belongs to that run (its `AX_RUN_ID` environment entry).

## Real processes ([evidence/smoke-03.sh](evidence/smoke-03.sh), [evidence/smoke-03.log](evidence/smoke-03.log))

| Step | Result |
|---|---|
| P1 `ax mcp remote serve` with the module off | 0 `orch_*` tables |
| P2 `ax settings set orchestration.enabled=true` while the server runs | Lease held by `remote-mcp-…` within seconds. `ax worker status` shows "running in …, heartbeat 99 ms ago". A queued run completes, with no other command. |
| P3 `ax schedule serve` next to it | `Standby { the service runs in remote-mcp-… }`. `--once` is refused. |
| P4 a 34 s agent, then a quick one | The quick one completes while the slow one is still running. |
| P5 SIGTERM to the server | Exit 0 after 31.8 s (30 s grace). The slow run is `cancelled`, the lease is released, no agent process is left. |
| P6 SIGKILL to the server during a run | The agent keeps running until recovery. The restarted server (its own publication lease, a check of `remote serve`, delayed the restart by 48 s) records `unknown_outcome`, stops the left-over tree, and creates no new run. |
| P7 `ax settings set orchestration.enabled=false` while the server runs | Lease not live; `service: not running`. The server exits 0 on SIGTERM. |

## Performance (debug build, same container)

| Measure | Value |
|---|---|
| Schedule delay with the only other slot busy (`l3`) | Fired and queued within 3 s, with a 2 s component cycle in production. The scheduler ran ≥ 3 steps with 0 failures during the long run. |
| `ax mcp remote serve`, idle project, RSS after 15 s | 154 MB with the module off; 160 MB with it on and the service leading (+6 MB) |
| Same, 30 s of idle activity (strace) | Off: 888 `pwrite64`, 66 `fsync`, 2,329 `pread64` (the server's own work). On: 931 `pwrite64`, 65 `fsync`, 3,590 `pread64`. That is +43 writes and +1,261 reads per 30 s for lease renewal and five components every 2 s. |
| Preflight | Unaffected: preflight reads no orchestration table; the service runs in the server process, not in preflight. |
| Recovery time after a crash | At most service lease (30 s) + run lease (30 s) after the host is back |

## Review rounds

| Round | Reviewer | Findings | Fixed |
|---|---|---|---|
| 1 | independent read-only subagent, the phase 03 diff | 16 | 16 |
| 2 | independent read-only subagent, the round-1 fixes | 4 (minor), 0 critical or important | 4 |
| 3 | independent read-only subagent, the round-2 fixes | 3 (1 medium-low, 2 low) | 3 |
| 4 | independent read-only subagent, the round-3 fixes (commit `e2206351`) | **0** | — |

Round 1 fixes, each with a test where one can prove it:
- **Service lease.** The leader tracks when it last renewed. If renewal fails, it keeps leading only while the lease is still fresh: renewed less than the lease minus two ticks ago. After that it stops claiming. A replica releases the lease and stands by. If the replication role cannot be read, the leader renews and stands by (fail closed). `l9`, `r3`.
- **Startup schedules fire once per service start, across processes.** A compare-and-set flag (`claim_flag`) replaces a read followed by a write.
- **Recovery.** `recover_expired` moves a run in one statement and checks the lease again. It skips paused runs. Runs stuck in `pending` are cancelled and runs stuck in `retrying` are queued again, so they never skip their gates. `r4`.
- **Orphans.** Recovery on the same host stops the recorded process group, but only after it proves the group belongs to the run. On Linux, the leader, or any live member of the group, must carry `AX_RUN_ID=<run>` in its environment. A pid that does not belong to the run is never signalled. `r1` (a real crash with the leader already reaped), `r2` (a stranger's process is left alone), `l6`.
- **Process groups after a normal exit.** The group is stopped after a normal exit too. Collecting output is bounded by 10 s, so a grandchild holding stdout cannot hang the worker. The recorded group is removed when the run ends.
- **Switching the module off** while a run is being prepared cancels it. The executor polls the module every 2 s.
- **Component steps.** A step listens for the stop signal, is aborted when it times out, and backs off after a failure. In a schedule tick, a broken row pauses that schedule. Only a disabled module or a storage error ends the tick.
- **Shutdown.** The hosts signal every supervisor as soon as SIGINT or SIGTERM arrives, then stop them in parallel, before waiting for the index. `ax schedule serve` and `ax server run` handle SIGTERM as well as Ctrl-C.
- **`retry`** is one transaction that writes first, so it cannot fail with SQLITE_BUSY.
- **`l7`** now asserts that the grace period was actually waited for (≥ 800 ms).

Round 2 fixes:
- **The lease is released only after the worker pool drained.** A run claimed while a stop arrived used to be counted too late, so the lease could be released while it still ran. `supervise` now waits for the pool's own "drained" mark, bounded by grace plus 15 s.
- **Startup schedules fire at most once per process**, also when the lease goes to another process and comes back.
- **The `--once` renewer retries a transient error.** It stops only when the lease is no longer this process's.
- **A cut-off orphan stop is finished later.** Every maintenance pass stops the still-recorded group of a run that is already `interrupted` or `unknown_outcome`. `r5` was RED before the fix (the group lived on) and is GREEN after it.

Round 3 fixes:
- **A retried run's live group is never stopped as an orphan.** The orphan stop takes the record in one statement, and only while the run is still `interrupted` or `unknown_outcome`. A retry deletes the previous attempt's record in its own transaction. `r6` was RED before the fix (the live attempt was killed) and is GREEN after it. `r7` covers the retry.
- **`--once` passes sweep recorded orphans too**, like the service's maintenance step.
- **The shutdown wait for the pool has a 30 s margin** over the grace period (was 15 s). That covers a claim in progress and the cancel writes.

The smoke run was repeated on the round-2 build. Every step gave the same result, and the log was replaced.

The loop ends here: round 4 found no defects. It checked every caller of the orphan stop, the retry transaction (it writes first, and the delete is in the same transaction), and RETURNING support (bundled SQLite 3.46).

## Limitations and unresolved issues

1. **Windows:** process-tree stopping uses `taskkill /T` then `/F`. It is not tested here (AOO-03-13), and there is no job object.
2. **A panic in the supervisor task itself** stops that project's service until the host restarts (AOO-03-14). Component steps are isolated.
3. **Orphan stopping after a crash** works on the same host only. On Linux it is pid-reuse safe. Without `/proc` (macOS), it reads the leader with `ps -E`. If the leader is gone there, nothing is stopped, and the left-over agents run until they end on their own.
4. **Takeover takes up to 60 s** after a crash: the service lease plus the run lease. A graceful stop releases the lease at once.
5. **`ax mcp remote serve` refuses to restart** for some time after a SIGKILL, because of its own publication lease. That predates this phase.
6. **Hosts:** only `ax mcp remote serve` and `ax server run` host the service. A machine that runs neither needs `ax schedule serve`.
7. **Concurrency is per project.** There is no machine-wide limit across projects yet.
