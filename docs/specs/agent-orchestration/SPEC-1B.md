# SPEC-1B: agents as the third kind of policy

Status: **approved by the owner on 2026-11-29** ("Yes, approve SPEC-1B", with
the recommended options P1 to P6). Written the same day after the owner's words
"volgens mij is dit een onderdeel van policy, dus ik wil dat de agent logica
[...] ook daar toegevoegd wordt en dat ik dat kan beheren" and, to the question
"agents as a third policy kind next to rules and skills, managed on the Policy
page?", "Yes, third kind".

Tier 2 (a new kind in an existing store, one tool, one admin page, one file
export).

This is an **approved revision of the master spec**
([SPEC.md](SPEC.md), revision 2). The master spec is not edited. This spec
replaces [SPEC-1.md](SPEC-1.md) (a draft, never approved) and
the rows listed under "What this changes in the master spec".

## Problem

The master spec puts agent definitions in a new crate with its own tables, its
own revision model and its own pages in ax-admin. The owner sees an agent
definition as policy: the same kind of thing as a rule or a skill, kept in the
same place and managed on the same page.

## What exists (checked 2026-11-29)

| Fact | Where |
|---|---|
| Policy has two kinds, rule and skill | `PolicyItemKind` in `crates/ax-policy/src/types.rs` |
| The Git copy is `.agents/rules/<id>.mdc` and `.agents/skills/<name>/SKILL.md`; an index of both is in `.ax/ax.db` (`policy_rules`, `policy_skills`) | `crates/ax-policy/src/paths.rs`, `index.rs`; `crates/ax-db/src/migrations.rs` (schema version 47) |
| One store saves, reads, enables and deletes both kinds | `PolicyStore` in `crates/ax-policy/src/store.rs` |
| `ax_policy_manage` (`get`, `save`, `set_enabled`, `delete`) takes `kind: rule \| skill`, project scope only | `policy_manage` in `crates/ax-mcp/src/tools.rs` |
| ax-admin lists with `ax_rules` and `ax_skill`, edits with `ax_policy_manage`; the pages Rules and Skills are one component with a `kind` | `crates/ax-admin/web-ui/src/pages/policy.tsx`, `policyModel.ts`, `pages.ts` |
| Rules and skills are **not** copied into IDE folders; agents read them through MCP | `crates/ax-policy/src/ide_seed.rs` writes bootstrap files only |
| Two agent definitions exist as Claude Code files, outside Ax | `.claude/agents/spec-validator.md`, `.claude/agents/website-maintainer.md` |
| `ax agent` is taken (Pi economics) | `crates/ax-cli` |

The one thing policy does not have today: an agent definition is only useful
when it is a file in the folder the vendor reads (`.claude/agents/` for Claude
Code). Rules and skills never needed that. It is the only new mechanism here.

## Decisions for the owner

The recommended option is first. Each row needs the owner's own words.

| # | Question | Recommended | Alternative, and why not |
|---|---|---|---|
| P1 | Where does an agent live and in what format? | `.agents/agents/<name>.md`: frontmatter and a body, the format Claude Code already uses (`name`, `description`, `tools`, `model`, `maxTurns`), plus the fields every policy item has (`enabled`, `status`, `scope`). Frontmatter keys Ax does not know are kept as they are. | A richer Ax-only format with every field of AO-1-01: nothing reads those fields until runs exist (slice 4). |
| P2 | Which scope? | Project only, as `ax_policy_manage` is today. | Company, workspace and member scope too: that is the policy hierarchy, a larger change, and no agent needs it yet. |
| P3 | How does an agent reach the IDE? | Ax writes `.claude/agents/<name>.md` when an agent is saved or enabled, and removes it when the agent is disabled or deleted. Ax touches a file only when it is absent or still byte-identical to what Ax last wrote there (master D10). Anything else is reported as a conflict and left alone. Claude Code only. | Other vendors now: each needs a verified format first (master D9). |
| P4 | What happens to the two existing files in `.claude/agents/`? | They are shown as "found in the IDE folder, not managed". **Import** copies one into `.agents/agents/` and makes Ax its owner. Nothing is imported without that action. | Import them automatically: Ax would take ownership of files the owner wrote by hand. |
| P5 | Where in ax-admin? | A page **Agents** in the group Policy, after Skills: same list, filters, editor, enable and disable. | The separate navigation of AO-10-01: it comes back when schedules and runs exist. |
| P6 | Are agents part of what `ax_preflight` injects? | No. An agent is not matched to a prompt; the IDE loads it from its own folder. | Inject agent names: adds tokens to every turn for nothing the agent can act on. |

