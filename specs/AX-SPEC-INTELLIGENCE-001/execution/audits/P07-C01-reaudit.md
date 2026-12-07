# P07-C01 re-audit: corrective rounds P07-C01-B and P07-C01-A

Scope: `git diff bc5d3204 7d1c490b -- crates docs Cargo.toml Cargo.lock` (P07-C01-B at `e96bde33`, P07-C01-A at `753cebb3`, round records at `7d1c490b`). I read it in the context of the whole P07 code: `crates/ax-knowledge/src/{reflection,dataset}/**`, the service dataset actions, the CLI and MCP surfaces and the scenario tests. Dimensions: security, specification, performance.

Basis:
- the P07-R06 audit, findings F01–F22, its notes and its round-record rulings;
- the round records `P07-C01-A.json` and `P07-C01-B.json` (`fixed`, `decided`, `limitations`, `coordinator_items`), including the orchestrator decision recorded under F08 in P07-C01-B (robustness items never cite invalidated, quarantined, owner-only or above-Internal records; unknown-subject abstentions cite no evidence), and P07-R01..R05;
- SPEC P07.A–H and the P07 acceptance criteria (SPEC.md:322-335), §5.2 and §0.1;
- `plans/P07-plan.md` decisions 1–10;
- threats T1, T2 and T3 (`adr/P01-G-adrs-and-threat-model.md:78-80`);
- OD-17 (24,500-character default `tools/list` ceiling) and OD-18.

Method: I read the code only. Nothing was built, run, compiled or committed (owner rule). The one tool I ran was `rustfmt --check --edition 2021` (rustfmt 1.9.0) on every changed `.rs` file: no diffs. Every finding is marked VERIFIED (traced with file:line) or SUSPECTED, and only VERIFIED findings count toward the verdict. Paths below are relative to `crates/` unless stated otherwise.
ax: no MCP server and no `ax` command in this session, and the auditor may write only this file → `AX: UNPERSISTED`.

Verdict: PASS (VERIFIED: P0 0, P1 0, P2 0, P3 1, P4 1, P5 7; carried: R06-F15 SUSPECTED P4, R06-F22 partial P5)

## Ruling on the P07-R06 findings

