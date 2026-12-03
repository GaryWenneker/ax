# AX-PLAN-RESILIENT-MEMORY-F: CLI, MCP and remote integration

Spec: AX-SPEC-RESILIENT-MEMORY ([SPEC.md](../SPEC.md), sections 5.3, 5.4, 7,
9). Depends on: Phase D. Status: TESTED on 2026-12-03 (owner approved the
local test build). Draft; capture is not approval. Not VERIFIED as a phase:
the `ax offline` command itself and a real remote round trip over HTTP are
compile-checked only.

Code:
- `crates/ax-offline/src/config.rs`: `OfflineConfig`, `load`, `Trigger`.
- `crates/ax-offline/src/ops.rs`: `list`, `inspect`, `validate_pending`,
  `resolve`, `retry_all`, `doctor`, `upload`, `audit_trail`.
- `crates/ax-offline/src/spool.rs`: `prune_with`, `relocate`, `reason`,
  `append_audit` (`resolutions.jsonl`).
- `crates/ax-memory/src/offline.rs`: `authorize_destructive`, authorized
  `memory.deleted`, `SyncOutcome::Disabled`, `SyncBudget::preflight`.
- `crates/ax-usage/src/offline.rs`: `sync_for`, `authorize_destructive`,
  `import_submitted`, `status_json`, `result_json`.
- `crates/ax-cli/src/commands/offline.rs`: `ax offline …` and the upload
  client (`--remote`).
- `crates/ax-mcp/src/offline_tool.rs`: `ax_offline`; schema in
  `tool_schemas.rs`; gated in `tool_filter.rs`; remote permissions in
  `remote/server.rs`; read classification in `event_source.rs`; never
  stubbed (`ax-usage/src/context_cache.rs`).
- `crates/ax-mcp/src/engine.rs`: startup and periodic worker; preflight in
  `tools.rs` follows the configuration.

Test command:
`CARGO_TARGET_DIR=target-offline cargo test -p ax-offline -p ax-db -p ax-memory -p ax-usage --offline --no-fail-fast`,
`cargo test -p ax-mcp --lib` and
`cargo check -p ax-cli --no-default-features --features "minimal-grammars mimalloc replication"`,
then delete `target-offline`.

| Step | Status | Evidence |
|---|---|---|
| F.1 CLI inspection | TESTED | `ax offline status`, `list`, `inspect`, `validate` over `ops` and `status_json`. Tests `list_shows_metadata_without_payload_and_is_bounded`, `inspect_withholds_a_payload_with_a_credential`, `validate_reports_without_moving_anything`, `status_reports_counts_project_and_config_warnings`. The command wiring is compile-checked only |
| F.2 CLI recovery | TESTED | `sync`, `retry`, `doctor`, `conflicts`, `resolve --retry/--dismiss/--apply --yes`, `prune [--dry-run]`; audit trail. Tests `a_conflict_is_retried_or_dismissed_with_an_audit_record`, `prune_dry_run_lists_only_acknowledged_events`, `doctor_names_problems_and_says_healthy_otherwise`, `a_delete_waits_until_a_person_authorizes_exactly_that_event`, `only_destructive_conflicts_can_be_applied` |
| F.3 MCP capabilities | TESTED | One opt-in tool `ax_offline` (deviation in SPEC section 9), same `ops` and engine; apply refused over MCP. Tests `ax_offline_is_opt_in_and_its_schema_stays_small`, `remotely_a_writer_may_only_learn_the_project_and_upload` |
| F.4 Remote event upload | TESTED | Client discovery and bounded batches, receipts checked by hash, interrupted upload returns events, resend safe; server `import_submitted`. Tests `upload_applies_remote_receipts_in_bounded_batches`, `an_interrupted_upload_keeps_everything_and_a_resend_is_safe`, `a_receipt_for_other_bytes_or_no_receipt_keeps_the_event_pending`, `a_client_uploads_to_a_remote_project_and_a_lost_answer_is_safe`, `the_server_refuses_events_of_another_project_and_oversized_batches`. On built binaries (`tools/offline-e2e.sh`): `ax offline sync --remote` against `ax mcp remote serve` imports 3 events, a read-only key cannot upload, a resend imports nothing twice, the client keeps the receipts, the server lists the client's report, no key in the server log. Two bugs found and fixed there: an agent-started spool (only `pending/`) could not be uploaded, and marker-mode events arrived without their ready file and never imported (`uploaded_marker_bytes_are_complete_without_the_agents_marker`) |
| F.5 Configuration | TESTED | `"offline"` in `ax.json` and `~/.ax/config.json`, precedence with security exceptions, clamping, warnings. Tests `config::tests::*` (5), `a_disabled_project_imports_nothing_and_creates_no_spool`, `auto_sync_off_leaves_events_for_a_manual_sync`, `without_archiving_an_explicit_sync_prunes_what_it_imported` |
| F.6 Editions | TESTED | Slim `ax-cli` compile check clean (existing warnings only). Full not built (rule `slim-ax-only`); it links the same crates |
| F.7 Compatibility and diagnostics | PARTIAL | `doctor`; an older remote without `ax_offline` leaves events pending; an old `protocol.md` is reported, not rewritten; unsupported schema versions are rejected as before; schema size under 3 KB and hidden by default. Older clients against this server are not tested |
| F.8 Transport validation | TESTED | Local engine (CLI and MCP share it), the remote path in process, mixed recovery (lost answer, resend). Run on the built ax: the CLI binary (17 checks), an MCP stdio session with `AX_MCP_TOOLS=offline` (tool listed, status, apply refused) and a real remote HTTP server (7 checks); 28 of 28 |

Also done (open from Phase D): D.5 manual resolution and D.7 startup,
periodic and reconnect triggers.

Found while testing: the first version of the server worker ran a startup
sync right away; that created the spool and a snapshot while the index
catch-up was writing, and two `ax-mcp` tests failed now and then with an
SQLite schema error (`nodes_fts`). The worker now waits for the catch-up and
runs only when events wait. Without the worker the tests passed 6 of 6, with
the fixed worker 6 of 6.

## Actual results, 2026-12-03

**1084 tests passed, 0 failed, 4 ignored (existing)** in 74 suites across
`ax-offline`, `ax-db`, `ax-memory` and `ax-usage`, including 14 new `config`
and `ops` tests and the 8 tests of `ax-usage/tests/offline_recovery.rs`.
`ax-mcp --lib`: **460 passed, 0 failed** after the worker fix (one run before
the fix failed 1). The `ax-mcp` integration tests (`tests/remote_admin.rs`,
whose admin tool list now names `ax_offline`) and `cargo clippy` were not
run. Slim `ax-cli` check: only existing warnings. `target-offline` (8.3 GB)
was deleted.
