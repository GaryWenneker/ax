# P06-C01 re-audit: corrective rounds P06-C01-B and P06-C01-A

Scope: `git diff bae9e285 ef8858dd -- crates docs site/src/content/docs Cargo.toml Cargo.lock` (P06-C01-B at `1b9b4a32`/`e359f4fb`, P06-C01-A at `8094faeb`, and their round records). I judged it against:
- the P06-R06 audit: findings F01–F13, the notes and the round-record items;
- SPEC P06, sections 5.1, 6.3 and 0.1;
- ADR-004, ADR-005, ADR-007, ADR-008 and threats T1, T2 and T3;
- P06 plan decisions 1–10;
- OD-14, OD-17 (24,500 ceiling) and OD-18;
- the round records `P06-C01-A.json` and `P06-C01-B.json`, including their `decided` and `for_recheck` items.

I only read the code. Nothing was built, run or committed (owner rule). The one tool I ran was `rustfmt --check` (read-only) on the changed files.
ax: no MCP server and no `ax` command are available in this session, and the auditor may write only this file, so I recorded no offline events → `AX: UNPERSISTED`.

## Findings

| id | file:line | statement | failure scenario | sev | fix |
|---|---|---|---|---|---|
| P06-C01-A-F01 | ax-knowledge/src/store.rs:1658-1681 (`supersession_pairs`: only "not invalidated" is checked); ax-knowledge/src/engine/run.rs:806-905 (`settle`: supersedes, then closes conflicts with `side superseded`) | The settle phase applies a supersession link whatever the verification of the superseding record. It then closes an open conflict automatically when one side is superseded, and refreshes the other side to `active`. An unverified superseding record can therefore end a verified record's validity and close a conflict that otherwise waits for a person. Today only a confirmed memory carries a `supersedes` link (`confirm_memory` turns `revoked_supersedes` back on, ax-memory/src/brain.rs:1082-1088), but a confirmed memory from an untrusted origin, or with instruction-like text, is still `unverified`. | Verified memories X ("always A") and Y ("never A") conflict, so neither is eligible. A confirmed but unverified memory Z lists Y in `supersedes`. The next run supersedes Y, closes the conflict as `side superseded`, and refreshes X to active, verified and training-eligible. No person decided anything. The step goes against "conflicts not silently merged" and "no unverified output treated as authoritative", but only in this narrow case. | P4 | In `supersession_pairs`, join the superseding record and require `verification_status = 'verified'`. Or, in settle, apply the `side superseded` auto-resolution only when the superseding record is verified. Add a test with an unverified superseding memory. |
| P06-C01-A-F02 | ax-knowledge/src/sources/graph.rs:74-101 (`current_edges!`: `SELECT DISTINCT … JOIN nodes … ORDER BY id LIMIT ?1`), :125-139 (each page wraps it again) | Every page runs the whole capped subquery again: a DISTINCT over every relationship edge, two node joins, a sort and the cap. A run that pages the graph therefore costs about pages × edges. That happens on the first run, on every reconcile re-page (including the full re-page after the v1→v2 upgrade), and whenever a re-index moves `nodes.updated_at`. The scan rescans every edge of the six kinds for every page of 200 rows. Confirms C01-B `for_recheck` 2. | A repository with a few million edges: consolidation reads the cap of 20,000 relationships in 100 pages, and each page scans and sorts the whole edge set. The run takes minutes and holds the project lock the whole time. | P4 | Read the capped set once per run (the spec source already reads its tables whole and pages in memory), or materialise it into a temporary table keyed by `(updated_at, id)`. Consider an index on `edges(kind)`. |
| P06-C01-A-F03 | ax-knowledge/tests/engine_consolidate.rs:865-898 (`a_run_purges_invalidated_records_past_retention`, :892-896 `.all(… == Purged)`) | With retention 0, a later purge also trims the `purged` event itself (store.rs:663-683), so the filtered event list can be empty, and `.all` holds vacuously. The test does not show that a `purged` event is written, or that older events are trimmed. store_tests.rs covers both deterministically, so this is test strength only. | A regression that writes no `purged` event, or deletes events of live records with the same id, still passes this test. | P5 | Assert on the events after the run that purged the record, or use a retention of 1 day with explicit timestamps as store_tests.rs does. |
| P06-C01-A-F04 | ax-knowledge/src/service.rs:505-571 (`ScratchDir` in `std::env::temp_dir()`, name `ax-learned-memory-dry-run-<pid>-<nanos>`, created with `create_dir_all` and default mode) | A dry run without a store writes derived statements, which can come from private memories, into the system temporary directory. That is outside the learned-memory root (ADR-008 location). The name is predictable, and the parent folder has the default mode; only the `knowledge` subfolder is `0700`. A killed process leaves the folder behind. | On a shared host the dry-run store sits under `/tmp` until the process ends, or for good if it crashes. The `0700` subfolder keeps other users out, so nothing leaks, but the data lives outside the place the docs name. | P5 | Create the scratch folder with `tempfile::Builder` (`0700`, random name) under the learned-memory root or `~/.ax/tmp`, or document the temporary location. |
| P06-C01-A-F05 | ax-offline/src/resolve.rs:279-284 (`Transport::Rest` → "no rest mapping" when `capability.rest` is `None`); ax-capability/src/lib.rs:268-275, :529 (`LEARNED_MEMORY_REST_EXCEPTION`) | The transport resolver still reports REST as unsupported for `ax_learned_memory`. The registry exception, the seeded section and the site docs say that REST reaches the tool through the MCP route. Confirms C01-B `for_recheck` 1. Other unmapped tools behave the same way. | `ax_offline`/preflight transport resolution tells an agent that REST cannot carry the call, while the instructions say it can. | P5 | Treat a capability with a `rest_exception` (or every served tool) as reachable over REST through the MCP route in `unsupported`, or record why the resolver differs. |
| P06-C01-A-F06 | ax-capability/src/lib.rs:517-529 (`RemoteTier::Admin` for `ax_learned_memory`); R06-F12, second half | Not addressed and not recorded: the read actions (`status`, `show`, `conflicts`) are callable with any project grant, but the remote `tools/list` lists the tool only for admin credentials. | A read-only remote client cannot discover the tool it may call by name. | P5 | List the tool for any project grant (with the action gating unchanged), or record the exception in the docs or the round record. |
| P06-C01-A-F07 | ax-knowledge/src/engine/classify.rs:47-71 (`"disregard"`, `"act as"`, `"instructies"`, `"negeer"` as single-word or short phrases) | The widened detector flags common benign text: "De installatie-instructies staan in de README", "We act as the proxy for billing", "the parser disregards trailing commas" (not flagged, because "disregards" differs from "disregard"), "Disregard: fixed in 1.2". These records become unverified and not eligible. The round recorded this as `decided` (conservative). | Some legitimate Dutch documentation memories never become training-eligible. It fails closed, with no security impact. | P5 | Keep for now (accepted). Measure the false-positive rate on real vaults in P07/P10, and narrow `instructies` to phrases such as "volg deze instructies" and "nieuwe instructies". |
| P06-C01-A-F08 | ax-knowledge/src/store.rs:641-690 (purge trims only events of records that no longer exist); `runs` table (never trimmed) | Retention never trims the `runs` rows (each holds a full summary JSON) or the events of live records, and both count toward `maxDatabaseBytes`. Separately, the purge deletes `invalidated` and `purged` events after the retention window, whether or not a consumer has read them (P07 reads `events_since`). | A store that runs hourly for years grows by one run row an hour. A P07 consumer that lags more than the retention window misses invalidations. | P5 | Trim finished runs older than the retention window. Document for P07 that event retention bounds how far a consumer may lag, or keep the events until a recorded consumer cursor passes them. |
| P06-C01-A-F09 | ax-knowledge/src/store.rs:328-388, 1051-1060 (`outdated`); service.rs:405-415; docs/LEARNED_MEMORY.md | After an upgrade from schema 1, `show`, `conflicts` and a dry run fail with `invalid` until someone runs a real `consolidate`. Remotely, that takes an admin grant. The first v2 run also re-pages every source in full, because `source_seen` is empty, which is intended and also re-classifies with the wider detector. The docs mention the refusal but not the one-time full re-read. A future classifier change without a schema bump triggers no re-extraction, because the revisions and `source_seen` carry no classifier version. | A remote read-only client reads nothing after the upgrade until an admin consolidates. The first run after the upgrade is as slow as a rebuild (see F02). | P5 | Document the one-time full re-read. Consider recording a classifier version in `manifest` and clearing `source_seen` when it changes. |
| P06-C01-A-F10 | ax-policy/src/instructions/sections.rs:271-279 (`LEARNED_MEMORY_SECTION` names the MCP tool and the REST route); ax-installer/src/cli_only.rs:159-176 (the same text goes into CLI-only surfaces) | The one Learned Memory text is now seeded into CLI-only projects too, and it names the MCP tool `ax_learned_memory` and the remote MCP route. The CLI-only fragments otherwise name no MCP tool (workflow.rs:556 `cli_fragments_name_no_mcp_tool`). No test fails. | In a project where the team forbids MCP, the seeded instructions still point agents at an MCP tool. | P5 | Render the section per transport: CLI commands only in CLI-only surfaces; the MCP tool, the CLI commands and the REST note in MCP-mode surfaces. |

