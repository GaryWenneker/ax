# PLAN-04: execution engine correctness

Spec: [SPEC.md](SPEC.md) (N7, N11, N12) · Previous: [PLAN-03](PLAN-03.md) · Next: [PLAN-05](PLAN-05.md)

Plan id in ax: `aoo-plan-04`. Depends on: PLAN-03.

Fixes: OD-05, OD-09, OD-10, OD-12, OD-14, OD-18, OD-20, OD-21, OD-22, OD-28, OD-30, OD-31, OD-36, OD-37, OD-40, OD-42.

## Requirements

- [ ] **AOO-04-01** Every stored text passes ax-usage `redact` at the repository boundary: log, output, error, snapshot, event payload, audit detail. `crates/ax-orchestrator/src/redact.rs` is removed.
  - *Acceptance:* a leak test runs a fake vendor that prints 10 secret shapes. Every column of every `orch_*` table is scanned, giving 0 matches. This is RED on `7938f5bc` via `orch_runs.output` (S8).
- [ ] **AOO-04-02** Every worker write takes a `Fence`, and a lower token is refused. Human writes are the `*_by_person` functions.
  - *Acceptance:* a test with two workers and a stale token tries snapshot, log, finish, cancel and retry. Each write by the stale worker is refused, and the row is unchanged.
- [ ] **AOO-04-03** `retry`, `create_run` (insert plus transition) and `recover_expired` are each a single transaction. `recover_expired` re-checks the lease in its UPDATE.
  - *Acceptance:* fault-injection tests abort between statements and find no run in `retrying` or `pending` afterwards.
  - *Acceptance:* a heartbeat that renews between select and update is not fenced out.
- [ ] **AOO-04-04** `pending` and `retrying` are covered by recovery.
  - *Acceptance:* a run left in either state by a crash is moved to `queued` (if never claimed) or `interrupted` within one recovery pass.
- [ ] **AOO-04-05** Cancel racing a normal exit ends as `cancelled` when the cancel was recorded first, keeping the output. It never errors.
  - *Acceptance:* a deterministic test with a barrier between cancel and exit gives a terminal state, no Err, and output stored.
- [ ] **AOO-04-06** The runtime and vendor are resolved before claim. A missing or unknown vendor rejects at queue time with `failed: no runtime for vendor '<v>'`.
  - *Acceptance:* S6 shows no run in `preparing`, and the error text has no double space.
- [ ] **AOO-04-07** The heartbeat runs from claim to finish, including `preparing`. Git and process calls are async (`tokio::process`). No synchronous `std::process` call remains in `exec.rs`.
  - *Acceptance:* a context provider that sleeps 3 × lease does not lose the lease.
  - *Acceptance:* `grep -n "std::process::Command" crates/ax-orchestrator/src/exec.rs` returns nothing.
- [ ] **AOO-04-08** Prompt and context go to the vendor through stdin or a 0600 temp file, never argv.
  - *Acceptance:* the fake vendor asserts that argv contains no prompt text, and a 1 MB context succeeds.
- [ ] **AOO-04-09** Process lifecycle:
  - Unix: SIGTERM, a grace period (default 10 s), then SIGKILL to the group.
  - Windows: a job object with kill-on-close.
  - All exit paths, including errors, kill the group.
  - *Acceptance:* a fake vendor that spawns a grandchild and ignores SIGTERM: after cancel, the timeout and an error return, no process with the run's marker env var remains (Unix test; Windows test behind `cfg(windows)` in CI).
- [ ] **AOO-04-10** Log lines are buffered per run with an in-memory sequence and flushed in batches. A flush error fails the run with `log store failed` instead of being dropped.
  - *Acceptance:* two streams printing 10,000 lines each store 20,000 rows with contiguous sequences.
- [ ] **AOO-04-11** Worktrees are removed (`git worktree remove --force` plus prune) when the run ends, unless `keepWorktree` is set or the run failed with changes. Prune removes the rest.
  - *Acceptance:* after 5 runs, `git worktree list` shows only kept ones.
- [ ] **AOO-04-12** Prune clears `snapshot_hash` together with `snapshot`. Replay of a pruned run is refused at request time.
  - *Acceptance:* test. AO-11-03: retention reads the existing retention setting.
- [ ] **AOO-04-13** `claim()` honours `not_before`. The `Paused` state is either reachable (pause and resume a run) or removed from the enum and the concurrency count.
  - *Acceptance:* tests for both.

## Old and new behaviour

| Action | Before | After |
|---|---|---|
| Secret printed by an agent | stored in `output` | `[redacted]` |
| Agent with no vendor | stuck in `preparing` | refused at queue time |
| Prompt | in argv | stdin |
