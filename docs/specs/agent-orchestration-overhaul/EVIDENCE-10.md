# EVIDENCE-10: visual workflow designer

Spec: [SPEC-10.md](SPEC-10.md) · Plan: [PLAN-10.md](PLAN-10.md) · Draft revision note: [SPEC-10-revision-note.md](SPEC-10-revision-note.md)

Status: **built; review loop in progress (round 7).** The gate numbers below are the last run before the loop closes (round 6, on `ec6608e5`). They are replaced by one fresh run once the loop closes. Not production-ready: see *Open* at the end.

## Slices

| Slice | Commit | Content |
|---|---|---|
| Spec | `dd864475`, `05be3b38` | SPEC-10 draft, then approved by the owner (Q10-1 … Q10-9). SPEC.md mappings corrected (C1-C3): AOO-10 is the designer, AO-6-* maps to AOO-10, AO-9-* and AOO-02-15 move to PLAN-12. |
| 10-A engine safety | `994e2952` | One transaction per step with compare-and-set on the node state; cancel ends nodes, workflow run and active runs in one transaction; `advance_all` goes on when one run fails; a missing node row is an error; a cancelled node ends the workflow `cancelled` (G11); the executor stores an attempt's end and its requeue together; `ax workflow status` only reads (G15). Race tests on two pools. |
| 10-B part 1 data model | `0d254564` | Declared inputs, output schema validated before redaction, fenced mappings, guards, node options that may only narrow, `wait.secs` 1..604800, approval `timeoutSecs` and reject. Schema step 12. |
| 10-B part 2 limits, retries, targets | `c2dfc062` | Node run limits stored on the run; `blocked` nodes; live `queued` and `approval-required`; attempts with their own keys; `retry_node`; `runRetry` refused for node runs; a schedule may target a workflow. Schema step 13. |
| 10-C validator and interfaces | `a327c57d` | One validator with a list of problems on save and `workflowValidate`; unknown keys refused on save; optional `layout`; `workflowShow`, `workflowHistory`, `workflowRestore`, `workflowRetry`, `workflowReject`, `workflowTemplates`, `workflowTemplateInstall` on MCP and CLI; `ax workflow runs`; contract regenerated. |
| 10-D part 1 designer | `822de221` | Layered layout model; SVG canvas with palette, move, connect, select, delete, panel, guards, auto-layout, dependency view, list view; JSON and YAML views; problems on nodes and edges. Screenshots. |
| 10-D part 2 live run | `e99c3832` | A workflow run on the canvas with states in words, refresh, Cancel, Approve, Reject and Retry; approve and reject of an agent node whose run waits for run approval. Stand-in runtime markers for the stories. Screenshots. |
| 10-E restart, reference | `53c2feb5` | A graceful stop ends a workflow node's run as lease recovery does; restart test with the real `Supervisor`; the `website-maintainer` workflow template, the `website-deployer` agent template and two paused schedules; end-to-end run and recorded evidence. |
| Review fixes | `2d7d3b52` (r1), `d4e2997f` (r2), `f5d19279` (r3), `0f4358c7` (r4), `3e0846aa` (r5), `ec6608e5` (r6) | See *Review rounds*. |

## Requirements and their evidence

Backend test files are in `crates/ax-orchestrator/tests` unless another crate is named. Admin unit tests are in `crates/ax-admin/web-ui/src`. Stories are in `crates/ax-admin/web-ui/e2e/workflow-designer.spec.ts`. Every name below was checked against the tree at `ec6608e5`.

