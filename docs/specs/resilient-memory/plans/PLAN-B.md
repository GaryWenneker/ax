# AX-PLAN-RESILIENT-MEMORY-B: Offline storage and protocol

Spec: AX-SPEC-RESILIENT-MEMORY ([SPEC.md](../SPEC.md)). Depends on: Phase A.
Status: TESTED on 2026-12-03 (owner approved the local test build). Not
VERIFIED as a phase: AC-B.1.1 (`ax init` wiring) waits for Phase F.

Crate: `crates/ax-offline` (`src/{lib,ids,limits,model,validate,spool}.rs`,
`templates/`, `tests/spool.rs`). Workspace member and workspace dependency
added in `Cargo.toml`.

Test command:
`CARGO_TARGET_DIR=target-offline cargo test -p ax-offline --offline`, then
delete `target-offline`.

| Step | Status | Acceptance | Code | Tests |
|---|---|---|---|---|
| B.1 Directory initialization | TESTED | AC-B.1.2 existing projects, AC-B.1.3 files kept, AC-B.1.4 no `.gitignore` change needed (`.ax/` ignored). AC-B.1.1 `ax init` wiring is BLOCKED on Phase F (CLI) | `Spool::init` | `init_creates_the_layout_and_keeps_existing_files`, `init_fills_a_missing_project_id_but_never_replaces_one` |
| B.2 Versioned models | TESTED | AC-B.2.1 to AC-B.2.4 | `model.rs` | `model::tests::*` |
| B.3 Schemas and validators | TESTED | AC-B.3.1 to AC-B.3.4 | `validate.rs`, `templates/*.schema.json` | `validate::tests::*` |
| B.4 Identity and dependencies | TESTED | AC-B.4.1 to AC-B.4.3; AC-B.4.4 provisional ids recognised, mapping is Phase E | `ids.rs`, `validate.rs` | `ids::tests::*`, `ids_must_be_safe_and_match_the_file`, `a_self_dependency_is_refused` |
| B.5 Safe publication | TESTED | AC-B.5.1 to AC-B.5.4 | `Spool::publish_bytes`, `discover` | `publish_is_atomic_idempotent_and_never_overwrites`, `a_file_only_agent_publishes_with_a_ready_marker`, `incomplete_json_waits_then_is_quarantined` |
| B.6 Lifecycle states | TESTED | AC-B.6.1 to AC-B.6.6 | `claim`, `complete`, `defer`, `release_stale_claims` | `concurrent_workers_claim_each_event_once`, `a_stale_claim_returns_to_pending`, `deferring_keeps_the_event_and_counts_attempts` |
| B.7 Storage safeguards | TESTED | AC-B.7.1 to AC-B.7.4 | `make_dir`/`open_new` modes, `StoragePressure`, `ensure_real_dir`, `prune` | `spool_folders_and_files_are_private_to_the_owner`, `storage_pressure_refuses_without_deleting`, `traversal_ids_are_refused`, `symlinks_are_not_followed`, `prune_never_removes_unacknowledged_events` |
| B.8 Independent storage tests | TESTED | AC-B.8.1 to AC-B.8.4: the crate has no MCP, CLI or database dependency; file-only, interrupted and concurrent cases are tests | | `ten_agents_publish_concurrently`, plus the above |

End-to-end scenarios covered at crate level by Phase B tests: TEST-004 to 006,
010, 018, 021 to 024, 026 to 030, 049, 050, 051, 053, 054, 055, 057 (partial),
062, 074, 075.

## Actual results, 2026-12-03

`CARGO_TARGET_DIR=target-offline cargo test -p ax-offline --offline` on the
machine in [BASELINE.md](../BASELINE.md): first build of the crate, 0
warnings shown in the tail, **22 unit tests passed, 18 integration tests
passed, 0 failed**. The two concurrency tests were run 5 more times: 5 of 5
passed (5.40 to 5.57 s each). `target-offline` (259 MB) was deleted afterwards.
`cargo clippy` was not run (not part of the approved build).

Risk found: `ten_agents_publish_concurrently` takes about 5 s because every
publish sums the spool's storage by listing the lifecycle folders, so 500
publishes cost O(n²) directory reads. Fine for the 100 MB default, but Phase H
(PERF-008, TEST-059 to 061) must measure it and Phase D should cache the total.
