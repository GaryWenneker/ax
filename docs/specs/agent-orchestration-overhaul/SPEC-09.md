# SPEC-09: scheduling and event automation

Master spec: [SPEC.md](SPEC.md) · Plan: [PLAN-09.md](PLAN-09.md) · Previous: [SPEC-08.md](SPEC-08.md)

Status: **approved by the owner on 2026-12-04**, with the answers Q9-1 "RunOnce for new", Q9-2 "True trailing edge", Q9-3 "No new sources", Q9-4 "Attribute writes to run", Q9-5 "Yes, 12 for events" and Q9-6 "lastFire + outcomes": C2, C3, C4, C5, C6 and C7 stand as written. Scope: the owner's instruction "Continue" after phase 08 (2026-12-04), which follows PLAN-09. Everything is built in the headless admin (`crates/ax-admin/web-ui`) and slim ax (`crates/ax-orchestrator`, `crates/ax-mcp`, `crates/ax-cli`); `slim-ax-only` applies.

## Audit (base `1de1c982`)

Paths: orch = `crates/ax-orchestrator/src`, srv = `crates/ax-mcp/src/remote/orchestration.rs`, cli = `crates/ax-cli/src/commands/orch.rs`, UI = `crates/ax-admin/web-ui/src`.

What already holds:
- All six trigger kinds exist (`cron`, `interval`, `once`, `startup`, `manual`, `event`; orch/schedule.rs:17-49).
- New schedules are stored paused on every interface (schedule.rs:225-322).
- Every trigger creates its run through the same `runs::create_run` (gates, budget, approval, grants, queue).
- Every path refuses while the module is off.
- One scheduler per project is enforced by a fenced lease.
- Fire times and keyed events are deduplicated by UNIQUE keys.