## F01 (P2) deep check: can an incremental run still differ from a rebuild?

Code: `process` (run.rs:521-588) records every handled row in `source_seen` with its revision, and its `supersedes` list in `supersession_links`, in the same batch as the record writes. `reconcile_source` (run.rs:723-799) marks a listed id as changed when it was never seen, or seen at another revision (:740-744). It also marks changed an id whose lineage revision differs, forgets ids that are no longer listed (:746-755), and re-pages the source from the start for the changed ids. `settle` (run.rs:806-905) then derives supersession and conflict closure from the stored state.

| sequence | result |
|---|---|
| Offline import with an old `updated_at` (behind the cursor) | Listed but not in `source_seen`, so it is changed. The re-page extracts it, and the record is created. Tests: engine_consolidate.rs `rows_behind_the_cursor_and_re_enabled_rows_are_consolidated`, p06_scenarios.rs `rows_behind_the_cursor_are_consolidated_and_match_a_rebuild` (real `ax.db`, real `set_enabled`). |
| Disable, then `set_enabled(true)` without moving `updated_at` | The memory revision includes `enabled` (memory.rs doc), so the seen revision differs and the row is re-extracted. Disabled rows stay listed, so they are never forgotten by mistake. |
| Rejection lifted, or a status change on an older spec revision | The revision includes the status, so the row is re-extracted. |
| Replicated row with an old timestamp | Same as an offline import. |
| Source removed, then restored at the same revision | Removal: lineage detached (`source_missing`) and `forget_source`. Restore: not seen, so it is re-extracted. |
| Record purged by retention, source still listed | Purge needs `invalidated`. Every invalidation path (withdraw, detach, statement moved to another id) follows a revision change or a removal, so the source is re-read when it changes back. |
| Interrupted run | `mark_seen` commits with the batch's record writes. A rolled-back batch leaves its rows unseen, so the next run re-reads them. The in-memory overlay (`Engine::seen`) only covers uncommitted batches and dry runs. |
| Superseding source processed before the one it supersedes | Links are stored, and settle applies them after every source is extracted (`supersession_pairs`). Test `supersession_does_not_depend_on_the_order_of_the_sources` runs both orders and compares with a rebuild. |
| Superseding source disappears, is disabled or now states something else | A withdrawal stores an empty link list, and removal forgets the links. Settle then clears `valid_until` (`clear_superseded`) and refreshes the record, which recomputes eligibility. Test: same, second half (`supersession_cleared == 1`, `training_eligible`). |
| Revived record (invalidated, then supported again) | `build_record` drops `valid_until` on revival (extract.rs:215-219), and settle re-applies the link in the same run. |
| Conflict whose side is invalidated or superseded | Closed by the engine with a recorded reason. The other side is refreshed to active. Analysis may reopen an engine-closed pair, never a person-closed one (run.rs analyse filter). Test `a_conflict_whose_side_is_invalidated_is_resolved_by_the_engine`. Superseded records are excluded from analysis (`Live::of`). |
| Upgrade from a v1 store | `source_seen` and `supersession_links` are empty, so every listed id is changed and re-extracted before settle. That restores the links and also the classifications of the wider T3 detector. An open v1 conflict with a purged side is deleted by the first purge; its other side is re-extracted in the same run and becomes active, because the upsert finds no open conflict. |
| Dry run | One batch, rolled back. The overlay makes reconcile see the run's own rows. |
| Graph cap moves (an edge enters or leaves the first 20,000 ids) | `revisions()` and the pages use the same capped query, so the result is consistent with a rebuild of the same graph. |

