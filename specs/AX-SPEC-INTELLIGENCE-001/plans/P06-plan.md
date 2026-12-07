# P06 plan: knowledge consolidation engine

Spec: rev 1.1, P06.A–H, §5.1 (consolidated record), §6.3 (logical storage). ADRs:
- 004: learned memory is advisory
- 005: consolidation writes derived records into a separate store with lineage
- 007: JSON config; the machine decides, the project restricts
- 008: portable project identity

Threats:
- T1: a derived record leaks a source the requester cannot read
- T2: silent transfer of training data
- T3: source text that injects instructions (handling here; rendering rules in P07 and P10)

Input: the explore map at `7b98a6db` (summarised below). Date 2026-12-07. Status: implementation plan under the approved spec.

## Facts this plan rests on

- **`brain::consolidate` is a deliberate no-op** (P01-F103). Durable memories become active only through `candidate` → `confirm_memory`. Memories have no `verified` flag. Status is `active`, `candidate`, `rejected`, `foreign` or `noise`, plus `trust_level`, `enabled`, `instruction_like` and `origin`.
- **Specs and plans:** `spec_revisions` and `plan_revisions` in the project `ax.db` carry a status (`draft`, `approved`, `superseded`) and a `content_hash`. `approval_events` records who approved each revision.
- **Code graph:** the graph keeps versioned node and edge rows with `valid_from`, `valid_to` and the commit.
- **Sessions:** sessions and turns live in `~/.ax/usage.db`, and `agent_turns.outcome` lives in `ax.db`. Both are agent claims, not verified facts.
- **No change feed for memories.** Memories have no revision number and no content hash. `updated_at` is not bumped by `set_enabled`. Deletes leave only `memory_tombstones`.
- **Deleting a memory drops its links**, including any `derived_from` link into it.
- **Existing building blocks:**
  - deduplication and contradiction analysis that never writes: `ax_intelligence::capability::memory::analyse`;
  - secret scanners: `ax_utils::redact` and the `ax-offline` credential detector;
  - `DataClass` and a fail-closed external-transfer policy, but only in the optional `ax-intelligence` crate.
- **Constraint:** `ax-memory` must build without intelligence.
- **Nothing reads `memoryProviders.providers.learned`** except seeding. There is no `ax learned-memory` command and no knowledge store.
- **Schema rules:** adding an `ax-db` migration changes the schema fingerprint that `Database::open` checks. `ax-intelligence` storage has its own versioned per-scope migrations.

## Decisions taken in this plan (within the spec; recorded for the audit)

1. **A new slim crate, `ax-knowledge`.**
   - It depends on `ax-memory`, `ax-db`, `ax-usage`, `ax-offline` (credential detector) and `ax-utils`. It does not depend on `ax-intelligence`, so it is in every build.
   - It is off at run time unless `memoryProviders.providers.learned` is enabled, with the machine deciding and the project restricting. When it is off, only `status` works; every other action is refused with `prohibited`.
2. **A separate store (ADR-005, §6.3).**
   - Location: `<ax home>/learned-memory/<project-key>/knowledge/knowledge.db`, where `<ax home>` is `ax_utils::paths::home_dir()`.
   - Schema: versioned, with its own version table. Each migration is atomic.
   - It is not replicated, not under git and not in the project `ax.db`, so the `ax-db` schema fingerprint does not change.
   - The project key is the replication project id when it can be resolved, otherwise the per-database offline project identity, as in P04 decision 6. A manifest records the key and the local path as an alias only. The full ADR-008 mapping stays in P12.
   - Writes are atomic; quota and retention settings come from config with documented defaults.
3. **Eligible sources (P06.A).**

   | Source | Eligible when | Verification |
   |---|---|---|
   | Memory | `status = active`, `enabled`, trusted `trust_level`, kind in {decision, architecture, convention, lesson, bug_fix, policy} | `verified` (confirmed) |
   | Memory | `candidate`, untrusted origin, or `instruction_like` | `unverified` or `rejected`; never training-eligible |
   | Spec or plan revision | `status = approved` | `verified`, keyed by its `content_hash` |
   | Code relationship | current graph edge (`valid_to` null) at the indexed generation | `verified`, structural |
   | Session or turn outcome | — | `unverified` (an agent claim); never training-eligible and never authoritative |

   Recall-only kinds (turn, doc, graph_diff, activity, file_change) are not sources.
4. **Incremental extraction with exact revisions (P06.B).**
   - A source revision is a content hash (`blake3:` prefix) over the source's canonical fields, including `enabled` and `status`.
   - Each run compares the current revisions with the lineage table. New or changed revisions are extracted; missing, tombstoned, disabled or rejected sources are invalidated.
   - Rows are read in pages of (updated_at, id) with a stored cursor. A light pass over ids and hashes catches what the cursor misses (unchanged `updated_at`, deletions).
   - A run is idempotent: running it twice changes nothing.
5. **Canonical knowledge (P06.C).**
   - The statement is normalised (NFKC, whitespace, and case folding for identity only).
   - `knowledge_id = "knw_" + blake3(project_key, knowledge_type, normalised statement)` (truncated). `content_hash` covers the full record.
   - Several sources with the same canonical id make one record with every source in its lineage.
   - Near-duplicates (Jaccard ≥ 0.8, re-implemented, not imported from intelligence) are linked as `near_duplicate`. They are never merged automatically.
