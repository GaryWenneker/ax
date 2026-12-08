# AX-PLAN-RESILIENT-MEMORY-E: Offline context and session continuity

Spec: AX-SPEC-RESILIENT-MEMORY ([SPEC.md](../SPEC.md)). Depends on: Phase B,
C, D. Status: TESTED on 2026-12-03 (owner approved the local test build).
Draft; capture is not approval. Not VERIFIED as a phase: E.6 has no test for
the graph or replication, and the triggers other than preflight are Phase F.

Code:
- `crates/ax-db/src/offline_id_map.sql`: migration 56, table
  `offline_id_map` (provisional `offline:` id to canonical id).
- `crates/ax-memory/src/offline.rs`: `IdKind`, `resolve_offline_id`,
  session and turn import into `agent_sessions` / `agent_turns`, progress,
  checkpoint and session-summary memories, `sync_offline_with`.
- `crates/ax-usage/src/offline.rs`: `FullImporter` (spec, plan and
  working-context events through the existing registry and `ax_session`
  code), `sync`, `export_snapshot`.
- `crates/ax-offline/src/reconstruct.rs`: `reconstruct` (snapshot plus
  unapplied events in apply order, staleness reported).
- `crates/ax-offline/src/validate.rs`: `find_credential` (the snapshot is
  checked before it is written).
- `crates/ax-offline/templates/protocol.md`: section 6, "What ax last knew".
- `crates/ax-mcp/src/tools.rs`: preflight calls `ax_usage::offline::sync`.

Test command:
`CARGO_TARGET_DIR=target-offline cargo test -p ax-offline -p ax-db -p ax-memory -p ax-usage --offline --no-fail-fast`
and `cargo check -p ax-cli --no-default-features --features "minimal-grammars mimalloc replication"`,
then delete `target-offline`.

| Step | Status | Evidence |
|---|---|---|
| E.1 Snapshot models | TESTED | Snapshot v1 (`kind` `context`) with `generated_at`, `valid_until` (24 h), source, `completeness` and `limitations`. Test `sync_creates_the_spool_and_a_snapshot_an_offline_agent_can_read` |
| E.2 Snapshot export | TESTED | `.ax/offline/context/latest.json`: project, recent sessions, working contexts, specs and plans (ids, titles, latest revision), recent decisions, rule names and levels (no bodies), spool status. Refused when the credential check finds a secret. Written by preflight at most every 300 s. Same test (also checks it is not rewritten inside the interval) |
| E.3 Offline reconstruction | TESTED | `reconstruct`: snapshot plus pending and processing events in apply order; unreadable files, conflicts, rejected counts and staleness reported. Tests `reconstruct::tests::snapshot_plus_pending_events_in_order`, `no_snapshot_is_reported_as_stale_not_as_empty_context` |
| E.4 Offline session continuity | TESTED | `session.*` and `turn.*` create or update the session and its turns (prompt, outcome, files, failure); a decision of that chat is a memory of the same session. `protocol.md` section 6 tells an agent how to continue or start a session offline. Tests `an_offline_session_with_turns_becomes_one_canonical_session`, `a_session_without_an_objective_is_kept` |
| E.5 Canonical id reconciliation | TESTED | `offline_id_map`: session `axs_…`, turn `turn_…`, spec and plan `<slug>-<8hex>`; first mapping wins, the offline id is kept. Same tests plus `offline_specs_and_plans_enter_the_registry_with_revision_checks` |
| E.6 Domain integration | PARTIAL | Memory search (imported memories), session listings, spec and plan registry and working context are reached through their existing code. Tests above plus `working_context_updates_reach_the_canonical_session`, `progress_and_checkpoints_become_tagged_memories`. Graph and replication have no specific test |
| E.7 Session replay integration | TESTED | No new replay store: turns go into the existing `agent_turns`, notes into the existing working context, so a new chat recovers them the normal way. Same tests as E.4 and E.6 |
| E.8 Continuity validation | TESTED | New agent offline (snapshot plus `protocol.md`), stale or missing snapshot reported, sessions without objectives kept, eventual reconciliation on the next preflight. Tests above; the stale-revision conflict for plans |

Known limitations:
- Spec, plan and context imports are not one transaction with
  `offline_applied`; a replay is recognised by comparing the body, so a
  crash in between is `already_imported`, never a duplicate.
- A plan step that names a provisional plan id keeps that raw id in its tags.
- Spools created before Phase E keep their old `protocol.md`.
- Startup, periodic and reconnect triggers and conflict resolution: Phase F.
  The cached spool size: Phase H.

## Actual results, 2026-12-03

**1062 tests passed, 0 failed, 4 ignored (existing)** in 73 suites across
`ax-offline`, `ax-db`, `ax-memory` and `ax-usage`, including the 6 new
continuity tests and the 2 reconstruction tests. The first full run had 1
failure: a test helper pointed `AX_USAGE_DB` into a temp folder another test
deleted; fixed by one kept folder per test process. The Phase D test
`session_events_wait_until_their_importer_exists` was replaced by
`spec_events_wait_for_the_registry_importer`, since sessions are now
imported. `cargo check` of slim `ax-cli` finished with only existing
warnings. `ax-mcp`'s own tests and `cargo clippy` were not run.
`target-offline` (4.6 GB) was deleted.