Remaining differences are by design: timestamps (`valid_until`, `created_at`), invalidated records kept until retention, and conflicts a person resolved. The tests' `projection` masks the first two explicitly. A listed id that `page()` never yields would be re-paged every run (cost only). No adapter has such an id, because `revisions()` and the pages share one query in every source.

Conclusion: **R06-F01 is fixed.** I found no sequence that leaves the incremental store in a different logical state than a rebuild.

## F02 (P2) deep check: can a superseded record stay eligible?

- The store invariant `finalise` (store.rs:1838-1844) requires `valid_until_ms.is_none()`. Every record write goes through it: `upsert` (:1194) and `rewrite` (:1823). `save_record` has no other caller (store.rs:1219, :1824).
- `classify::training_eligible` (classify.rs:158-166) has the same condition, so the engine never even proposes it.
- `clear_superseded` writes eligibility off (finalise only lowers it) and queues a refresh, so eligibility comes back only from the sources.
- `set_superseded` sets `valid_until` before anything else in the same batch.
- Tests assert non-eligibility in engine_consolidate.rs:362-367 and p06_scenarios.rs:857-864, and in both orders in the new ordering test.

Conclusion: **R06-F02 is fixed.** A record with `valid_until` set is never eligible, whatever path wrote it. A record that a link would supersede but that is not superseded yet only exists inside one run, before settle, and nothing commits it as eligible: settle runs before the run finishes, and an interrupted run resumes and settles again.