| # | Gap | Where | Rows |
|---|---|---|---|
| G1 | No Duplicate for schedules in the library, CLI, MCP or admin. | orch/schedule.rs, srv, cli, `UI/pages/orchestration.tsx` | 01 |
| G2 | The admin event form has only `eventType`. It has no fields for filter, debounce, cooldown, max depth or allowSelf. No kind has fields for startAt/endAt, maxConcurrent, catchUpLimit or priority. | `UI/pages/orchestrationEditors.tsx:262-285` | 01, 04 |
| G3 | Event triggers are not validated. A type no source emits (`git.push`) is accepted and never fires. Filter keys and values are not checked. `maxDepth`, `debounceSecs` and `cooldownSecs` have no upper bound. | schedule.rs:127-154 | 01, 04 |
| G4 | Backend tests do not cover every trigger kind. Interval and once are tested through `next_times` only; startup has no positive test. | `orch/../tests/runs.rs`, `module.rs` | 01 |
| G5 | A `once` schedule that is late or resumed after its time never fires (missed=Skip), yet it still reads "active". | schedule.rs:325-345, 532-605 | 01, 02 |
| G6 | `ax schedule serve --once` fires startup schedules on every pass. | orch/service.rs:1083 | 01, 07 |
| G7 | No calendar or upcoming-runs list covers all schedules. There is only the editor's preview of one draft and each schedule's single `next_run_at`. | `UI/pages/orchestrationEditors.tsx:300-310`, srv:478 | 02 |
| G8 | Times are shown only in the browser's zone. The schedule's zone and UTC are never shown. The CLI `schedule next` prints raw epoch ms. | `UI/orchestrationModel.ts:24-26`, cli:1662-1670 | 02 |
| G9 | Overlap and missed policies are shown as tokens (`runOnce`, `catchUp`), not in plain language. | `orchestration.tsx:182-191` | 02 |
| G10 | DST tests: the server tests cover one zone with a daily cron. Untested: sub-hourly crons, an interval across DST, and missed-run enumeration across DST. In the admin, `zonedToUtc` has no gap or fold test, and the calendar does not mark DST shifts. | orch/cron.rs:199-221, `UI/orchestrationTruth.test.ts` | 02 |
| G11 | The default missed policy is `Skip` on the server and in the admin form. This contradicts master spec N6/Q6 (`RunOnce` for new schedules). | schedule.rs:66, `UI/orchestrationModel.ts:203-206` | 02 |
| G12 | The Events page has no correlation column, does not say which schedules listen for an event, and shows no per-schedule outcome or resulting run. Its status is one boolean, `processed`, even when every schedule refused the event. The reasons live only in the audit trail. There is no event detail, no filter, and no runs-by-event list. | events.rs:245-303, `orchestration.tsx:464-491` | 03 |
| G13 | Event sources are misstated in several places: the editor's event type is free text; the hint omits three types that do exist; the Events page says "by a webhook", but no webhook source exists; and the docs and a test use `git.push`. The real sources are `run.completed`, `run.failed`, `spec.updated`, `spec.approved`, `plan.updated`, `plan.approved`, `memory.changed`, `git.commit`, plus custom types from `ax event emit`. | orch/sources.rs, `orchestrationEditors.tsx:277`, `orchestration.tsx:479`, site guide:349 | 03 |
| G14 | Debounce is a fixed time bucket and fires on the leading edge (the first payload wins). A burst that crosses a bucket boundary starts two runs. | events.rs:256-261 | 04 |
| G15 | Self-trigger protection covers only causation-linked events. An agent's own git commit, spec or plan revision, or memory write arrives at depth 0 with no origin. Such a loop is bounded only by cooldown or debounce, which default to 0 (old spec AO-12-04). | sources.rs:100-106, events.rs | 04 |
| G16 | No per-schedule run limit. With debounce and cooldown at 0, a 1,000-event storm creates 1,000 runs; only the project's `maxRunsPerDay` budget stops it. | runs.rs:443-453 | 04, 07 |
| G17 | Events have no age limit. A backlog left by the kill switch or the module being off fires in full when switched back on. | events.rs, sources.rs | 04, 06 |
| G18 | External payloads: the free `--source` lets a caller label an event `ax`; anyone may emit a reserved type (`run.completed`); the payload's label boundary in the prompt is not escaped. | events.rs:89-162, 245 | 04 |
| G19 | Event runs ignore the overlap policy (Skip/Replace/Queue) and the startAt/endAt window. | events.rs:268-283 vs schedule.rs:398-422 | 05 |
| G20 | A refusal at fire time (agent disabled, no runtime, template, kill switch) leaves only an audit row. The schedule shows no reason, `next_run_at` advances, and the admin shows "active". | schedule.rs:578-587, events.rs:287-296 | 05 |
| G21 | Catch-up with the default overlap Skip starts 1 run and marks N−1 `skipped`. | schedule.rs:381-442 | 02, 05 |
| G22 | No test covers a scheduled or event run started through the service, blocked (budget, approval or no runtime), with its stated reason. No test disables the module while due work is waiting and checks that nothing starts within one tick. | tests | 05, 06 |
| G23 | Step writes are not fenced or CAS-checked: the `next_run_at` UPDATE, `processed_at`, and the cooldown and overlap read-then-insert. No test runs two concurrent ticks or `process` calls that bypass the lease, and there is no storm test. | schedule.rs:532-605, events.rs:185-306 | 07 |
| G24 | Manual trigger keys use `now_ms`, so two clicks in different milliseconds start two runs (CLI and MCP have no guard). | schedule.rs:445-452 | 07 |
| G25 | `poll_git` advances its cursor before emitting, so a failed emit loses the commit. `memory.changed` can skip rows that share a timestamp across a batch cut. | sources.rs:95, 196-199 | 07 |
| G26 | Parity: preview exists only in MCP; history, emit and show exist only in the CLI; `scheduleNext` count is fixed at 10 in MCP. | srv, cli | all |

## Conflicts with approved decisions

