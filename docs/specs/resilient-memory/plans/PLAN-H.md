# AX-PLAN-RESILIENT-MEMORY-H: Security, performance and regression

Spec: AX-SPEC-RESILIENT-MEMORY ([SPEC.md](../SPEC.md)). Depends on: Phase A-G.
Status: see the table. Draft; capture is not approval. Acceptance criteria are
the AC ids of the same step in [REQUEST.md](../REQUEST.md) section 13.

Code:
- `crates/ax-usage/tests/offline_hardening.rs` (new, 9 tests): the full stack
  (spool, engine, `FullImporter`, SQLite) under hostile input, foreign
  projects, tampering, a closed database, a dead worker and two importers
  alongside online writes.
- `crates/ax-usage/tests/offline_perf.rs` (new, ignored by default): PERF
  measurements, one `PERF {json}` line each.
- `crates/ax-usage/src/offline.rs`: `record_run` no longer writes
  `sync-state.json` for an idle run unless it ends a failure streak. That
  write (an fsynced rename) was the whole cost of an empty-spool preflight.

Test command:
`CARGO_TARGET_DIR=target-offline cargo test -p ax-offline -p ax-db -p ax-memory -p ax-usage --offline --no-fail-fast`,
`cargo test -p ax-mcp --offline --no-fail-fast`,
`cargo check -p ax-cli --no-default-features --features "minimal-grammars mimalloc replication"`,
benchmark `cargo test -p ax-usage --test offline_perf -- --ignored --nocapture`,
then delete `target-offline`.

| Step | Status | Evidence |
|---|---|---|
| H.1 Protocol security | TESTED | Full stack: `a_credential_is_quarantined_and_never_copied_outside_its_file` (rejected, nothing stored, the secret is in no receipt, reason, metrics file or inspection), `imported_text_is_stored_as_data_not_followed` (an "ignore all previous instructions" body is stored once, as data, flagged `instruction_like`), `malformed_oversized_and_unknown_events_never_reach_the_store` (schema 99, unknown type, unknown envelope field, 2 MB event: only the valid event is imported, nothing invalid is deleted). Unit level: `validate.rs`, `spool.rs` (size, depth, traversal, symlinks) |
| H.2 Isolation and authorization | TESTED | `an_event_of_another_project_is_quarantined_in_this_one` (`invalid_project`, neither database changes), `an_authorized_delete_applies_only_to_the_bytes_that_were_authorized` (tampered after authorization: no memory deleted, back in conflicts). Phase F: `the_server_refuses_events_of_another_project_and_oversized_batches`, the remote permission test in `offline_tool.rs` (write keys: status and import only). Policy-denied fallback: `a_disabled_project_imports_nothing_and_creates_no_spool` |
| H.3 Data loss and recovery | TESTED | `an_unavailable_database_keeps_every_event_and_recovers_later` (closed pool: 5 of 5 stay, failure recorded; reopened: 5 imported once, streak ends), `a_worker_that_died_mid_import_loses_nothing_and_duplicates_nothing` (stale claim released, imported once, a rerun changes nothing). Earlier: `a_lost_acknowledgement_is_recognised_as_already_imported`, `a_client_uploads_to_a_remote_project_and_a_lost_answer_is_safe`, `storage_pressure_refuses_without_deleting`. A real full disk was not simulated; the storage limit stands in for it |
| H.4 Concurrency | TESTED | `two_importers_and_online_writes_together_import_each_event_once` (60 events from 3 agents, two concurrent importers, 10 online `remember` calls: 60 offline and 10 online memories, nothing pending or doubled). Earlier: `concurrent_workers_claim_each_event_once`, `ten_agents_publish_concurrently`, `offline_specs_and_plans_enter_the_registry_with_revision_checks` (conflicting plan revisions) |
| H.5 Platforms | PARTIAL | macOS (aarch64) runs everything. Linux and Windows were reviewed, not run: CI (`ci.yml`, ubuntu, windows, macos) is `workflow_dispatch` only and was not dispatched. Review: `cfg(unix)` covers file modes (0600/0700) and directory fsync only; event ids refuse Windows reserved names and `:`. Headless: the slim `ax-cli` build compiles; all tests are headless. Limitations below |
| H.6 Performance | TESTED | [PERFORMANCE.md](../PERFORMANCE.md): empty-spool preflight p95 13.0 ms → 0.50 ms after the fix (debug, M4 Pro); 8 measurements; `an_idle_preflight_writes_nothing_to_disk` keeps the fix |
| H.7 Regression | TESTED | 1103 passed, 0 failed, 5 ignored (77 suites: `ax-offline`, `ax-db`, `ax-memory`, `ax-usage`); `ax-mcp` 595 of 596 in the first full run, then 461 of 461 lib; slim `ax-cli` check clean. Not run: `ax-admin` web UI e2e, graph/search crates outside these four, replication end to end |
| H.8 Audit | TESTED | This table, PERFORMANCE.md, the comparison with BASELINE.md and the limitations below. One blocker found and fixed (PERF-001); none open |

## Actual results, 2026-12-03

With the owner's approval of one local debug build (`target-offline`, 11 GB,
deleted afterwards):

- New hardening suite: **9 passed, 0 failed**. Two expectations of my own were
  wrong on the first run and were corrected, not the code: the reason text is
  `credential_detected: <where>` (the test now checks the prefix and that the
  secret is absent), and `sync` takes its claim timeout from `ax.json`, so the
  dead worker's claim is now aged by its file time.
- Regression: **1103 passed, 0 failed, 5 ignored** (4 existing plus the
  benchmark). `ax-usage` `offline_observability`: 3 of 3 after the
  `record_run` change.
- `ax-mcp`, all targets: 18 suites, **595 passed, 1 failed** in the first
  run: `tools::tests::preflight_is_unchanged_by_agents`. It passed 3 of 3
  alone and the whole lib passed 461 of 461 on the next run. Flaky under
  parallel load; the cause is not determined. It does not touch the offline
  code beyond preflight's idle sync.
- Slim `ax-cli` compile check: clean (existing warnings only).
- Benchmark: see PERFORMANCE.md.

Not run: Linux and Windows (needs a CI dispatch, owner's OK), a release build,
the G.8 browser story, `cargo clippy`.

## Limitations recorded

1. Publishing costs about 14 ms per event and importing about 41 events per
   second in debug: every file is fsynced, and so is its directory on Unix.
   Release numbers are not measured.
2. The preflight budget is checked between events, so a run can overrun it by
   one import (83 ms against 50 ms with 2000 queued, debug).
3. `status` (134 ms) and a filtered listing (74 ms) walk the folders: with
   2000 queued they are slow but they are not on the preflight path.
4. Windows: no Unix file modes; the spool relies on the profile's ACLs. On a
   file system without hard links, publication falls back to an existence
   check and a rename, which is not atomic against a second writer.
5. Peak memory and CPU time are not measured: RSS is read with `ps` after
   each measurement (15 to 24 MB).
6. A real full disk was not simulated; the storage limit test stands in.
