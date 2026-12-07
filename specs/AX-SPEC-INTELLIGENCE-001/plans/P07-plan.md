# P07 plan: reflection dataset generation

Spec: rev 1.1, P07.A–H, §5.2 (reflection and dataset), §5.3 and §6.3 (storage layout), §6.4 (CLI). ADRs:
- 004: learned memory is advisory
- 005: derived records in a separate store with lineage
- 007: the machine decides, the project restricts
- 008: portable project identity

Threats:
- T1: a derived item leaks a source the requester cannot read
- T2: silent transfer of training data
- T3: source text that injects instructions

Auditors: security, specification, performance. Input: the P06 `ax-knowledge` crate as verified at `8957af00`. Date 2026-12-07. Status: implementation plan under the approved spec.

## Facts this plan rests on (P06 as built)

- **Knowledge records.** `KnowledgeRecord` (§5.1) carries:
  - `knowledge_type`: decision, architecture_decision, convention, lesson, bug_fix, policy, specification, plan, code_relationship, session_outcome;
  - `statement`, which is `None` once the record is invalidated or quarantined;
  - `source_ids`, `source_revisions`, `content_hash`, `verification_status` and `training_eligible`;
  - `security_classification`, `access` (project plus `owner_only`), `status` (active, conflicted, stale, invalidated, quarantined), `quality_flags`, `valid_from` and `valid_until`, and `supersedes`.
- **Store reads.** `KnowledgeStore` gives:
  - unchecked reads of records, lineage, conflicts, near-duplicates and supersession pairs;
  - an append-only `events_since(seq)` feed with created, updated, conflicted, superseded, stale, invalidated, quarantined and purged events;
  - checked reads that take a `KnowledgeCaller`.
- **Where things live.** The store is at `<ax home>/learned-memory/<project-key>/knowledge/knowledge.db`. The config gate `memoryProviders.providers.learned` and `StoreLimits` live in `config.rs`. `service.rs` holds the actions the CLI and MCP surfaces call.
- **No model.** There is no local generation model, and P06 forbids external transfer (`transfer.rs`). Choosing and running any model is P08–P10.

## Decisions taken in this plan (within the spec; recorded for the audit)

1. **Modules in `ax-knowledge`, not a new crate.**
   - `reflection` (model, store, generators, validation) and `dataset` (partitions, manifests, reports, regeneration).
   - Both are in every build and off unless the same config gate is on, so status works and everything else is refused with `prohibited`.
2. **A deterministic, local, template-based generator (P07.B–E).**
   - Every reflection is built from verified knowledge records by versioned templates: no model and no network.
   - Generation is seeded (`seed: u64`) and reproducible bit for bit for the same inputs, generator revision and seed.
   - A `Generator` trait leaves room for a model-backed generator later. Any such generator needs an owner decision and the P08–P10 runtime, and stays forbidden here; the transfer rule still denies everything.
   - The generator revision is a constant string plus a hash of the template table, recorded on each reflection and in each manifest.
3. **Reflection record (§5.2).**
   - The §5.2 fields: `schema_version`, `reflection_id`, `project_id`, `category`, `question`, `answer`, `evidence_ids` (knowledge ids), `source_revisions`, `verification_status`, `dataset_version` (set when a manifest includes it), `generator_revision`.
   - It also carries:
     - `answer_kind`: answer, abstain or contradiction;
     - `seed`, `content_hash` and `group_id` (the leakage group, decision 6);
     - `classification`, taken as the maximum over its evidence;
     - `access`, the intersection over its evidence;
     - `status`: valid, rejected or invalidated, with `status_reason`;
     - `created_at`.
   - `reflection_id = "ref_" + blake3(project_key, category, normalised question, sorted evidence content hashes)`, truncated.
   - Categories:
     - factual;
     - multi_hop, relationship;
     - causal, procedural, architectural_reasoning, troubleshooting, temporal;
     - contradiction, abstention, insufficient_information, stale_information, misleading_source.