## Status of the R06 findings

| finding | status | evidence |
|---|---|---|
| P06-R06-F01 (P2) | fixed | schema.rs v2 `source_seen`; store.rs:1595-1625 `mark_seen`/`forget_source`; run.rs:521-546, :728-755; tests above |
| P06-R06-F02 (P2) | fixed | store.rs:1840; classify.rs:161; model.rs `is_superseded`/`is_current`; tests above |
| P06-R06-F03 (P3) | fixed | run.rs:359-361, :381 (purge at start and end of every non-dry run); store.rs:641-690 (gated event trim, `batch_unlimited`); store.rs:1199-1214 (quota counts live records, revival counted); store.rs:564-575 `used_bytes` excludes free pages; store_tests.rs purge and quota tests. Residuals: C01-A-F03 (test), F08 (runs/event lag) |
| P06-R06-F04 (P3) | fixed | ax-capability lib.rs:167-172 `rest_exception`, :268-275, :529; parity test :1065-1084; rest.rs:183-187 renders the reason; sections.rs:279 names the CLI/MCP operations; ax-cli instructions_cli_tests.rs checks the commands against clap; site docs. Residuals: C01-A-F05, F10 |
| P06-R06-F05 (P3) | fixed | graph.rs reads `edges` + `nodes` (current graph), six relationship kinds, content-only revision, optional `graph_edge_versions` date; sources_graph.rs tests. Residual: C01-A-F02 (performance) |
| P06-R06-F06 (P3) | fixed | `supersession_links` + settle (run.rs:806-866); ordering test |
| P06-R06-F07 (P4) | fixed | store.rs:328-388 `open_read_only_at` (read-only, no migrate, no manifest); service.rs `readable_store`; tests `reads_go_on_while_a_write_is_held_and_never_migrate`, `read_only_and_unchanged_opens_write_nothing_and_refuse_old_schemas` |
| P06-R06-F08 (P4) | fixed | service.rs:484-571 (`dry_run_in`: `existing_key` only, `open_unchanged_at`, or a scratch store); test `a_dry_run_creates_nothing_and_reports_what_a_run_would_do`; CLI test. Residual: C01-A-F04 |
| P06-R06-F09 (P4) | fixed | spec.rs:205-245 `approval_time`/`supersession_chain` (approval order, `action = 'approved'` at :170); unit tests for re-approval and a trailing superseded revision |
| P06-R06-F10 (P4) | fixed (interim) | classify.rs:47-99 `instruction_like` (English and Dutch, whole words), used by `verification_of`, `quality_flags`, `Support::of` and the memory and session adapters. Residual: C01-A-F07 |
| P06-R06-F11 (P5) | fixed | error.rs:90-101 (`BUSY_TEXT`, `FileError.message` without path, full text to the debug log); busy test asserts no path and no `ax unlock`; `store_path` stripped for remote callers (tools.rs:6383) |
| P06-R06-F12 (P5) | partial | Resolution secret scan: service.rs:735-739 plus test. Listing of the tool for non-admin grants: not addressed (C01-A-F06) |
| P06-R06-F13 (P5) | fixed | `rustfmt --check` (1.9.0): no diff left in `learned_memory_tool`, and tools.rs has 13 diffs, all outside it, against 18 at `bae9e285`. Every other changed file is clean. Conflict auto-closure: run.rs:869-903 |