6. **Conflicts, supersession, validity, deletion (P06.D).**
   - Contradicting directives get a conflict record, and both sides are `conflicted`. A conflict is never merged and never training-eligible until resolved.
   - A memory `supersedes` link or a superseded spec or plan revision sets the old record's `valid_until` and the new record's `supersedes`.
   - When a source is deleted, purged, disabled or rejected, every derived record that depends on it becomes `invalidated` and its statement text is dropped. Only the id, the reason and the time remain.
   - An anchor marked stale or orphaned makes the record `stale`.
   - Every transition is written to an append-only `knowledge_events` table, which P07 uses to invalidate its own derived records.
7. **Classification (P06.E).**
   - Verification status: `verified` only when every source is authoritative (decision 3), otherwise `unverified` or `rejected`.
   - Quality flags: too short, low information, instruction-like.
   - Training-eligible only when all of these hold:
     - the record is verified;
     - it is not conflicted, stale or invalidated;
     - it is not instruction-like;
     - no secret was found;
     - its classification is at most Internal;
     - every source permits training.
   - Unsupported agent claims are never authoritative.
8. **Security (P06.F).**
   - **Secrets:** each statement is scanned with `ax_utils::redact` and the `ax-offline` credential detector. A hit puts the record in quarantine: only the id, the source ids and the reason are kept, never the text.
   - **Classification:** `{public, internal, confidential, restricted, secret}`, matching the `ax-intelligence` names. The default is `internal` (project-restricted). Sources tagged `private`, `noshare` or `local` make the record `confidential`.
   - **Access:** a record's access scope is the intersection of its sources' scopes. Today sources only have project-level and private/local tags (F105), so a record is readable by the project, or only by its author when any source is private. Per-user memory ACLs are P14. Reads check the caller's scope.
   - **External transfer:** `may_transfer` is always denied in P06, and no transfer path exists. A test asserts the engine opens no network connection.
9. **Injection handling (P06.H, T3).** Source text is data. Instruction-like statements are flagged and kept out of training. No P06 output is rendered into instructions or prompts.
10. **Surfaces.**
    - CLI: `ax learned-memory status | consolidate [--dry-run] [--json] | show <knowledge_id> | conflicts`.
    - A registry capability `learned_memory` (Admin tier for consolidate, Context tier for status and read) and an MCP tool `ax_learned_memory`, unlisted so the default tools/list stays the same size (OD-17).
    - Remote: consolidate is Admin, reads are scope-checked.
    - Runs happen on demand only. Scheduling is P11. A run takes one lock per project; each batch is one transaction, with a checkpoint so an interrupted run resumes idempotently.

## Rounds

| Round | Steps | Owner files | Content |
|---|---|---|---|
| P06-R01 | core | new `crates/ax-knowledge/**` (lib, `model.rs`, `store.rs`, `schema.rs`, `canonical.rs`, `config.rs`, `project.rs`), root `Cargo.toml` members, `Cargo.lock` path-crate entry | Decisions 1, 2, 5 and the types for 3, 4, 6, 7, 8. The §5.1 record plus access, status and quality fields; the store API with versioned schema, lineage, conflicts, events and cursor; canonicalisation and hashing; the config gate; the project key. Also the `SourceRecord` trait and types that R02 and R03 implement against. |
| P06-R02 | A, B | `crates/ax-knowledge/src/sources/**` | Read-only source adapters: memories (`ax-memory`), spec and plan revisions (`ax-usage` `spec_hierarchy`), graph edges (`ax-db`), session outcomes. Revision hashing, paging cursor and id/hash reconciliation. Runs after R01, in parallel with R03. |
| P06-R03 | C, D, E, F | `crates/ax-knowledge/src/engine/**` | Run orchestration (lock, batches, checkpoint), dedup and near-duplicate detection, conflicts, supersession, invalidation and staleness, classification, secret quarantine, access scope, `may_transfer`. Runs after R01, in parallel with R02. |
| P06-R04 | surfaces | `crates/ax-cli/src/commands/learned_memory.rs`, ax-cli `main.rs` (clap only), `Cargo.toml` of ax-cli and ax-mcp, `crates/ax-capability/src/lib.rs` (one entry), `crates/ax-mcp/src/{tools.rs,tool_schemas.rs}` (`ax_learned_memory` only), remote gating, `docs/LEARNED_MEMORY.md` | Decision 10. Runs after R02 and R03. |
| P06-R05 | H | tests in `crates/ax-knowledge/tests/`, `crates/ax-cli/tests/`, `crates/ax-mcp/tests/` | Scenarios: traceability (every record back to exact sources); conflicts never merged; denied, private and secret data excluded; source deletion and supersession invalidate derived records; no repeated duplicates (twice-run idempotence); interruption recovery (resume after a crash between batches); injection text flagged and not training-eligible; project isolation; off by default; no network. |
| P06-R06 | audit | — | Architecture, security and specification audit (L5 under OD-03). |
| boundary | — | — | fmt; clippy with and without intelligence (`--keep-going`, all targets); tests for ax-knowledge, ax-memory, ax-usage, ax-capability, ax-mcp and ax-cli; slim checks; default check. Needs the owner's yes. |

## Acceptance mapping

| P06 AC | Evidence |
|---|---|
| All eligible facts traceable | Lineage table with exact source revision; R05 traceability |
| Conflicts not silently merged | Decision 6; R05 conflict scenario |
| Denied data excluded | Decisions 3 and 8; R05 denied, private and secret scenarios |
| Source deletion or supersession invalidates derived knowledge | Decisions 4 and 6; R05 invalidation scenarios |
| No repeated duplicates | Decision 5; R05 idempotence |
| No unverified output treated as authoritative | Decisions 3 and 7; R05 agent-claim scenario |
