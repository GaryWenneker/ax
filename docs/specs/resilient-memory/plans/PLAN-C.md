# AX-PLAN-RESILIENT-MEMORY-C: Agent fallback integration

Spec: AX-SPEC-RESILIENT-MEMORY ([SPEC.md](../SPEC.md)). Depends on: Phase B.
Status: TESTED on 2026-12-03 (owner approved the local test build). Draft;
capture is not approval. Not VERIFIED as a phase: no running ax calls the
transport selection yet (CLI and MCP wiring is Phase F), and `ax remember` /
`ax_remember` do not accept an operation id yet (Phase D).

Code: `crates/ax-offline/src/{transport,writer}.rs`, the provisional-project
rule in `validate.rs`, `crates/ax-policy/src/ide_seed.rs`
(`OFFLINE_PROCEDURE_SENTENCE`, drift check), `crates/ax-policy/templates/`
(claude, cursor, continue, cline rules and block, startup skill v8,
degraded-continue rule v3), `crates/ax-policy/tests/offline_procedure.rs`.

Test command:
`CARGO_TARGET_DIR=target-offline cargo test -p ax-offline -p ax-policy --offline`,
then delete `target-offline`.

| Step | Status | Evidence |
|---|---|---|
| C.1 Shared transport-selection semantics | TESTED | `transport::persist`: MCP, then CLI, then spool, else UNPERSISTED. Tests `mcp_first_when_it_works`, `cli_when_mcp_is_unavailable`, `spool_when_both_are_unavailable`, `nothing_works_is_unpersisted_not_silence` |
| C.2 Transport failure classification | TESTED | `Failure` and `Failure::from_cli`; refusals never fall back. Tests `cli_failures_are_classified`, `a_refusal_never_falls_back`, `a_forbidden_transport_is_not_tried` |
| C.3 Generated agent instructions | TESTED | One offline-procedure paragraph in every bootstrap surface and in the CLAUDE.md / AGENTS.md managed blocks (Gemini, Copilot, Windsurf use the AGENTS block); `verify`/drift report a block that lost it. Tests `every_bootstrap_surface_carries_the_offline_procedure_once`, `the_offline_procedure_names_a_complete_event_and_marker`, `verify_names_a_managed_block_that_lost_the_offline_procedure`. User text outside the markers is untouched (existing marker tests still pass) |
| C.4 Agent identity and context | TESTED | `writer::Identity`; one provisional session id when ax gave none. Tests `events_carry_identity_and_sequence`, `a_session_without_an_ax_id_gets_one_provisional_id` |
| C.5 Transport-independent operation identity | TESTED (crate level) | The event id is the operation id for MCP, CLI and spool; an ambiguous answer is spooled under the same id. Tests `the_operation_id_survives_every_transport`, `an_ambiguous_write_is_reconciled_not_repeated`, `an_ambiguous_answer_is_spooled_under_the_same_id`. Open: the MCP and CLI memory writes must accept the operation id (Phase D) |
| C.6 Retry and availability | TESTED | Busy: 3 attempts, backoff 100 ms doubling to 2 s. A dead transport is skipped for 60 s. Tests `busy_retries_with_backoff_then_falls_back`, `a_dead_transport_is_skipped_for_the_rest_of_the_window`, `a_disabled_spool_is_blocked_not_unpersisted` |
| C.7 Status reporting | TESTED | `Mode` and `Availability::report`: one line per mode change. Test `status_lines_appear_once_per_mode_change` |
| C.8 Validate integrations | PARTIAL | Filesystem-only agent: tests `a_file_only_agent_following_the_instructions_is_accepted`, `without_a_manifest_the_agent_writes_an_unresolved_project_that_waits`, `an_unknown_project_is_provisional_and_waits`. MCP-only and CLI-only are covered with simulated transports only; against a real ax: the built ax ran the CLI path and an MCP stdio session end to end (`tools/offline-e2e.sh`, 28 of 28). Still open: an agent session with MCP and then the CLI switched off |

## Actual results, 2026-12-03

First run: `ax-offline` lib tests did not compile (E0499: two test closures
borrowed one `Vec`). Fixed with a `RefCell` in the test; no production code
changed. Second run: **ax-offline 39 unit + 18 integration passed; ax-policy
481 unit + 6 + 2 (`offline_procedure.rs`) + 1 integration passed; 0 failed.**
The three new `ide_seed` tests were confirmed by name. No warnings from these
crates (only the existing unused-workspace-dependency warnings for `gix` and
`self_update`). `target-offline` (1.6 GB) was deleted. `cargo clippy` was not
run.
