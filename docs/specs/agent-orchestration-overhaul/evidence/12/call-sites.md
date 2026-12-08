# Call sites of the orchestration interfaces (SPEC-12 V9)

Slice 12-B, AOO-12-10, Q12-9 answer (a). This file documents two tables that live as data in code, where tests read them:

- MCP: `CALL_SITES` in `crates/ax-mcp/src/remote/orchestration.rs`. The dispatcher takes the module access and the gate operation of an action from this table. An action without a row is refused as an unknown action. The `_ => Operation::Read` default is gone.
- CLI: `CLI_CALL_SITES` in `crates/ax-cli/src/commands/orch.rs`. The CLI gates are exhaustive matches without a `_` arm, so a new command does not compile until it has its gate. A test parses each row's example command line and checks that the gate the command asks is the row's.

This file is generated from the two tables. When a table changes, regenerate it; the tests fail on the code, not on this file.

## What counts as a service function

A service function is a function of `ax-orchestrator`, or of the host modules of `ax-mcp` (`agent_editor`, `agent_migration`, `orchestration_host`), that reads or writes orchestration state: the registry, the project store or the settings files. These are not counted:

- opening the store, the module gate and the identity gate (`gate::check`, the remote check that global agents are changed on the machine);
- runtime detection (`vendor::detect_*`), which reads no orchestration state;
- pure parsing, checks and formatting (`parse_definition`, `schedule::validate`, `schedule::next_times`, `schedule::upcoming`, `describe::*`, `workflow::validate`).

Each call of an interface calls one service function. Where a command or action takes one of several paths (for example `--rollback`, or a file that is a policy agent), each path calls one; the table lists them as `a | b`.

## Tests

| Test | What it checks |
|---|---|
| `ax-mcp` `contract::every_action_has_one_call_site` | Every action in `ACTIONS` has exactly one row, every row names an action, and every row has a gate and a service function. |
| `ax-mcp` `contract::the_gate_comes_from_the_table_only` | An action without a row has no gate. The `state` argument decides the gate of `killSwitch` and of `agentMigrate` as before. |
| `ax-mcp` `contract::each_workflow_action_has_its_access_and_gate` | The SPEC-10 U8 pins, now read from the table. |
| `ax-mcp` `contract::the_interface_holds_no_sql` (+ `the_sql_check_finds_sql`) | No SQL in the MCP interface outside its tests. |
| `ax-cli` `call_sites::every_command_has_a_call_site` | Every leaf command under `ax agent`, `schedule`, `run`, `event`, `workflow`, `vendor`, `worker` and `ax audit` has a row; every row names a command and a service function. |
| `ax-cli` `call_sites::each_row_is_the_gate_its_command_asks` | Each row's example parses to its command, and `*_access` / `*_operations` give the row's access and operations. |
| `ax-cli` `call_sites::the_cli_holds_no_sql` | No SQL in `commands/orch.rs` outside its tests. |
| `ax-cli` `call_sites::orchestration_help_names_no_slice` | 11-P3: no help text of these commands names a plan slice such as `11-B`. |

The SQL check looks for `sqlx::query`, `query_as(`, `query_scalar(`, `.execute(`, `.fetch_*(` and a string that starts with `SELECT `, `INSERT `, `UPDATE `, `DELETE `, `WITH ` or `PRAGMA `. Comment lines are skipped.

## MCP `ax_orchestration` (63 actions)

