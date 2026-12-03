# SPEC-04: one agent registry for Policy and Orchestration

Master spec: [SPEC.md](SPEC.md) (N1, N13) · Plan: [PLAN-04.md](PLAN-04.md) · Previous: [SPEC-03.md](SPEC-03.md)

Status: **implemented (slices 04-A to 04-F); the review loop ended at round 9 with no findings ([EVIDENCE-04](EVIDENCE-04.md)).** Waiting for the owner's decision on the PLAN-04 deviations. Scope comes from the owner's instruction "AX Agent Orchestration — Phase 04/12: Unified Agent Registry", resumed on 2026-12-03 ("Ga door met fase 04"). That instruction answers master-spec Q2 and Q3: keep global agents, inheritance, project overrides and vendor overrides, and do not flatten them.

## Audit: two stores today (base `df99b72f`)

| # | Problem | Where | Effect |
|---|---|---|---|
| U1 | Two definition stores that do not know about each other | `ax-policy` `policy_agents` and `.agents/agents/<name>.md`; `ax-orchestrator` `orch_agents`, `orch_agent_revisions`, `orch_agent_overrides` | A policy agent cannot be run (OD-01). An orchestrator agent is not a policy agent. |
| U2 | Two writers of `.claude/agents/<name>.md` | policy `agent_export` (blake3 `export_hash`, automatic); orchestrator `sync` (SHA-256 `orch_vendor_files`, explicit) | Each writer sees the other's file as foreign. `ax agent sync --force` takes a policy-owned file away from policy for good (OA-04). |
| U3 | Different keys and rules | orchestrator `id` plus `name`; policy `name` only | Schedules, workflows and runs reference the orchestrator `id`. |
| U4 | Different defaults | orchestrator creates agents disabled; a policy file without `enabled` is enabled | — |
| U5 | Narrowing is enforced only by the orchestrator | `narrow.rs` through `Registry::check` | An agent saved through `ax_policy_manage` would skip it. |
| U6 | Orchestrator delete leaves the vendor file and its ownership row | `store.rs` `delete` | The file outlives the agent. |
| U7 | Orchestrator tables are created by `ensure_schema`, which only checks whether the tables exist | `schema.rs` | A database from the first build pass with a missing column is never repaired (OD-11). |

## Decisions

