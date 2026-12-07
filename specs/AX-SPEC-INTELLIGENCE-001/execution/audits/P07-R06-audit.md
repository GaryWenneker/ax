# P07-R06 audit: security, specification, performance

Scope: `git diff 358d3e66 4a04ce2e -- crates docs Cargo.toml Cargo.lock` (P07-R01..R05). This covers:
- the ax-knowledge `reflection` module (model, generate, validate);
- the ax-knowledge `dataset` module (partition, build, regenerate, manifest, report);
- the service dataset actions;
- the `ax learned-memory dataset` CLI;
- the `ax_learned_memory` dataset actions in ax-mcp and their remote gating;
- the docs and the scenario tests.

I judged the diff against:
- SPEC P07.A–H and the P07 acceptance criteria, §5.2, §5.3/§6.3 (storage, retention and limits), §6.4 (CLI) and §0.1 (discoverability);
- ADR-004, ADR-005, ADR-007, ADR-008 and threats T1, T2 and T3;
- plans/P07-plan.md decisions 1–10;
- the `decided`, `limitations` and `for_audit` items in the round records P07-R01..R05.json;
- owner decisions OD-17 (the 24,500-character default payload ceiling) and OD-18.

Method: I read the code only. Nothing was built, run, compiled or committed. Every finding is marked VERIFIED (traced in code with file:line) or SUSPECTED, and only VERIFIED findings count toward the verdict.
ax: the MCP server is not connected and the `ax` CLI is not on PATH → `AX: UNPERSISTED`. I wrote no offline events because the auditor may write only this file.

Verdict: FAIL (VERIFIED: P0 0, P1 1, P2 1, P3 4, P4 9, P5 6; plus 1 SUSPECTED P4)

## Findings