| # | PLAN-09 / audit says | Approved before | Proposed |
|---|---|---|---|
| C1 | PLAN-09 is scheduling and events. | SPEC.md:102, 198, 208 map AOO-09 to vendor integration and AO-12 templates to "AOO-09-08". | Correct both mappings in this phase, as SPEC-08 C7 did. AO-3-*, AO-10-03 and AO-12-04 map to AOO-09. |
| C2 | Missed default. | Master N6/Q6: `RunOnce` for new schedules; the code says `Skip`. | `RunOnce` for new schedules (server default, admin form, CLI template). Stored schedules keep the value in their body. A `once` trigger always fires once when missed, whatever the policy. **Q9-1** |
| C3 | 09-04: trailing-edge debounce. | The site guide documents the fixed window (leading payload). | A true trailing edge: one pending row per schedule holding the latest event and a deadline. The run starts after the quiet period with the last payload; `maxWaitSecs` (default 10 × debounce) makes a constant stream still fire. The guide changes. **Q9-2** |
| C4 | 09-03: only existing sources are offered. | Old spec AO-3-03 and D7 list webhooks, file and push sources. | No new sources in phase 09. The server publishes the known types; the editor offers them plus a labelled "custom (`ax event emit`)". Webhook, file and push sources are deferred to a later spec. Wrong texts are fixed. **Q9-3** |
| C5 | 09-04: self-trigger protection. | Old AO-12-04: the agent's own commits and deployments do not trigger it again. Today only causation-linked events count. | Writes made by a run carry that run: a commit with an `Ax-Run:` trailer or from a run worktree, and spec, plan and memory writes made with a run token, become events caused by that run (origin, depth). A source event with no cause stays depth 0. **Q9-4** |
| C6 | Storm safety (09-04, 09-07). | Old AO-3-05 and AO-3-16: a per-period limit; PLAN-09 does not name one. | A per-schedule `maxRunsPerHour` (default 12 for event triggers, unset for time triggers), checked inside the run-creation transaction, with a refusal reason. **Q9-5** |
| C7 | 09-05: an actionable blocking reason. | SPEC-05 X5: a refusal is decided before anything is stored, and no `blocked` run state exists (EVIDENCE-05 open item 04). | No run rows for refusals. Instead, a schedule-level `lastFire {at, outcome, reason}` and per-event outcomes (`orch_event_outcomes(event_id, schedule_id, run_id?, outcome, reason)`), served by MCP, CLI and the admin. **Q9-6** |
| C8 | One policy model for every trigger. | Event runs bypass overlap and the start/end window. | Event runs go through the same `fire` path as time triggers, so overlap and startAt/endAt apply. |
| C9 | DST. | Old AO-3-06: a repeated time fires once. | Keep: a time in the gap fires at the first valid minute after it, and a repeated time fires once (the first occurrence), also for sub-hourly crons. Each case is stated in the plain-language description and tested explicitly. |
| C10 | Master N3: one gate. | Scheduler runs act as the machine and are not gated per fire. | Authorization happens when the schedule is saved (operator class `ChangeSchedule`) and when the run is created (module, kill switch, agent, runtime, budget, approval, grants). The gate matrix test gains an explicit `service` identity. |
| C11 | 09-06: disabling stops new automated runs. | Re-enabling replays everything stored while off. | Events get a maximum age (`maxAgeSecs`, default 3600); an expired event's outcome reads `expired`. On re-enable, source cursors move to now, as `cancel_stale_queued` does for runs. |

## Decisions

