# SPEC-03: the orchestration service: lifecycle, scheduler, workers, recovery

Master spec: [SPEC.md](SPEC.md) (N4, N5, N6, N7, N14) · Plan: [PLAN-03.md](PLAN-03.md) · Evidence: [EVIDENCE-03.md](EVIDENCE-03.md) · Previous: [SPEC-02.md](SPEC-02.md)

Status: **implemented in the working tree.** Scope comes from the owner's instruction of 2026-12-02, "AX Agent Orchestration — Phase 03/12: Service Lifecycle and Scheduler". The owner's "Allow all" build answer covers this work. The master spec is still a draft.

## Numbering

The owner's phase 03 is "service lifecycle and scheduler". Phase 01 drafted that work as PLAN-05 (scheduler host and workers), and PLAN-03 held "single definition store", which the owner put in phase 04 ("Unified Agent Registry"). The plans follow the owner's numbering:

- [PLAN-03](PLAN-03.md): service lifecycle and scheduler. It takes the PLAN-05 rows and the supervision rows handed over from phase 02.
- [PLAN-04](PLAN-04.md): unified agent registry. This is the former PLAN-03.
- [PLAN-05](PLAN-05.md): execution, context and security. It takes the former PLAN-04 (engine correctness), PLAN-06 (security) and PLAN-08 (context).

Phases 06 to 12 keep their subjects until the owner's next instructions say otherwise.

## Audit of the loop it replaces (`ax schedule serve` at `7938f5bc`/`02b1e899`)

| # | Problem | Where | Effect |
|---|---|---|---|
| L1 | Runs execute inline: `while let Some(run) = work_once(..)` | `orch.rs` serve loop | A long run blocks ticks, events, workflows and recovery. Fires are dropped as "missed" after 90 s (OD-02, OD-03). |
| L2 | The queue drains completely before the next tick | same | The loop is unbounded while work keeps arriving. |
| L3 | Every step uses `?` | same | One corrupt schedule, a busy database or a cancel race ends the scheduler (OD-04). |
| L4 | No lease between processes | — | Two `serve` processes both tick, and with Replace overlap they cancel each other (OD-24). |
| L5 | A Replica check that fails open | `.ok().flatten()` | A read error counts as "not a Replica". |
| L6 | No signal handling | — | Ctrl-C does not reach the agent's process group, so processes are orphaned (OD-09). |
| L7 | SIGKILL only; Windows `taskkill /T /F` | `kill_group` | No grace period for an agent to stop cleanly (OD-42). |
| L8 | No heartbeat while preparing; synchronous `git` | `execute`, `prepare_workdir` | A slow context build loses the lease, and the runtime thread blocks (OD-14). |
| L9 | Heartbeat failure means the worker is stale | poll loop | A transient SQLITE_BUSY kills a healthy run. |
| L10 | Recovery is not atomic; `pending` and `retrying` are never recovered | `recover_expired`, `retry` | A renewed run can be fenced out, and a crash can leave a run in a dead state (OD-20–22). |
| L11 | The only host is a terminal command | — | Nothing runs unless a person keeps `ax schedule serve` open. |

## Decisions

| # | Decision |
|---|---|
| S1 | The service is a library component, `ax_orchestrator::service::Supervisor`, one per project per process. Hosts are `ax mcp remote serve` (each configured project) and `ax server run` (each replicated project). `ax schedule serve` runs the same supervisor in the foreground as the diagnostic mode, and `--once` does one pass of every component. |
| S2 | The service runs when the module is on **and** `orchestration.autoStart` is on. The `autoStart` default becomes **on**, because the service now exists. Existing installations are unaffected: the module itself is still off by default. |
| S3 | A service lease row per project (`orch_service_lease`: owner, host, fencing, expiry, heartbeat, health) is taken with one `INSERT … ON CONFLICT … WHERE expired OR mine RETURNING fencing`. Only the holder runs the components. Other processes stand by and take over after expiry. Renewal is every tick (2 s) with a 30 s lease. A transient renewal error keeps leading while the lease lasts. |
| S4 | Primary-only: a node whose `local_replication_status.role` is `replica` never takes the lease. A read error other than "no such table" also refuses, which fails closed. |
| S5 | Components never wait on each other: scheduler, events (source poll and event processing), workflows, maintenance (lease recovery, stranded-run recovery, stale-queue cancel, prune) and a worker pool. Each step has a timeout (120 s). A failed or panicking step is recorded and retried after `every × 2^failures`, capped at 60 s. A step never ends the service. |
| S6 | The worker pool has `maxConcurrency` slots. Each claim counts active runs inside the claiming statement (`claim_next_within`). Each run executes in its own task, so a long run occupies one slot and nothing else. With all slots busy the pool stops claiming (backpressure). |
| S7 | Heartbeat: a separate task renews the run lease every `lease / 3`, from claim to finish, preparing included. A database error is retried. The run counts as lost only when the renewal is refused (the fencing token moved) or when renewals fail until the lease is over. |
| S8 | Process tree: Unix starts the agent in its own process group, sends SIGTERM to the group, waits `kill_grace` (5 s), then sends SIGKILL to the group. macOS is the same. Windows uses `taskkill /T` first, then `/F` after the grace period, and is not tested in this environment. Every path that ends a run stops its group. |
| S9 | Recovery never re-executes on its own. An expired lease means a preparing run becomes `interrupted` and a running one `unknown_outcome`. A run stuck in `pending` or `retrying` with no worker becomes `queued` when no runtime work had begun. The `fencing + 1` and the state change happen in one transaction, with the lease expiry re-checked in the same statement. `retry` is one transaction. |
| S10 | Shutdown (host signal, or `stop()`): claims stop; running runs get `shutdown_grace` (30 s); then they move to `cancelling` and their executors stop their process groups; the lease is released. Whatever is left loses its task, and its lease then expires into `unknown_outcome`. |
| S11 | Switching the module off while the service runs: `stop_for_disable` runs at once (waiting runs are cancelled, running runs move to `cancelling`), the lease is released, and the service state becomes `Stopped`. Switching it on, with `autoStart`, starts the service again within one tick. No restart of the host is needed. |
| S12 | Health: a report of the state (`Stopped`, `Standby`, `Running`, `Stopping`, each with a reason), the slots and busy count, and per component the runs, last success, last error, consecutive failures, restarts and slowest step. The supervisor writes it into the lease row on renewal. `ax_orchestration` `module` and `ax worker status` show the lease holder and that report. |