| Action | Module access | Gate operation | Service function |
|---|---|---|---|
| `module` | Read | Read | `ModuleSource::status` |
| `overview` | Read | Read | `health::overview` |
| `health` | Read | Read | `health::read` |
| `agents` | Read | Read | `runs::agent_activity` |
| `agent` | Read | Read | `runs::agent_detail` |
| `agentHistory` | Read | Read | `Registry::history` |
| `agentPreview` | Read | Read | `agent_editor::preview` |
| `agentValidate` | Read | Read | `agent_editor::check_save | orchestration_host::check_policy_item` |
| `contextOptions` | Read | Read | `agent_editor::context_options` |
| `agentSave` | Author | ChangeAgent | `Registry::save_expected` |
| `agentClone` | Author | ChangeAgent | `Registry::clone_agent` |
| `agentRestore` | Author | ChangeAgent | `Registry::restore_based_on` |
| `agentEnable` | Author | EnableAgent | `Registry::set_enabled_audited` |
| `agentDisable` | Shutdown | DisableAgent | `Registry::set_enabled_audited` |
| `templates` | Read | Read | `templates::templates` |
| `templateInstall` | Author | ChangeAgent | `templates::install` |
| `schedules` | Read | Read | `schedule::list` |
| `scheduleShow` | Read | Read | `schedule::get` |
| `scheduleUpcoming` | Read | Read | `schedule::list` |
| `scheduleNext` | Read | Read | `schedule::get` |
| `scheduleHistory` | Read | Read | `schedule::history` |
| `schedulePreview` | Read | Read | `schedule::check_preview` |
| `scheduleSave` | Author | ChangeSchedule | `schedule::save_as` |
| `scheduleDuplicate` | Author | ChangeSchedule | `schedule::duplicate` |
| `schedulePause` | Shutdown | ChangeSchedule | `schedule::set_enabled` |
| `scheduleResume` | Author | ChangeSchedule | `schedule::set_enabled` |
| `scheduleDelete` | Author | ChangeSchedule | `schedule::delete` |
| `scheduleTrigger` | Execute | StartRun | `schedule::trigger_fired` |
| `runs` | Read | Read | `runs::list_runs_page` |
| `run` | Read | Read | `runs::run_with_logs` |
| `runSnapshot` | Read | Read | `runs::snapshot` |
| `runStart` | Execute | StartRun | `exec::start` |
| `runReplay` | Execute | StartRun | `exec::start` |
| `runRetry` | Execute | StartRun | `runs::retry_run` |
| `runApprove` | Execute | Approve | `runs::approve_run` |
| `runCancel` | Shutdown | Cancel | `runs::cancel` |
| `audit` | Read | Read | `runs::audit_trail` |
| `limits` | Read | Read | `runs::limits_report` |
| `limitsSet` | Author | SetBudget | `runs::limits_report` |
| `workflows` | Read | Read | `workflow::list` |
| `workflowShow` | Read | Read | `workflow::show` |
| `workflowHistory` | Read | Read | `workflow::revisions` |
| `workflowValidate` | Read | Read | `workflow::check` |
| `workflowTemplates` | Read | Read | `workflow::templates` |
| `workflowRuns` | Read | Read | `workflow::history` |
| `workflowRun` | Read | Read | `workflow::status_with_definition` |
| `workflowSave` | Author | ChangeWorkflow | `workflow::save_value` |
| `workflowRestore` | Author | ChangeWorkflow | `workflow::restore` |
| `workflowTemplateInstall` | Author | ChangeWorkflow | `workflow::install_template` |
| `workflowDelete` | Author | ChangeWorkflow | `workflow::delete` |
| `workflowStart` | Execute | StartRun | `workflow::start_with` |
| `workflowRetry` | Execute | StartRun | `workflow::retry_node` |
| `workflowApprove` | Execute | Approve | `workflow::approve_node` |
| `workflowReject` | Execute | Approve | `workflow::reject_node` |
| `workflowCancel` | Shutdown | Cancel | `workflow::cancel` |
| `events` | Read | Read | `events::query` |
| `event` | Read | Read | `events::detail` |
| `eventTypes` | Read | Read | `events::types` |
| `eventEmit` | Execute | EmitEvent | `events::emit_external` |
| `vendors` | Read | Read | `agent_editor::vendor_readiness` |
| `workers` | Read | Read | `service::workers` |
| `agentMigrate` | state dryRun: Read; Author | state dryRun: ChangeAgent; ChangeAgent | `agent_migration::apply` |
| `killSwitch` | state on: Shutdown; Author | state on: KillSwitchOn; KillSwitchOff | `runs::set_kill_switch` |

## CLI (78 commands, 85 rows)

A command whose gate depends on its arguments has one row per case. Access "none" means the command reads no store and passes no module gate. No operations means no identity gate.