## What this changes in the master spec

| Master spec | Becomes |
|---|---|
| D1: one crate `ax-orchestrator` holds the domain model and every operation | Agent **definitions** are policy, in `ax-policy`. `ax-orchestrator` starts at runs (slice 4) and reads definitions from policy. |
| D2: definitions are append-only revisions with status and approval events, copied from the spec tables | Agent definitions get what rules and skills get: the policy history. Schedules and workflows keep D2. |
| D3: agent tables in `ax.db` and `global.db` | One table `policy_agents` in `ax.db`. No global agents (P2). |
| D4: precedence over template, parent, global, project, override, vendor | Not built. One project definition per agent. |
| Row "Policy revisions: do not reuse for definitions" | Reused for agents, by the owner's direction. |
| Slices 1, 2 and the configuration half of 3 | Replaced by this spec. |
| AO-10-01: navigation Agents, Schedules, Workflows, Runs, Workers, Vendors | Agents is a Policy page (P5). The other five are unchanged. |

Requirements this spec meets in part, and what is left of each:

| Requirement | Met here | Not met here |
|---|---|---|
| AO-1-01 typed model | name, description, instructions (body), model, tools, max turns, scope, enabled | vendor, fallbacks, skills, rules, specs, plans, memory selectors, permissions, budget, execution policy |
| AO-1-02 create, update, delete, enable, disable | all five | archive |
| AO-1-03 every save a revision, uncapped, rollback | the policy history as it is | uncapped history and rollback as a new revision |
| AO-1-04 global and project scope | project | global |
| AO-1-05 inheritance and overrides | none | all |
| AO-1-06 clone | none | all |
| AO-1-07 validation | name, required fields, types of known fields | unknown fields are kept, not rejected (P1) |
| AO-1-08 dependency tracking | none | all |
| AO-1-09 YAML round trip | the `.md` file is the export | a separate YAML form |
| AO-2 Claude Code export, import, ownership | P3, P4 | `ax agent sync`, `ax vendor ...`, the capability matrix |

No box in the master spec is ticked by this spec. The owner decides, per row,
whether "not met here" stays a requirement for a later slice or is dropped.

## Scope

Slim ax and the headless admin only.

- `crates/ax-db/src/migrations.rs`: schema version 48, table `policy_agents`.
- `crates/ax-policy`: `types.rs` (kind `Agent`, frontmatter, row), `paths.rs`, `parse.rs`, `index.rs`, `store.rs`, a new `agent_export.rs` (P3, P4).
- `crates/ax-mcp/src/tools.rs`: `ax_policy_manage` accepts `kind: "agent"` and the action `import`; new read-only tool `ax_agents`.
- `crates/ax-mcp/src/remote/server.rs`: `ax_agents` offered as `ax_skill` is.
- `crates/ax-cli/src/commands/policy.rs`: `ax policy agents`; `ax policy enable` and `disable` accept an agent.
- `crates/ax-admin/web-ui`: `pages.ts`, `policyModel.ts`, `pages/policy.tsx`.
- Docs in the same change: `reference/mcp-server.md`, `reference/cli.md`, the Policy section of `guides/remote-admin.md`, the policy guide, `README.md`.

No file of old ax. No new dependency. No change to `.claude/agents/` of this
repository except through Import, done by the owner.

## Behavior

### A. Store and tools

