# PLAN-05: scheduler host and workers

Spec: [SPEC.md](SPEC.md) (N4, N5, N6, N14) · Previous: [PLAN-04](PLAN-04.md) · Next: [PLAN-06](PLAN-06.md)

Plan id in ax: `aoo-plan-05`. Depends on: PLAN-04.

Fixes: OD-02, OD-03, OD-04, OD-13, OD-24, OD-25, OD-35, OD-41, OA-03.

## Requirements

- [ ] **AOO-05-01** One service function `host::run(ctx, HostOptions, shutdown)` in `ax-orchestrator`. `ax server run` starts it when the module is on. `ax schedule serve` calls it in the foreground.
  - *Acceptance:* `grep -n "schedule::tick\|work_once" crates/ax-cli` finds no call outside the alias.
  - *Acceptance:* `ax server run` with the module on shows `host: running` in status.
- [ ] **AOO-05-02** The scheduler tick never awaits a run. Runs execute in a bounded worker pool (`orchestration.workers`, default 2).
  - *Acceptance:* with 2 slots and 3 queued 60 s fake runs, 2 run in parallel, the third waits, and tick latency stays under 1 s throughout (measured).
- [ ] **AOO-05-03** Errors on one item never end the host. Each tick step catches its error, logs it with the item id, and continues. A corrupt schedule is marked `invalid` and skipped.
  - *Acceptance:* a test inserts a corrupt schedule body and gets: the other schedules fire, the corrupt one shows `invalid` with the parse error.
  - *Acceptance:* SQLITE_BUSY injected into a heartbeat makes the run retry the heartbeat inside the lease, and the host keeps running.
- [ ] **AOO-05-04** Single scheduler per project: a scheduler lease row (owner, expiry, fencing) is taken at start and renewed. A second host or `serve` exits with "scheduler held by <owner> until <time>". The Replica check fails closed.
  - *Acceptance:* a two-process test gives exactly one tick owner.
  - *Acceptance:* with Replace overlap, a fire time produces exactly one run.
  - *Acceptance:* a replication status read error refuses to schedule.
- [ ] **AOO-05-05** The missed-run decision uses the fire's due time against an unblocked tick. New schedules default to `RunOnce` (Q6).
  - *Acceptance:* a 5-minute run on a 1-minute schedule with `RunOnce` gives one catch-up run after it, not zero (RED on `7938f5bc`).
- [ ] **AOO-05-06** Catch-up after a long outage plans the latest `catchUpLimit` fire times, not the oldest.
  - *Acceptance:* a 30-day outage on a per-minute cron with limit 3 gives the 3 most recent times.
- [ ] **AOO-05-07** Overlap, start, end and concurrency apply to every trigger kind (time, event, manual trigger, workflow node), checked atomically with the insert.
  - *Acceptance:* a test with a burst of 10 events against overlap `skip` gives 1 run.
- [ ] **AOO-05-08** Debounce is trailing-edge per key: the last event in a quiet window fires once.
  - *Acceptance:* a burst across a window boundary fires once.
- [ ] **AOO-05-09** Graceful shutdown on SIGINT and SIGTERM (Windows: Ctrl-C and the service stop):
  - stop claiming;
  - wait up to `orchestration.shutdownGraceSecs` (default 30);
  - then cancel, which kills the process groups;
  - release the scheduler lease.
  - *Acceptance:* a test sends SIGTERM during a run, then sees no orphan process and the run in `cancelled` or `completed`, never `running`.
- [ ] **AOO-05-10** Workflows advance inside the host on run completion and on a tick, without blocking.
  - *Acceptance:* the existing `tests/workflows.rs` stay green under the host.
  - *Acceptance:* the example workflow (old AO-6-10) runs end to end with fake vendors.
- [ ] **AOO-05-11** Heartbeat interval is 10 s with a 60 s lease, configurable. Heartbeat and claim latency are recorded as metrics in the run.
  - *Acceptance:* the run detail shows p50 and p95 heartbeat latency. These numbers feed N14 in PLAN-12.

## Old and new behaviour

| Action | Before | After |
|---|---|---|
| Where the scheduler runs | `ax schedule serve` only | `ax server run`; `serve` is an alias |
| A run longer than 90 s on a `Skip` schedule | the next fire is dropped silently | the next fire runs on time (parallel slot) or follows the overlap policy |
| A corrupt schedule | kills the scheduler | marked `invalid` |