4. **What each category is built from.**

   | Category | Built from |
   |---|---|
   | factual (B) | one active, verified, training-eligible record; the question names its type and subject, and the answer is its statement |
   | relationship (C) | `code_relationship` records |
   | multi_hop (C) | two or more eligible records that share a source, a code anchor or a supersession link; the answer joins their statements and cites every record |
   | causal, architectural_reasoning (D) | decision and architecture_decision records |
   | procedural (D) | convention and policy records |
   | troubleshooting (D) | bug_fix and lesson records |
   | temporal (D) | supersession pairs; the answer states the current record and that the older one ended at `valid_until` |
   | contradiction (E) | open conflicts; the answer states that the sources disagree and cites both, never picking one |
   | stale_information (E) | stale records; the answer abstains and names the stale evidence |
   | insufficient_information, abstention (E) | questions about subjects with no eligible evidence, including ids of invalidated records, which have no text; the answer is a fixed abstention |
   | misleading_source (E) | records flagged instruction_like; the answer treats the text as data and abstains from following it |

   - E items are evaluation and robustness examples. They cite evidence ids but never copy the text of ineligible records.
   - The texts of quarantined, invalidated, instruction-like and conflicted records never appear in any reflection field (T3).
5. **Validation (P07.F).** A reflection is accepted only when all of these hold; otherwise it is stored as rejected with a reason and never enters a dataset:
   - every evidence id exists in the knowledge store, is active, has not been superseded (`valid_until` unset) and has the content hash recorded at generation;
   - for `answer_kind = answer`, every evidence record is verified and training-eligible, and the classification is at most Internal;
   - each normalised content token of the answer appears in the evidence statements (a support check that blocks unsupported claims), and the question holds no evidence text beyond the subject;
   - the access scope is project-wide (owner-only evidence is excluded from datasets until P14 ACLs);
   - no secret pattern is found by the P06 scanners;
   - abstention and contradiction answers come from the fixed template set.
6. **Grouped partitions (P07.G).**
   - A union-find groups reflections whose evidence shares a knowledge id, a source id, a near-duplicate link or a supersession link. One group lands in one partition only.
   - Partitions: train, validation, test. The share comes from `blake3(seed, group_id)` with configurable fractions (default 80/10/10).
   - The held-out evaluation set has its own generator seed and its own group exclusion: no group in held-out appears in train or validation.
   - A leakage check reruns the grouping on the finished split and fails the build if any group crosses partitions, or if any normalised question appears in two partitions.
7. **Immutable datasets (P07.A, §5.2, §6.3).**
   - Layout: `<ax home>/learned-memory/<project-key>/reflections/reflections.db` (versioned schema, own version table) and `datasets/<dataset_version>/`, which holds `manifest.json` and one `items.jsonl` per partition.
   - `dataset_version = "ds_" + blake3(manifest body without the version)`, truncated.
   - The manifest lists:
     - the schema version, project key, creation time, generator revision, seed and configuration;
     - the knowledge store schema version, and the last knowledge event seq seen;
     - every item's `reflection_id` and `content_hash` with its partition, and its evidence ids, content hashes and source revisions;
     - counts per category and partition, the maximum classification, and the access scope;
     - `nondeterminism: []`, which records any input that was not deterministic.
   - Writes go to a temp directory and are renamed into place. A finished manifest is never rewritten.
   - Datasets are never in git, never replicated, and never transferred. `may_transfer` stays false.
8. **Incremental regeneration and revocation (P07.H).**
   - Every build reads `events_since(last_seq)`. Reflections whose evidence was updated, superseded, conflicted, marked stale, invalidated, quarantined or purged are invalidated. Their question and answer text is dropped; only the id, the reason and the time remain. Only affected reflections are regenerated.
   - A dataset holding an invalidated reflection is marked `revoked` in a `dataset_state` table. Its items files are deleted, and the manifest stays as the hash-only record (§5.3 deletion contract; full propagation into models is P14).
   - A fresh build never includes an invalidated or rejected reflection.
   - Builds take a per-project lock and are idempotent: unchanged inputs give the same dataset version, and the build reports `unchanged`.
