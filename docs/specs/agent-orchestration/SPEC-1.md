# SPEC 1: service crate and agent registry

Status: **draft, not approved.** Master spec: [SPEC.md](SPEC.md), approved by the owner on 2026-11-29 ("Yes, approve"), revision 2 in Ax. Plan: [PLAN.md](PLAN.md), slice 1.

Tier 3 (permissions and budgets are decided here; a wrong merge widens what an agent may do).

## What this slice delivers

A new library crate `crates/ax-orchestrator` with the agent model, its storage, and these operations as plain async functions over a `SqlitePool`: create, save, get, list, resolve, restore, clone, enable, disable, archive, delete, dependents. Plus a reader for the `orchestration.enabled` setting.

No command, no MCP tool, no page, no scheduler, no execution. Nothing a user can reach yet; slice 2 adds the CLI. Because nothing is reachable, the site and README are not changed in this slice.

Requirements covered: AO-1-01 to AO-1-08, AO-14-03.

## Revision to the master spec (needs the owner's yes with this slice)

D3 says the tables are "added by a new numbered migration". That does not fit: `ax-db` migrations run only on `.ax/ax.db`, and global agents live in `~/.ax/global.db`, which has its own `initialize_schema`. The spec and plan tables already use a second pattern: the owning crate creates its tables on first use (`ensure_hierarchy_schema` in `ax-usage`), skips the write when the schema is complete, and so also works on a read-only pool.

**R1.** `ax-orchestrator` owns its schema through `ensure_schema(pool)` in that same pattern, applied to whichever pool it is given. `CURRENT_SCHEMA_VERSION` in `ax-db` does not change. Everything else in D3 stands. If approved, R1 is appended to the master spec as a new draft revision; the approved body is not edited in place.

## Model

`AgentDefinition` (serde, `deny_unknown_fields`, camelCase in JSON):

| Field | Type | Rule |
|---|---|---|
| `id` | string | `^[a-z0-9][a-z0-9-]{0,63}$`, fixed after creation |
| `name` | string | 1 to 120 characters after trim |
| `description` | string | at most 2000 characters |
| `kind` | `agent` or `template` | a template cannot be enabled |
| `parent` | optional id | an agent or template visible in the same scope |
| `instructions` | string | at most 200 000 characters |
| `vendor` | optional string | free text in this slice; checked against the catalog in slice 3 |
| `model` | optional string | |
| `fallbacks` | list of `{vendor, model?}` | |
| `tools` | `{allow: [string], deny: [string]}` | |
| `skills`, `rules`, `specs`, `plans` | lists of ids | must exist (see Validation) |
| `memory` | `{scopes: [project, global], tags: [string], maxItems?: u32}` | |
| `permissions` | see below | default is the most restrictive value of each |
| `budget` | `{maxCostUsd?, maxInputTokens?, maxOutputTokens?, maxDurationSecs?, maxTurns?}` | each a positive number; absent means no limit |
| `executionPolicy` | `{timeoutSecs?, maxRetries?, requiresApproval: bool}` | `maxRetries` at most 10 |
| `vendorOverrides` | map vendor to partial definition | may set only `model`, `instructions`, `tools`, `permissions`, `budget`, `executionPolicy` |
| `metadata` | `{tags: [string], owner?: string, extra: map string to string}` | |
| `listMode` | map field name to `replace` or `append` | applies to list fields when this definition is merged over a lower layer; default `replace` |

`Permissions`: `filesystem` (`none` < `read` < `write`), `network` (`none` < `allowlist` with hosts < `any`), `gitCommit` (bool), `gitPush` (bool), `gitBranches` (list of patterns; empty means none), `deploy` (bool). Defaults: `none`, `none`, false, false, empty, false.

Stored beside the definition, not inside it: scope (`global` or `project`), version, content hash, `based_on`, source (`create`, `edit`, `restore`, `clone`, `import`), actor, time, `enabled`, `archived_at`, `cloned_from`, `review_state` (`accepted`; `pending_review` is used from slice 10).

The version is an integer that starts at 1 and increases by one per stored revision. The content hash is SHA-256 over the definition serialized with sorted keys.

## Storage

Tables, created by `ensure_schema` in the pool it is given (`ax.db` for project scope, `global.db` for global scope):