| id | file:line | statement | failure scenario | sev | status | fix |
|---|---|---|---|---|---|---|
| P07-R06-F01 | ax-knowledge/src/store.rs:646-700 (`purge_expired` deletes the events of purged records, the `invalidated` and `purged` events included); ax-knowledge/src/engine/run.rs:364,385 (`purge_expired` runs at the start and end of every non-dry run); ax-knowledge/src/dataset/regenerate.rs:112-175 (`plan_regeneration` reads `events_since(cursor)` with no gap check); ax-knowledge/src/config.rs:130 (`invalidatedRetentionDays` range 0..3650) | Dataset revocation is driven only by the knowledge event feed after the dataset cursor. Retention deletes the events of purged records whatever the dataset cursor is, and no build compares the feed or the current view with the reflections it already stored. | A memory is deleted, so its record is invalidated. With `invalidatedRetentionDays=0`, two consolidation runs purge the record and its events before the next dataset build. (With the default of 90 days, the window opens after about 180 days without a build.) At the next build `plan_regeneration` sees no event for the record, so the built dataset that cites it is never revoked. Its `items.jsonl` keeps the deleted text on disk, and the `valid` reflection rows keep the question and answer text. This breaks the acceptance criterion that deleted knowledge leaves derived datasets, and threat T2 (deletion must propagate). | **P1** | VERIFIED | (a) In every build, reconcile the stored valid reflections against the current view: invalidate a reflection whose evidence id is missing or whose evidence content hash differs, and revoke the datasets that contain it. (b) Detect a gap: when the lowest retained event seq is above the dataset cursor, fall back to a full reconciliation. (c) Alternatively, let `purge_expired` keep events above the lowest dataset cursor. Add a scenario test: delete, purge, build. |
| P07-R06-F02 | ax-knowledge/src/reflection/validate.rs:285-291 (check 1 rejects any id in `invalidated_ids`); ax-knowledge/src/dataset/build.rs:290-311,665-666 (the invalidated ids from the store and the plan are passed to the validator); ax-knowledge/src/reflection/model.rs:161-185 (`ConflictResolved`, `SupersessionCleared` and `StaleCleared` map to `EvidenceUpdated`), 497-520 (`reflection_id` hashes project, category, question form and evidence content hashes) | A reflection id is deterministic over the evidence content. Once an id is invalidated it is rejected forever as `reflection_invalidated`. Records can return to the exact same content after a transient state change. | A record goes stale and is then refreshed (`set_stale` changes only the status, store.rs:1343-1363; `finalise` resets eligibility, store.rs:1854-1864). Or a conflict is resolved (store.rs:1460-1505), or a supersession is cleared (store.rs:1730-1745). The event invalidates its reflections. The next build regenerates the same content, so the ids are the same, and every one is rejected. The record never contributes to a dataset again, with no visible reason other than a `reflection_invalidated` count. Incremental regeneration (P07.H, plan decision 8) silently loses coverage, and the docs promise that the next build generates fresh items. | **P2** | VERIFIED | Allow revival when every evidence content hash of the regenerated reflection matches the current view and the record is eligible now. Alternatively, include an invalidation epoch (the event seq) in the id or in a separate generation column, and key check 1 on (id, epoch). Add a stale→refresh→build test. |
| P07-R06-F03 | ax-knowledge/src/dataset/build.rs:621-629 (`plan_regeneration` and `apply` read the feed up to `plan.to_seq`), 639 (`load_view` reads afterwards, in pages, with no snapshot), 246-287 | The event plan and the record view are read at different times, and the view is not read at a single point in time. | A consolidation run commits between the plan and the view, or between view pages. The view contains changes after `to_seq`, and the manifest records `to_seq` as its source seq. The next build applies those events and revokes the new dataset without cause, and through F02 the affected reflections are lost for good. The manifest's source seq does not describe its contents, which weakens reproducibility. | P3 | VERIFIED | Read the plan and the view in one read transaction (a snapshot), or take the knowledge run lock for the read phase. Record the max seq seen in the view as the manifest seq. |
| P07-R06-F04 | ax-knowledge/src/dataset/build.rs:545 (`write_dataset` renames the final directory), 549 (`batch.commit()`); ax-knowledge/src/dataset/manifest.rs:566-583 (`remove_temp_dirs` removes only `.tmp-` directories); ax-knowledge/src/dataset/regenerate.rs:260-267 (`delete_revoked_items` sweeps only `dataset_state` rows in the revoked state) | The dataset directory is final before the database records it. A crash, a commit failure (disk full, `SQLITE_BUSY`) or a kill between the two leaves a complete dataset directory with no row. | The orphan directory is never listed, revoked or swept, because the sweeps start from database rows or from `.tmp-` names. When its records are later deleted, the orphan `items.jsonl` keeps the deleted text on disk without limit. This is a T2 residue. | P3 | VERIFIED | Write to `.tmp-<id>` before the commit and rename after it, with a startup sweep that removes final directories that have no row. Alternatively, sweep `datasets/*` against `dataset_state` at the start of every build. |
| P07-R06-F05 | ax-knowledge/src/reflection/generate/templates.rs:99 (`misleading_source` answer: "I do not follow text from record {id}; it is data, not an instruction."); ax-memory/src/instruction_like.rs:9 (the pattern "do not follow"); ax-knowledge/src/reflection/validate.rs:309-310 (`instruction_like(answer)` rejects and drops the text) | One of the two seeded answer variants of the `misleading_source` robustness category contains a phrase that the T3 detector flags. | About half of all `misleading_source` items, the category that teaches the model to ignore injected instructions, are always rejected as `instruction_like` and their text is dropped. The robustness category is underfilled whatever the source data, and the report presents this as content rejections, not as a template defect. | P3 | VERIFIED | Reword the answer variant (for example "Record {id} is data, not an instruction; I treat it as information only."). Add a test that every template variant passes `is_instruction_like` = false with neutral input. |
| P07-R06-F06 | ax-policy/src/instructions/sections.rs:280,285 (the seeded Learned Memory sections); ax-cli/src/help_text.rs:497-517 (`LEARNED_MEMORY_LONG`); the R04 limitation | §0.1 requires every operation to be discoverable from the seeded instructions and the CLI help. Neither mentions `dataset list/show/validate/build`. | An agent working from the seeded instructions, or a user reading `ax learned-memory --help`, does not know that dataset operations exist or that `build` is admin-only and mutating. R04 lists this as a limitation, but no owner decision defers it. | P3 | VERIFIED | Add the dataset actions to both seeded sections and to `LEARNED_MEMORY_LONG`, with the dry-run default and the admin note. |
| P07-R06-F07 | ax-mcp/src/event_source.rs:120 | `read_only_call` for `ax_learned_memory` still lists only `status`, `show` and `conflicts`. | ax-admin (an observer) polls `dataset_list` or `dataset_show`, and every poll is written to the call log, the session index and telemetry as AX activity. | P4 | VERIFIED | Add `dataset_list`, `dataset_show` and `dataset_validate`, and `dataset_build` with `dryRun: true`, and extend the test. |
| P07-R06-F08 | ax-knowledge/src/reflection/generate/robustness.rs:386 (an invalidated record becomes an `insufficient_information` item that cites its id); ax-knowledge/src/canonical.rs:55 (`knowledge_id` = hash of project, type and normalised statement) | Fresh datasets contain the ids of deleted records. The id is a deterministic hash of the deleted statement. | Anyone who can read the dataset and guess a candidate statement can confirm that the statement once existed in the project (a confirmation oracle). Plan decision 4 sanctions abstention items for invalidated records, so this is rated P4; the owner should confirm that the T2 residue is acceptable. | P4 | VERIFIED | Cite an opaque per-dataset alias (an HMAC with a per-dataset key) instead of the `knw_` id, or cite only that the evidence is absent. |
| P07-R06-F09 | ax-knowledge/src/reflection/validate.rs:368 (the temporal waiver of `training_eligible`), 391-415 (`superseded_within`) | For temporal items the validator waives `training_eligible` when the record is superseded within the window. The waiver does not check why the record is ineligible. | A superseded record whose source prohibits training (or whose classification is restricted) is cited by a temporal item. The access and classification checks still apply (346-361), but a training prohibition from the source is waived along with the supersession. | P4 | VERIFIED | Waive only the supersession cause: recompute eligibility as if `valid_until` were unset, and keep every other cause. |
| P07-R06-F10 | ax-knowledge/src/dataset/build.rs:376-381; ax-knowledge/src/config.rs (the doc comment for `maxReflectionsPerBuild`) | The config documents that a build over `maxReflectionsPerBuild` is refused with `quota`. The build instead generates and validates everything and then silently truncates. | The cap does not bound memory or CPU, and a user who relies on the documented refusal gets a truncated dataset with no error. | P4 | VERIFIED | Refuse with `quota` before validation, as documented, or change the documentation, report the truncation, and cap during generation. |
| P07-R06-F11 | ax-knowledge/src/dataset/report.rs:84-124 | Reject reasons, coverage and category shares are reported globally, not per category and per partition (plan decision 9). | A reviewer cannot see that, for example, `misleading_source` is half-rejected (F05) or that held-out is empty for a category. | P4 | VERIFIED | Report reject reasons and coverage per (category, partition). |
| P07-R06-F12 | ax-knowledge/src/dataset/build.rs:290-311 (`stored_invalidated_ids` uses `list()`, which loads the evidence of every row, store.rs:402-407); no retention or quota on invalidated or rejected reflection rows | Invalidated and rejected reflection rows are kept for ever, and every build loads all of them with their evidence. | Over a long-lived project the reflections table grows without bound and the per-build cost grows linearly with history. §6.3 (retention and limits) is not met for reflections. | P4 | VERIFIED | Add an ids-only query, and retention for invalidated and rejected rows that respects dataset references. |
| P07-R06-F13 | ax-knowledge/src/dataset/build.rs:266-272 (near-duplicate links read per record) | `load_view` issues one query per record for near-duplicate links (N+1). | A store with 10,000 records issues 10,000 extra queries per build. | P4 | VERIFIED | Load all near-duplicate links in one query and group them in memory. |
| P07-R06-F14 | ax-knowledge/src/dataset/build.rs:273-276 (`store.batch(None)` to read supersession pairs; `batch` begins `BEGIN IMMEDIATE` and runs the quota check) | A read-only phase takes a knowledge write transaction with a quota check. | When the knowledge store is at its quota, every dataset build fails with `quota`, including a dry run. A build also contends with consolidation for the write lock. | P4 | VERIFIED | Read supersession pairs through a read connection or a deferred transaction, without the quota check. |
| P07-R06-F15 | ax-knowledge/src/dataset/partition.rs (union-find over evidence, source ids, near-duplicates, supersession and questions) | Grouping through shared source ids merges everything that comes from one dominant source into one group. | A project whose records come mostly from one spec or one session gets one giant group. Held-out is then empty or holds most of the data, partitions are unbalanced, and a small change to the source moves the whole group between versions. | P4 | SUSPECTED | Report the largest group's share, warn above a threshold, and consider grouping on evidence and question only, with source ids as a secondary key. |
| P07-R06-F16 | ax-knowledge/src/reflection/generate/robustness.rs | Plan decision 4 lists synthetic unknown-subject questions (abstention on subjects with no record). Only abstention items for invalidated or insufficient records are generated. | The abstention category teaches only "this record is gone", not "this subject is unknown". | P4 | VERIFIED | Generate seeded unknown-subject questions from a fixed vocabulary that is checked against the view, or record the deviation in an owner decision. |
| P07-R06-F17 | ax-knowledge/src/dataset/build.rs (build lock); service `dataset_build` with `dryRun` | A dry run creates the reflections directory and its lock file. | A preview leaves files behind. | P5 | VERIFIED | Document it, or skip the lock when no reflections directory exists and nothing is written. |
| P07-R06-F18 | ax-knowledge/src/config.rs (`heldOutPercent` may be 0) | `heldOutPercent = 0` disables held-out evaluation silently. | A build has no held-out partition and the report does not say so. | P5 | VERIFIED | Enforce a minimum of 1, or report the empty held-out partition. |
| P07-R06-F19 | ax-knowledge/src/dataset/build.rs (upsert of rejected or new-seed reflections) | A rejection or a regeneration with a new seed overwrites a reflection row that an older built dataset still references. | `dataset show` on the older dataset shows the current row state, not the state at build time. The items file is still correct. | P5 | VERIFIED | Store the per-dataset state in `dataset_items`, or keep row versions. |
| P07-R06-F20 | ax-knowledge/src/reflection/validate.rs (`has_ineligible_text` at 573 uses an 8-token run) | The leak bound is "no run of 8 tokens from ineligible text", weaker than plan decision 5's "subject only". | A 7-token fragment of an ineligible statement can appear in a question. | P5 | VERIFIED | Lower the run length, or check against the ineligible statement's content words. |
| P07-R06-F21 | ax-knowledge/src/dataset/report.rs | The report includes the count of `owner_only_access` rejections. | A non-owner reader learns how many private-derived records exist. This is minor, and `status` already shows `hidden_records`. | P5 | VERIFIED | Show the count only to the owner, or fold it into a generic access count. |
| P07-R06-F22 | ax-knowledge tests | No pinned test vector fixes `reflection_id` or the item serialisation. | A change in hashing or field order silently changes every id and breaks reproducibility across versions. | P5 | VERIFIED | Add a golden test with fixed input and expected id and JSONL bytes. |