| Command | Case | Module access | Gate operations | Service function |
|---|---|---|---|---|
| `ax agent list` | `ax agent list` | Read | Read | `Registry::list` |
| `ax agent create` | `ax agent create a.yaml` | Author | ChangeAgent | `Registry::create` |
| `ax agent show` | `ax agent show a` | Read | Read | `Registry::resolve | Registry::get` |
| `ax agent update` | `ax agent update a a.yaml` | Author | ChangeAgent | `Registry::update` |
| `ax agent delete` | `ax agent delete a` | Author | ChangeAgent | `Registry::delete` |
| `ax agent clone` | `ax agent clone a b` | Author | ChangeAgent | `Registry::clone_agent` |
| `ax agent validate` | `ax agent validate a.yaml` | none | Read | `validate_definition | orchestration_host::check_policy_item | Registry::check_definition` |
| `ax agent import` | `ax agent import a.yaml` | Author | ChangeAgent | `sync::import_file | Registry::create_with_source` |
| `ax agent export` | `ax agent export a` | Read | Read | `Registry::resolve | Registry::get` |
| `ax agent history` | `ax agent history a` | Read | Read | `Registry::history` |
| `ax agent restore` | `ax agent restore a 1` | Author | ChangeAgent | `Registry::restore_based_on` |
| `ax agent enable` | `ax agent enable a` | Author | EnableAgent | `Registry::set_enabled` |
| `ax agent disable` | `ax agent disable a` | Shutdown | DisableAgent | `Registry::set_enabled` |
| `ax agent archive` | `ax agent archive a` | Shutdown | ChangeAgent | `Registry::archive` |
| `ax agent unarchive` | `ax agent unarchive a` | Author | ChangeAgent | `Registry::unarchive` |
| `ax agent override` | `ax agent override a p.yaml` | Author | ChangeAgent | `Registry::set_project_override` |
| `ax agent migrate` | `ax agent migrate --dry-run` | Read | ChangeAgent | `agent_migration::migrate` |
| `ax agent migrate` | `ax agent migrate` | Author | ChangeAgent | `agent_migration::migrate` |
| `ax agent migrate` | `ax agent migrate --rollback` | Author | ChangeAgent | `agent_migration::rollback` |
| `ax agent sync` | `ax agent sync` | Author | ChangeAgent | `orchestration_host::sync_claude_agents | sync::sync` |
| `ax agent preview` | `ax agent preview a` | Read | Read | `agent_editor::preview` |
| `ax agent context-options` | `ax agent context-options` | Read | Read | `agent_editor::context_options` |
| `ax agent templates` | `ax agent templates` | none | Read | `templates::templates` |
| `ax agent install` | `ax agent install website-maintainer` | Author | ChangeAgent | `templates::install_with_schedule` |
| `ax agent run` | `ax agent run a` | Execute | StartRun | `exec::start` |
| `ax agent run` | `ax agent run a --accept-unenforced` | Execute | StartRun, AcceptUnenforced | `exec::start` |
| `ax schedule list` | `ax schedule list` | Read | Read | `schedule::list` |
| `ax schedule create` | `ax schedule create s.yaml` | Author | ChangeSchedule | `schedule::save_as` |
| `ax schedule show` | `ax schedule show s` | Read | Read | `schedule::get` |
| `ax schedule duplicate` | `ax schedule duplicate s t` | Author | ChangeSchedule | `schedule::duplicate` |
| `ax schedule update` | `ax schedule update s.yaml` | Author | ChangeSchedule | `schedule::save_as` |
| `ax schedule delete` | `ax schedule delete s` | Author | ChangeSchedule | `schedule::delete` |
| `ax schedule pause` | `ax schedule pause s` | Shutdown | ChangeSchedule | `schedule::set_enabled` |
| `ax schedule resume` | `ax schedule resume s` | Author | ChangeSchedule | `schedule::set_enabled` |
| `ax schedule trigger` | `ax schedule trigger s` | Execute | StartRun | `schedule::trigger_fired` |
| `ax schedule next` | `ax schedule next s` | Read | Read | `schedule::get` |
| `ax schedule upcoming` | `ax schedule upcoming` | Read | Read | `schedule::list` |
| `ax schedule preview` | `ax schedule preview s.yaml` | Read | Read | `schedule::check_preview` |
| `ax schedule history` | `ax schedule history s` | Read | Read | `schedule::history` |
| `ax schedule serve` | `ax schedule serve --once` | Execute | StartRun | `service::run_once | service::Supervisor::start` |
| `ax run list` | `ax run list` | Read | Read | `runs::list_runs_page` |
| `ax run show` | `ax run show r` | Read | Read | `runs::run_detail` |
| `ax run logs` | `ax run logs r` | Read | Read | `runs::log_tail` |
| `ax run cancel` | `ax run cancel r` | Shutdown | Cancel | `runs::cancel` |
| `ax run retry` | `ax run retry r` | Execute | StartRun | `runs::retry_run` |
| `ax run approve` | `ax run approve r` | Execute | Approve | `runs::approve_run` |
| `ax run snapshot` | `ax run snapshot r` | Read | Read | `runs::sealed_body` |
| `ax run replay` | `ax run replay r` | Execute | StartRun | `exec::start` |
| `ax run diff` | `ax run diff r q` | Read | Read | `runs::run_pair` |
| `ax run prune` | `ax run prune` | Author | Read | `runs::prune_with` |
| `ax run prune` | `ax run prune --days 30` | Author | Prune | `runs::prune_with` |
| `ax run kill-switch` | `ax run kill-switch on` | Shutdown | KillSwitchOn | `runs::set_kill_switch` |
| `ax run kill-switch` | `ax run kill-switch off` | Author | KillSwitchOff | `runs::set_kill_switch` |
| `ax run kill-switch` | `ax run kill-switch status` | Read | Read | `runs::kill_switch` |
| `ax run budget` | `ax run budget` | Read | Read | `runs::limits_report` |
| `ax run budget` | `ax run budget --max-runs-per-day 3` | Author | SetBudget | `runs::limits_report` |
| `ax event emit` | `ax event emit custom.deploy` | Execute | EmitEvent | `events::emit_external` |
| `ax event list` | `ax event list` | Read | Read | `events::query` |
| `ax event show` | `ax event show e` | Read | Read | `events::detail` |
| `ax event types` | `ax event types` | Read | Read | `events::types` |
| `ax workflow list` | `ax workflow list` | Read | Read | `workflow::list` |
| `ax workflow show` | `ax workflow show w` | Read | Read | `workflow::show` |
| `ax workflow create` | `ax workflow create w.yaml` | Author | ChangeWorkflow | `workflow::save_value` |
| `ax workflow history` | `ax workflow history w` | Read | Read | `workflow::revisions` |
| `ax workflow restore` | `ax workflow restore w 1` | Author | ChangeWorkflow | `workflow::restore` |
| `ax workflow delete` | `ax workflow delete w` | Author | ChangeWorkflow | `workflow::delete` |
| `ax workflow validate` | `ax workflow validate w.yaml` | none | Read | `workflow::check` |
| `ax workflow run` | `ax workflow run w` | Execute | StartRun | `workflow::start_with` |
| `ax workflow status` | `ax workflow status r` | Read | Read | `workflow::status` |
| `ax workflow approve` | `ax workflow approve r n` | Execute | Approve | `workflow::approve_node` |
| `ax workflow reject` | `ax workflow reject r n` | Execute | Approve | `workflow::reject_node` |
| `ax workflow retry` | `ax workflow retry r n` | Execute | StartRun | `workflow::retry_node` |
| `ax workflow cancel` | `ax workflow cancel r` | Shutdown | Cancel | `workflow::cancel` |
| `ax workflow runs` | `ax workflow runs` | Read | Read | `workflow::history` |
| `ax workflow templates` | `ax workflow templates` | none | Read | `workflow::templates` |
| `ax workflow template install` | `ax workflow template install t` | Author | ChangeWorkflow | `workflow::install_template` |
| `ax vendor list` | `ax vendor list` | none | none | `vendor::matrix` |
| `ax vendor detect` | `ax vendor detect` | none | none | `vendor::detect_all` |
| `ax vendor readiness` | `ax vendor readiness` | none | none | `agent_editor::vendor_readiness` |
| `ax vendor capabilities` | `ax vendor capabilities` | none | none | `vendor::matrix | vendor::matrix_entry` |
| `ax vendor validate` | `ax vendor validate claude a.md` | none | none | `VendorAdapter::validate` |
| `ax worker list` | `ax worker list` | none | none | `service::lease_holder` |
| `ax worker status` | `ax worker status` | none | none | `service::lease_holder` |
| `ax worker health` | `ax worker health` | none | none | `health::read` |
| `ax audit` | `ax audit` | Read | Read | `runs::audit_trail` |