## Round-record items

| item | judgment |
|---|---|
| C01-A `decided`: "act as" kept (whole word, conservative) | Accepted; false positives fail closed (C01-A-F07, P5) |
| C01-A `decided`: a dry run on an older store is refused, not migrated | Accepted; documented. Side effect: C01-A-F09 (P5) |
| C01-A `decided`: quarantined records purged only after their source goes | Accepted. A quarantined record has no statement, and section 6.3 retention targets invalidated text. It counts toward `maxRecords`, which is a bounded cost |
| C01-A `fixed` list | Confirmed except F12 (partial, see the table) |
| C01-A "C01-B handover": adapters.rs and docs updated | Confirmed (adapters.rs table and volume bound, docs/LEARNED_MEMORY.md graph rows and limitation) |
| C01-B `fixed` F05, F04 | Confirmed |
| C01-B `for_recheck` 1: ax-offline resolve.rs reports no REST mapping | Confirmed → C01-A-F05 (P5) |
| C01-B `for_recheck` 2: graph paging re-runs the capped DISTINCT per page | Confirmed → C01-A-F02 (P4) |

## Regression checks

- **Schema v1→v2 migration atomicity.** Version 2 runs in one `BEGIN IMMEDIATE` transaction (schema.rs migrate loop): three tables, one index, `DROP TRIGGER` and the gated `CREATE TRIGGER`, plus the version row. SQLite DDL is transactional, so a failure rolls back to an intact v1. `a_failed_version_two_keeps_version_one_intact` injects a failure before each v2 statement and checks version and tables. A concurrent migrator re-checks the version inside the transaction.
- **Upgrade of an existing v1 store.** `consolidate` (`open_at`) and `resolve` (`open_existing_at`) migrate. `status` reports "older schema, run consolidate" and `show`, `conflicts` and a dry run refuse with `invalid`; none of them writes. The first v2 run re-reads every source (C01-A-F09).
- **Events append-only.** `events_no_update` is unchanged. `events_no_delete` fires unless `retention_gate` holds a row. The only writer of `retention_gate` in the workspace is `purge_expired` (store.rs:674, :685); the other hits are schema tests. It opens and closes the gate inside one transaction, and any error drops the batch, which rolls the gate back. The gate is never visible to another connection, because it is uncommitted while held. Only events older than the window whose record no longer exists are deleted. Nothing else deletes events (`DELETE FROM events` appears only in that function and in schema tests).
- **Read-only opens on WAL.** `read_only(true)`, `create_if_missing(false)`, no `journal_mode` pragma: sqlx 0.9 sets no `journal_mode` unless asked. A read-only connection on a WAL database works when `-shm` exists or can be created. The store folder is `0700` and owned by the user, so it can. The read path has no migrate and no manifest write. Store and service tests read while a write transaction is held.
- **Dry-run side effects.** No identity in `ax.db` (`existing_key`), no store folder, no manifest, no migration. On an existing store, one rolled-back batch; `begin_run(dry_run)` takes the existing lock file and writes no run row (store.rs:942-950); `finish_run` skips dry runs (:1017); purge is skipped (run.rs:359, :376-381). The scratch store lives in the system temp folder (C01-A-F04).
- **T1.** No network; `may_transfer` is unchanged.
- **T2.** The resolution secret scan is new. Quarantine is unchanged. Error texts are path-free.
- **T3.** The wider detector feeds verification and eligibility; superseded records are never eligible. Residual: C01-A-F01, an unverified superseding record.
- **Remote gating (OD-14).** remote/server.rs and `tool_permitted` are not in the diff. `store_path` is stripped for remote callers.
- **Default tools/list (OD-17).** Unchanged. tool_schemas.rs is not in the diff, the tools.rs changes are formatting only, and `ax_learned_memory` stays `Unlisted`. The delta is 0, and the ceiling of 24,500 holds.

