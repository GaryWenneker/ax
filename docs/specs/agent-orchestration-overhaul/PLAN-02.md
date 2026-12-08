# PLAN-02: optional module activation, settings and gates

Spec: [SPEC.md](SPEC.md) (N2, N3) · Detail spec: [SPEC-02.md](SPEC-02.md) · Evidence: [EVIDENCE-02.md](EVIDENCE-02.md) · Previous: [PLAN-01](PLAN-01.md) · Next: [PLAN-03](PLAN-03.md)

Plan id in ax: `aoo-plan-02`. Depends on: PLAN-01. Approved by the owner on 2026-12-08, together with [SPEC.md](SPEC.md) (AOO-01-12).

Fixes: OD-08, OD-17 (both halves for an off module), OD-18 (CLI half), OD-23, OD-59, OD-60, OD-61. Partly fixes OA-08.

Numbering: phase 01 drafted this as PLAN-03. The owner made it phase 02 ("Optional Module and Settings"), and the definition store moved to [PLAN-03](PLAN-03.md).

A box is ticked only with the evidence named in [EVIDENCE-02.md](EVIDENCE-02.md).

## Requirements

- [x] **AOO-02-01** Module state is one function over the existing settings files: machine `~/.ax/config.json` (`orchestration`), project `ax.json` (`orchestration`). The module is off by default and an install without the key stays off. The machine decides and a project only restricts. A bad master value is off.
  - *Acceptance:* `tests/module.rs` S1–S4, S7: the precedence matrix, the defaults, bad values and re-reading.
- [x] **AOO-02-02** Machine settings: master switch, automatic start, maximum concurrency, default runtime, default timeout, default turn limit, default per-run cost limit, default 30-day cost limit. Project restrictions: switch off and lower concurrency.
  - *Acceptance:* `ax_settings` schema (10 rows, group `modules`, `scope`), with tests `m1`–`m5`.
- [x] **AOO-02-03** Changes persist atomically in the existing files, under their existing locks. Other keys are kept, and so is a concurrent writer's change.
  - *Acceptance:* tests `m2` (keys kept, no temp file left), `m7` (a broken file is never replaced), `m8` (a concurrent `ax.json` change is never overwritten). No new settings store exists.
- [x] **AOO-02-04** One gate for every interface: `Access::{Read, Shutdown, Author, Execute}`. While off, only Read and Shutdown are allowed, and only on stored data, without creating tables.
  - *Acceptance:* `tests/module.rs` S5, S9. Remote test `orchestration_follows_the_module_switch_and_creates_nothing_while_off`. CLI smoke P1 and P2: 0 `orch_*` tables in `ax.db` and `global.db` (it was 18 + 18 before).