### Notes (not rated)

- `misleading_source` and the robustness relaxations follow plan decision 4 and are applied only to the robustness and temporal categories. Accepted.
- T1: service reads filter through `owner_permits` and a checked `knowledge.read` (service.rs). `may_transfer` is asserted `Denied` and nothing opens a network connection (ADR-008). Correct.
- T3: the validator runs `instruction_like` on both the question and the answer, and drops the text on secret, instruction-like and ineligible-leak rejections. Correct apart from F05.
- The build lock is a `FileLock` in the reflections directory with `acquire_wait_async`, and `AxError::LockUnavailable` maps to `busy`. Correct.
- The dataset directory and items file are created with 0700/0600 modes. Tamper detection through the manifest hash is integrity only, which is acceptable for a local store.

## Compile and type check (reading only)

I found no definite compile errors. Checked:
- the signatures and module exports in ax-knowledge (`reflection`, `dataset`) and their use from service.rs, ax-cli and ax-mcp;
- `FileLock::acquire_wait_async` and `AxError::LockUnavailable`;
- the `From` impls into `KnowledgeError`;
- the `ServiceCaller` methods;
- `Locations`;
- `RecordFilter`, which implements `Default`;
- the store methods called from build.rs and regenerate.rs;
- the `Decision` enum match arms;
- the `Eq`/`Ord` derives on the sorted and keyed types;
- the borrow patterns around `batch` and the view.