| # | Given | Then |
|---|---|---|
| A1 | `ax_policy_manage {action:"save", kind:"agent", item:{frontmatter:{name:"spec-validator", description:"Validates implementation against specifications.", tools:"Read, Grep, Glob", model:"sonnet", maxTurns:30}, body:"You are ..."}}` | `.agents/agents/spec-validator.md` holds that frontmatter and body; the answer is `{ok:true, kind:"agent", id:"spec-validator", item:{frontmatter, body, raw}}` with text `agent spec-validator created`. |
| A2 | The same save again with another description | Text `agent spec-validator updated`; one file, the new description. |
| A3 | `save` with a `name` that is empty, longer than 64 characters, or has a character outside `a-z`, `0-9`, `-` | Refused with `name must be 1 to 64 characters: a-z, 0-9 and -`; no file written. |
| A4 | `save` without `description`, or with `maxTurns` that is not a positive whole number | Refused with a message naming the field; no file written. |
| A5 | `save` with a frontmatter key Ax does not know (`color: blue`) | Saved; the key is in the file and in the next `get`. |
| A6 | `save` with `scope` other than `project`, or with `rootId` | Refused with the messages rules and skills give today. |
| A7 | `get`, `set_enabled`, `delete` on a name that does not exist | `agent not found: <name>`. |
| A8 | `set_enabled {enabled:false}` | The file stays in `.agents/agents/` with `enabled: false`; see C3 for the IDE file. |
| A9 | `delete` | The file in `.agents/agents/` is gone; a second `delete` answers `agent not found`. |
| A10 | `ax_agents {}` | Lists every agent: name, description, model, tools, enabled, scope, `export` (see C). No bodies. |
| A11 | `ax_agents {name:"spec-validator"}` | That agent with its body. An unknown name: `agent not found: <name>`. |
| A12 | A rule, a skill and an agent share the id `review` | Each is read, saved, disabled and deleted on its own. |
| A13 | `ax policy index` in a project with files in `.agents/agents/` | They are indexed; the count line names agents. A file with broken frontmatter is reported by path and skipped; the others are indexed. |
| A14 | The project's policy storage is `database` | Agents follow it as rules and skills do. |

### B. Access on the remote server

| # | Given | Then |
|---|---|---|
| B1 | A credential without the admin grant | `ax_agents` is offered as `ax_skill` is; `ax_policy_manage` with `kind:"agent"` is refused as it is for rules. |
| B2 | A credential with the admin grant | Both work. Every change is in the audit table as a rule change is. |

### C. The IDE file

"Owned" means: Ax wrote that path, and its content still has the hash Ax
recorded.

| # | Given | Then |
|---|---|---|
| C1 | An enabled agent is saved and `.claude/agents/<name>.md` does not exist | Ax writes it and records path and hash. `export` is `written`. |
| C2 | The agent is saved again and the IDE file is owned | The file is replaced; the hash is updated. |
| C3 | The agent is disabled or deleted and the IDE file is owned | The file is removed. `export` is `none`. |
| C4 | The IDE file exists and is not owned (never written by Ax, or edited since) | Ax does not touch it. `export` is `conflict`, and the answer says which path. The save in `.agents/agents/` still succeeds. |
| C5 | `.claude/agents/` holds a file with no agent of that name in policy | `ax_agents` lists it under `unmanaged`: name and path. |
| C6 | `ax_policy_manage {action:"import", kind:"agent", id:"website-maintainer"}` on an unmanaged file | The agent is created in `.agents/agents/` from that file, byte for byte in frontmatter values and body; the IDE file becomes owned. Importing a name that is already in policy is refused. |
| C7 | A path that leaves `.claude/agents/` (`../x`) or a symbolic link there | Refused; nothing read or written outside the folder. |
| C8 | The project has no `.claude` folder | No folder is created and no file written. `export` is `none`; the reason is `no Claude Code folder in this project`. |

### D. ax-admin