- `orch_agents`: one row per agent (id, kind, parent, current version, enabled, archived_at, cloned_from, review_state, created_at, updated_at).
- `orch_agent_revisions`: primary key (agent id, version); body, content hash, based_on, source, actor, created_at. Never updated, never deleted except by agent delete.
- `orch_agent_overrides` (project pool only): a project's override of a global agent; primary key (agent id, version); partial body, content hash, created_at.
- `orch_references`: (owner kind, owner id, ref kind, ref id), rewritten in the same transaction as each save.
- `orch_tombstones`: (kind, id, deleted_at), written by delete.

## Behaviours

Each line is one test in `crates/ax-orchestrator`, named as written. `P` is a project pool and `G` a global pool, both fresh temporary databases.

### Create, save, history

1. `a_created_agent_is_version_1_disabled_and_readable`: create `reviewer` in `P`; get returns version 1, `enabled: false`, source `create`, the same body, a 64-character hash.
2. `creating_an_existing_id_is_refused`: second create of `reviewer` returns `AlreadyExists("reviewer")`; one revision remains.
3. `a_save_appends_a_revision_and_keeps_the_previous_body`: save based on 1 with a new description; versions are 1 and 2, version 1 body unchanged, `based_on` of 2 is 1.
4. `a_save_with_the_same_body_adds_no_revision`: save the identical body; still one revision, the call returns version 1.
5. `a_save_based_on_an_old_version_is_a_conflict`: with versions 1 and 2 stored, save based on 1 returns `Conflict { current: 2, based_on: 1 }`; nothing is written.
6. `history_is_not_capped`: 60 saves give 61 listed revisions in order.
7. `restore_writes_the_old_body_as_a_new_revision`: restore version 1 when 3 is current gives version 4 with source `restore`, the body and hash of 1, `based_on` 3.
8. `the_id_cannot_change_in_a_save`: a save whose body has another `id` returns `Invalid`.

### Scopes

9. `a_project_lists_its_own_and_the_global_agents`: `helper` in `G`, `reviewer` in `P`; list for the project returns both, each with its scope; list for global returns only `helper`.
10. `a_project_agent_cannot_take_a_global_id`: create `helper` in `P` while `G` has `helper` returns `AlreadyExists` naming the global scope.
11. `a_global_agent_cannot_reference_project_specs_or_plans`: a global agent with a non-empty `specs` or `plans` returns `Invalid`.

### Precedence and resolve

Order, lowest first: the parent chain from the root (a template or agent) down to the agent itself, then the project override, then the vendor override for the requested vendor.

12. `a_child_replaces_scalars_and_lists_of_its_parent`: parent has `model: a`, `skills: [x]`; child has `model: b`, `skills: [y]`; resolved is `b`, `[y]`.
13. `append_adds_to_the_parent_list_without_duplicates`: child `listMode.skills: append`, `skills: [y, x]`; resolved is `[x, y]`.
14. `an_absent_field_inherits`: child sets no `instructions`; resolved has the parent's.
15. `a_project_override_applies_over_a_global_agent_only_in_that_project`: override sets `model: c` in `P`; resolve in `P` gives `c`, resolve in a second project gives the global value.
16. `a_vendor_override_applies_last_and_only_for_that_vendor`: `vendorOverrides.claude.model: d`; resolve for `claude` gives `d`, resolve for `codex` and resolve with no vendor give the base value.
17. `resolve_is_deterministic`: property test; for generated chains of up to five layers, resolving twice gives byte-identical JSON, and the result does not depend on map iteration order.
18. `resolve_reports_the_layers_it_used`: the result lists each layer with scope, id and version, in order.

### Narrowing

A layer may keep or narrow what the layer below grants, never widen. Narrower means: a lower `filesystem` or `network` level; an allowlist that is a subset; `false` where the lower layer has `false`; `gitBranches` a subset; a budget or timeout number that is lower or equal; a limit present where the lower layer has none; `requiresApproval: true` stays true; `tools.allow` a subset, `tools.deny` a superset.