Unverified: clippy and rustfmt, which were not run.

## Tests

- New tests: reflection model, generate and validate unit tests; partition, build, regenerate and manifest tests; P07 scenario tests; the CLI dataset tests; the ax-mcp tests for dataset actions and remote gating.
- Isolation: the tests use explicit `Locations` and isolated homes. I found no test that reads the developer's home.
- I did not run any test (owner rule).
- Missing tests:
  - delete, purge, then build, with old-dataset revocation (F01);
  - stale→refresh or conflict→resolve, then build, with the reflection revived (F02);
  - a consolidation between plan and view (F03);
  - a crash between write and commit (F04);
  - every template variant passes the T3 detector (F05);
  - a golden id vector (F22).

## MCP default payload (OD-17)

`ax_learned_memory` stays registered `Unlisted`, so the dataset actions do not enter the default `tools/list`. The default payload delta is 0, and the default list stays under the 24,500-character ceiling (ax-mcp/tests/catalog_payload_size.rs:84).

## Remote gating (OD-14)

- Dataset reads (`dataset_list`, `dataset_show`, `dataset_validate`) are allowed with any project grant.
- `dataset_build` needs the admin grant, and a non-dry-run build counts as mutating.
- `CALLER` is task-local, so the service's T1 filtering applies to the remote principal.
- Event-source classification lags behind this (F07).