| finding | ruling | evidence |
|---|---|---|
| F01 (P1) deletion revocation depends on a purgeable feed | **FIXED** | Every non-dry build reconciles every non-invalidated stored reflection against the snapshot view: `ax-knowledge/src/dataset/regenerate.rs:310-327` (`reconciliation_rows`, `Validator::evidence_failure`), then revokes every built dataset that lists an invalidated or missing row (:330-340) and deletes its items before the commit (:432-437). The knowledge `content_hash` covers status, statement, eligibility, classification, access and validity (`ax-knowledge/src/canonical.rs:141-156`), so every deletion, purge or state change fails the hash or existence check. Scenario test `regenerate.rs:667` (delete, purge with retention 0, build). Residual: the gap report is unreliable (C01-F01) and old R05-era robustness items stay until purge (C01-F06) |
| F02 (P2) an invalidated id can never be revived | **FIXED** | The id ban is gone (`reflection/validate.rs:296-345`, `ValidateOptions::new` has two arguments at :220). A candidate with an invalidated id is judged on the current view, and `ReflectionBatch::upsert` replaces the invalidated row (`reflection/store.rs:828-853`). Reconciliation never reads invalidated rows (`reflection/store.rs:523-558`, `WHERE status != 'invalidated'`), and a rejection never overwrites an invalidated row (`dataset/build.rs:497-506`). Because the id hashes the exact evidence content hashes, revival happens only when every cited record returns to identical content, status included. Test `regenerate.rs:771` (stale, then refresh, then build) |
| F03 (P3) plan and view read at different times | **FIXED** | `KnowledgeStore::read_snapshot_unchecked` (`ax-knowledge/src/store.rs:849-927`) reads records, lineage, conflicts, near-duplicates, supersession pairs, the events after the cursor and `MAX/MIN(seq)` in one `BEGIN DEFERRED` transaction that is rolled back. `snapshot_view` feeds plan, view and manifest seq from it (`regenerate.rs:357-380`, `build.rs:602`). Test `regenerate.rs:865` |
| F04 (P3) orphan dataset directory after a crash | **FIXED** (sweep) | `remove_orphan_dirs` (`dataset/manifest.rs:595-614`) runs under the build lock in every non-dry build, after the regeneration commit (`build.rs:620-628`), and in `dataset_validate` only when the lock is free (`service.rs:1456-1473`). Symlinks are not followed (`file_type().is_dir()`). Residual: an orphan lives until the next build or validate (accepted, `decided` F04) |
| F05 (P3) a `misleading_source` variant trips the T3 detector | **FIXED** | New wording at `reflection/generate/templates.rs:133-134`. Test `generate/tests.rs:677` renders every question and answer variant with every type and vocabulary subject against `ax_memory::is_instruction_like`, the widened `engine::classify::instruction_like` and `holds_secret`. I checked the table against both phrase lists (`engine/classify.rs:47-71`, `ax-memory/src/instruction_like.rs:3-11`): no match |
| F06 (P3) §0.1 discoverability of dataset operations | **FIXED** | `ax-policy/src/instructions/sections.rs:280` (MCP actions and CLI commands, admin note, `dryRun: true`), :285 (CLI-only: commands only, no MCP names, pinned by the test at :614-630); `ax-cli/src/help_text.rs:509-529`; `ax-cli/src/instructions_cli_tests.rs:225-229` walks the clap tree for every named dataset command (`--seed`, `--items`, positional `<dataset_version>` exist in `ax-cli/src/commands/learned_memory.rs:76-110`) |
| F07 (P4) event-source classification | **FIXED** | `ax-mcp/src/event_source.rs:120-134`: dataset reads, and `dataset_build` only with `dryRun: true` (the same key the tool reads, `ax-mcp/src/tools.rs:6450`); positive and negative tests |
| F08 (P4) fresh datasets cite ids of deleted records | **FIXED** for fresh datasets (orchestrator decision ACCEPTED) | `citable` (`reflection/generate/mod.rs:262-268`) gates contradiction (`robustness.rs:64`) and every other robustness item (`robustness.rs:83`); invalidated and quarantined records are skipped; `insufficient_information` no longer cites anything. The validator accepts `insufficient_information` with no evidence only (`validate.rs:327-333`), and with one id `fixed_answers` is empty, so it is `template_mismatch`. The decision narrows plan decision 4 ("including ids of invalidated records") towards safety. Residual: built R05-era datasets (C01-F06) |
| F09 (P4) temporal waiver waives every eligibility cause | **FIXED** (limitation accepted) | `eligible_but_for_supersession` (`validate.rs:649-660`) recomputes every cause except `valid_until`, used at :417-420. A source-level training prohibition other than "private" or `session_outcome` cannot be read back (C01-A limitation). Only the old record's id and end date enter a temporal item, never its text |
| F10 (P4) documented `quota` refusal vs silent truncation | **FIXED** (documentation changed to match) | `config.rs:262-263`, docs `LEARNED_MEMORY.md` limits paragraph, `capped` and `max_reflections_per_build` in the report, `BuildOutcome.warnings` (`build.rs:766-779`), test `build.rs` cap test. Residual: the CLI text output does not print the warning (C01-F05) |
| F11 (P4) report not per category and partition | **FIXED** | `SliceReport`, `per_category`, `per_partition`, `per_cell`, `category_share` (`dataset/report.rs:120-145`, :393-463); rejections per category and per seed pool through `RejectionTally` (:150-188) and `QualityReport::add_rejections` (:345-362), wired in at `build.rs:665-666`, :764. Rejected candidates have no partition, so the two seed pools stand in for it, which is acceptable |
| F12 (P4) unbounded reflection rows; full row loads | **FIXED** (residual P5) | Ids-only queries `ids_with_status` / `ids_in_built_datasets` (`reflection/store.rs:504-515`, :1056-1078); retention purge of invalidated and rejected rows not listed by a built dataset (`reflection/store.rs:1029-1055`, `build.rs:629-632`), test `build.rs` `old_invalidated_rows_are_purged_but_built_items_stay`. Residual growth of valid rows and built datasets: C01-F07 |
| F13 (P4) N+1 near-duplicate reads | **FIXED** | One query per table in `read_snapshot_unchecked` (`store.rs:870-895`) |
| F14 (P4) read phase takes a write transaction and the quota check | **FIXED** | `BEGIN DEFERRED`, no `batch()` quota check (`store.rs:850-856`); test at `regenerate.rs:865` reads while a write is held |
| F15 (P4, SUSPECTED) giant groups through a dominant source | **NOT FIXED** (carried, SUSPECTED P4) | Not addressed or recorded in C01. `largest_group` is still reported (`report.rs:466`), but there is no warning threshold |
| F16 (P4) no unknown-subject abstentions | **FIXED** (deviation not recorded, C01-F02) | `unknown_subjects` (`robustness.rs:156-178`), 24-entry vocabulary (`templates.rs:59-82`), seed-independent variant (`generate/mod.rs:359`, :459-498), coverage over every statement (`robustness.rs:135-152`) |
| F17 (P5) dry run creates lock file and directory | **FIXED** | `begin_build` returns a lock-free handle for a dry run when no lock file exists (`reflection/store.rs:666-676`); `FileLock` never deletes its file (`ax-utils/src/file_lock.rs:7-12`), so once a real build has run, dry runs lock again. Scenario `p07_scenarios.rs` dry-run test asserts no reflections folder |
| F18 (P5) `heldOutPercent = 0` silent | **FIXED** | Config range 1..=50 (`config.rs:314`) with test; API value 0 warns (`build.rs:774-778`) |
| F19 (P5) rejection overwrites a built dataset's row | **FIXED** | `build.rs:497-506` skips ids in built datasets; `show` reads the items file (`service.rs:1318-1330`, unchanged code, doc updated); test `a_rejection_never_overwrites_an_item_of_a_built_dataset` |
| F20 (P5) 8-token leak bound | **FIXED** | Four-token check in every category with the item's own eligible evidence exempt (`validate.rs:319-322`, `own_runs` :434-457, `leaks` :531-541); test `ineligible_text_is_refused_in_every_category` |
| F21 (P5) owner-only rejection count | **FIXED** (residual P5) | `reported_reason` aggregates `owner_only_access` and `classification_too_high` as `restricted` (`report.rs:71-76`, :384) everywhere, including per category. Residual: C01-F09 |
| F22 (P5) no golden id/serialisation vector | **PARTLY FIXED** (carried P5) | `tests/p07_golden.rs` exists, but `EXPECTED_REFLECTION_ID` and `EXPECTED_ITEM_JSON` are placeholders and both pinning tests are `#[ignore]` (:28-32, :125-135). Nothing is pinned until the boundary build fills them |