| Row | Evidence | Ticked |
|---|---|---|
| AOO-10-01 Graph editor | U1, scenario 1. Story "10-01 scenario 1: add, connect, move, auto-layout, delete an edge, configure, save, and reopen the same graph" (palette, connect by keyboard, move, auto-layout, edge selected and deleted with the key, panel, guard, dependency view, YAML view, reopen). Layout model, `workflowLayout.test.ts`: "layers: a node sits one layer after the last node it needs (longest path)", "crossings: counted between adjacent layers", "barycenter ordering beats insertion order on a known graph", "barycenter ordering: a long edge passes through placeholder slots and is counted", "node size follows the label width, within bounds", "auto layout: deterministic, layers left to right, no two boxes overlap", "stored layout positions are respected; nodes without one get the automatic place", "edge routes are orthogonal: every segment is horizontal or vertical", "an edge routes around a box that lies in its way". Edit model, `workflowDesign.test.ts`: "connecting adds to needs; a self link, a duplicate and a cycle are refused with a message", "removing an edge drops the need and a guard on it", "the dependency view: ancestors and dependants of a node". Stories "10-01: the designer at … px in the … theme: axe clean, no sideways scroll" (390, 768, 1280 px, dark and light). No new dependency (Q10-8). Zoom and pan: built on the tested `zoomAt`/`fitView` (`forceLayout.test.ts`), with keys and buttons, but no story zooms or pans the designer. | partly: zoom and pan not verified by a story |
| AOO-10-02 Node types | U2, C4, scenario 2. No new kinds. Agent: `workflows.rs` `nodes_run_in_order_in_parallel_and_wait_for_approval`; `workflows_safety.rs` `a_run_for_a_node_of_a_cancelled_workflow_run_is_refused`; `workflows_retry.rs` `node_options_are_applied_to_the_run_and_its_runtime`. Approval: `workflows_model.rs` `an_approval_can_be_rejected_with_a_reason`, `an_approval_with_a_timeout_fails_when_it_runs_out`. Wait: `wait_is_bounded_and_waits_its_seconds_on_a_controlled_clock`. Node limits: `node_options_may_narrow_the_agent_and_never_widen_it`. Workflow as target (scenario 11): `workflows_targets.rs` `a_workflow_target_is_checked_on_save`, `a_manual_trigger_starts_one_workflow_run_and_last_fire_names_it`, `interval_and_cron_ticks_start_one_workflow_run_per_fire`, `an_event_starts_the_workflow_once_with_the_payload_fenced`, `overlap_and_the_hourly_limit_hold_a_workflow_fire_back`, `the_kill_switch_refuses_a_workflow_fire`. The admin has no workflow target in the schedule editor and no trigger badges on the canvas: see *Deviations*. | yes (engine); admin part of U2 not built |
| AOO-10-03 Data flow | U3, scenario 3, `workflows_model.rs`: `declared_inputs_are_checked_at_start_with_the_input_named`, `an_input_declaration_that_does_not_hold_is_refused`, `a_structured_output_is_validated_and_only_the_object_is_stored`, `the_output_is_validated_before_redaction`, `a_mismatch_fails_the_node_with_the_path_and_skips_its_dependants`, `an_output_schema_outside_the_subset_is_refused`, `mappings_fill_a_later_prompt_inside_a_fence_it_cannot_close`, `a_mapping_to_a_non_ancestor_or_an_undeclared_field_is_refused`, `a_guard_on_an_output_field_takes_one_branch_and_two_paths_join`, `every_guard_op_reads_the_stored_value`, `a_guard_that_reads_what_is_not_declared_is_refused`, `old_when_bodies_load_and_keep_their_canonical_form`, `an_old_workflow_keeps_its_single_input_and_it_is_fenced`; review 4: `a_valid_output_stored_after_the_node_states_were_read_completes_the_node`. Guards read only stored outcomes and validated fields. | yes |
| AOO-10-04 Validation on the graph | U4, scenario 4. `workflows_validate.rs`: `every_problem_is_reported_on_its_node_in_one_answer`, `references_cycles_and_bounds_are_reported_together`, `an_agent_node_needs_a_runtime_and_its_grants`, `a_valid_workflow_has_no_problem_and_is_stored`, `the_layout_is_kept_and_checked`, `a_stored_workflow_with_unknown_keys_loads_and_says_so`, `an_agent_node_without_a_prompt_is_a_problem_on_its_prompt`, `revisions_are_read_and_an_earlier_one_is_restored`, `a_restore_is_checked_as_a_save_is`. MCP: `crates/ax-mcp/tests/workflow_actions.rs` `validate_lists_every_problem_and_save_refuses_them`, `show_history_and_restore_read_and_restore_revisions`, `the_schema_lists_the_workflow_actions_and_arguments`; CLI parity in `crates/ax-cli/tests/orchestration_parity.rs`. JSON and YAML: `workflowDesign.test.ts` "canonical form: a fixed key order, so JSON and YAML of one workflow give the same form", "YAML: comments are read past and not kept; strings that look like other values stay strings", "problems: read from the validate answer, each on its node or edge". Story "10-04: problems of Check and of a refused save are shown on their node and in a list". Budgets: agent limits only (Q10-7). | yes |
| AOO-10-05 Live execution | U5, scenarios 5-8. Stories with the stand-in runtime: "10-05 scenario 5 and 6: running and queued on the canvas, and Cancel ends the workflow cancelled", "10-05: an approval node waits (approval-required), a guard not met is skipped, Approve completes and Reject fails with the reason", "10-05: an agent node whose run waits for run approval is approved and rejected from the canvas", "10-05 scenario 7: a failed node shows its error and Retry runs it again", "10-05: a used-up budget blocks a node with its reason; Cancel, then Retry once the budget allows it", "10-05: a refused read shows its error, never an empty graph; a refused action shows the server text", and the run view at 390/768/1280 px in both themes (axe). Model: `workflowRunModel.test.ts` "every live state has a text label and a tone; colour is never the only sign", "Approve and Reject only where a node waits in a run that goes on; Retry only for failed, blocked or cancelled nodes". Backend: `workflows_retry.rs` `queued_and_approval_required_are_read_from_the_run`, `the_kill_switch_blocks_a_node_until_it_is_off`, `no_runtime_blocks_a_node_until_a_process_with_it_advances`, `a_used_up_period_budget_blocks_a_node_without_storing_a_run_each_tick`, `a_hard_refusal_fails_the_node_and_a_cancel_ends_a_blocked_one`, `a_node_with_retries_retries_itself_and_then_fails`, `a_person_retries_a_failed_node_and_its_skipped_dependants_run`, `a_person_retries_a_blocked_or_cancelled_node`; `workflows_safety.rs` `a_cancelled_agent_run_ends_the_workflow_cancelled` (scenario 6), `advancers_and_a_cancel_on_two_pools_start_nothing_in_a_cancelled_workflow` and `workflows_retry.rs` `a_retry_racing_a_cancel_and_advances_on_two_pools_starts_at_most_one_run` (scenario 8). | yes |
| AOO-10-06 Website Maintainer | U7, scenario 10. `workflows_website.rs` `the_website_maintainer_template_is_the_reference_workflow`, `the_template_without_its_agents_is_refused_with_what_to_do`, `a_spec_update_runs_the_website_maintainer_end_to_end`. Story "10-06 scenario 10: the Website Maintainer runs end to end from a spec change, and ends after inspect when nothing needs an update". Recorded run `evidence/10/website-maintainer-run.json`: a run started by `spec.updated` through `website-maintainer-workflow-on-spec-updated` with all five nodes `completed`, a manual run with `needsUpdate: false` that completes after `inspect` with the other four `skipped`, one stand-in deploy, and the audit lines. Screenshots `website-maintainer-*.jpg`. No paid runtime, no network, no deployment. | yes |
| AOO-10-07 Restart recovery | U6, scenario 9. `workflows_restart.rs` with the real `Supervisor`: `a_graceful_restart_retries_the_running_node_and_the_approval_still_waits`, `a_graceful_restart_fails_a_node_without_retries_with_the_reason`, `after_a_crash_the_running_node_retries_and_the_approval_still_waits`. Also `workflows_retry.rs` `a_node_cut_off_by_a_restart_retries_or_fails_with_the_reason`, `a_running_run_whose_worker_is_lost_still_retries`; `workflows_safety.rs` `a_failure_the_executor_retries_is_never_read_as_failed`. | yes |