| # | Decision |
|---|---|
| U1 | **Schedule editor (09-01).** Every trigger kind has its own fields: cron (presets, description), interval, once (wall time in its zone), startup, manual, and event (type from the known list or custom, filter rows key = value, debounce, maxWait, cooldown, maxDepth, allowSelf, maxAge, maxRunsPerHour). Common fields: timezone, overlap, missed, maxConcurrent (shown for Parallel), catchUpLimit (shown for CatchUp), startAt/endAt, priority. Actions: edit, duplicate (`scheduleDuplicate {id, newId}`, stored paused), delete, pause and resume, run now. New and duplicated schedules start paused. |
| U2 | **Validation (09-01, 09-04).** On the server: the event type must be a known type or match `custom.*`/`[a-z0-9._-]` with the `custom` label. Filter keys follow `[A-Za-z0-9_.-]{1,64}` (dot = nested path); there are at most 16 filter rows, each value a string of at most 256 characters. Bounds: maxDepth 1..10, debounce 0..86400, cooldown 0..86400, maxWait ≥ debounce, maxRunsPerHour 1..3600. Errors name the field. |
| U3 | **Calendar and upcoming runs (09-02).** A new read, `scheduleUpcoming {from, to, ids?}`, returns fire times for all enabled time schedules in a window (cap 500). Each entry carries the authoritative time (the schedule's zone and UTC), a DST mark when the offset differs from the previous time, and the overlap and missed policies in words. The admin Schedules page gains an Upcoming list and a week calendar. Each time shows local time with the schedule's zone beside it. The CLI `schedule next`/`upcoming` prints ISO times in both. |
| U4 | **Plain language (09-02).** One description per trigger and per policy, shared by the admin and the CLI text output. Examples: "Runs at 09:00 on weekdays (Europe/Amsterdam). If a run is still going: skip this one. If ax was off at a fire time: run once when back." |
| U5 | **Events page (09-03).** Columns: time, type, source, correlation, cause (run and agent), depth, outcome summary ("2 schedules: 1 started, 1 cooldown"). The detail shows the payload (redacted) and one row per listening schedule: outcome, reason, run link. Filters: type, outcome, correlation, from run. Runs can be filtered by event and by correlation. Actions: `events {type?, outcome?, correlation?, limit}`, `event {id}`, `eventTypes`, `eventEmit` (operator, the MCP twin of `ax event emit`). |
| U6 | **Safeguards (09-04).** Dedup by key (existing); unkeyed deliveries are distinct events. Cooldown counts from the last started run. Debounce works as C3. Correlation is inherited (existing). maxDepth applies. Self-trigger works as C5. Per-schedule rate limit as C6; max age as C11. Reserved types (`run.*`, `git.*`, `spec.*`, `plan.*`, `memory.*`) can only be emitted by ax itself. `--source` is stored as given but shown as "external: …" unless ax made the event. The payload in the prompt is truncated to 8 KiB and fenced in a block whose delimiter cannot occur in the payload. |
| U7 | **One execution path and its reason (09-05).** Every automated run is created by `create_run` (existing). Each refusal is stored as the schedule's `lastFire` and as the event outcome (C7). The Schedules page shows "Not firing: agent `x` is disabled — enable it or pause this schedule"; CLI `schedule show` and MCP `schedules` show the same text. Catch-up fires are queued, so they are not skipped by their own siblings (G21). |
| U8 | **Disable (09-06).** Switching the module off or turning on the kill switch stops new automated runs at the next check, which every path already performs. A service test proves it: with a due schedule and a waiting event, switching the module off creates no run within one component tick (2 s). Library writes (`save_as`, `set_enabled`, `delete`) gain the module check. |
| U9 | **No duplicates (09-07).** `next_run_at` advances by CAS on the old value. Events are claimed (`processed_at` set inside the transaction that records the outcomes and creates the runs). Cooldown, overlap and the rate limit are checked inside the run-creation transaction. Manual triggers take a client key (`requestId`, else a 2 s bucket). `--once` fires startup schedules only when `service.startup_fired` is unclaimed. The git cursor advances after the emit succeeds; the memory cursor is `(updated_at, id)`. Tests: two processes that bypass the lease and tick the same database; 1,000 events in one storm; the same event delivered 50 times. |
| U10 | **Parity.** New `ax_orchestration` actions with CLI equivalents: `scheduleDuplicate`, `scheduleUpcoming`, `scheduleShow` (with `lastFire`), `scheduleHistory`, `scheduleNext {count}`, `event`, `eventTypes`, `eventEmit`; and `events` gains its filters. The CLI gains `ax schedule duplicate`, `ax schedule upcoming`, `ax schedule preview <file>` and `ax event show`. Each is in the generated contract fixture. |

## Scenarios (each becomes a test, RED first)

1. Each trigger kind is saved, resumed, fires through `tick`/`process` once, and its run is created through `create_run` (one backend test per kind; startup only once per service start, also with `--once`).
2. A new or duplicated schedule is paused; the duplicate keeps every field except id; delete asks first (browser story covering create → preview → save → resume → pause → duplicate → delete).
3. An event schedule with `git.push`, a filter key `a b`, or maxDepth 0 is refused with the field named.
4. DST: in Europe/Amsterdam, `0 2 * * *` fires once on the spring day at 03:00; `*/15 * * * *` fires the repeated hour once; an hourly interval keeps a 3600 s gap across both changes; Australia/Sydney and Asia/Kolkata (half hour) have one case each. Admin `zonedToUtc` gap and fold cases are tested.
5. `scheduleUpcoming` returns the times of three schedules in order, with zone, UTC, DST mark and policies in words; the admin calendar shows them (model test and browser story).
6. The missed policy defaults to `RunOnce` for a new schedule; a stored schedule keeps `skip`; a `once` schedule late by 5 minutes fires once.
7. The Events page lists an event with correlation, cause and the outcome per schedule; the detail links to the run; the filters narrow the list (browser story with the seed).
8. Safeguards, one test each: filter nested match and mismatch; cooldown boundary (at −1 s refused, at 0 started); trailing debounce (a burst of 5 gives one run with the last payload; a constant stream fires at maxWait); maxDepth; self-trigger via `run.completed`, via an `Ax-Run:` commit and via a run-token spec write; allowSelf; rate limit; max age expiry; a reserved type emitted by a person refused; a payload containing the fence delimiter stays inside the fence.
9. Storm: 1,000 events of one type with debounce 0 and cooldown 0 create at most `maxRunsPerHour` runs; the rest have outcome `rate_limited`; nothing is duplicated.
10. A scheduled run blocked by budget, by approval, and by a disabled agent each states its reason on the schedule, in MCP `scheduleShow` and in the CLI (integration test through the service).
11. With the Supervisor running, a due schedule and a waiting event, switching the module off creates no run within one tick; switching it back on does not replay expired events.
12. Two processes ticking one database while bypassing the lease create exactly one run per fire time and per event; the same keyed event delivered 50 times starts one run.

## What must not change

- New schedules are stored paused (SPEC-03).
- Refusals are decided before a run is stored (SPEC-05 X5). No `blocked` run state is added.
- Grants, roles and narrowing are decided by the server (SPEC-05 X13, X15); an event payload never grants anything.
- Payloads are redacted before storage (N12).
- One scheduler per project via the fenced lease (SPEC-03); replicas never lead.
- No paid runtime in any test; the stand-in `claude` is used.
- `crates/ax-web` and `crates/ax-desktop-client` are not touched.

## Slices

| Slice | Content | Rows |
|---|---|---|
| 09-A | Server model: validation (U2), missed default (C2), new event-trigger fields, `scheduleDuplicate`, `lastFire`, `orch_event_outcomes`, module check in library writes. CLI and MCP parity. Per-kind tests. | 01, 04, 05 |
| 09-B | Events engine: trailing debounce, rate limit, max age, reserved types, fenced payload, run attribution for source events (C5), event runs through `fire` (C8), claims and CAS (U9), cursor fixes. Safeguard, storm and two-process tests. | 04, 05, 07 |
| 09-C | Reads: `scheduleUpcoming`, `scheduleShow`, `scheduleHistory`, `scheduleNext {count}`, `event`, `eventTypes`, `eventEmit`, `events` filters; plain-language descriptions shared with the CLI; DST tests. | 02, 03 |
| 09-D | Admin: the editor fields per kind, duplicate, Upcoming list and calendar, local and authoritative times, Events page and detail, blocking reasons. Model tests and browser stories. | 01, 02, 03, 05 |
| 09-E | Service tests (disable within one tick, blocked runs with reasons); site docs and README; evidence; review loop; rebuild of headless and admin. | 06, all |

## Error cases

- A refused schedule save shows the server's text with the field named, and the draft is kept.
- A fire refused at run creation stores the reason on the schedule and the event outcome; the schedule shows "Not firing: …" with what to do.
- A failed read (upcoming, events) is said where the list would be, never shown as an empty list.
- The module off: Schedules and Events say the module is off; no orchestration call is made.

## New dependencies

None.

## Questions for the owner

- **Q9-1 (C2).** Missed policy default. Recommended: `RunOnce` for new schedules (master N6), stored schedules unchanged, and a missed `once` always fires once. Alternative: keep `Skip`.
- **Q9-2 (C3).** Debounce. Recommended: a true trailing edge with `maxWaitSecs` (default 10 × debounce); the last payload wins. Alternative: keep the fixed window and document it as such (PLAN-09 row 04 then stays open).
- **Q9-3 (C4).** Event sources. Recommended: no new sources in phase 09; offer the eight real types plus custom; webhooks, file and push sources go to a later spec. Alternative: add an authenticated webhook receiver in this phase.
- **Q9-4 (C5).** Self-trigger scope. Recommended: commits, spec, plan and memory writes made by a run are attributed to it, so the existing self-trigger and depth checks apply. Alternative: only require cooldown or debounce > 0 on such event triggers.
- **Q9-5 (C6).** A per-schedule `maxRunsPerHour`. Recommended: yes, default 12 for event triggers and unset for time triggers. Alternative: no per-schedule limit; the project budget alone bounds a storm.
- **Q9-6 (C7).** Blocking reasons. Recommended: the schedule's `lastFire` plus a per-event outcome table; no run rows for refusals. Alternative: store refused fires as runs in a new `blocked` state (changes SPEC-05 X5).

## Revision note for the owner (2026-12-05)

Approved by the owner on 2026-12-07 as written ("akkoord op alles", in answer to the phase-12 question on the revision notes, SPEC-12 Q12-2).

This section is a **draft**. It does not change the approved text above; it lists where the build differs from it, or goes beyond it, so the owner can accept or reject each point. Evidence for each is in [EVIDENCE-09](EVIDENCE-09.md).

| # | Approved text | As built | Proposed |
|---|---|---|---|
| D1 | U9: events are claimed by setting `processed_at` inside the transaction that records the outcomes and creates the runs. | An event is claimed with a lease (`CLAIM_LEASE_MS`), because runs are created through `create_run`, which has its own transaction. A dead claim delays the event, or its debounced burst, by at most the lease. The two-process, 50-delivery and storm tests hold. | Accept the lease claim as the U9 mechanism. |
| D2 | U7: "Not firing: agent `x` is disabled — enable it or pause this schedule". | Same form for every refusal cause, each with its own advice; a schedule whose next fire time cannot be worked out reads "Not firing: its next fire time cannot be worked out: <error> — fix the schedule or pause it". | Accept the wording. |
| D3 | Not in the spec. | A *finished* status (no fire time left, with the reason in words); `nextFire {at, overdue}` and `nextFireError` on `schedules`, `scheduleShow` and the CLI `list`/`show --json`; `unplanned` on `scheduleUpcoming` so one unplannable schedule does not empty the list. Status order: paused > not running > Not firing > finished > active. | Accept as additions. |
| D4 | C2: a `once` trigger always fires once when missed. | Also: a `once` outside its own `startAt`/`endAt` is refused when saved (inclusive bounds); a passed once that has not fired is marked overdue, and a paused one says it fires when resumed. | Accept. |
| D5 | C3: one pending row per schedule. | Schema step 11 adds `orch_event_bursts`, so a burst keeps its first event and deadline across restarts and a late event joins its own burst; `SCHEMA_VERSION` is 11. | Accept. |
| D6 | U6/C5: an outside source is labelled as such. | A person's `eventEmit` carries no run cause; an `Ax-Run:` trailer counts only when it names a stored run, and a run worktree's mark wins over a trailer naming another run. | Accept. |
| D7 | C11 / U2: bounds and defaults. | `catchUpLimit` 0 is valid and means none; a time less than 90 s late fires whatever the missed policy. | Accept. |
| D8 | Overlap `replace` (C8). | A new run that waits for approval cancels nothing until it is approved; the approval then cancels the schedule's earlier active runs (review round 18). A run a worker has claimed (`preparing`) is cancelled like a queued or running one. | Accept. |
| D9 | U1: hidden policy fields. | A policy field the admin form hides goes back as stored (AOO-07-05). | Accept. |

The accepted limits found in review are listed in EVIDENCE-09 under *Accepted limits*.