| # | Given | Then |
|---|---|---|
| D1 | The server offers `ax_agents` | The Policy group shows **Agents** after Skills. The page lists agents with name, description, model, enabled and the export state. |
| D2 | The server does not offer `ax_agents` (older server) | The page says it needs a newer Ax, as the Skills page does; nothing else changes. |
| D3 | The admin may manage policy | New, edit, enable, disable and delete work as on Rules and Skills, with the same confirmation before delete. |
| D4 | `export` is `conflict` | The row shows a warning badge and the detail names the path. |
| D5 | Unmanaged files exist | A section "Found in the IDE folder" lists them, each with **Import**. |
| D6 | Look | Badges follow the outline-badges rule; text meets WCAG AA in the light and dark theme; usable at phone width. |

## Must not change

- Rules and skills: their files, tables, tools, answers and pages. Every existing test of `ax-policy`, of `policy_manage` and of `policyModel` passes unmodified.
- `ax_preflight` injects exactly what it injects today (P6).
- Install, init, upgrade and `ax policy sync --fix` never write or replace an agent file (rule `preserve-user-policy`).
- No file outside `.agents/agents/` and `.claude/agents/` is written by this feature.
- Replication carries no agent. The dataset whitelist is unchanged.
- `ax agent` (Pi economics) is unchanged.

## Not in this spec

- Running an agent, schedules, workflows, budgets, workers: slices 4 and later of [PLAN.md](PLAN.md).
- Vendors other than Claude Code.
- Global, company, workspace and member scope.
- Inheritance, overrides, templates, clone, dependency tracking, approval of a definition.
- Replication of agents.

## Tests (named)

Rust, `crates/ax-policy`:

- `an_agent_round_trips_through_its_file` (A1, A5)
- `agent_names_and_fields_are_validated` (A3, A4)
- `a_rule_a_skill_and_an_agent_may_share_an_id` (A12)
- `index_reports_a_broken_agent_file_and_keeps_the_rest` (A13)
- `agents_follow_the_storage_mode` (A14)
- `an_absent_ide_file_is_written_and_owned` (C1, C2)
- `disable_and_delete_remove_only_an_owned_ide_file` (C3)
- `an_edited_ide_file_is_a_conflict_and_is_left_alone` (C4)
- `unmanaged_ide_files_are_listed_and_imported_on_request` (C5, C6)
- `paths_outside_the_agents_folder_and_links_are_refused` (C7)
- `nothing_is_written_without_a_claude_folder` (C8)
- Property: for any valid frontmatter and body, save then get returns the same values.

Rust, `crates/ax-mcp`:

- `policy_manage_handles_agents_like_rules_and_skills` (A1, A2, A6 to A9)
- `ax_agents_lists_without_bodies_and_gets_one_with_its_body` (A10, A11)
- `agents_need_the_admin_grant_to_change_and_not_to_read` (B1, B2)
- `preflight_is_unchanged_by_agents` (P6)

TypeScript, `crates/ax-admin/web-ui/src/policyModel.test.ts`:

- `agentsFrom` reads a full answer and survives malformed fields (D1, D4, D5)
- the navigation has Agents after Skills (D1)

Browser: one story in `crates/ax-admin/web-ui/e2e/admin.spec.ts`: create an
agent, see the IDE file, edit the IDE file by hand, see the conflict, import an
unmanaged file, delete.

## Setup plan

- Order: after the replication work on `feat/headless-replication` is finished and its evidence written. The two changes are not mixed in one tree.
- Isolation: a branch `feat/policy-agents`, created in place. No commit unless the owner asks.
- New dependencies: none.
- Migration: schema version 48 adds `policy_agents`. It adds a table and changes no existing one. Rollback rehearsal: open a version 47 database, migrate, check rules and skills read the same.
- Builds, each asked for separately with its disk estimate, output removed afterwards: the tests of `ax-policy`, `ax-mcp`, `ax-cli`; the web-ui tests, typecheck and build; the headless `ax` and `ax-admin` for the real run and for the owner to test on port 58784.
- Gauntlet: the tests above; clippy with warnings denied; changed-line coverage where `cargo llvm-cov` is present; manual mutants on the ownership check (script kept in this folder); the browser story; one real run in a temporary project; review loop until a round has no findings.
- Evidence: `docs/specs/agent-orchestration/EVIDENCE-1B.md`.
- Stored in Ax: not yet; this draft is a file only.