## Deviations and notes

These are built differently from, or beyond, the approved SPEC-10 text. They are listed for the owner in [SPEC-10-revision-note.md](SPEC-10-revision-note.md); the approved text is not rewritten.

- **No lease on a workflow run (U6).** U6 asks for a per-workflow-run lease with a fencing token. The build has no lease: every step is one write transaction that takes the write lock first and moves a node by compare-and-set from the state it read (`step`, `step_fenced`, `Held` in `workflow.rs`). The race tests of scenario 8 hold.
- **Retry epoch, schema step 14** (round 1). `orch_workflow_runs.epoch`: a person's retry raises it, and every step decided on other nodes' states is fenced on it. Round 3 adds the fence on the node's own attempt, run and deadline. SPEC-10 names only schema step 12; the build uses steps 12, 13 and 14 (`SCHEMA_VERSION` is 14).
- **`ax workflow runs`** (10-C). The list of workflow runs moved from `ax workflow history` to `ax workflow runs`; `ax workflow history` now lists revisions. U8 does not name `runs`, and the meaning of `history` changed for CLI users.
- **MCP `prompt` kept beside `input`.** U8 says the input is `input` on both. `workflowStart` takes `input`, and still accepts `prompt` as its older name.
- **`MAX_REJECT_REASON` 2000** (round 1). A reject reason is trimmed and at most 2000 characters, counted per character, on MCP, CLI and the admin; a longer one is refused and nothing moves. Round 6 makes the admin count as the server does.
- **Other bounds the spec did not name.** `timeoutSecs` of an approval is at most 2 592 000 (30 days); at most 32 declared inputs.
- **An agent node needs a prompt** (round 1). Within U4's "required configuration", reported on the node's `prompt`. A stored workflow with an empty prompt now has that problem in `workflowShow`.
- **A second cancel** (round 5). `runs::cancel` and `cancel_in` leave a `cancelling` run to its worker instead of marking it `cancelled`. This changes `runCancel` and `ax run cancel` for every run, not only workflow runs. A retry stays refused until the previous run really stopped (also for a dependant's run, round 2).
- **A lost worker of a cancelled node** (round 6). A run a person cancelled whose worker was lost before it confirmed the stop is stored `unknown_outcome` from `cancelling`; its node ends `cancelled`, makes no new attempt and is not reported as a restart (`cancel_before_lost`).
- **A graceful stop of the service** (10-E). It ends a workflow node's run as lease recovery does (`interrupted` or `unknown_outcome`) instead of cancelling it, so the node retries or fails with "interrupted by a restart". Other runs are still cancelled.
- **`workflowSave` `id` check** (round 5). A remote save may name the stored workflow it starts from with `id`; a body with another id is refused. The admin sends `id` with every edit and keeps the id read-only while editing.
- **`runRetry` of a node run is refused** (10-B part 2) and points to `workflowRetry`. A person's retry reopens dependants that were `skipped` or `cancelled` (U6 names skipped only).
- **A workflow that a schedule starts cannot be deleted** (10-C). The refusal names the schedule.
- **Workflow targets and overlap.** A workflow run does not wait in a queue: `queue` and `replace` start each fire, `parallel` is bounded by `maxConcurrent`. An event schedule that starts a workflow does not fire on an event caused by one of the workflow's own agents unless `allowSelf`. A workflow with a required input without a default cannot be a target.
- **Website Maintainer pieces** (10-E). A new agent template `website-deployer` holds the deploy step; the install stores two paused schedules (`…-every-30-minutes`, `…-on-spec-updated`), refuses missing agents with what to do, and `--new-id` renames the schedules.
- **Stored outputs.** Only the declared fields of a validated output are stored, redacted. `{{input}}` is now fenced too, so the prompt text of old workflows changes.
- **Admin: unknown keys.** The editor opens from `workflowShow`, names the keys ax does not know, and asks before a save leaves them out.
- **Admin part of U2 not built.** The schedule editor offers no workflow target, and the canvas shows no trigger badges. A workflow target is set over MCP or the CLI.
- **Stand-in markers.** `tools/ax-admin-e2e.sh` adds `E2E-SLOW-ON-REQUEST` (30 s) and `E2E-FAIL-ONCE` (fails the first such run only) beside `E2E-FAIL-ON-REQUEST`, and answers Website Maintainer steps from "Website Maintainer step: <step>" and `E2E-NEEDS-UPDATE:false`. Test-only.

## Accepted limits

Knowingly not done in phase 10; each was checked in the spec, code or guide:

- No new node kinds and no loops (C4, Q10-2); the spec-updated review workflow with its loop stays deferred.
- No workflow budget; nodes are checked against agent limits only (Q10-7, AOO-11-05). The admin Budgets page says budgets per workflow are not available yet.
- Comments and key order of a JSON or YAML source are not kept (Q10-9).
- A node that was mid-run at a restart does not resume: it retries if it has retries, else fails with "interrupted by a restart".
- A cancelled run whose worker was lost stays `unknown_outcome`, and a retry of its node waits until that run ended.
- Webhook, file and push event sources stay deferred (SPEC-09 Q9-3).
- The template's interval schedule is not exercised as such; interval and cron targets are covered by `interval_and_cron_ticks_start_one_workflow_run_per_fire`.

## Review rounds

Each round was a fresh reviewer that had not seen the code before, one for the server, CLI and docs and one for the admin and guide. Each fix commit names the tests it added; whether every test was seen failing first is not recorded in the commit messages.

| Round | Server | Admin | Fix commit | Fixed |
|---|---|---|---|---|
| 1 | 6 | 6 | `2d7d3b52` | Server: retry epoch (schema step 14); attach checks the attempt of the key; retry refused while the previous run is stopping; an agent node needs a prompt; reject reason at most 2000 characters; guide on parallel workflow schedules. Admin: field guards in the panel; guard value kept as typed; comparison read as the server reads it; drafts stay with their node and hold Save; a rename follows output mappings; the editor opens from `workflowShow` and asks about unknown keys. |
| 2 | 1 | 4 | `d4e2997f` | Server: retry refused while a dependant's run is still stopping. Admin: Reload after a conflict reads `workflowShow`; Close, Edit and New ask before dropping changes; guard null read as absent; an invalid node id holds Save; node list buttons named by their text. |
| 3 | 1 (high: run_ended not fenced) | 2 | `f5d19279` | Server: steps decided on a node's own run or deadline are fenced on attempt, run, deadline and epoch; wait and approval timeouts too. Admin: Close, Discard and New drop an Edit still on its way; a rename onto a leftover layout entry keeps the node in place. |
| 4 | 1 (high: stale output read) | 4 | `0f4358c7` | Server: a completed node with a declared output decides on a fresh read of its output. Admin: the editor is locked while a save is on its way; a Check answer counts only for the canvas it checked; a refused save's check takes over; a run question closes once a poll shows the action is gone. |
| 5 | 1 (a second cancel finishes a stopping run, retry beside it) | 2 (id change overwrote another workflow; refused Reject lost its reason) | `3e0846aa` | Server: a cancel of a `cancelling` run leaves it to its worker. MCP: `workflowSave` refuses an `id` that differs from the body's. Admin: id read-only while editing; a refused Reject keeps its dialog and reason, with a 2000-character counter. |
| 6 | 1 (lost worker of a cancelled node restarted it) | 1 (reason counted in UTF-16, paste cut) | `ec6608e5` | Server: a cancelled run whose worker was lost ends the node `cancelled`, no new attempt. Admin: the reason is counted trimmed and per character; a long paste is kept whole and over the limit Reject is held, announced in a live region. |
| 7 | <!-- ROUND7-SERVER --> | <!-- ROUND7-ADMIN --> | | |

Counts are as the reviewers reported them.

## Gates

<!-- GATES: fresh run after the loop closes -->

Last run before closing (round 6, on `ec6608e5`; not re-run for this draft):

| Gate | Result |
|---|---|
| `cargo fmt --all --check` | clean |
| clippy `-p ax-orchestrator -p ax-mcp -p ax-policy --no-deps --all-targets -D warnings` | 0 warnings |
| `cargo test -p ax-orchestrator -p ax-mcp -p ax-policy` | 1585 passed, 1 failed: the known root-only `ax-policy agents::tests::a_policy_file_that_cannot_be_removed_is_named` (this container runs as root; it has failed in every phase) |
| `cargo test -p ax-cli --test orchestration_parity` | 17 passed |
| web-ui `npm test` | 621 passed |
| web-ui `npm run typecheck`, `npx vite build` | clean |
| `ax version` (ax-cli built headless) | `ax 2026.3.0 (headless)` |
| e2e `orchestration-views.spec.ts` | 77 passed |
| e2e `orchestration.spec.ts` | 29 passed |
| e2e `modules.spec.ts` | 3 passed |
| e2e `workflow-designer.spec.ts` | 33 passed (21 stories and 12 axe stories at 390/768/1280 px in two themes) |

The counts agree with the tests each review commit added (round 4: 1580, admin 616, designer 31).

## Open

- The review loop is open: round 7 is running. Its findings, fixes and the fresh gate run are still to come.
- The release rebuild waits for the owner's yes.
- The deviations above wait for the owner's review in [SPEC-10-revision-note.md](SPEC-10-revision-note.md).
- Not verified: zoom and pan on the designer canvas have no story (AOO-10-01).
- Not built: the admin part of U2 (a workflow target in the schedule editor, trigger badges on the canvas).
- The screenshots in `evidence/10` were taken at `822de221`, `e99c3832` and `53c2feb5`, before the review fixes; they are refreshed by the fresh gate run.
- PLAN-10 boxes are not ticked yet.
- The known root-only failure `ax-policy agents::tests::a_policy_file_that_cannot_be_removed_is_named`.
- The accepted limits above, and the open items of phases 07 to 09.
- Not production-ready.