## New findings

| id | file:line | statement | failure scenario | sev | status | fix |
|---|---|---|---|---|---|---|
| P07-C01-F01 | ax-knowledge/src/store.rs:912-914 (`SELECT MAX(seq), MIN(seq) FROM events`); ax-knowledge/src/dataset/regenerate.rs:108-115 (`gap_detected`), :425-431 (cursor moves back); test regenerate.rs:667-727 (asserts `gap_detected` at :725-726) | Gap detection compares the events after the cursor with `MAX(seq)` of the rows still present. The retention purge deletes events of purged records, including the newest ones, so `MAX(seq)` can fall back to the cursor or below it. When the purged events are the tail, `last_event_seq == from_seq` and `events.len() == 0`, so no gap is reported. The next event gets a seq above the old high-water mark (AUTOINCREMENT), so the following build reports a gap that is not there. | The F01 scenario test builds over 10 statements (cursor 10), then invalidates and purges one cited record and its events. Unless the cited record is the last one inserted (seq 10), `MAX(seq)` stays 10 and `gap_detected` is false. The assertion at :725 then fails in about 9 of 10 hash orders, and which record is cited depends on blake3 ids, so the boundary build very likely fails this test. In production only the report is wrong: reconciliation still revokes (F01 stays fixed). | P3 | VERIFIED (logic); the test failure is SUSPECTED (depends on the hash order) | Read the high-water mark from `sqlite_sequence WHERE name = 'events'` inside the snapshot transaction and use it as `last_event_seq` for the gap check and the cursor, or compare `events.len()` with `last - from` only when `MIN(seq) > from`. Make the test independent of which record is cited, for example by asserting on `invalidated_by_reconciliation` only, or by citing the record with the highest seq |
| P07-C01-F02 | ax-knowledge/src/reflection/generate/robustness.rs:156-178; ax-knowledge/src/reflection/validate.rs:327-333; specs/…/SPEC.md:335 ("Verified evidence per training item"); plans/P07-plan.md decision 4 ("E items … cite evidence ids") | Unknown-subject `insufficient_information` items carry no evidence and `verification_status` unverified (`combined_verification` of nothing), and they land in train, validation and test as well as held-out. That departs from the AC wording and from plan decision 4's "E items cite evidence ids". Neither round record nor any owner decision records the deviation. The F08 orchestrator decision also narrows decision 4. That narrowing is safe, but it is likewise recorded only in a round record. | A reviewer applying the AC literally rejects datasets with evidence-free training items. A training consumer that requires evidence per item (P08/P09) receives items without any. No security impact. | P4 | VERIFIED | Record an owner decision or a SPEC-AMENDMENTS entry that accepts evidence-free abstentions (and the F08 narrowing). Alternatively, keep evidence-free items out of `train` (evaluation partitions only) |
| P07-C01-F03 | ax-knowledge/src/reflection/generate/robustness.rs:135-152 (`uncovered_subjects` counts every record statement, owner-only and above-Internal included) | Which vocabulary subjects a project-wide dataset asks about depends on owner-only and Confidential statements. A subject that only a private record mentions is never asked about. | A non-owner who reads datasets (any project grant) across builds with different seeds can see which of the 24 subjects never appear, and so learn that some restricted record covers them: one bit per subject about restricted text (T1). The entropy is low, and counting the restricted records is the conservative choice, because it never claims "unknown" for something the owner knows. | P5 | VERIFIED | Accept and document. Or decide coverage over all records but choose the asked subjects from a fixed seeded list that ignores coverage, and drop a chosen subject (never replace it) when any record covers it, so absence is not linked to a specific record |
| P07-C01-F04 | ax-knowledge/src/service.rs:1438-1473 (`dataset_validate_in` → `sweep_orphan_dirs` → `begin_build(true, 0)`); ax-knowledge/src/reflection/store.rs:677 (`acquire_wait_async(Duration::ZERO)`); ax-mcp/src/event_source.rs:120-134 | `dataset_validate`, a read action open to any project grant and classified read-only, now takes the project's build lock and deletes directories. | An admin `dataset_build` that starts while a remote reader validates fails with `busy`, because builds do not wait. The call log records a writing action as passive activity. No data a recorded dataset needs is removed. | P5 | VERIFIED | Let builds wait briefly for the lock (a short `acquire_wait_async` timeout), or sweep only in builds. Document the validate sweep in the event-source comment |
| P07-C01-F05 | ax-cli/src/commands/learned_memory.rs:351-412 (`dataset_build_text` prints `built.warnings`, not `outcome.warnings`), :415-467 (`dataset_validate_text` omits `revocation_pending` and `orphan_dirs_removed`) | The cap-cut and no-held-out warnings (F10, F18) and `revocation_pending` (F01) appear only in JSON. | A CLI user without `--json` gets a truncated dataset with no warning on screen, and a validate output that does not say the dataset will be revoked. | P5 | VERIFIED | Print `outcome.warnings` and a `revocation pending` line in the text renderers |
| P07-C01-F06 | ax-knowledge/src/reflection/validate.rs:360-430 (`evidence_failure`: abstain and contradiction items are checked for existence and hash only; no `citable` check); regenerate.rs:310-327 | F08 is enforced by the generator only. The validator and reconciliation accept a robustness item that cites an invalidated, quarantined, owner-only or above-Internal record while the record exists with the same hash. Datasets built by the R05 generator, with `insufficient_information` items citing invalidated ids and `abstention` items citing quarantined or owner-only ids, therefore stay `built` until those records are purged (default 90 days). | A dataset built before C01 keeps the `knw_` id of a deleted statement (the F08 confirmation oracle) for up to the retention window after the upgrade. | P5 | VERIFIED | In `evidence_failure`, reject a non-answer item whose evidence is not `citable` (owner-only and classification are already rejected there; add invalidated and quarantined). Reconciliation then revokes such old datasets at the first build |
| P07-C01-F07 | ax-knowledge/src/reflection/store.rs:1029-1055 (purge: invalidated and rejected only), :563-596 and :1069-1078 (full scans of all items of all built datasets); dataset/build.rs:497-498 | Valid rows that no dataset lists (variants of other seeds, older template revisions) are never purged, and built datasets never retire. Every build scans every item of every built dataset three times: `built_dataset_items`, `ids_in_built_datasets` and the purge subquery. | Daily builds with changing seeds over a stable store keep every built dataset `built`. The per-build cost and the reflections table grow linearly with history (§6.3 retention for reflections is only partly met). | P5 | VERIFIED | Retention for valid rows not in a built dataset. A cap on, or explicit retirement of, superseded built datasets (keep the newest N per seed) |
| P07-C01-F08 | ax-knowledge/src/store.rs:897-904 (`SELECT * FROM events WHERE seq > ?` without a limit) | The snapshot loads every event after the cursor into memory at once. The P06 retention never trims events of live records (P06-C01-A-F08). | The first build on a long-lived store, or after the cursor moved back (C01-F01), holds every retained event in one `Vec`. The events carry ids only, and the cost is bounded by the store size. | P5 | VERIFIED | Within the same transaction, read only `knowledge_id`, `kind` and `seq`, or aggregate to the latest event per knowledge id in SQL (`GROUP BY knowledge_id`) |
| P07-C01-F09 | ax-knowledge/src/reflection/generate/reasoning.rs:63-106 (temporal: `old` is not checked for access or classification); ax-knowledge/src/dataset/report.rs:25-30 (docs: "the bucket stays empty in a normal build") | Temporal items can cite an owner-only or above-Internal superseded record. The validator rejects them as `owner_only_access` or `classification_too_high`, so the `restricted` bucket is not empty in a normal build, contrary to the report's documentation. | The aggregated count still tells any reader how many restricted superseded records exist. This is small, and F21's intent (aggregation) holds. | P5 | VERIFIED | Skip temporal pairs whose old record is not `citable` in the generator, or correct the documentation |