| # | Decision |
|---|---|
| R1 | **One canonical definition: the policy agent.** A project agent is the file `.agents/agents/<id>.md` plus its `policy_agents` row. The policy `name` **is** the agent id. The orchestrator reads definitions from policy and never keeps a second copy. `Registry` keeps its method signatures as a facade over policy (master spec N1). |
| R2 | **Orchestration fields are typed frontmatter keys** of the policy agent (mapping below). Unknown keys stay as they are (SPEC-1B P1). |
| R3 | **One model, one resolution function, one narrowing check.** The pure model (`model.rs`, `resolve.rs`, `narrow.rs`) moves to `ax-policy` (`agent_model`). `ax-orchestrator` depends on `ax-policy` and re-exports it, so its public paths stay. `ax-policy` saves run the narrowing check, so both interfaces are held to the same rules. There is no dependency cycle: `ax-policy` does not depend on `ax-orchestrator`. |
| R4 | **Scopes.** Global agents are kept (Q2). They stay in the machine store (`~/.ax/global.db`, the orchestrator's revisioned tables), with the same model, the same resolution function and the same narrowing check. Policy has no machine-level agent kind (SPEC-1B P2), and a machine-level definition is not shared through git. A **project override** of a global agent is a policy file of the project with `overrides: global`. It holds only the patch fields, it may only narrow, and it is never exported (`enabled: false`), because a patch is not an agent. A plain project agent with the id of a global agent is refused at save and named as a problem when it is found on disk. Vendor files (R9) are written for project agents only. To use a global agent in Claude Code for one project, clone it into the project. *(Revised during 04-C: the first draft put global agents in a new `global_policy_agents` table. That would have been a third agent store, and its vendor export a second writer.)* |
| R5 | **Inheritance** (Q3 kept): `parent: <id>` and `kind: template`. A chain is at most 8 long. A global agent's chain is all global. A child never widens an inherited restriction. Vendor overrides are `vendorOverrides: {<vendor>: {…}}`. Layer order: the parent chain (root first), then the project override, then the vendor override. That is the order the orchestrator used. |
| R6 | **Versions.** `policy_agents` gets `version` (it starts at 1 and goes up when the content hash changes); each agent revision in `policy_revisions` records the version it holds (migration 51), whether it came from a save or from a file changed outside Ax. Runs keep recording `agent_id` and `agent_version`. History and restore of a policy agent read these revisions. Agent revisions are **not** pruned, because runs refer to them. The cap of 20 stays for rules and skills. A save with a stale `basedOn` is refused with a conflict, on both interfaces (`ax_policy_manage` takes `basedOn`). The check and the write run under the policy lock plus a file lock (`.ax/agents.lock`) that other processes honour. *(Revised in review round 1: no separate `based_on` column; the caller's version is checked at the write.)* |
| R7 | **Enabled.** A file without `enabled` stays enabled, as policy behaves today. A new agent created through the orchestration interfaces (`ax agent create`, remote `agentSave` create) is written `enabled: false`, as the orchestrator behaves today. A run needs `enabled: true` and `status: approved`. |
| R8 | **Gating.** Agent definitions are policy, so `ax_policy_manage kind=agent` works whatever the module state, as it does today. The orchestration surfaces (`ax agent …`, remote `agent*` actions) keep the phase 02 rule B11: authoring is refused while the module is off. Both surfaces write the same store. |
| R9 | **One writer of `.claude/agents/<id>.md`: policy export.** `ax agent sync` calls policy export. The exported frontmatter holds the keys the vendor reads (`name`, `description`, `tools`, `disallowedTools`, `model`, `maxTurns`, and `memory` when it is text, which is Claude Code's own key), metadata and unknown keys. Orchestration keys (`kind`, `parent`, `overrides`, `vendor`, `fallbacks`, `budget`, `permissions`, `executionPolicy`, `rules`, `specs`, `plans`, `memory` as a map, `vendorOverrides`, `listMode`) are never exported, and neither is an `overrides: global` file. A symlink at the target, or a file Ax does not own, is a conflict and is never written. `--force` overwrites a foreign regular file and never follows a link. A disabled or deleted agent's file is removed only when Ax owns it. |
| R10 | **Adoption of orchestrator-owned files.** An `orch_vendor_files` row whose SHA-256 equals the file on disk makes that file policy-owned (`export_hash` = blake3 of the file). A file that does not match is a conflict and is left as it is. |
| R11 | **Delete** is refused while a schedule, a workflow node or an event trigger references the agent. The refusal lists their ids. When the module never created its tables there are no references. |
| R12 | **Migration** `ax agent migrate [--dry-run | --rollback]`: <br>- It imports every agent of the project store (`orch_agents` in `.ax/ax.db`) into policy, keeping ids, all revisions (oldest first), the current version, enabled state (archived becomes disabled), this project's overrides of global agents (as `overrides: global` files), and vendor-file ownership. Global agents stay in the machine store (R4), so the migration does not touch them. *(Revised with R4 during 04-E.)* <br>- `--dry-run` prints each agent with its outcome (`imported`, `merged` when a policy agent with that id and the same content exists, `conflict` when it differs), plus a JSON report. <br>- A run writes a backup (`.ax/backups/agent-migrate-<time>.json`) of every policy row and file it touches. `--rollback` restores it. <br>- It is idempotent: a second run changes nothing. <br>- Each imported agent records `importedFrom: orch:<id>@<version>`. |
| R13 | **Old tables read-only.** After a migration, `Registry` writes never touch `orch_agents*`. Before a migration, the facade refuses writes to an id that exists only in `orch_agents` with "run `ax agent migrate` first". Switching such an agent off and archiving it are stops, and a stop is never refused: they still go to the old tables. |
| R14 | **Orchestrator schema** is versioned: `orch_schema_version` holds numbered steps, which run in order inside one `BEGIN IMMEDIATE` transaction. Step 1 creates the missing tables. Step 2 adds every column an older store lacks (compared with an in-memory copy of today's schema; a unique column gets a unique index), then creates the indexes (OD-11, AOO-04-02). A column that SQLite cannot add (a primary key, or NOT NULL without a default) is refused with the table and column named, and nothing is applied. The tables are still created only when the module first needs them, so phase 02's guarantee (module off, no `orch_*` tables) holds. This **replaces** the AOO-04-01 acceptance "ensure_schema removed, `CURRENT_SCHEMA_VERSION` incremented". Reason: that acceptance would create orchestration tables in every project database while the module is off. |

## Field mapping (policy frontmatter ↔ canonical model)

| Frontmatter key | Model field | Notes |
|---|---|---|
| `name` | `id` | `[a-z0-9][a-z0-9-]{0,63}` for new agents; existing names that start with `-` load, and cannot be referenced by schedules |
| `displayName` | `name` | defaults to the id |
| `description` | `description` | required |
| body | `instructions` | |
| `kind` | `kind` | `agent` (default) or `template` |
| `parent` | `parent` | |
| `overrides` | — | `global`: this file is a project override of the global agent with this id |
| `vendor`, `model`, `fallbacks` | same | |
| `tools` / `disallowedTools` | `tools.allow` / `tools.deny` | `tools` stays text or a list, as written |
| `maxTurns` | `budget.max_turns` | |
| `budget` | other budget limits | `maxCostUsd`, `maxInputTokens`, `maxOutputTokens`, `maxDurationSecs` |
| `permissions` | `permissions` | |
| `executionPolicy` | `execution_policy` | |
| `skills`, `rules`, `specs`, `plans`, `memory` | same | references are checked at save |
| `vendorOverrides` | `vendor_overrides` | |
| `tags`, `owner` | `metadata` | |
| `enabled`, `status`, `scope` | stored state | policy copy only |

## What must not change

- An existing `.agents/agents/*.md` file loads with the same frontmatter, body and unknown keys. When it has none of the orchestration keys of R9, it exports the same `.claude/agents` file.
- `ax_policy_manage kind=agent` keeps its actions and JSON shape. It gains fields; it loses none.
- `ax agent …` keeps its flags and `--json` shapes.
- With the module off, no `orch_*` table is created.
- Run history (`orch_runs.agent_id`, `agent_version`) stays valid.

## Slices

| Slice | Content | Plan rows |
|---|---|---|
| 04-A | Model in `ax-policy`, field mapping with round trip, the orchestrator reads policy agents: a policy agent runs | 03, 04, 12 (read half) |
| 04-B | The write path through policy: versions, `basedOn`, narrowing at save on both interfaces, the delete reference check | 05, 09, 12, 13 |
| 04-C | Global agents and project overrides in policy | 11, 13 |
| 04-D | One export writer, adoption, symlink safety | 08, 10, 15 |
| 04-E | Migration with dry run, backup and rollback; old tables read-only | 06, 07, 14 |
| 04-F | Versioned orchestrator schema and repair; CLI, MCP, site and README | 01, 02 |

## Error cases

| Case | Result |
|---|---|
| A save widens a permission, budget or grant against its parent or the global agent | refused, naming the field and the agent |
| A save with a stale `basedOn` | conflict, with the current version |
| A project agent reuses a global id without `overrides: global` | refused |
| A parent cycle, a chain longer than 8, or a missing parent | refused |
| A deleted agent is referenced by a schedule | refused, listing the schedule ids |
| An export target is a symlink | conflict; the link and its target are unchanged |
| Migration finds a policy agent with the same id and different content | `conflict` in the report; nothing is written for that agent |
| Rollback without a backup | refused |
