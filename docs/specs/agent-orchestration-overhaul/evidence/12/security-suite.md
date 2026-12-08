# 12-D: the failure and security suite (SPEC-12 V4, AOO-12-04)

Date: 2026-12-07. Platform: Linux x86_64. Branch `ccr-1c3a22de-jkmzkj`, base `e9b13ac8`, with the
uncommitted 12-D changes in `crates/ax-orchestrator`.

## The failure suite, run again

`cargo test --no-fail-fast -p ax-orchestrator` (`--target-dir target-dev`,
`CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0`): 60 test binaries, 590 passed, 0 failed,
4 ignored. `tests/failure_suite.rs`: 11 of 11 passed (`f01` to `f11`).

## Map: each security scenario to its test

Paths are under `crates/`. "New" tests are in `ax-orchestrator/tests/security_suite.rs`.

| # | Scenario (SPEC-12 V4) | Test(s) | Origin |
|---|---|---|---|
| 1 | The gate per identity | `ax-orchestrator/tests/gate.rs::the_gate_matrix` (every operation against owner, project admin, client key and run; refusals audited); `gate.rs::a_run_with_its_variables_unset_is_still_a_run`; `gate.rs::outside_a_run_the_owner_is_the_owner`; `ax-mcp/tests/run_gate.rs::a_run_cannot_enable_an_agent_through_the_policy_tool` | phase 05 |
| 2 | A run token used on another run | **new** `security_suite.rs::s02_a_run_token_used_on_another_run_names_only_its_own_run`; with `gate.rs::the_run_token_names_the_run_while_it_is_active` (only the hash is stored, the token ends with the run) and `gate.rs::a_borrowed_run_id_names_no_run` (an id without a token) | new; phase 05 |
| 3 | Redaction at the storage boundary | `ax-orchestrator/tests/leaks.rs::no_secret_reaches_the_orchestrator_store` (ten secret shapes through prompt, output, error, events and every public free-text writer; none in any text column of any `orch_*` table); `events.rs::context_reaches_the_run_and_the_snapshot_with_secrets_masked`; `workflows_model.rs::the_output_is_validated_before_redaction` | phase 05 |
| 4 | The child environment allowlist | `ax-orchestrator/tests/grants.rs::the_child_gets_only_granted_variables`; `grants.rs::a_replay_gets_no_variables_and_reads_its_sealed_grants` | phase 05 |
| 5 | Grants for push and deploy | **new** `security_suite.rs::s05_push_and_deploy_each_need_their_own_grant`; with `grants.rs::a_grant_lets_a_scheduled_run_start_and_only_an_operator_adds_one` (deploy and network), `grants.rs::a_replay_never_uses_a_git_grant`, `events.rs::a_replay_uses_the_original_agent_and_never_pushes_or_deploys`, `grants.rs::an_event_payload_cannot_grant` | new; phase 05 |
| 6 | The kill switch | `ax-orchestrator/tests/failure_suite.rs::f11_the_kill_switch_stops_runs_and_says_why`; `runs.rs::nothing_runs_while_orchestration_is_off_or_the_kill_switch_is_on`; `workflows_targets.rs::the_kill_switch_refuses_a_workflow_fire`; `workflows_retry.rs::the_kill_switch_blocks_a_node_until_it_is_off`; `events_round7.rs::an_event_fire_stopped_by_the_kill_switch_mid_pass_waits` | phases 03, 05, 09, 10, 11 |
| 7a | Duplicate execution: two hosts | `failure_suite.rs::f08_two_hosts_one_leader_and_one_run_per_fire_time`; `service.rs::l5_two_processes_one_service_and_a_takeover`; `two_processes.rs::two_processes_that_bypass_the_lease_start_one_run_per_fire_time_and_event`; `events_safeguards.rs::two_pools_ticking_one_database_start_one_run_per_fire_time_and_event` | phases 03, 09, 11 |
| 7b | Duplicate execution: two advancers | `workflows_safety.rs::advancers_and_a_cancel_on_two_pools_start_nothing_in_a_cancelled_workflow`; `workflows_retry.rs::a_retry_racing_a_cancel_and_advances_on_two_pools_starts_at_most_one_run` | phase 10 |
| 7c | Duplicate execution: an event storm | `events_safeguards.rs::a_storm_of_1000_events_starts_at_most_the_hourly_limit`; `events.rs::an_event_starts_the_matching_schedule_once_however_often_it_is_delivered`; `events_safeguards.rs::a_burst_of_five_fires_once_after_the_quiet_period_with_the_last_payload` | phase 09 |

## The new tests and their red

Both new tests pass on the current code: the behaviour existed, only the named test was missing.
Each was made red by a named mutation, applied to `src`, run, and reverted (the files were copied
back from a saved copy; `git diff` of both files is empty afterwards).

| Test | Mutation | Red output |
|---|---|---|
| `s02_a_run_token_used_on_another_run_names_only_its_own_run` | `gate::detect_local` reads `AX_RUN_ID` first and returns that run when it is active, before the token is checked | `assertion left == right failed: token A never acts as run B` (the probe with run A's token and run B's id was named run B) |
| `s05_push_and_deploy_each_need_their_own_grant` | the `git` line of `exec::unenforced_controls` dropped | `left: Some("blocked: this runtime cannot enforce the deployment restriction")`, `right: Some("blocked: this runtime cannot enforce the git restriction, the deployment restriction")`: a run without the git grant would no longer be blocked on push |

What each new test checks:

- `s02`: two active runs A and B, each with its own token. A child process carrying A's token
  and `AX_RUN_ID=B` is run A; B's token with A's id is run B; a made-up token is a run identity
  that names no run. After both runs end, A's token names no run and does not fall back to the
  id it is carried with.
- `s05`: an agent that may not push and may not deploy, on a runtime that enforces neither, is
  blocked naming both restrictions. A run identity and a client key cannot add the `git` or the
  `deploy` grant (four refusals, each audited). The `git` grant alone still blocks on deployment.
  With both grants from the operator the run completes and its snapshot lists `grantsUsed`
  `deploy`, `git` and both restrictions as accepted.

## Related (V2): the supervisor restart

`service.rs::l14_a_panic_of_the_supervisor_task_restarts_the_service_loop` (AOO-03-14) uses a
test-only hook, `ServiceOptions::supervisor_fault`, which hosts leave `None`. Red on the base
(hook added, fix not yet): the loop never ran again after the first injected panic,
`timed out waiting for the injected panics happened`. Green after the fix.