- [x] **AOO-02-05** Every execution path refuses while off: CLI, remote MCP, schedules (tick, trigger, startup), events, workflows (start, advance, approve), retries (CLI, MCP, and the executor's automatic retry), approvals, replays, and the worker claim.
  - *Acceptance:* S8, S10, S11, plus the remote test (8 refused actions) and CLI smoke P2 (5 commands, exit 1).
- [x] **AOO-02-06** Turning the module off stops active executions safely without deleting data.
  - *Acceptance:* S11 shows a running run `cancelling → cancelled` within 10 s with no retry. S12 shows `stop_for_disable` (waiting runs cancelled, running runs set to `cancelling`, row count unchanged, audited). CLI smoke P6 shows the scheduler exits, the agent process is gone, and run rows are 2 before and 2 after.
- [x] **AOO-02-07** Turning it on again does not start runs queued before.
  - *Acceptance:* S13. CLI smoke P7: the event "queued before orchestration was last turned on; not started".
- [x] **AOO-02-08** The defaults apply to agents that set none: runtime, timeout, turns, per-run cost reserve and the 30-day limit. Concurrency counts every active run.
  - *Acceptance:* S14–S17 and CLI smoke P4.
- [x] **AOO-02-09** Service-lifecycle interface defined: `ModuleSource`, `transition`, `ModuleWatch`, `stop_for_disable` and `cancel_stale_queued`. Today's host, `ax schedule serve`, observes every tick.
  - *Acceptance:* S6 and smoke P6. **Supervision and `autoStart` are phase 03** (see "Dependencies on phase 03").
- [x] **AOO-02-10** Settings UI: Settings > Optional modules with the master switch and the configuration rows, built in the existing design system. Machine rows carry a badge, and numbers show their unit. Switching off asks first. The master switch exists only on the Settings page.
  - *Acceptance:* `settingsModel.test.ts` (4 new tests) and the browser story `e2e/modules.spec.ts` steps 2 and 3.
- [x] **AOO-02-11** Navigation gating: while off or unknown, the six orchestration pages, their group and their addresses are gone. The pages appear after switching on, without a reload. Visited pages unmount when switched off, so their polling stops. Exactly one `module` read per connection, and no polling.
  - *Acceptance:* `pages.test.ts` (new test), `modulesModel.test.ts`, and the browser story step 1 (1 `ax_orchestration` call, unchanged after 6 s, 0 tables) and step 3 (call count unchanged after 6 s).
- [x] **AOO-02-12** Authorization: settings are changed only by an admin (an existing remote rule). A process started by an agent run cannot change `orchestration.*`.
  - *Acceptance:* `m6` and CLI smoke P8. Existing remote tests: client and write keys get 403 for `ax_settings` and `ax_orchestration`.
- [x] **AOO-02-13** CLI parity: `ax settings get|set` uses the same engine as `ax_settings`.
  - *Acceptance:* CLI smoke P1, P3, P4, P5 and P8.
- [x] **AOO-02-14** No unnecessary database or frontend activity while off.
  - *Acceptance:* [EVIDENCE-02](EVIDENCE-02.md) "Activity". `ax agent list` while off: 36 writes and 0 tables, against 517 writes and 36 tables before. Preflight is unchanged within noise. Admin: 1 call per connection.
- [ ] **AOO-02-15** Compile-time exclusion: a cargo feature `orchestration` lets a build leave the module out (master spec N2, first half).
  - *Status:* **not done in this phase.** Moved to [PLAN-12](PLAN-12.md) (per SPEC-10 C3; PLAN-10 is the workflow designer). The runtime switch covers the owner's requirements for this phase.
- [x] **AOO-02-16** Docs in the same change: the guide, the CLI reference (`ax settings`), the MCP reference (`ax_settings` keys, `module` action), the admin guide and the README.
  - *Acceptance:* the doc diff in this change.

## Old and new behaviour

| Action | Before | After |
|---|---|---|
| `ax agent list` with the module off | creates 18 tables in `ax.db` and 18 in `global.db` | "off, nothing is stored", with no table |
| `ax schedule trigger`, `run retry`, `run approve`, `event emit` with the module off | queue work | refused, exit 1 |
| Module switched off while `ax schedule serve` runs | keeps running | stops the running run, cancels waiting runs, exits |
| Module switched on after an off period | old queued runs start | old queued runs are cancelled |
| ax-admin with the module off | six pages showing empty or error lists | the pages and their addresses are absent |
| `ax_settings` | project keys only, `ax.json` written non-atomically, home from `$HOME` | plus the module rows; atomic, locked writes; home from `AX_HOME_DIR`/`$HOME` like the rest of ax |

## Dependencies on phase 03 (service supervision)

1. **`orchestration.autoStart` is stored but not acted on.** Today the scheduler starts only with `ax schedule serve`. Phase 03 hosts the `ModuleWatch` loop in `ax server run`, starts it on `Transition::Enabled` when `autoStart` is set, and supervises restarts.
2. **Stopping waiting runs needs a host.** When the module is turned off and no host runs, a run that is `running` in another process is stopped by its own executor within about 2 s (it re-reads the module). But `pending`, `queued` and `waiting_for_approval` rows stay as they are until a host observes the change, or are cancelled at the next claim after the module is switched on again (B14). Phase 03's always-on host applies `stop_for_disable` at once.
3. **The scheduler still runs runs inline** (OD-02). With `maxConcurrency` above 1, the setting is enforced as a ceiling, but one `serve` process does not yet run runs in parallel. That is phases 04 and 05.
4. **Status in ax-admin shows no host state** (`host: running | absent`) yet. That needs the supervised host.