19. `a_child_cannot_widen_filesystem`: parent `read`, child `write` returns `Widens { field: "permissions.filesystem" }` on save.
20. `a_child_cannot_drop_a_budget_limit`: parent `maxCostUsd: 5`, child sets it to 10, or a vendor override removes it; both return `Widens`.
21. `a_child_cannot_turn_off_required_approval`.
22. `an_override_cannot_add_a_network_host`: allowlist `[a.example]` below, `[a.example, b.example]` above returns `Widens`.
23. `a_child_may_narrow_every_permission`: the narrower value in each field is accepted and is the resolved value.
24. `the_resolved_agent_never_exceeds_any_layer`: property test over generated layers that pass validation; every resolved permission and limit is at most that of every layer below it.
25. `a_parent_change_that_would_widen_a_child_is_refused`: saving the parent with a lower limit than an existing child's returns `Widens` naming the child.

### Validation

26. `an_unknown_field_is_refused`: a body with `foo: 1` returns `Invalid` naming `foo`.
27. `a_missing_parent_is_refused`.
28. `a_parent_cycle_is_refused`: `a` parent `b`, then save `b` with parent `a` returns `Cycle(["b", "a", "b"])`; a self-parent is the same error.
29. `a_parent_chain_longer_than_8_is_refused`.
30. `a_missing_skill_rule_spec_or_plan_is_refused`: each of the four, one at a time, returns `MissingReference { kind, id }`. Skills and rules are looked up in `policy_skills.name` and `policy_rules.id` for project scope, and in the global policy tables for global scope; specs and plans in `specs.id` and `plans.id`.
31. `a_template_cannot_be_enabled`.
32. `an_invalid_id_is_refused`: `Reviewer`, `-x`, an empty string, 65 characters.
33. `a_vendor_override_cannot_set_other_fields`: `vendorOverrides.claude.skills` returns `Invalid`.

### Lifecycle

34. `enable_and_disable_change_no_revision`.
35. `an_archived_agent_is_disabled_hidden_from_the_default_list_and_still_readable`.
36. `an_archived_agent_cannot_be_enabled_or_saved_until_unarchived`.
37. `clone_creates_a_new_id_at_version_1_with_the_source_recorded`: `cloned_from` is `reviewer@3`; the clone is disabled; the source is unchanged.
38. `delete_needs_an_archived_agent`: delete of an active agent returns `NotArchived`.
39. `delete_removes_the_agent_and_its_revisions_and_leaves_a_tombstone`.
40. `delete_is_refused_while_another_agent_names_it_as_parent`: returns `Referenced` with the dependents.

### Dependencies

41. `dependents_lists_every_agent_that_references_a_skill_rule_spec_plan_or_parent`.
42. `references_follow_the_current_revision`: after a save that drops a skill, that skill has no dependent.

### Setting

43. `orchestration_is_off_when_nothing_is_set`: no files gives `false`.
44. `orchestration_is_on_only_when_the_machine_says_so_and_the_project_does_not_say_no`: `~/.ax/config.json` `{"orchestration":{"enabled":true}}` gives true; with the project's `ax.json` `{"orchestration":{"enabled":false}}` it is false; the project alone saying true gives false.
45. `a_wrongly_typed_value_is_off_and_named`: `"enabled": "yes"` gives false and a diagnostic that names the key.

Registry operations do not depend on the setting. Defining an agent runs nothing.

### Schema

46. `ensure_schema_is_idempotent_and_writes_nothing_when_complete`: a second call on a read-only pool with a complete schema succeeds.
47. `an_existing_database_keeps_its_tables_and_rows`: apply `ensure_schema` to a database created by the current `ax-db` migrations with sample rows; row counts of every earlier table are unchanged and `PRAGMA integrity_check` is `ok`.

## Must not

- Change any existing table, migration, command, tool or JSON field. `CURRENT_SCHEMA_VERSION` stays 47.
- Change `ax agent economics` or `ax agent optimize`.
- Touch the uncommitted files in the working tree (`crates/ax-mcp/src/remote/server.rs`, `crates/ax-mcp/src/server.rs`, `crates/ax-mcp/src/tools.rs`, `crates/ax-usage/src/budget.rs`, `cost_report.rs`, `lib.rs`, `savings.rs`).
- Store a credential value: the model has no field for one.
- Start anything at build, install or first use.

