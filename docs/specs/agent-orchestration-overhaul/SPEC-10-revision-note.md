# SPEC-10 revision note (draft)

**Draft — not approved. The approved SPEC-10 stays the agreement until the owner approves this note.**

Spec: [SPEC-10.md](SPEC-10.md) · Evidence: [EVIDENCE-10.md](EVIDENCE-10.md)

The build differs from, or adds to, the approved SPEC-10 in the places below. The review loop is still open (round 7), so this list can grow. For each: where it is, why, and the question.

| # | Deviation | Where | Why | Question |
|---|---|---|---|---|
| R1 | No per-workflow-run lease (U6). Each step is one write transaction with compare-and-set on the node state, fenced on attempt, run, deadline and a retry epoch. | `crates/ax-orchestrator/src/workflow.rs` (`step`, `step_fenced`, `Held`) | The database write lock already serializes advancers and cancels across processes; a lease would add a second mechanism. Scenario 8 tests hold. | Approve the fence without a lease, or ask for a lease? |
| R2 | Retry epoch, schema step 14; the build uses steps 12, 13 and 14 where the spec names step 12. | `schema.rs` (`orch_workflow_runs.epoch`, `SCHEMA_VERSION` 14) | Review round 1: an advance that read the states before a person's retry must change nothing. | Approve? |
| R3 | `ax workflow runs` lists workflow runs; `ax workflow history` now lists revisions (it listed runs before). | `crates/ax-cli/src/commands/orch.rs` (`WorkflowCommand::Runs`, `History`) | `history` means revisions for agents; U8 adds revision history. | Approve the changed meaning of `history`, or keep `history` for runs and name revisions differently? |
| R4 | MCP `workflowStart` still accepts `prompt` as the older name of `input` (U8: `input` on both). | `crates/ax-mcp/src/remote/orchestration.rs` | Older clients keep working. | Keep the alias, or remove it (and when)? |
| R5 | A reject reason is at most 2000 characters (`MAX_REJECT_REASON`), trimmed and counted per character. Also: approval `timeoutSecs` at most 30 days; at most 32 inputs. | `workflow.rs` (`MAX_REJECT_REASON`, `MAX_APPROVAL_TIMEOUT_SECS`, `MAX_INPUTS`); admin reject dialog | Bounded input on every interface (review rounds 1, 5, 6). | Approve the bounds? |
| R6 | An agent node needs a non-empty prompt; a stored workflow with an empty prompt now reports it. | `workflow/check.rs` | Read as "required configuration" in U4 (review round 1). | Approve? |
| R7 | A second cancel of a `cancelling` run leaves it to its worker. This changes `runCancel` and `ax run cancel` for every run. A retry waits until the previous run (and a dependant's run) stopped. | `runs.rs` (`cancel`, `cancel_in`); `workflow.rs` (`retry_node`) | Marking it `cancelled` raised the fence while the process might still run, so a retry could start a second run beside it (review rounds 2 and 5). | Approve the change to run cancel? |
| R8 | A run a person cancelled whose worker was lost (`unknown_outcome` from `cancelling`) ends its node `cancelled`, with no new attempt. | `workflow.rs` (`cancel_before_lost`); `runs.rs` lease recovery | The person's cancel must hold (review round 6). | Approve? |
| R9 | A graceful service stop ends a workflow node's run as lease recovery does (`interrupted` or `unknown_outcome`), not `cancelled`. Other runs are still cancelled. | `runs.rs`, `service.rs` (10-E) | So the node retries or fails with "interrupted by a restart", as U6 and scenario 9 require. | Approve? |
| R10 | `workflowSave` refuses an `id` that differs from the body's id; the admin keeps the id read-only while editing. | `crates/ax-mcp/src/remote/orchestration.rs`; admin editor | An edit could overwrite another workflow (review round 5). | Approve? |
| R11 | `runRetry` of a node's run is refused and points to `workflowRetry`; a person's retry also reopens `cancelled` dependants, not only `skipped` ones. | `runs.rs`, `workflow.rs` (`retry_node`) | A plain run retry did not reopen the node (G10); cancelled dependants would otherwise stay stuck. | Approve? |
| R12 | A workflow that a schedule starts cannot be deleted. | `workflow.rs` (`delete`) | A schedule would point at nothing. | Approve? |
| R13 | Workflow targets: `queue` and `replace` start each fire (no queue of workflow runs); an event schedule does not fire on events caused by the workflow's own agents unless `allowSelf`; a workflow with a required input without a default cannot be a target. | `schedule.rs`, `events.rs` | A workflow run has no queue; the SPEC-09 self-trigger guard applied to the workflow's agents; a fire cannot supply inputs. | Approve? |
| R14 | Website Maintainer: a new agent template `website-deployer`; two paused schedules; install refuses missing agents; `--new-id` renames the schedules. | `templates.rs`, `workflow.rs` (`install_template`) | Keeps the deploy grant on its own agent, set by an operator. | Approve? |
| R15 | Only the declared fields of a validated output are stored; `{{input}}` is now fenced, which changes the prompt text of old workflows. | `workflow.rs` | U3 storage rule and the SPEC-09 fence applied to the old input. | Approve? |
| R16 | Not built: the admin part of U2 (a workflow target in the schedule editor, trigger badges on the canvas). A target is set over MCP or the CLI. | `crates/ax-admin/web-ui` | Not done in 10-D. | Build it in phase 10, or move it to a later phase? |
| R17 | Stand-in runtime markers `E2E-SLOW-ON-REQUEST` and `E2E-FAIL-ONCE`. | `tools/ax-admin-e2e.sh` | To reach running, queued and retry states in the stories. Test-only. | Note only. |

Placeholder for round 7 deviations: <!-- ROUND7-DEVIATIONS -->