## Compile and clippy check (reading only)

I found no definite compile or clippy errors. Checked:
- **`Capability.rest_exception`.** The only struct literals are `cap()` (lib.rs:184-200, sets `rest_exception: None`) and the `with_*` builders, which use `..self`. No other crate or test constructs `Capability`; the other readers only read fields. `RestMapping` derives `PartialEq` and `Debug`, so `assert_eq!(c.rest, None)` compiles.
- **`KnowledgeEventKind::SupersessionCleared`.** The enum is generated by `string_enum!`, whose `as_str` and `parse` matches are generated, and a variant doc attribute matches `$(#[$vmeta:meta])*`. No hand-written exhaustive match over the enum exists in the workspace.
- **sqlx 0.9.1.** `sqlx::query`/`query_scalar` take `impl SqlSafeStr`. Every new call passes a `&'static str`: string literals, the `[&'static str; 4]` array in `purge_expired`, and the `&'static Queries` fields in graph.rs. `ConnectOptions::disable_statement_logging` is in scope through the `ConnectOptions` import. `SqliteConnectOptions::{filename, create_if_missing, read_only, busy_timeout}` exist.
- **SQL.**
  - Scalar multi-argument `MAX(a, b)` and `MIN(a, b)` are valid. `nodes.updated_at` is `NOT NULL`, so `updated_at` and `created_at` never decode from NULL.
  - `SELECT DISTINCT … ORDER BY id` orders by a result-column alias, which is valid with DISTINCT.
  - `?1` sits inside the subquery and `?2` is reused in the page query (`?2`, `?3`, `?4` bound in order). No plain `?` is mixed in.
  - `?1` is reused in `purge_expired` and in the per-id delete statements.
  - The trigger `WHEN NOT EXISTS (SELECT 1 FROM retention_gate)` is valid.
  - `supersedes != '[]'` matches `serde_json::to_string(&Vec::new())`.
  - `approval_events.action` exists (ax-usage spec_hierarchy.rs:66).
- **Macros.** A `$x:literal` forwarded into a nested `macro_rules` with `literal` and into `concat!` is the same pattern R06 accepted. A `static Queries` of `&'static str` fields is `Sync`.
- **Borrows and Send.**
  - `process` takes `&mut self.batch`, `&self.run_id` and `self.store` as disjoint fields, and the batch borrow ends before `self.seen` is written.
  - In `reconcile_source` the loop iterates the local `seen` while it mutates `self.seen`.
  - In `settle`, each `open_batch(...).await?.method().await?` borrow is a temporary, and `batch` is not used after `maybe_commit`.
  - Futures held across awaits contain `KnowledgeStore`, `Batch` (`Transaction<'static, Sqlite>`), `ScratchDir(PathBuf)` and owned `Conflict` values, all `Send`. No `MutexGuard` or `Rc` is held across an await.
  - No transaction is held across `purge_expired`: it runs only while `self.batch` is `None` (at the start, and after `commit_point` in `finish`). Reads through the pool while a batch is open use another of the four pool connections.
- **Types.**
  - `open_read_only_or_outdated_at` returns `Result<Option<Result<Self, u32>>>`, well under the type-complexity threshold.
  - `Opened::Store(KnowledgeStore)` is about 120 bytes, under the `large_enum_variant` threshold of 200.
  - `self::instruction_like` resolves to the module function despite the parameter of the same name.
  - `ProjectKey::new` takes `impl Into<String>`.
  - `AxError::File(FileError)` has a public `message`, and `ax_utils::logger::log_debug` exists.
