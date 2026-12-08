# EVIDENCE-09: scheduling and event automation

Spec: [SPEC-09.md](SPEC-09.md) · Plan: [PLAN-09.md](PLAN-09.md)

Status: **built and reviewed.** The review loop closed when a round had zero findings on each side: the admin at round 17 (no admin code changed after it) and the server at round 19. The gate numbers below come from one fresh run on commit `d023079f` after the loop closed. Not production-ready: see *Open* at the end.

## Slices

| Slice | Commit | Content |
|---|---|---|
| Spec | `d429002a`, `3e95cfee` | SPEC-09 draft, then approved by the owner (Q9-1 … Q9-6). |
| 09-A schedule model | `839b4c81` | Event-trigger validation (U2), `RunOnce` default for new schedules (C2), `scheduleDuplicate`, `lastFire`, `orch_event_outcomes` (C7), module check in library writes (U8), one test per trigger kind. |
| 09-B events engine | `7b9d4c9a` | Trailing debounce with `maxWaitSecs` (C3), `maxRunsPerHour` (C6), `maxAgeSecs` (C11), reserved types, fenced payload, run attribution for commits, specs, plans and memory (C5), event runs through `fire` (C8), claims and CAS (U9), cursor fixes. Storm and two-pool tests. |
| 09-C reads | `9dd0ee70` | `scheduleUpcoming`, `scheduleShow`, `scheduleHistory`, `scheduleNext {count}`, `event`, `eventTypes`, `eventEmit`, `events` filters; plain-language descriptions shared with the CLI; DST tests (C9). |
| 09-D admin | `ff3cfbcd` | Editor fields per kind, Duplicate, Upcoming list and week calendar, your time and the schedule's clock, Events page and detail, "Not firing" reasons. |
| 09-E service, docs | `38146f6b`, `dbe34234`, `11af6578` | Guide, references and README; the agent editor's Scheduling section and the Overview's next runs; service tests (scenarios 10, 11), two processes (scenario 12), attribution end to end. |
| Review fixes | `046cee48` … `d023079f` | 18 rounds of fixes, every fix with a test seen failing first, except where named under *Review rounds*. |

## Requirements and their evidence

Backend test files are in `crates/ax-orchestrator/tests` unless another crate is named. Stories are in `crates/ax-admin/web-ui/e2e/orchestration-views.spec.ts`.