### Checked and found sound (not rated)

- **Reconciliation vs revival.** Reconciliation reads only non-invalidated rows (`reflection/store.rs:530-543`), and revival is a valid upsert of a candidate validated against the same view. The knowledge content hash covers every eligibility input, so a stored row and the candidate with the same id get the same `evidence_failure` verdict: the evidence ids, hashes and recorded access, classification and verification are equal. The only view-dependent input outside the hash is `superseded_within`, which depends on the same evidence set. The two can neither undo each other in one build nor oscillate across builds. Within one build, `apply_regeneration` commits before `seal_and_write`, so a feed-invalidated id that is regenerated with identical content is revived in the same build (an unnecessary revocation of the old dataset, which is plan decision 8's fast path and is pre-existing).
- **Zero-evidence items.**
  - Group id: hashes the reflection ids in their own domain (`partition.rs:184-198`). The id is identical under both seeds because the variant seed is fixed, so the item gets one group and one partition.
  - Leakage, manifest (`manifest.rs:230-242`, empty evidence and revisions), coverage (`report.rs:272-286`), reconciliation (skipped, `regenerate.rs:318`), show (`service.rs:1380-1406`, vacuous evidence loop), validate and the adapted scenario assertions (`p07_scenarios.rs:702-712`, `build.rs:1013-1018`, `generate/tests.rs:271-276`): no remaining non-empty assumption.
- **Snapshot on a read-only pool.** `BEGIN DEFERRED` plus SELECTs plus rollback works on a `read_only(true)` pool. The build itself uses `open_unchanged_at` (dry run) or `open_existing_at`. An error mid-read drops the transaction, which rolls back.
- **Orphan sweep vs a build in progress.**
  - A real build always holds the lock from before its first write until `finish_build`.
  - The build sweeps under its own lock, after its regeneration commit and before it writes its own directory.
  - Validate sweeps only when the lock file exists and `try-lock` succeeds (`holds_lock`), reading `recorded` under the lock.
  - A dry run never writes a directory, so its lock-free mode cannot race the sweep.
  - `FileLock` never unlinks its file, so "the lock file exists" stays true after the first real build.
- **Retention purge vs built datasets.** Both deletes exclude every id listed by a `built` dataset (`reflection/store.rs:1031-1052`). Valid rows are never purged. `record_dataset` requires `valid` rows, which the same transaction has just upserted.
- **T1 on new output fields.**
  - `warnings` holds fixed text and counts.
  - `RegenerationReport` gains counts (`gap_detected`, `reflections_reconciled`, `invalidated_by_reconciliation`, `reflections_purged`, `orphan_dirs_removed`).
  - `SliceReport` holds counts and per-mille shares.
  - `revocation_pending` and `orphan_dirs_removed` are a boolean and a count.
  - None carries text or an owner name. The test at `report.rs` asserts that the JSON holds no question text.
- **T3 through the vocabulary or the report.** The vocabulary is fixed English in the table (`templates.rs:59-82`) and is rendered only into `insufficient_information` questions. Its answers contain no placeholder. The report holds no text.
- **T2 / ADR-008.** No new network path. `may_transfer` is unchanged, and `Cargo.toml` and `Cargo.lock` are unchanged in the range (OD-18 not affected).
- **OD-17.** `tool_schemas.rs` and `tools.rs` are not in the diff, and `ax_learned_memory` stays `Unlisted`: the default `tools/list` delta is 0 and the 24,500 ceiling holds.

## Round-record items

| item | ruling |
|---|---|
| C01-A `fixed` F01, F02, F03, F04, F09, F10, F12, F13, F14, F17, F18, F19, F20 | Confirmed as in the table above (F01 with C01-F01 and C01-F06 residuals, F10 with C01-F05, F12 with C01-F07) |
| C01-A `decided` reconcile: valid rows on any evidence failure, rejected rows only on missing or changed evidence | Accepted. Since the knowledge hash covers status and eligibility, "changed" catches every state change of the evidence, so a rejected row's text never outlives a change to its evidence |
| C01-A `decided` F04: sweep rather than commit reordering | Accepted. Residual window until the next build or validate (P5, not rated separately) |
| C01-A `decided` cursor may move back, reported as gap | Accepted for the cursor. The gap report itself is unreliable → C01-F01 (P3) |
| C01-A limitation: F09 source permission recomputed from proxies | Accepted. Temporal items carry the old record's id and end date only, never its text |
| C01-A limitation: validate sweep best effort when idle | Accepted. See C01-F04 for the build-side effect |
| C01-A limitation: a version equal to a revoked version reports `unchanged` and is not re-recorded | Accepted. The manifest hash includes `knowledge_event_seq` (`manifest.rs:140`), and revocation means some cited evidence changed, so an identical item set at an identical seq is not reachable in practice |
| C01-A limitation: retention reuses `invalidatedRetentionDays` | Accepted (documented in `docs/LEARNED_MEMORY.md`) |
| C01-A `coordinator_items`: NoEvidence hardening, three tests adapted, `RejectionTally` wiring | Confirmed: `validate.rs:327-333`; `build.rs:1013-1018`, `p07_scenarios.rs:702-712`, `generate/tests.rs:271-276`; `build.rs:665-666`, :764 |
| C01-B `fixed` F05, F06, F07, F11, F16, F21 | Confirmed (F16 with C01-F02, F21 with C01-F09) |
| C01-B `fixed` F08 (orchestrator decision) | Accepted as a safe narrowing of plan decision 4. Enforced in the generator only → C01-F06. It should still be recorded with the owner (C01-F02) |
| C01-B `fixed` F22 | Partly: the values are placeholders and the pinning tests are ignored (carried P5) |
| C01-B limitation: an old unknown-subject abstention is not revoked when a later record covers its subject | Accepted (P5). The item makes a stale "no record covers" claim but leaks no text |
| C01-B limitation: stored rejected rows still carry `status_reason owner_only_access` | Accepted. Rejected rows are not returned by any surface: `show` reads items files, and `validate` returns only the status of listed items |
| C01-B limitation: fixed English vocabulary | Accepted |
| R01 `for_audit` "upsert over an invalidated row revives it" | Now intended (F02). Gated by validation against the current view and by the content-addressed id |
| R02 limitation "no synthetic unknown-subject questions" | Resolved (F16) |
| R03 limitation "1-token ineligible statements not leak-checked" | Unchanged (accepted earlier) |
| R04 limitations: quota on read, N+1 near-duplicates, no revival, rejection overwrite, dry-run lock file, help text | All resolved (F14, F13, F02, F19, F17, F06) |
| R05 `decided` docs "the next build generates fresh items" | Now true. Docs updated with reconciliation, revival and retention (`docs/LEARNED_MEMORY.md` revocation section) |
| OD-17 | Met (delta 0) |
| OD-18 | Met (no dependency change) |

## Likely compile errors (reading only)

I found no definite compile errors. I checked every cross-call between C01-A and C01-B, which were written in parallel:
- **`RejectionTally::new(&main_outcome.rejected, &held_outcome.rejected)`** (`build.rs:665-666`). The signature is `new<'r>(impl IntoIterator<Item = &'r Rejection>, impl IntoIterator<Item = &'r Rejection>)` (`report.rs:155-176`). `&Vec<Rejection>` and `&[Rejection; N]` (test `report.rs`) both yield `&Rejection`. Both array entries unify to `(&str, Vec<&Rejection>)`. `Rejection` and its fields are `pub` (`validate.rs:578-584`), so the struct literals in the test compile.
- **`QualityReport::add_rejections(&mut self, RejectionTally)`** (`report.rs:345`). Called on `let mut report` (`build.rs:751`, :764), with the tally moved after its borrows of the outcomes end. `reject_counts()` and the `into_iter()` of `rejected` come later.
- **`robustness_evidence_count`.** Public in `generate/templates.rs:349`, re-exported from `generate/mod.rs:70-72`. Used through both paths: `report.rs:50` and `build.rs:816`, where `templates` is `pub mod`.
- **`ValidateOptions::new` arity 2.** Every call site in the workspace passes 2 arguments: `build.rs:662`, `regenerate.rs:312` (`&[]`/`&[]` coerce to `&[&str]`), and the `validate.rs` tests. No caller remains in ax-cli, ax-mcp or the integration tests.
- **`Validator::evidence_failure`.** `pub` (`validate.rs:360`), and `Validator` is imported in `regenerate.rs:66`. `Validator::new(&KnowledgeView, ValidateOptions)`, `validate()`, `Verdict: PartialEq + Debug` (`validate.rs:186-187`) and `Verdict::reason` support the new tests.
- **`KnowledgeStore::read_snapshot_unchecked`.** It builds a `Batch` literal inside `impl KnowledgeStore` in the same module (private fields accessible). It uses `begin_with` as `begin()` does. The row helpers exist (`store.rs:2042-2141`). `query_as::<(Option<i64>, Option<i64>)>` is fine. `KnowledgeSnapshot: Default` holds only `Default` fields.
- **`EventFeed` `#[derive(PartialEq, Eq, Default)]`.** `KnowledgeEvent` derives `Eq` (`model.rs:450`).
- **`reconcile_reason` closures.** The `&&String` → `&str` deref coercion into `view.record` works, and the `KnowledgeStatus` match covers all five variants. Every `ReflectionInvalidationReason` variant used exists (`reflection/model.rs:143-153`).
- **`reconciliation_rows`.** `NULL AS question/answer` decodes into `Option<String>`, and the column list matches `reflection_from_row`, which reads no `updated_at_ms` (`reflection/store.rs:1229-1272`).
- **`ReflectionStore::begin_build`.** `FileLock::path()` exists (`ax-utils/src/file_lock.rs:40`), and `BuildHandle::holds_lock` → `FileLock::is_held` exists.
- **`service.rs` `sweep_orphan_dirs`.** Uses `datasets(None)`, `datasets_dir()`, `remove_temp_dirs` and `remove_orphan_dirs`. The `BTreeSet` import is used.
- **Generator.** `emit_evidence_free` builds `CandidateParts { evidence: &[] }`. `Emitter::seed()` and `view()` are `pub(crate)`, and `view()` returns `&'v KnowledgeView`, so `robustness.rs:157-177` does not overlap the mutable borrow. `usize::div_ceil` is stable. `canonical::tokens` is used as a fn item in `map`.
- **Test helpers across modules.**
  - `crate::dataset::build::tests::{fixture, options, record, STATEMENTS, T}`: the module is `pub(crate)`, and `T` was made `pub(crate)` (`build.rs:819`).
  - `robustness::{subject_words, uncovered_subjects}` are `pub(super)`, visible from `generate::tests`.
  - `templates::keys` (`templates.rs:283`), `validate::holds_secret` (`validate.rs:676`), `ax_memory::is_instruction_like` (re-exported at `ax-memory/src/lib.rs:69`), `KnowledgeType::ALL` and `type_words() -> String` all exist.
  - `KnowledgeStore::{open_at, purge_expired, events_since, mark_invalidated, upsert}`, `Batch::set_stale(&str, bool, i64)`, `SourceRef::new(kind, impl Into<String>)`, `Reflection::reject(&str)`, `StoreLimits::retention_ms` and `InvalidationReason::SourceDeleted` match their uses.
- **`tests/p07_golden.rs`.** `reflection::model::{reflection_id, is_reflection_id, CandidateParts, REFLECTION_ID_PREFIX}` are public, and the crate-root re-exports cover the other names (`lib.rs:63-96`). `serde_json` is a dependency.
- **Removed imports.** `RecordFilter`, `ReflectionFilter`, `plan_regeneration` and the `VIEW_PAGE`/`INVALIDATED_PAGE` constants have no remaining use in `build.rs`. `validate.rs` narrowed its import to `BTreeMap, HashSet` (:82) and no longer uses `BTreeSet`.
- **Struct literals of changed types.** `BuildOutcome`, `RegenerationReport`, `DatasetValidateResult` and `QualityReport` are constructed only inside their own modules, and every literal sets the new fields or uses `..Default::default()`.

Unverified: clippy (not run). I saw no obvious lint. `drop(handle)` drops a type with a `Drop` field, so it is not `drop_non_drop`.

## Tests

- New and changed tests:
  - regenerate: feed, gap, purge→build, stale→refresh→build, snapshot;
  - build: orphan sweep, retention, F19, cap warning;
  - validate: revival, every-category leak, temporal waiver, no-evidence;
  - generator: never cite gone records, unknown subjects, T3 over every variant, table limits;
  - report: slices, restricted aggregation;
  - manifest: orphan sweep;
  - config: `heldOutPercent` 0;
  - ax-policy and ax-cli: section needles and the clap walk;
  - ax-mcp: event-source classification;
  - `tests/p07_golden.rs`, with the pinning tests ignored.
- Assertions vs code: they match, with one exception. `purged_events_still_revoke_the_old_dataset` asserts `gap_detected` (`regenerate.rs:725-726`), which holds only when the purged record has the highest event seq (C01-F01). Expect this test to fail at the boundary build unless the gap logic or the assertion changes.
- `old_invalidated_rows_are_purged_but_built_items_stay` mixes clocks: rejected rows get `updated_at_ms = now_ms()` (`reflection/store.rs:851`), while invalidations use the build's `created_at_ms`. It passes because the test cutoff (2026-03, from `T`) is before the wall clock, but it would purge rejected rows too if run with a fixed-clock build time later than the wall clock. Not rated.
- Isolation: tempdirs and fixture homes. No test reads the developer's home.
- I did not run any test (owner rule).
- Missing tests:
  - a gap at the tail of the feed (C01-F01);
  - an old (pre-C01) robustness item citing an invalidated id being revoked (C01-F06);
  - a CLI text output with a cap warning (C01-F05).

## P07 acceptance criteria after the fixes

| criterion | result | basis |
|---|---|---|
| Verified evidence per training item | MET (deviation to record) | Every answer item cites verified, eligible, current evidence (`validate.rs:360-430`). Robustness items cite only citable records. Unknown-subject abstentions cite none (C01-F02, P4) |
| Reproducible versioned manifests | MET | One snapshot fixes the content and the recorded seq (F03). The seed-independent evidence-free variant gives the same id under both seeds. Golden vectors are not pinned yet (F22, P5) |
| Grouped evaluation partitions | MET | Grouping and the leakage check are unchanged. The evidence-free group id domain was checked. F15 is still SUSPECTED P4 |
| Unsupported or prohibited content excluded | MET | Four-token ineligible-text bound in every category (F20), temporal waiver narrowed (F09), T3-clean templates (F05) |
| Deleted or restricted knowledge cannot enter fresh datasets | MET | `citable` in the generator (F08), the hash covers status, and reconciliation runs every build |
| Deletion revokes existing datasets (plan decision 8, R06 row) | MET | Reconciliation runs independently of the feed (F01), plus the orphan sweep (F04). Residual: R05-era robustness items until purge (C01-F06, P5) |

| step | result | basis |
|---|---|---|
| P07.A reflection and manifest formats | MET | Unchanged; the golden file is present but unpinned |
| P07.B–D generation | MET | Unchanged apart from the leak bound |
| P07.E robustness | MET | F05, F08, F16 fixed. C01-F02 (record the deviation) and C01-F09 |
| P07.F validation | MET | F02, F09, F20 fixed. C01-F06 (validator does not enforce `citable`) |
| P07.G partitions and held-out | MET | F18 fixed. F15 carried |
| P07.H regeneration and report | MET | F01, F03, F04, F11, F12 fixed. C01-F01 (gap report and test), C01-F07, C01-F08 |
| Surfaces (§0.1, §6.4, OD-14, OD-17) | MET | F06, F07 fixed. Delta 0. C01-F04, C01-F05 |
| Tests | PRESENT, NOT RUN | One likely failing assertion (C01-F01) |

## Verdict

**PASS.** No VERIFIED P0–P2 finding remains. The former blockers are fixed:
- R06-F01 (P1): every build reconciles every stored reflection against one snapshot, and the knowledge content hash covers every state change.
- R06-F02 (P2): an id is revived exactly when its evidence content returns, and reconciliation and revival cannot undo each other.

The findings are P0 0, P1 0, P2 0, P3 1 (C01-F01), P4 1 (C01-F02) and P5 7 (C01-F03–F09), plus R06-F15 (SUSPECTED P4, not addressed) and R06-F22 (P5, partly fixed) carried. I found no definite compile error.

Before the boundary build:
- fix C01-F01, or at least the `gap_detected` assertion in `purged_events_still_revoke_the_old_dataset`, which will very likely fail;
- record C01-F02 with the owner;
- fill the F22 golden values at that build.

AX: UNPERSISTED
