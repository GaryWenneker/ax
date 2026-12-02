# PLAN-03: service lifecycle and scheduler

Spec: [SPEC.md](SPEC.md) (N4–N7, N14) · Detail spec: [SPEC-03.md](SPEC-03.md) · Evidence: [EVIDENCE-03.md](EVIDENCE-03.md) · Previous: [PLAN-02](PLAN-02.md) · Next: [PLAN-04](PLAN-04.md)

Plan id in ax: `aoo-plan-03`. Depends on: PLAN-02.

Numbering: this is the owner's phase 03, "Service Lifecycle and Scheduler". It takes the rows of the former PLAN-05 (scheduler host and workers) and the supervision rows handed over from phase 02. The former PLAN-03 (definition store) is now [PLAN-04](PLAN-04.md).

Fixes: OD-02, OD-03 (structurally), OD-04, OD-09, OD-13 (in part), OD-14, OD-20, OD-21, OD-22, OD-24, OA-03.

A box is ticked only with the evidence named in [EVIDENCE-03.md](EVIDENCE-03.md).

## Requirements

- [x] **AOO-03-01** One service component, `ax_orchestrator::service::Supervisor`, hosted by `ax mcp remote serve` and `ax server run` for each project they serve. `ax schedule serve` is its foreground diagnostic mode; `--once` does one pass.
  - *Acceptance:* `orchestration_host::Services` is started in both hosts. Smoke P2: the service runs inside the remote server with no command. Smoke P3: the CLI mode stands by.
- [x] **AOO-03-02** It starts automatically when the module is switched on (with `autoStart`, default on) and stops when it is switched off, with no restart of the host.
  - *Acceptance:* `l1`, `l2`; smoke P2 and P7.
- [x] **AOO-03-03** Separate components: scheduler, event processor, workflow engine, maintenance (recovery, pruning), a worker pool over the durable queue, and health reporting. A long run never blocks the scheduler or the events.
  - *Acceptance:* `l3`: a schedule fires within 3 s while the only other slot runs a 30 s agent, and the scheduler keeps ticking. Smoke P4.
- [x] **AOO-03-04** Bounded concurrency with backpressure. The project maximum is counted inside the claim, so no two processes take the last slot.
  - *Acceptance:* `l4` (never more than 2 at once, all 5 complete); `r4` from phase 02 (one winner among 4 concurrent claims).
- [x] **AOO-03-05** One service per project across processes: a service lease with a fencing token; standby and takeover.
  - *Acceptance:* `l5`: the second process stands by; 5 fire times give 5 runs; takeover after a stop. `r3`: takeover after a crash. Smoke P3.
- [x] **AOO-03-06** Heartbeat renewal from claim to finish, in its own task, tolerant of transient database errors.
  - *Acceptance:* `l11` (preparation 3× the lease, never interrupted); `l12` (a writer holds the lock for 2 s and the run still completes).
- [x] **AOO-03-07** Recovery never re-executes work with an unknown outcome: an expired lease becomes `interrupted` or `unknown_outcome`, atomically, with the lease re-checked. The process tree a crashed host left behind is stopped. Runs stuck in `pending` or `retrying` are re-queued. `retry` is one transaction.
  - *Acceptance:* `l6`, `r1`, `r2`, `r4`; smoke P6 (after a SIGKILL: `unknown_outcome`, the left-over tree stopped, no new run); `one_claim_wins_and_a_stale_worker_cannot_write` (the retry path).
- [x] **AOO-03-08** Component failures are bounded: a step that fails, times out or panics is retried with a backoff that doubles up to 60 s, and it never ends the service. A broken schedule is paused and named while the others keep firing.
  - *Acceptance:* `l10`, `l13`.
- [x] **AOO-03-09** Graceful shutdown on SIGINT and SIGTERM: no new claims; the grace period (30 s); then cancel; the process group gets SIGTERM, then SIGKILL; the lease is released.
  - *Acceptance:* `l7` (a SIGTERM-ignoring agent and its grandchild are gone, the run is `cancelled`, the lease is released); smoke P5 (the server exits 0 after 32.4 s, nothing is left).
- [x] **AOO-03-10** Primary-only: a Replica never takes the lease, and an unreadable replication role refuses (fail closed). `--allow-replica` no longer overrides it.
  - *Acceptance:* `l9`.
- [x] **AOO-03-11** Switching off while the service runs cancels what waits and stops what runs; nothing is deleted.
  - *Acceptance:* `l8`.
- [x] **AOO-03-12** The service state is visible. The lease row holds the owner, host, heartbeat and health report; `ax worker status` and the remote `workers` and `overview` actions show it, and they report no worker when none runs.
  - *Acceptance:* smoke P2 and P7 (`service: running in … / not running`).
- [ ] **AOO-03-13** Windows process-tree termination tested on Windows (`taskkill /T`, then `/F`).
  - *Status:* **implemented, not tested.** There is no Windows machine in this environment. Moved to PLAN-10's failure suite.
- [ ] **AOO-03-14** A supervisor that restarts the whole service loop after a panic of the supervisor task itself.
  - *Status:* **not done.** Component steps are isolated (a panic is caught per step); a panic in the supervisor task would stop that project's service until the host restarts. Recorded as a limitation.

## Old and new behaviour

| Action | Before | After |
|---|---|---|
| Running scheduled agents | someone keeps `ax schedule serve` open | the long-running ax process runs the service by itself |
| A 15-minute agent run | blocks every schedule, event and workflow | uses one slot; the rest goes on |
| Two scheduler processes | both schedule (Replace overlap cancels runs) | one leads, the other stands by |
| Ctrl-C / SIGTERM | agent processes orphaned | grace period, then the tree is stopped |
| `orchestration.autoStart` default | off (stored only) | on |
| `ax schedule serve --allow-replica` | runs on a Replica | ignored with a notice |