| Row | Evidence (fresh run on `d023079f`) | Ticked |
|---|---|---|
| AOO-09-01 Structured schedule editor | One backend test per kind (scenario 1): `triggers.rs` `an_interval_schedule_fires_through_tick_and_plans_the_next_interval`, `a_once_schedule_fires_once_at_its_time_and_then_has_no_next_time`, `a_manual_schedule_fires_only_when_triggered_also_while_paused`, `an_event_schedule_fires_through_process_once_per_event`, `a_startup_schedule_fires_once_and_a_second_once_pass_does_not_fire_it_again`; cron through `tick`: `runs.rs` `a_schedule_fires_once_per_fire_time_and_skips_while_a_run_is_going` (phase 03) and `two_processes.rs`. New and duplicated schedules are paused: `a_duplicate_copies_every_field_but_the_id_and_is_paused`. Validation names the field (scenario 3): `an_event_type_must_be_known_or_custom`, `filter_rows_are_bounded_and_their_keys_checked`, `event_trigger_bounds_name_their_field`, `a_save_refuses_an_event_type_no_source_emits`. Story (scenario 2): "09-1: an event schedule with a filter and a debounce is checked, stored paused, resumed, paused, duplicated paused and deleted". | yes |
| AOO-09-02 Calendar, upcoming runs, plain language, DST | DST (scenario 4): `cron.rs` `daily_at_two_fires_once_at_three_on_the_spring_day_in_amsterdam`, `a_quarter_hourly_cron_runs_the_repeated_hour_once_in_the_autumn`, `a_quarter_hourly_cron_runs_the_skipped_hour_once_at_its_end_in_the_spring`, `sydney_springs_forward_in_october`, `kolkata_keeps_its_half_hour_offset`; `reads.rs` `an_hourly_interval_keeps_a_3600_s_gap_in_utc_across_both_clock_changes`, `catch_up_across_a_clock_change_runs_each_real_fire_time_once`; admin `orchestrationTruth.test.ts` "C9: zonedToUtc puts a gap time at the first minute after it and a repeated time at its first occurrence". Upcoming (scenario 5): `upcoming_lists_three_schedules_in_order_with_zone_utc_dst_mark_and_policies`, `upcoming_is_capped_at_500_entries_and_says_so`; admin `orchestrationSchedulingModel.test.ts` U3 tests (days, authoritative time, clock-change mark, week calendar). Missed default (scenario 6): `the_missed_default_is_run_once_and_a_stored_skip_is_kept`, `a_missed_once_schedule_fires_once_whatever_the_policy`; admin "C2: a new schedule runs once after a missed time; a stored one keeps its value". Stories: "09-2: the Upcoming list and the week calendar show three schedules …", "09-7: the Overview's next scheduled runs show your time and the schedule's clock …", "review 09-12", "review 09-14". | yes |
| AOO-09-03 Events page | Backend: `reads.rs` `events_are_read_with_filters_outcome_summaries_and_a_detail_per_schedule`, `the_known_event_types_name_their_source_and_the_custom_rule`; `triggers.rs` `event_outcomes_are_written_and_read_per_event`, `process_records_an_outcome_per_listening_schedule`; MCP and CLI parity in `crates/ax-mcp/tests/orchestration_actions.rs` and `crates/ax-cli/tests/orchestration_parity.rs`. Only existing sources are offered (Q9-3): the editor lists the known types plus custom. Story (scenario 7): "09-3: the Events page lists an event with its correlation, source and outcome per schedule; the detail links to the run; the filters narrow the list"; "review 09-7: an open event detail follows the event once the scheduler handles it". | yes |
| AOO-09-04 Trigger safeguards | One test each (scenario 8), `events_safeguards.rs`: `a_dotted_filter_key_matches_a_nested_payload_field`, `cooldown_counts_from_the_last_started_run_to_the_second`, `a_burst_of_five_fires_once_after_the_quiet_period_with_the_last_payload`, `a_constant_stream_still_fires_at_max_wait`, `an_event_deeper_than_max_depth_starts_nothing`, `a_completed_run_does_not_trigger_its_own_agent_unless_allow_self`, `a_commit_with_an_ax_run_trailer_is_caused_by_that_run`, `a_spec_written_for_a_run_is_caused_by_that_run`, `the_runs_per_hour_limit_refuses_with_its_reason_for_events_and_times`, `an_event_older_than_max_age_expires`, `a_reserved_type_from_outside_is_refused_and_an_outside_source_says_so`, `the_payload_stays_inside_a_fence_it_cannot_close_and_is_cut_at_8_kib`. A memory write by a run: `crates/ax-mcp/tests/run_attribution.rs` `a_memory_written_through_mcp_by_a_run_is_an_event_caused_by_that_run`. Storm (scenario 9): `a_storm_of_1000_events_starts_at_most_the_hourly_limit`. | yes |
| AOO-09-05 One execution path, actionable reason | Through the service (scenario 10), `service_automation.rs`: `s10_a_scheduled_run_over_the_period_limit_states_the_limit_on_the_schedule`, `s10_a_scheduled_run_that_needs_approval_says_so_on_the_schedule`, `s10_a_scheduled_run_of_a_disabled_agent_is_refused_with_the_agent_named`. `not_firing.rs` `each_refusal_cause_has_its_advice`; `triggers.rs` `every_fire_attempt_is_stored_as_the_schedules_last_fire`; event runs follow overlap and window (C8): `an_event_trigger_obeys_the_overlap_policy_and_its_window`. Stories: "09-4: a refused fire reads "Not firing" with the reason and what to do …", "09-6: the agent editor's Scheduling section shows "Not firing" after a refused fire …". | yes |
| AOO-09-06 Disabling stops new automated runs | Scenario 11: `service_automation.rs` `s11_switching_off_in_the_config_stops_due_work_and_on_again_replays_nothing_old` (no run within one 2 s tick; no replay of expired events). `triggers.rs` `library_writes_are_refused_while_the_module_is_off_but_pause_is_allowed`; `events_safeguards.rs` `switching_the_module_on_again_or_the_kill_switch_off_moves_the_sources_to_now`, `an_event_pass_stopped_by_the_module_consumes_nothing`; review round 8: the kill switch stops source polling. | yes |
| AOO-09-07 No duplicates under concurrency and storms | Scenario 12: `two_processes.rs` `two_processes_that_bypass_the_lease_start_one_run_per_fire_time_and_event` (two OS processes); `events_safeguards.rs` `two_pools_ticking_one_database_start_one_run_per_fire_time_and_event`, `one_keyed_event_delivered_50_times_starts_one_run`, `a_manual_trigger_is_one_run_per_request_id_or_two_second_bucket`, `two_racing_replace_fires_leave_the_newest_run`; the storm test above. The event claim is a lease, not an in-transaction claim: see *Deviations*. | yes |

