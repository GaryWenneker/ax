# AX Resilient Memory: final acceptance audit (I.6)

Done 2026-12-03 on `feat/resilient-memory` against [REQUEST.md](REQUEST.md)
sections 2 and 17. Statuses come from the plan tables and
[progress.json](progress.json); a status is never higher than its evidence.

Verdict: **not done.** Every objective has an implementation and automated
tests, but several are tested only at crate level, the spec and plans are not
approved by the owner, and no scenario has run end to end on a built ax. The
request forbids a 100% claim in that case (section 17).

## Objectives (REQUEST.md section 2)

| Objective | Status | Evidence | Missing |
|---|---|---|---|
| Memory without MCP, without CLI, without both | TESTED | `transport.rs` (11), `writer.rs` (6), `offline_import.rs`; rule `degraded-continue` | A real agent session with MCP and CLI switched off |
| Session and turn continuity | TESTED | `an_offline_session_with_turns_becomes_one_canonical_session`, `offline_id_map` | |
| Spec and plan progress, relationships | TESTED | `offline_specs_and_plans_enter_the_registry_with_revision_checks`, `progress_and_checkpoints_become_tagged_memories` | Graph links (E.6) have no dedicated test |
| Automatic synchronization | TESTED | preflight, server start, periodic, reconnect triggers; `auto_sync_off_leaves_events_for_a_manual_sync`, `an_idle_preflight_writes_nothing_to_disk` | Seen only in tests, not in a running server |
| No duplicates (records or side effects) | TESTED | `offline_applied` in the same transaction; `a_lost_acknowledgement_is_recognised_as_already_imported`, `two_importers_and_online_writes_together_import_each_event_once` | |
| Recovery from interrupted sync | TESTED | `a_worker_that_died_mid_import_loses_nothing_and_duplicates_nothing`, `an_unavailable_database_keeps_every_event_and_recovers_later` | |
| Concurrent agents | TESTED | `ten_agents_publish_concurrently`, `concurrent_workers_claim_each_event_once` | |
| Local and remote AX | TESTED | `a_client_uploads_to_a_remote_project_and_a_lost_answer_is_safe`; on built binaries `tools/offline-e2e.sh` uploads to `ax mcp remote serve` | |
| Full and Slim | PARTIAL | Slim compile check; Full links the same crates | No Full build (rule `slim-ax-only`) |
| Windows, macOS, Linux | PARTIAL | macOS: all suites | Linux and Windows not run (H.5) |
| Agents without shell, without an ax executable | TESTED | marker publication, `protocol.md` and schemas in every spool | |
| Observable offline operation | TESTED | status, doctor, metrics, clients; `e2e/offline.spec.ts` 4 of 4 on built ax and ax-admin | |
| Security boundaries | TESTED | `validate.rs` (13), H.1 and H.2 suites, remote permission test | |
| No significant preflight slowdown | TESTED | PERF-001 p95 0.50 ms (debug) | Release numbers |

## Steps (72)

| Phase | Verified | Tested | Partial | Implemented only | Open |
|---|---|---|---|---|---|
| A Analysis and design | 5 | | | 3 (A.6 to A.8 await owner approval) | |
| B Protocol and spool | | 8 | | | |
| C Transport fallback | | 7 | 1 (C.8) | | |
| D Recovery and import | | 8 | | | |
| E Continuity | | 7 | 1 (E.6) | | |
| F CLI, MCP, remote | | 7 | 1 (F.7) | | |
| G Admin and observability | | 8 | | | |
| H Hardening | | 7 | 1 (H.5) | | |
| I Docs and release | | | 1 (I.8) | 7 (I.1 to I.7: documents; links checked by hand, site not built) | |
| **Total** | **5** | **52** | **5** | **10** | **0** |

## Scenarios and performance

- End-to-end scenarios TEST-001 to TEST-076: **0 counted as passed.** On
  2026-12-03 the built ax and ax-admin passed `tools/offline-e2e.sh` (28 of
  28: CLI, file-only agent, MCP stdio, remote upload) and
  `e2e/offline.spec.ts` (4 of 4). Those checks are not yet mapped to the
  scenario ids, so the counter stays at 0 until they are.
- Performance PERF-001 to PERF-012: **5 measured and met**, 6 tested without
  a number, 1 partial (peak memory and CPU not measured). Debug profile only;
  see [PERFORMANCE.md](PERFORMANCE.md).

## Found by the run on built binaries (2026-12-03)

Fixed, with a test each:
1. `ax offline sync --remote` failed on a spool an agent started (only
   `pending/`); the upload now completes it (`Spool::init`).
2. The local import failed the same way; it now completes the spool when
   there is work (`a_spool_an_agent_started_with_only_pending_is_completed_and_imported`).
3. Marker-mode events uploaded to a remote never imported: their ready file
   stays on the client. `publish_bytes` now marks complete bytes ready
   (`uploaded_marker_bytes_are_complete_without_the_agents_marker`).
4. `ax_offline clients` and `ax offline clients` errored without a spool;
   they now answer an empty list (UNKNOWN for unlisted clients).
5. ax-admin: a conflict's reason was not shown (it lives in the receipt),
   the Decisions card did not refresh after an action, and filter controls
   carried option text in their accessible name.

Open:
- An event written as `offline:unresolved-project` is kept but can never be
  imported: SPEC.md 3.1 says the owner assigns the project, and no command
  does. Needs a design decision (events are immutable).
- The full ax-admin suite stops in `admin.spec.ts` at tests that read seeded
  rules and skills (F1-F3, nested plans, links): a fresh `ax init` now seeds
  none. Outside this feature; not checked against a `main` build.

## What closes the gap

1. The owner reviews and approves SPEC.md and the plans (A.6 to A.8 become
   VERIFIED; nothing is VERIFIED without it).
2. A decision on assigning a project to unresolved events.
3. Map the end-to-end checks to TEST-001 to TEST-076; an agent session with
   MCP and then the CLI switched off (C.8).
4. The CI matrix (`workflow_dispatch`, owner's OK) for Linux and Windows.
5. A release-profile benchmark run.