## Call sites refactored to one service function

Q12-9 (a): only where an interface called more than one service function. The new functions compose the calls the interface made before, in the same order.

| Interface call | Before | Now |
|---|---|---|
| MCP `overview` | 9 reads (agents, schedules, runs, blocked runs, workflow approvals, lease, health, run counts, kill switch) | `health::overview` |
| MCP `agents` | `Registry::list`, `schedule::list`, `runs::list_runs`, `runs::agent_costs` | `runs::agent_activity` |
| MCP `agent` | `Registry::get`, `Registry::resolve`, `runs::list_runs` | `runs::agent_detail` |
| MCP `agentSave` | `Registry::get`, then `create` or `save` | `Registry::save_expected` |
| MCP `agentValidate` (body) | `agent_editor::stored_state`, `Registry::check_definition` | `agent_editor::check_save` |
| MCP `agentMigrate` | `agent_migration::migrate` or `rollback`, `runs::audit` | `agent_migration::apply` |
| MCP `agentEnable`, `agentDisable` | `Registry::set_enabled`, `runs::audit` | `Registry::set_enabled_audited` |
| MCP `scheduleHistory`, `ax schedule history` | `schedule::get`, `runs::list_runs`, `workflow::schedule_history` | `schedule::history` |
| MCP `run` | `runs::run_detail`, `runs::logs` or `logs_page` | `runs::run_with_logs` |
| MCP `runSnapshot` | `runs::sealed_body`, `runs::manifest` | `runs::snapshot` |
| MCP `runStart`, `ax agent run` | `runs::create_run`, `runs::audit_acceptance` (CLI also: `claim_within`, `exec::execute`) | `exec::start` (with `runs::start_manual`) |
| MCP `runReplay`, `ax run replay` | `runs::replay` (CLI also: `claim_within`, `exec::execute`) | `exec::start` |
| MCP `limits`, `limitsSet`, `ax run budget` | `migrate_period_limits`, the change (`set_limits` in the MCP file, `clear_limits`, `set_project_limits`), `budget_report` | `runs::limits_report`; `set_limits` moved from the MCP file to `runs::set_limits`; the machine settings are read again after the change, as before |
| MCP `workflowRun` | `workflow::status`, `workflow::run_definition` | `workflow::status_with_definition` |
| MCP `workers` | `runs::list_runs`, `service::lease_holder` | `service::workers` |
| `ax agent update` | `Registry::get`, `Registry::save` | `Registry::update` |
| `ax agent install` | `templates::install`, `schedule::save` | `templates::install_with_schedule` |
| `ax run logs` | `runs::logs` or `logs_page`, `runs::get_run` | `runs::log_tail` |
| `ax run diff` | `runs::get_run` twice | `runs::run_pair` |
| `ax run prune` | `set_retention_days`, `set_run_retention_days`, `retention`, `prune`, `prune_runs` | `runs::prune_with` |