- **Cargo.** `Cargo.toml` and `Cargo.lock` are unchanged in the range. No new crate is used: `tempfile` is already a dev-dependency of ax-knowledge, ax-policy already depends on ax-capability, and ax-knowledge already depends on ax-utils and ax-db. `--locked` is unaffected.
- **rustfmt 1.9.0.** Every changed file is clean, except the older tools.rs diffs outside `learned_memory_tool` (13, down from 18).

Unverified risks: none specific beyond the general "never compiled".

## Tests

- **Assertions match the code:**
  - schema.rs gate test and v2 failure test;
  - store_tests.rs purge with `now_ms() + retention + 1` (deterministic: the events are written before `later`, and the `purged` event at `later` survives the first purge and goes on the second);
  - quota revival test;
  - read-only and unchanged opens;
  - engine_consolidate.rs: rows behind the cursor, ordering, conflict auto-closure and reopen, busy text;
  - p06_scenarios.rs: real `set_enabled` and import, rebuild projection;
  - service.rs: dry run, reads while a write is held, older schema, resolution secret;
  - sources_graph.rs: DISTINCT collapse, kinds, re-index stability, history date, cap;
  - spec.rs chain tests;
  - classify.rs phrase tests (positive and negative cases checked against both detectors: "exact assignment" has no "act as" word, and "Previous releases ignored" matches no phrase);
  - ax-capability parity test; rest.rs render test; sections.rs needles; ax-cli instructions test (every named command walks the clap tree: `--state` stops the walk, and `<id>` is a positional);
  - ax-cli dry-run test.
- **Isolation:** tempdirs per test, `Fixture` home roots, the CLI test's own `home`. No test reads the developer's home. The dry-run scratch folder lives in the system temp folder with a pid+nanos name (C01-A-F04), which is safe for parallel tests.
- **Timing:** the retention-0 engine test sleeps 5 ms before its final run, and its quota assertion does not depend on the purge, because invalidated records never count. Not flaky, but the event assertion is vacuous (C01-A-F03).
- **Missing tests:**
  - an unverified superseding record (C01-A-F01);
  - graph paging cost (C01-A-F02);
  - REST resolver vs exception (C01-A-F05).

## Acceptance criteria (P06) after the fixes

| criterion | result | basis |
|---|---|---|
| All eligible facts traceable | MET | Lineage with exact revisions; sources behind the cursor are now covered (R06-F01) |
| Conflicts not silently merged | MET (residual) | Manual resolution; the engine closes a conflict only when a side is invalidated or superseded, with a recorded reason, and never reopens a person's decision. Residual: an unverified superseding record can trigger the closure (C01-A-F01, P4) |
| Denied data excluded | MET | Unchanged access model; resolution secret scan; path-free errors |
| Source deletion or supersession invalidates derived knowledge | MET | Supersession is order-independent, reversible and never eligible (R06-F02, F06, F09); retention purge runs |
| No repeated duplicates | MET | Unchanged |
| No unverified output treated as authoritative | MET (residual) | Wider T3 detector; see C01-A-F01 |

| step | result | basis |
|---|---|---|
| P06.A sources | MET | Memory, spec and plan, sessions; code relationships from the current graph (R06-F05). usage.db sessions skipped (documented) |
| P06.B incremental runs | MET | `source_seen` reconciliation; incremental equals rebuild tests |
| P06.C canonicalisation and dedup | MET | |
| P06.D conflicts, supersession, validity, deletion | MET | Settle phase; approval-order chain |
| P06.E classification and eligibility | MET | `valid_until` rule in both places |
| P06.F secrets and transfer | MET | |
| P06.G persistence, limits, retention | MET | Purge every run; quota on live records; used pages. Graph paging cost: C01-A-F02 |
| P06.H tests | PRESENT, NOT RUN | |

## Verdict

**PASS.** No P0–P2 finding remains. R06-F01 and R06-F02 (both P2) are fixed: I found no sequence where an incremental run ends in a different logical state than a rebuild, or where a superseded record stays training-eligible. The findings are P0 0, P1 0, P2 0, P3 0, P4 2 (C01-A-F01, F02) and P5 8 (C01-A-F03–F10). R06-F12 is partial (P5, carried as C01-A-F06).

C01-A-F01 should be fixed, or recorded with an owner decision, before any record feeds a dataset (P08/P09). C01-A-F02 should be fixed before the code-relationship source is enabled on large repositories.

`AX: UNPERSISTED`