## Deviations and notes

These are built differently from, or beyond, the approved SPEC-09 text. They are listed for the owner in the draft revision note at the end of SPEC-09; the approved text is not rewritten.

- **U9, event claim.** An event is claimed with a lease (`CLAIM_LEASE_MS`) rather than by setting `processed_at` inside the run-creation transaction: runs are created through `create_run`, which has its own transaction. A dead claim delays an event, or a debounced burst, by at most the lease. The two-process and storm tests hold.
- **U7 wording.** The status reads "Not firing: <reason> — <what to do>", and a schedule whose next fire time cannot be worked out reads "Not firing: its next fire time cannot be worked out: <error> — fix the schedule or pause it".
- **Beyond the spec: a "finished" status, `nextFire`, `nextFireError` and `unplanned`.** A schedule with no fire time left is *finished*, with the reason in words. `schedules`/`scheduleShow` (MCP) and `ax schedule list`/`show --json` (CLI) carry `nextFire {at, overdue} | null` and `nextFireError`; `scheduleUpcoming` carries `unplanned: [{scheduleId, error}]` so one unplannable schedule does not empty the list. The status order is paused > not running > Not firing > finished > active.
- **A `once` schedule.** A once outside its own startAt/endAt is refused (inclusive bounds) on the server and in the admin. A passed once that has not fired is marked overdue; a paused one says it fires when resumed.
- **Burst storage.** Schema step 11 adds `orch_event_bursts`, so a debounced burst survives restarts and a late event joins its own burst; `SCHEMA_VERSION` is 11. Step 9 moves outside keys losslessly.
- **eventEmit.** A person's `eventEmit` is not attributed to a run (`RunSelf` is not set); only ax's own sources and writes with a run token carry a cause.
- **Trailer trust.** An `Ax-Run:` trailer is trusted when it names a stored run; a worktree mark wins over a trailer naming another run. A trailer naming no stored run is no cause.
- **Hidden policy fields.** A policy field the admin form hides goes back as stored (AOO-07-05).
- **`replace` and approval** (round 18). A new run that waits for approval cancels nothing until it is approved; the approval then cancels the schedule's earlier active runs (`events_round18.rs`).
- **`catchUpLimit` 0** is valid and means none; a time less than 90 s late fires whatever the missed policy.
- **SPEC.md mappings (C1).** AO-3-*, AO-10-03 and AO-12-04 map to AOO-09.

## Accepted limits

Each was raised in review, judged, and accepted rather than fixed:

