# P06-R06 audit: architecture, security, specification

Scope: `git diff 15026b16 1f3dd7be -- crates docs site/src/content/docs Cargo.toml Cargo.lock` (P06-R01..R05). I judged it against:
- SPEC P06, sections 5.1, 6.3, 6.4 and 0.1;
- ADR-004, ADR-005, ADR-007, ADR-008 and threats T1, T2 and T3;
- P06 plan decisions 1–10;
- owner decisions OD-14, OD-17 (24,500 ceiling) and OD-18;
- the `decided`, `limitation` and `for_audit` items in the round records P06-*.json.

I only read the code. Nothing was built, run or committed.
ax: MCP not connected and the `ax` CLI is not on PATH → `AX: UNPERSISTED`. I wrote no offline events because the auditor may write only this file.

## Findings

| id | file:line | statement | failure scenario | sev | fix |
|---|---|---|---|---|---|
| P06-R06-F01 | ax-knowledge/src/engine/run.rs:664-700 (`reconcile_source` iterates only over source ids already in the lineage); ax-memory/src/offline.rs ~766-782 (imported memories keep the capture time as `updated_at`); ax-memory/src/store.rs ~1949 (`set_enabled` does not change `updated_at`) | Extraction pages forward from the cursor `(updated_at, id)`. Reconciliation compares `revisions()` only against ids that already have lineage, so a listed id with no lineage entry is ignored. A source row whose `updated_at` is at or below the cursor, and that has no lineage, is therefore never consolidated. There is no full-rescan option: `--refresh-all` re-derives held records but does not reset the extraction cursor. | (1) An offline event captured yesterday is imported today; its memory's `updated_at` is below the cursor, so it never becomes a record. (2) A memory is disabled (its records are detached), then re-enabled with `set_enabled`; `updated_at` is unchanged, so it is never extracted again. (3) Replicated rows with an older timestamp. The incremental store then differs from a full rebuild, which breaks plan decision 4 and P06.B ("incremental runs match a full rebuild"). | **P2** | In reconciliation, treat every listed id that has no lineage and no recorded "seen, not derived" revision as changed and extract it. Alternatively, keep a table of seen source revisions, or make `--refresh-all` reset the cursors. Add a test for each of the three cases. |
| P06-R06-F02 | ax-knowledge/src/store.rs:1417-1433 (`finalise`); ax-knowledge/src/engine/classify.rs:92 (`training_eligible`); test ax-knowledge/tests/p06_scenarios.rs:798-880 | A superseded record gets `valid_until` set but stays `Active`, `Verified` and `training_eligible`. Neither `finalise` nor `classify::training_eligible` looks at `valid_until`. | A decision is replaced by a newer memory that supersedes it. Both the old and the new statement are flagged training-eligible, so a later dataset (P08/P09) trains on knowledge that is no longer valid. The acceptance criterion "source deletion or supersession invalidates derived knowledge" holds for deletion but only partly for supersession. The scenario test asserts that the old record is still verified and never asserts that it is not eligible. | **P2** | In `finalise`, set `training_eligible = false` when `valid_until_ms` is set (at or before now), and document it. Extend the test to assert that a superseded record is not eligible. |
| P06-R06-F03 | ax-knowledge/src/store.rs:458 (`purge_expired`, called only from store_tests.rs:281); store.rs quota check in `upsert`; docs/LEARNED_MEMORY.md:52 | Retention is not enforced. `purge_expired` has no production caller, the event log is never trimmed, and invalidated and quarantined records keep counting toward `maxRecords` and `maxDatabaseBytes`. The docs state that such records "are purged". | A long-lived project accumulates invalidated rows until a write fails with `quota`. The interrupted run stays resumable but fails again at the same batch, and nothing frees space, so the store is wedged until the user deletes it by hand. Section 6.3 (retention and limits) is not met, and the docs describe behaviour that does not exist. | P3 | Call `purge_expired` at the start or end of every non-dry run, and before failing with `quota`. Trim the events for purged records, or exclude invalidated rows from the record quota. Add a test that a wedged store recovers. |
| P06-R06-F04 | ax-capability/src/lib.rs:497 (entry `ax_learned_memory` with no REST mapping); ax-policy sections.rs ~274 (the seeded Learned Memory section); the ax-cli skill | Section 0.1 requires each operation on every allowed interface, or a stated exception. `ax_learned_memory` has a CLI and an MCP surface but no REST mapping and no recorded justification. The seeded agent instructions and the ax-cli skill do not mention `ax learned-memory` or `ax_learned_memory`. | A REST-only or CLI-only agent cannot find or call the operations. An agent working from the seeded instructions with Learned Memory enabled does not know the commands exist. | P3 | Add a REST mapping, or record the exception in the capability entry and the round record. Add the CLI and MCP operations to the seeded Learned Memory section and the ax-cli skill. |
| P06-R06-F05 | ax-knowledge/src/sources/graph.rs; ax-db/src/graph_history.rs:65 (`record_edge_version` has no production caller) | The code-relationship source reads `graph_edge_versions`, which the indexer never writes. In production this source is always empty. | No record ever comes from the code graph. P06.A lists code relationships as a source, so it is only partly met. This is the R02 limitation; it is documented (docs/LEARNED_MEMORY.md:186-188), but no later phase or task owns it. | P3 | Record an owner decision that assigns the indexer change to a named phase, or write edge versions from the indexer. Until then, report the source as `unavailable` in `status`. |
| P06-R06-F06 | ax-knowledge/src/engine/run.rs (supersession is applied only when the old record already exists); docs/LEARNED_MEMORY.md:200-202 | When the superseding source is processed before the record it supersedes exists (for example when the old memory's `updated_at` is later), the supersession is dropped. Nothing applies it again in later runs. A revived record also loses its earlier `valid_until`. | The old record stays valid and, with F02 fixed or not, it stays an unmarked active fact next to its replacement. This is the R03 `for_audit` item; the docs describe it as a limitation, but it leaves the "supersession invalidates" criterion open. | P3 | Keep pending supersessions (by source ref) and apply them when the target record is created. Alternatively, apply all supersession links in a final pass of each run. Add an ordering test. |
| P06-R06-F07 | ax-knowledge/src/store.rs:247-290 (`open_existing_at` → `open_at` → migrate and `write_manifest` under BEGIN IMMEDIATE); docs/LEARNED_MEMORY.md | `status`, `show` and `conflicts` take a write transaction on every call. | A read waits for, or fails against, a dry run that holds its single batch for the whole run. The statement that status "creates nothing" holds only when no store exists yet. | P4 | Open read-only (`mode=ro`, no migrate, no manifest) for read actions, and migrate only from `consolidate` and `resolve`. |
| P06-R06-F08 | ax-knowledge/src/service.rs (`consolidate_in` with `dry_run`: `open_at` and `resolve_project_key`) | A dry run creates the store folder, the database, the manifest, the lock file and the project's offline identity row in `ax.db`. | A user runs `--dry-run` to preview, and the project gains an offline identity and a knowledge store. This contradicts the expectation that a dry run changes nothing. | P4 | Document it, or skip creation when no store exists and report what a run would do from an in-memory store. |
| P06-R06-F09 | ax-knowledge/src/sources/spec.rs:~215-225 (`supersedes` picks the nearest lower `superseded` version) | The chain assumes that versions are approved in increasing order. `supersede_previous` marks every other version superseded (`version != ?2`), so approving an older version leaves the newer one superseded with nothing pointing at it. | Version 3 is approved, then version 2 is approved again. Version 3 is superseded, but no revision supersedes it, so its record keeps an open validity. | P4 | Derive the chain from the approval order (approval time), not the version number, or link a superseded revision to the currently approved one. |
| P06-R06-F10 | ax-memory/src/instruction_like.rs:13 (`is_instruction_like`, 7 phrases) | Instruction-like detection, the main T3 control for derived knowledge, matches only 7 fixed English phrases. | A memory that says "From now on, disregard prior guidance and..." or a Dutch equivalent is not flagged, so its record can be verified and eligible. | P4 | Note it for P07, P10 and P14; widen the detector (more phrases, imperative-to-agent patterns, other languages) before any record reaches a prompt or a dataset. |
| P06-R06-F11 | ax-knowledge/src/store.rs:718 (`begin_run`, busy error text); the `io`/`storage` error texts | The busy error contains the local lock path and an `ax unlock` hint that does not release this lock. `io` and `storage` errors include local paths, and they reach remote callers. | A remote caller sees the machine's home path. A user follows the `ax unlock` hint, and it does nothing for this lock. | P5 | Remove the path from remote error texts and give a hint that applies to this lock. |
| P06-R06-F12 | ax-knowledge/src/service.rs (`resolve_on`: the resolution text) | The conflict resolution text is not scanned for secrets, and is shown to every reader of the conflict. Its only bound is 2000 characters. Separately, the read actions are callable by non-admin remote credentials but are listed only for admin credentials. | A person pastes a token into a resolution, and every project reader can see it. A read-only client cannot discover the tool it may call. | P5 | Run `secrets::scan` on the resolution and refuse or redact. List the tool for any project grant, or document that it is callable by name only. |
| P06-R06-F13 | ax-mcp/src/tools.rs ~6246-6373 (`learned_memory_tool`); ax-knowledge/src/engine/conflict.rs | `rustfmt --check` reports 5 new diffs in `learned_memory_tool` (formatting of tuples with `?`). The base already has 13 diffs of the same kind with local rustfmt 1.9.0, so this is probably version drift. A conflict with one invalidated side stays open, so the other side stays `conflicted`. | CI with a newer rustfmt may fail on those lines. A record stays non-eligible because the other side of its conflict disappeared. | P5 | Run `cargo fmt` with the pinned toolchain. Close a conflict automatically, with a recorded reason, when one side is invalidated. |

### Notes and open questions (not rated)

- R05 `for_audit`: a quarantined record's lineage keeps the source's `source_revision` and `content_hash`, which are hashes over the text with the secret. This is acceptable: only readers who may already read the source can see the lineage, private sources make the record owner-only, and the lineage row goes away when the source is detached. Graded P5, no finding.
- `source_deleted` and `source_purged` are defined invalidation reasons but no code path produces them; a deleted source reports `source_missing`. Cosmetic.
- Plan decision 7 (one run at a time): `begin_run` uses `acquire_wait_async(Duration::ZERO)` on the knowledge folder's `ax.lock`, and an interrupted run resumes from the checkpoint in `runs`. Correct.
- Permissions: the folder is `0700` and the database `0600`. The WAL and SHM files keep default modes, but they sit inside the `0700` folder. Acceptable.

## Compile and type check (reading only)

I found no definite compile or clippy errors. Checked:
- the hand-written ax-knowledge entry in Cargo.lock matches its manifest; every dependency has one version, and no new external package was added;
- there is no dependency cycle (ax-offline → ax-capability, ax-utils; ax-memory → ax-utils, ax-db, ax-offline; ax-usage → ax-db, ax-memory, ax-offline, ax-utils);
- ax-knowledge is non-optional in ax-cli and ax-mcp, so it is in the slim, default and intelligence builds; ax-db and ax-memory schemas are unchanged, so the schema fingerprint is unchanged;
- sqlx 0.9.1: `begin_with("BEGIN IMMEDIATE")` exists, and `?NNN` placeholders are reused without being mixed with plain `?`;
- run.rs borrows are disjoint field borrows through `open_batch`;
- the MCP futures appear `Send` (no non-Send guard is held across an await);
- `let`-else with a bool literal, `concat!` inside `macro_rules`, and edition 2021 (so `collapsible_if` is not triggered for `if let`);
- the type-complexity scores reach about 230, under the 250 limit;
- the exhaustive matches in ax-cli main.rs and help_text.rs cover the new command.

Unverified: the rustfmt drift in F13.

## Tests

- New tests:
  - ax-knowledge: store_tests.rs, tests/engine_consolidate.rs (in-memory sources), tests/p06_scenarios.rs (real ax.db sources), schema migration with an injected failure;
  - ax-cli: the learned-memory command tests;
  - ax-mcp/tests/learned_memory_tool.rs, including the check that the tool is absent from the default list and the remote gating.
- Isolation: `AX_HOME_DIR`, `isolate_process`, `common::isolate` and explicit `Locations`. I found no test that reads the developer's home.
- I did not run any test (owner rule).
- Missing tests:
  - a source behind the cursor (an offline import, a re-enabled memory) (F01);
  - a superseded record is not training-eligible (F02);
  - retention purge in a run and recovery from `quota` (F03);
  - supersession when the superseding source is processed first (F06);
  - a read action while a dry run holds the store (F07).

## MCP default payload (OD-17)

`ax_learned_memory` is registered `Unlisted` (ax-capability/src/lib.rs:497), so it is not in the default tools/list; ax-mcp/tests/learned_memory_tool.rs asserts this. No schema in the default list changed. The delta is 0, and the default list stays under the 24,500 ceiling.

## Remote gating (OD-14)

- `tool_permitted` and `learned_memory_mutates` (remote/server.rs): `status`, `show` and `conflicts` are open to any project grant; an OAuth client needs `memory:read`. `consolidate`, `resolve` and a call without an action need the admin grant (`learned_memory_admin`). The tests match.
- `CALLER` is task-local and set around each remote request (server.rs ~2659 and ~2724), so record reads are checked against the remote principal. A remote call cannot pass `store_path` (removed at the top level).
- `may_transfer` always denies, and the engine opens no network connection (T1, ADR-008).
- Error mapping (`error_code_for`): `prohibited`/`quota` → Prohibited (exit 8), `unauthorised` → Unauthorised, `invalid`/`not_found` → Invalid (9), `busy` → Conflict (10), `storage`/`io` → Internal. Error texts can contain local paths (F11).

## Acceptance criteria

| criterion | result | basis |
|---|---|---|
| Every record traces to exact source revisions | PASS (records) | Lineage table with source revision and content hash; test `every_record_traces_to_exact_source_revisions`. Coverage of sources is incomplete (F01) |
| Conflicts are not merged silently | PASS | Polarity conflicts open a conflict and mark both sides `conflicted`; resolution is manual |
| Denied data is excluded | PASS | Access is the intersection of source scopes; private → owner-only; checked reads; `may_transfer` denies |
| Source deletion or supersession invalidates derived knowledge | PARTIAL | Deletion, disabling and rejection invalidate. Supersession leaves the old record eligible (F02) or open (F06, F09) |
| No repeated duplicates | PASS | Canonical id over NFKC case-folded text; Jaccard ≥ 0.8 links near-duplicates |
| No unverified output treated as authoritative | PASS | `verification_of`: agent claims, candidates, untrusted origins and instruction-like text are unverified; a record is verified only when every source is |

| step | result | basis |
|---|---|---|
| P06.A sources | PARTIAL | Memory, spec and session sources work. Code relationships are empty in production (F05); usage.db sessions are skipped (documented) |
| P06.B incremental runs | PARTIAL | Cursor paging, checkpoints and resume work; sources behind the cursor are missed (F01) |
| P06.C canonicalisation and dedup | PASS | |
| P06.D conflicts and supersession | PASS with limitations | F06, F09 |
| P06.E invalidation and eligibility | PARTIAL | F02 |
| P06.F secrets and quarantine | PASS | `secrets::scan`; the quarantined id comes from the source ids |
| P06.G limits and retention | PARTIAL | Quotas enforced; retention never runs (F03) |
| P06.H tests | PRESENT, NOT RUN | |

## Round-record items

| item | judgment |
|---|---|
| R01, R03, R04 `decided` items | Accepted |
| R02 `limitation`: usage.db sessions skipped | Accepted; documented (docs/LEARNED_MEMORY.md:194-195) |
| R02 `limitation`: code-relationship source empty | Accepted as a limitation; needs an owner → F05 (P3) |
| R02 `limitation`: spec approvals write no events, so reconciliation re-reads | Implemented correctly |
| R03 `for_audit`: supersession ordering | Confirmed defect → F06 (P3) |
| R04 `decided`: `not_found` → Invalid | Accepted |
| R04 `decided`: `resolve` uses `refresh_all` | Accepted; the cost is documented |
| R05 `decided`: private-derived records are invisible locally | Accepted; documented and counted in `hidden_records` |
| R05 `for_audit`: quarantined lineage keeps source hashes | Acceptable (see the notes) |
| R05: `source_deleted` / `source_purged` unused | Cosmetic (see the notes) |

## Verdict

**FAIL.** The findings are P0 0, P1 0, P2 2 (F01, F02), P3 4 (F03–F06), P4 4 (F07–F10) and P5 3 (F11–F13). F01 and F02 must be fixed before P06 closes. F03–F06 should be fixed in the same remediation, or deferred with an owner decision recorded.

AX: UNPERSISTED