Each line is checked: the first two by `git diff --stat` against the base limited to the new crate, the workspace manifest and the lockfile; the fourth by test 26 (an unknown field such as `apiKey` is refused); the fifth by the crate having no `tokio::spawn`, checked in the gauntlet script with a negative control.

## Failure model

| Way this can hurt | Layer that catches it |
|---|---|
| A merge widens a permission or drops a limit | tests 19 to 25, the property test 24, mutants on the narrowing module |
| Two saves race and one is lost | test 5; a stress test with 16 concurrent saves on one agent: exactly one succeeds per version, no version is skipped or duplicated |
| A crash between the revision and the reference rows | both in one transaction; a test that fails the second statement and finds no revision |
| An inheritance cycle loops forever | tests 28 and 29 |
| The schema step damages an existing database | test 47 |
| Queue writes contend with the indexer (D3) | measurement below |

Known limits of this slice: no authorization check (slice 8 gates the interfaces; the functions take an `actor` string only for the record); vendor names are not validated; replication is slice 10.

## Contention measurement (D3)

An ignored test, `contention_with_a_busy_writer`, on a temporary database in WAL mode: one task writes 5 000-row transactions in a loop to an unrelated table while 1 000 single-row revision saves run. It prints p50, p99 and the count of busy errors. The numbers go into the evidence report. A p99 above 250 ms or any busy error is reported to the owner as a reason to revisit D3 before slice 4; it does not fail this slice. Limit: this is a stand-in for the indexer, not the indexer.

## Setup plan

- **Isolation:** branch `feat/agent-orchestration-1` cut from `main`. The uncommitted changes that are already in the working tree stay uncommitted and are not staged. A worktree is not used, because it would not contain `.ax` or the build cache.
- **Commits:** on that branch only: this spec at approval, then one commit per green group of behaviours, then the evidence. No push, no pull request, no merge without the owner saying so.
- **Files added:** `crates/ax-orchestrator/Cargo.toml`, `src/lib.rs`, `src/model.rs`, `src/schema.rs`, `src/store.rs`, `src/resolve.rs`, `src/narrow.rs`, `src/validate.rs`, `src/settings.rs`, `src/error.rs`, `tests/registry.rs`, `tests/properties.rs`; `tools/gauntlet-agent-orchestration-1.sh`; `docs/specs/agent-orchestration/EVIDENCE-1.md`.
- **Files changed:** `Cargo.toml` (workspace member and dependency entry), `Cargo.lock`.
- **Dependencies:** workspace crates already present: `sqlx`, `serde`, `serde_json`, `thiserror`, `tokio`, `tracing`, `ax-utils` (home directory); `sha2` (already in the lockfile through `ax-usage`). New, development only: `proptest` (property tests 17 and 24; no property-testing crate is in the workspace). `tempfile` for tests, as in `ax-pi`. The crate does not depend on `ax-db`, `ax-usage` or `ax-global-db`: it takes a pool, so both stores work and no dependency cycle can form.

## Gauntlet

One entry point, `tools/gauntlet-agent-orchestration-1.sh`, fails on the first failing layer:

| Layer | Command |
|---|---|
| Tests | `cargo test -p ax-orchestrator` |
| Workspace still builds | `cargo check --workspace` |
| Lint | `cargo clippy -p ax-orchestrator --tests -- -D warnings` |
| Format | `cargo fmt -p ax-orchestrator -- --check` |
| Changed-line coverage | `cargo llvm-cov -p ax-orchestrator --lcov` then `scripts/changed-line-coverage.py main <lcov> --fail-under 100 crates/ax-orchestrator` |
| Mutation | `cargo mutants -p ax-orchestrator`; every survivor is killed or classified as equivalent with a reason |
| Properties alone | the mutants of `narrow.rs` and `resolve.rs` rerun against `tests/properties.rs` only |
| Stress | the 16-writer test, 20 repetitions |
| Supply chain | `cargo audit`; `proptest` licence checked |
| Scope | `git diff --stat main` shows only the files named above; no `tokio::spawn` in the crate (control: a file with one makes the check fail) |
| Real execution | not applicable: no reachable surface in this slice; stated in the evidence |
| Review loop | until a round has no findings |
| Independent verification | one fresh-context round on the narrowing and resolve modules before the evidence is signed |
