# AX-PLAN-RESILIENT-MEMORY-D: Recovery and synchronization engine

Spec: AX-SPEC-RESILIENT-MEMORY ([SPEC.md](../SPEC.md)). Depends on: Phase B, C.
Status: TESTED on 2026-12-03 (owner approved the local test build). Draft;
capture is not approval. Not VERIFIED as a phase: D.5 manual resolution and
D.7 triggers other than preflight wait for Phase F; session, turn, spec, plan
and context events wait for their importers in Phase E.

Code:
- `crates/ax-offline/src/engine.rs`: `run`, `Importer`, `Decision`,
  `RunOptions`, `RunReport`, `ONLINE_CONTENT_HASH`. No database.
- `crates/ax-db/src/offline_applied.sql`: migration 55, table
  `offline_applied`.
- `crates/ax-memory/src/offline.rs`: `DbImporter`, `sync_offline`,
  `SyncBudget`, `project_identity`, `remember_operation`.
- `crates/ax-mcp/src/tools.rs`: preflight imports a bounded batch and reports
  `offline`; `ax_remember` takes `operationId`
  (`crates/ax-mcp/src/tool_schemas.rs`).
- `crates/ax-cli`: `ax remember --operation-id`.

Test command:
`CARGO_TARGET_DIR=target-offline cargo test -p ax-offline -p ax-db -p ax-memory --offline`
and `cargo check -p ax-cli --no-default-features --features "minimal-grammars mimalloc replication"`,
then delete `target-offline`.

| Step | Status | Evidence |
|---|---|---|
| D.1 Shared Rust recovery engine | TESTED | `ax_offline::run` over the `Importer` trait; `DbImporter` over the existing ax database, no second database. Tests `engine::tests::valid_events_are_applied_once_with_receipts`, `a_decision_becomes_a_memory_with_its_receipt` |
| D.2 Validation and resolution | TESTED | Validation after every claim; project identity per database (`project_metadata.offline_project_id`), a foreign manifest is not imported; dependencies before dependents; revision check on updates. Tests `invalid_events_are_quarantined_with_a_reason`, `a_spool_of_another_project_is_not_imported`, `a_spool_without_a_project_id_receives_the_database_id`, `streams_apply_in_sequence_and_dependencies_first`, `a_missing_dependency_waits_and_is_never_rejected`, `a_dependency_cycle_is_deferred_not_lost` |
| D.3 Transactional idempotency | TESTED | `offline_applied` row in the same `BEGIN IMMEDIATE` transaction as the memory change; same hash: already imported, other hash: `event_id_reused`; a taken or purged memory id: `memory_id_taken`. Tests `duplicate_delivery_and_a_lost_receipt_apply_once`, `a_crash_after_commit_before_the_receipt_is_recognised`, `a_reused_event_id_is_a_conflict_and_changes_nothing` |
| D.4 Lifecycle processing | TESTED | Stale claims released at the start of a run; a store failure defers and stops; types without an importer wait (`importer_unavailable`). Tests `a_crashed_worker_claim_is_released_and_finished`, `a_store_failure_defers_and_stops_the_run`, `types_the_importer_cannot_apply_yet_wait`, `session_events_wait_until_their_importer_exists` |
| D.5 Conflict handling | TESTED | Detected and preserved in `conflicts/` with a reason: `event_id_reused`, `memory_id_taken`, `stale_revision`, `memory_not_found`, `destructive_change_needs_review`. Test `an_update_checks_the_revision_and_a_delete_waits_for_review`. Authorized manual resolution (`ax offline resolve`) completed in Phase F: test `a_delete_waits_until_a_person_authorizes_exactly_that_event` |
| D.6 Durable acknowledgements | TESTED | Receipts after the commit, with canonical ids and attempt counts; `duplicate` on replays; nothing is pruned that is not acknowledged (Phase B). Same tests as D.3, plus `an_operation_written_online_is_already_imported` |
| D.7 Automatic triggers | TESTED | Every preflight (MCP and `ax preflight`, which runs the same tool) imports at most 25 events in about 50 ms (configurable since Phase F); nothing happens without `.ax/offline`. Test `nothing_to_do_is_cheap_and_creates_nothing`; the preflight wiring is compile-checked only. Startup, periodic and reconnect triggers completed in Phase F: test `auto_sync_off_leaves_events_for_a_manual_sync` |
| D.8 Recovery and integrity tests | TESTED | Crash after commit, duplicate delivery, lost acknowledgement, reused ids, conflicts, 4 concurrent workers on 40 events. Test `concurrent_workers_apply_each_event_once` (6 of 6 runs passed) |

Also done here (open from Phase C, C.5): `ax_remember operationId` /
`ax remember --operation-id` make a write idempotent and record it in
`offline_applied`, so a spooled copy of the same operation is
`already_imported`. Test `an_operation_id_makes_remember_idempotent_across_transports`.
Known gap: the memory and its row are not one transaction there; a crash in
between turns a spooled copy into a `memory_id_taken` conflict, never a
duplicate.

Not done: the cached spool size (O(n²) publish, noted in Phase B) is left for
Phase H, where PERF-008 measures it.

## Actual results, 2026-12-03

First build, no compile errors. **458 tests passed, 0 failed, 3 ignored
(existing)** across `ax-offline`, `ax-db` and `ax-memory`, including the 13
new engine tests and the 12 new import tests. `concurrent_workers_apply_each_event_once`
passed 5 more times. `cargo check` of slim `ax-cli` (which builds `ax-mcp`)
finished with only existing warnings. `ax-mcp`'s own tests and `cargo clippy`
were not run. `target-offline` (3.3 GB) was deleted.