- A process that dies between deleting a pending fire and firing it loses that fire.
- Older binaries ignore claims.
- One pass reads one snapshot; a pass longer than the lease may overwrite `started` with `cooldown`.
- A retried event fires early while a newer burst waits; a late event debounced into a fired burst keeps that burst's payload; with maxWait, membership is judged by debounce distance; an event folded while a fire is in flight is debounced even if the fire is put back.
- The kill switch switched on mid-pass records `lastFire` as refused; a poll started just before it can still store a change.
- An event that keeps failing blocks the fires behind it; a leftover burst record is audited (`event.burst_cleanup_failed`).
- A late interval's projected times move with the read time while the scheduler is down; an interval or once in a zone the server cannot read still plans.
- `schedulePreview` returns a fixed 60 times; the `overview` answer's `upcoming` lists raw `next_run_at` and is unused by the admin.
- With `replace` and approval, approving a later catch-up time also cancels the earlier runs of its tick; the runs an approval cancels are recorded as cancelled by `scheduler`.
- Admin: the week calendar can miss a day-7 fire in a clock-back hour; `allowSelf:false` is dropped on an unchanged edit; the first preview time has no DST mark; a once in a zone the browser cannot read blocks Save; clock skew can flash a skeleton; legacy custom event options are shown as stored.

## Review rounds

Each round was a fresh reviewer that had not seen the code before, one for the server, CLI and docs and one for the admin and guide. Fixes were made with a test seen failing first.

| Round | Server findings | Admin findings |
|---|---|---|
| 1 | 13 | 8 |
| 2 | 6 | 6 |
| 3 | 7 | 6 |
| 4 | 4 | 5 |
| 5 | 3 | 2 |
| 6 | 1 | 1 |
| 7 | 3 | 2 |
| 8 | 2 | 5 |
| 9 | 2 | 2 |
| 10 | 0 | 2 |
| 11 | 1 | 2 (docs) |
| 12 | 1 (a test that would break in some years) | 4 |
| 13 | 1 | 2 |
| 14 | 3 (one already there before the round) | 2 |
| 15 | 0 | 1 |
| 16 | 3 | 0 |
| 17 | 1 | 0 |
| 18 | 1 | — (no admin code changed after round 17) |
| 19 | 0 | — |

Counts are as the reviewers reported them; plausible findings that did not hold up on reading the code are counted where they were reported.

Not RED first, named: the round 1 admin browser stories could not be run GREEN in the same step and were run after; round 8 updated three earlier-round tests (rounds 4 and 5) whose expected behaviour that round changed.

## Gates (fresh run on `d023079f`)

| Gate | Result |
|---|---|
| `cargo fmt --all --check` | clean |
| clippy `-p ax-orchestrator -p ax-mcp -p ax-policy --no-deps --all-targets -D warnings` | clean |
| `cargo test -p ax-orchestrator -p ax-mcp -p ax-policy` | 1483 passed, 1 failed: the known root-only `ax-policy agents::tests::a_policy_file_that_cannot_be_removed_is_named` |
| `cargo test -p ax-cli --test orchestration_parity` | 15 passed |
| web-ui `npm test` | 567 passed |
| web-ui `npm run typecheck`, `npx vite build` | clean |
| e2e `orchestration-views.spec.ts` (seeded) | 77 passed, with the 390/768/1280 px and axe stories |
| e2e `orchestration.spec.ts` | 29 passed |
| e2e `modules.spec.ts` | 3 passed |
| e2e `admin.spec.ts` | not run in phase 09; its known flaky stories are listed under *Open* in EVIDENCE-08 |

The screenshots in `evidence/09` were taken by an earlier run of the same stories; this run's copies differed only in timestamps and were not committed.

## Open

- The known root-only failure `ax-policy agents::tests::a_policy_file_that_cannot_be_removed_is_named` (this container runs as root).
- The 2 ax-cli clippy errors outside the gated crates (`orch.rs` large_enum_variant, `server_http.rs:787`).
- Webhook, file and push event sources are deferred to a later spec (Q9-3).
- The accepted limits above.
- Flaky admin.spec stories (not touched by phase 09) and phase 07's open items.
- Not production-ready.