Messages that the MCP file and the CLI built themselves are now `Error::Request`, a new error variant that shows its text as is. For example: "body must be an object", "--days is at least 1", and the hint after a missing runtime.

One difference remains, and it only shows on refused input. `ax run budget` moved the earlier period limits into the budget settings before it checked its flags. Now the move happens in `runs::limits_report`, after the flags pass. A refused command line therefore no longer runs that one-time move. The next accepted `ax run budget`, MCP `limits` or `limitsSet` runs it.

## Red first

Both runs used the code as it was on HEAD. Each table held only the rows that HEAD's maps named outright, not the rows reached only through a default arm.

`cargo test -p ax-mcp --lib -- contract::`:

```text
test remote::orchestration::contract::every_action_has_one_call_site ... FAILED
actions without exactly one call-site row: ["agents", "agent", "agentHistory", "schedules", "scheduleNext", "runs", "run", "runSnapshot", "limits", "workflows", "workflowRuns", "workflowRun", "events", "vendors", "workers", "overview", "health", "schedulePreview", "workflowValidate", "templates", "module", "audit", "agentPreview", "agentValidate", "contextOptions", "scheduleShow", "scheduleUpcoming", "scheduleHistory", "event", "eventTypes", "workflowShow", "workflowHistory", "workflowTemplates"]; rows of no action: []
test result: FAILED. 2 passed; 1 failed
```

`cargo test -p ax-cli --no-default-features --features "minimal-grammars mimalloc replication" --bin ax -- call_sites`, with the HEAD help text of `ax run budget`:

```text
test commands::orch::call_sites::every_command_has_a_call_site ... FAILED
commands without a call-site row: ["agent create", "agent update", "agent delete", "agent clone", "agent import", "agent restore", "agent enable", "agent archive", "agent unarchive", "agent override", "agent migrate", "agent sync", "agent install", "schedule create", "schedule duplicate", "schedule update", "schedule delete", "schedule pause", "schedule resume", "run prune"]; rows of no command: []
test commands::orch::call_sites::orchestration_help_names_no_slice ... FAILED
help that names a slice: ["ax run budget: 11-B"]
test result: FAILED. 2 passed; 2 failed
```

The 33 MCP actions were the read actions that only the `_ => Operation::Read` and `_ => Access::Read` defaults gated. The 20 CLI commands were gated only through the `_ =>` arms of `agent_operations`, `agent_access`, `schedule_operations`, `schedule_access` and `run_access`. Those arms are now explicit lists.

## Gates

Gates on 12-B (2026-12-07), working tree fingerprint unchanged across the run: fmt, clippy (0), Rust 2298 passed with the known root-only failure, parity 28, npm 655, typecheck, vite build, `ax version` "(headless)", e2e orchestration-views 83 (seeded), orchestration 30, modules 3. workflow-designer: the first run stopped at its first story "10-01 scenario 1" (a drag meant to connect agent-1 to approval-1 moved approval-1 instead); 12-B changed no web file; two reruns of the whole suite passed 62 of 62. Listed as a pink-gate flake (12-P1).