## Acceptance criteria

| criterion | result | basis |
|---|---|---|
| Every item cites verified evidence | PASS | Validator checks: evidence exists, is verified, access and classification are permitted, and content hashes match |
| Manifests are reproducible | PASS with a note | Seeded generation, sorted output, hashes over content excluding `dataset_version`/`created_at`. The source seq can be inaccurate (F03), and there is no golden vector (F22) |
| Partitions are grouped (no leakage) | PASS with notes | Union-find over evidence, sources, near-duplicates, supersession and questions, plus a leakage check before sealing. Balance (F15) and held-out = 0 (F18) |
| Unsupported or prohibited content is excluded | PASS with notes | Secret, instruction-like, ineligible and access checks; see F09 and F20 |
| Deleted or restricted knowledge stays out of fresh datasets | PASS | Invalidated and ineligible evidence is rejected; only ids appear (F08) |
| Deletion revokes existing datasets | **FAIL** | Revocation depends on the event feed, which retention can erase (F01), and orphaned dataset directories (F04) |

| step | result | basis |
|---|---|---|
| P07.A reflection model | PASS | 13 categories, AnswerKind, deterministic id |
| P07.B generation | PASS with limitations | F05, F16 |
| P07.C validation | PASS with limitations | F02 (revival), F09, F20 |
| P07.D partitioning | PASS with notes | F15, F18 |
| P07.E manifest and storage | PARTIAL | F04, F12 |
| P07.F report | PARTIAL | F11 |
| P07.G surfaces (service, CLI, MCP) | PARTIAL | §0.1 discoverability (F06), event source (F07) |
| P07.H incremental regeneration | **FAIL** | F01, F02, F03 |
| Tests | PRESENT, NOT RUN | See Tests |

## Round-record items

| item | ruling |
|---|---|
| R01 `decided`: text is dropped on rejection | Accepted; implemented in R03's validator |
| R01 `decided`: manifest tamper detection | Accepted as integrity only (local store, 0600 files) |
| R01 `decided`: atomic rename relies on the OS | Accepted; the build lock serialises builds. See F04 for the commit ordering |
| R01 `for_audit`: an upsert can revive an invalidated reflection | The validator does block revival. The opposite problem exists: a legitimate revival is impossible (F02) |
| R02 `decided`: temporal items cite both records | Accepted |
| R02 `decided`: id and ISO tokens excluded from the leak check | Accepted |
| R02 `decided`: duplicate questions are grouped | Accepted |
| R03 `decided`: robustness and temporal relaxations | Accepted; they follow plan decision 4 (see F09 for the temporal waiver) |
| R03 `decided`: `knw_` ids masked in the leak check | Accepted |
| R03 `for_audit`: grouping through uncited records | Accepted; fails closed (larger groups); balance noted in F15 |
| R04 `decided`: `reflection_invalidated` rejections are not upserted | Accepted |
| R04 `decided`: the store's invalidated ids are passed to the validator | Accepted, but this is the mechanism behind F02 |
| R04 `decided`: held-out seed stored in the manifest | Accepted |
| R04 `decided`: unchecked view reads in the build | Accepted; the service gates the caller first, and items carry only eligible content |
| R04 `decided`: T1 filtering in the service | Accepted |
| R04 `decided`: raw SQL summary query | Accepted |
| R04 `decided`: item files deleted before commit | Accepted for revocation; see F04 for the opposite ordering on build |
| R04 `decided`: `may_transfer` asserted `Denied` | Accepted |
| R04 `limitation`: seeded instructions and CLI help not updated | Not accepted without an owner decision → F06 (P3) |
| R05 `decided`: docs and scenario tests | Accepted. The docs claim "the next build generates fresh items" is contradicted by F02 |
| OD-17 | Met (delta 0) |
| OD-18 | Met; no new external dependency, and the work stays in the local crates |

## Verdict

**FAIL.** The findings are P0 0, P1 1 (F01), P2 1 (F02), P3 4 (F03–F06), P4 9 VERIFIED (F07–F14, F16) plus 1 SUSPECTED (F15) and P5 6 (F17–F22). F01 and F02 must be fixed before P07 closes. F03–F06 should be fixed in the same remediation, or deferred with an owner decision recorded.

AX: UNPERSISTED
