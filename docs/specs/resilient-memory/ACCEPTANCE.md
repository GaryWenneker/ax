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
| Local and remote AX | PARTIAL | `a_client_uploads_to_a_remote_project_and_a_lost_answer_is_safe` (server function in process) | The HTTP client against `ax mcp remote serve` (F.4, F.8) |
| Full and Slim | PARTIAL | Slim compile check; Full links the same crates | No Full build (rule `slim-ax-only`) |
| Windows, macOS, Linux | PARTIAL | macOS: all suites | Linux and Windows not run (H.5) |
| Agents without shell, without an ax executable | TESTED | marker publication, `protocol.md` and schemas in every spool | |
| Observable offline operation | PARTIAL | status, doctor, metrics, clients, ax-admin page; model tests | Browser story not run (G.8) |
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
| F CLI, MCP, remote | | 5 | 3 (F.4, F.7, F.8) | | |
| G Admin and observability | | 7 | 1 (G.8) | | |
| H Hardening | | 7 | 1 (H.5) | | |
| I Docs and release | | | 1 (I.8) | 7 (I.1 to I.7: documents; links checked by hand, site not built) | |
| **Total** | **5** | **49** | **8** | **10** | **0** |

## Scenarios and performance

- End-to-end scenarios TEST-001 to TEST-076: **0 counted as passed.** The
  crate-level suites cover parts of most groups (transport, recovery,
  filesystem, identity, conflict, security), but none ran through a built
  `ax` binary, an MCP stdio session or a browser.
- Performance PERF-001 to PERF-012: **5 measured and met**, 6 tested without
  a number, 1 partial (peak memory and CPU not measured). Debug profile only;
  see [PERFORMANCE.md](PERFORMANCE.md).

## What closes the gap

1. The owner reviews and approves SPEC.md and the plans (A.6 to A.8 become
   VERIFIED; nothing is VERIFIED without it).
2. A slim ax and ax-admin build (owner's approval), then: the `ax offline`
   commands, `ax offline sync --remote` against `ax mcp remote serve`, an MCP
   session with the tools off, and `e2e/offline.spec.ts`.
3. The CI matrix (`workflow_dispatch`, owner's OK) for Linux and Windows.
4. A release-profile benchmark run.