9. **Quality report (P07.H).** Each build records, per category and partition:
   - counts, the reject reasons, evidence coverage (items with full lineage over total), the abstention and contradiction share, and the duplicate-question rate;
   - the leakage check result, and the time and size per step.
   - Performance budget: a build over 10,000 knowledge records finishes in linear time in records and groups. A test checks the step counts, not wall time.
10. **Surfaces (§6.4).**
    - CLI `ax learned-memory dataset list | build [--dry-run] [--seed N] | validate <dataset_version> | show <dataset_version>`, each with `--json`.
    - New `ax_learned_memory` actions: `dataset_list`, `dataset_show` and `dataset_validate` read with any project grant; `dataset_build` is Admin and runs alone on the project.
    - The tool stays unlisted, so the `tools/list` size does not change.
    - The REST exception carries over to P12. Docs go in `docs/LEARNED_MEMORY.md`.
    - Reads never return reflection text for owner-only scopes to other principals (T1).

## Rounds

| Round | Steps | Owner files | Content |
|---|---|---|---|
| P07-R01 | A | new `crates/ax-knowledge/src/reflection/{mod,model,store,schema}.rs`, `crates/ax-knowledge/src/dataset/{mod,manifest}.rs`, `lib.rs` (module lines and re-exports), `config.rs` (dataset limits only) | Decisions 1, 3 and 7: the reflection record and categories, the reflections store with versioned schema and dataset state, the immutable manifest format with atomic write, the `Generator` trait and generator revision, the config limits. |
| P07-R02 | B–E | `crates/ax-knowledge/src/reflection/generate/**` | Decisions 2 and 4: the deterministic template generators for every category. Runs after R01, in parallel with R03. |
| P07-R03 | F, G | `crates/ax-knowledge/src/reflection/validate.rs`, `crates/ax-knowledge/src/dataset/{partition,leakage}.rs` | Decisions 5 and 6: validation and grouped partitions with the held-out set and the leakage check. Runs after R01, in parallel with R02. |
| P07-R04 | H, surfaces | `crates/ax-knowledge/src/dataset/{build,report,regenerate}.rs`, `service.rs` (dataset actions only), the ax-cli `learned_memory.rs` and clap entry, the `ax_learned_memory` actions in ax-mcp `tools.rs` and `tool_schemas.rs`, remote gating for the new actions, `docs/LEARNED_MEMORY.md` | Decisions 8, 9 and 10. Runs after R02 and R03. |
| P07-R05 | H tests | `crates/ax-knowledge/tests/p07_*.rs`, `crates/ax-cli/tests/learned_memory_dataset_cli.rs`, `crates/ax-mcp/tests/learned_memory_dataset_tool.rs` | Scenarios: every item traces to verified evidence; reproducible manifest for the same seed; grouped partitions with no leakage; unsupported, prohibited, secret, private and instruction-like content excluded; deletion and restriction keep content out of fresh datasets and revoke old ones; incremental regeneration touches only affected items; off by default; no network. |
| P07-R06 | audit | — | Security, specification and performance audit (L5 under OD-03). |
| boundary | — | — | fmt; clippy with and without intelligence; tests of ax-knowledge, ax-mcp and ax-cli; slim and default checks. Needs the owner's yes. |

## Acceptance mapping

| P07 AC | Evidence |
|---|---|
| Verified evidence per training item | Decisions 3 and 5; R05 traceability scenario |
| Reproducible versioned manifests | Decisions 2 and 7; R05 same-seed scenario |
| Grouped evaluation partitions | Decision 6; R05 leakage scenarios |
| Unsupported or prohibited content excluded | Decisions 4 and 5; R05 exclusion scenarios |
| Deleted/restricted knowledge cannot enter fresh datasets | Decision 8; R05 deletion and restriction scenarios |
