# SPEC: selective and reversible skills and rules seeding

Status: **draft, 2026-12-02.** Written from the owner's brief "AX – Selective
and Reversible Skills & Rules Seeding". Not approved. Decisions marked
**(recommended)** are what the implementation follows until the owner says
otherwise; the owner can change any of them by name (D1 … D9).

Tier 2 (project configuration, files in the user's repository, no
credentials).

Applies to slim ax and ax-admin only (rule `slim-ax-only`). Nothing in
`crates/ax-web` or `crates/ax-desktop-client` changes.

## Principle

**AX Core ≠ AX Content.** The code graph, memory, sessions, specs, MCP, CLI,
ax-admin, replication and the IDE bootstrap that tells an agent to call
`ax_preflight` are core. Every bundled rule and skill is content: optional,
off in a clean install, and switched on one by one by the user.

## What exists today (audit, 2026-12-02)

Every path that writes, restores or injects a bundled rule or skill:

| # | Path | What it writes | When | File |
|---|---|---|---|---|
| S1 | `seed_default_policy` | 20 rules + 6 skills (`TEMPLATES`) into `.agents/` | every `ax init`, every `Ax::init` (`ensure_scaffold`) | `crates/ax-policy/src/seed.rs` |
| S2 | `seed_project_cursor_skills` | 6 skill bundles (old-coder, old-coder-api, pr, dotnet-code-review, typescript-review, react-review) into `.agents/skills`, symlinked from `.cursor/skills` | every `ax init` | `seed.rs` |
| S3 | `sync_instructions(fix=true)` | restores the 6 `MANAGED` startup-protocol files when missing | every `ax init`, `ax policy sync --fix` | `seed.rs` |
| S4 | `bootstrap::apply` (architecture seed) | 12 Pi/Ax rules (4 CRITICAL alwaysApply) + 7 skills into `.agents/`, and rewrites them when their seed marker is present | every `ax init`, `ax bootstrap` | `crates/ax-policy/src/bootstrap.rs` |
| S5 | `seed_global_policy` | 2 rules + 8 skill bundles into `~/.ax/global_policy/` | every `ax init`, `ax install` | `seed.rs` |
| S6 | `seed_global_cursor_skills` | 8 skill bundles into `~/.cursor/skills/` | `ax install` | `seed.rs` |
| S7 | `store_seeded_skills_in_global_db` | review-loop, pr-review-comments into `~/.ax/global.db` | `ax install` | `crates/ax-cli/src/commands/init.rs` |
| S8 | stack packs (`stacks::apply`) | per-stack rules/skills | only when the user picks a stack | `crates/ax-policy/src/stacks.rs` |
| S9 | replication `stage_policies` | a peer's rules/skills into the pending review queue | each replication pull | `crates/ax-cli/src/server_apply.rs` |
| S10 | `restore_removed_item` | one removed bundled item | `ax policy restore-item` | `seed.rs` |

Measured on 2026-12-02 with ax 2026.3.0 (`bench.py --profiles legacy`): a
fresh `ax init` leaves **32 rules and 19 skills** in `.agents/`. Preflight on
that project: p50 83.4 ms, p95 84.9 ms, p99 85.7 ms; inject 50,722 bytes
(about 12,700 tokens); 19 rules and 3 skills matched per prompt. With four
concurrent callers: p50 89.5, p95 97.0, p99 102.2 ms.

Mechanisms that already exist and are reused, not rebuilt:

| Mechanism | Where | Reused for |
|---|---|---|
| `enabled` frontmatter flag, DB column, matcher skips `enabled = false` before scoring | `types.rs`, `matcher.rs` | the activation check in preflight |
| `.ax/policy-inactive/` (local, git-ignored, imported with `enabled = 0`) and `PolicyStore::set_enabled` that moves a file there | `agents_share.rs`, `store.rs` | keeping a user-modified component when it is switched off |
| `policy-history.jsonl` ledger (`present` / `removed` / `restored`) | `history.rs` | migration: telling "never seen" from "removed by the user" |
| `update_config` (file lock + atomic replace) on `ax.json` | `config.rs` | the authoritative selection |
| stack lock with per-file hashes (`.ax/stacks.lock.json`) | `stacks.rs` | the same hash rule for "written by ax" vs "edited by the user" |
| `prompt_menu` checklist (arrows, space, enter, esc, paging) | `init.rs` | the interactive picker |
| policy cache keyed on a one-row generation query | `matcher.rs` | cache invalidation after a change |

## Decisions

| # | Decision | Options | Chosen |
|---|---|---|---|
| D1 | Source of truth | **`ax.json` → `policy.seeding` (recommended)**; a new `.ax/seeding.json`; the DB | `ax.json`: it already holds `policy.stacks` and `agents.ides`, is written with a lock and atomically, and is shared through git like the rest of the project settings. |
| D2 | What a component is | **every bundled rule and skill from S1, S2, S4 (project scope) and S5–S7 (machine scope) (recommended)**; only S1 | All of them. Stacks (S8) stay their own opt-in mechanism with their own lock and are listed read-only. User-authored items (anything not in the catalog, `.ax/seed/project.json` rules) are never touched. |
| D3 | IDE bootstrap (`CLAUDE.md` / `AGENTS.md` ax section, `.cursor/rules/ax.mdc`, …) | **core (recommended)**; optional | Core: it is the integration that makes an agent call `ax_preflight`, not instructions about how to code. It stays seeded in Clean. |
| D4 | Clean when the startup skill is absent | **`ax_skill("startup")` answers a short core notice instead of "not found" (recommended)**; keep the error | Core notice: the bootstrap's "inject fallback" sentence must keep working without optional content. |
| D5 | `ax init --all` | **keep its meaning (refresh all projects); Full is `--profile full` (recommended)**; reuse `--all` | Keep. `--all` has meant "every project under home" since `init-all-existing-only`; changing it would break install and upgrade. |
| D6 | CLI names | **`ax configure`, `ax skills …`, `ax rules …` as in the brief (recommended)**; only `ax policy bundled …` | As in the brief. `ax skill` (singular, the skills.sh catalog) and `ax policy enable/disable` (any item) keep working unchanged. |
| D7 | Deactivating an unmodified component | **delete the AX-written file and record `removed` (recommended)**; always move to `policy-inactive` | Delete when the bytes match what ax wrote (template or lock hash); otherwise move to `.ax/policy-inactive/` with `enabled: false`, so the user's version is kept and comes back on activation. |
| D8 | Recommended profile | **the ax protocol aids and general engineering practice (recommended)** | Rules `explore-before-grep`, `mcp-callmcp-shape`, `prefer-mcp-ops`, `subagents`, `utf8-no-bom`, `generated-files`, `policy-capture`; skills `startup`, `subagents`, `systematic-debugging`, `tdd`, `design-first`. Project-specific rules (release, web-ui-rebuild, Dutch PR comments, Pi/Ax architecture, …) are not in it. The list is a flag on each catalog entry. |
| D9 | Replication | **reuse; refuse to stage a peer's copy of a bundled component that is disabled here (recommended)** | Policy rows already arrive only as *pending* review items (S9). The receiving node now also skips a bundled id whose local state is `disabled`, so a peer cannot bring it back through review. The selection in `ax.json` is project configuration and travels with git, not with replication. |

## Model

### Component

Every catalog entry has a stable id `rule:<id>` or `skill:<name>`, plus:
kind, name, description (read from the template's frontmatter at run time),
origin (`template`, `bundle`, `architecture-seed`, `machine`), version (the
template's `seedVersion`, else the ax version), scope (`project` or
`machine`), dependencies (`require-skill:` / `requires:` in the frontmatter),
`recommended`, and its managed file locations.

### Selection (authoritative)

`ax.json` of the project (machine scope: `~/.ax/config.json`):

```json
{
  "policy": {
    "seeding": {
      "schemaVersion": 1,
      "profile": "custom",
      "autoEnableNew": false,
      "rules":  { "explore-before-grep": { "enabled": true,  "at": 1796300000000 } },
      "skills": { "tdd":                 { "enabled": false, "at": 1796300000000 } }
    }
  }
}
```

A component with no entry was **never selected** and is inactive. A
component that a newer ax adds has no entry, so it is inactive.
`autoEnableNew` is false by default and only the user sets it.

### State

Activation (from the selection) and condition (from disk) are separate:

| Activation | Meaning |
|---|---|
| `available` | no entry: never selected |
| `enabled` | entry `enabled: true` |
| `disabled` | entry `enabled: false` |

| Condition flag | Meaning |
|---|---|
| `modified` | the active or kept file differs from both the template and the hash ax recorded |
| `missing` | enabled, but no file and no DB row (the user deleted it) |
| `conflict` | a file with that id exists that ax did not write and does not match the template (a user's own rule with the same id) |

File presence never decides activation. The ownership lock
`.ax/seeding.lock.json` (same shape as `stacks.lock.json`) records, per
component, the hash of each file ax wrote.

### Apply (one operation for CLI, MCP and ax-admin)

`ax_policy::seeding::plan(root, desired)` → `SeedingPlan` (activate,
deactivate, unchanged, blocked with reasons). `apply(plan)`:

1. Validate ids, dependencies (missing, cycle, needed by an enabled
   component) before any write. A blocked plan writes nothing.
2. Write the new selection to `ax.json` (locked, atomic). This is the
   journal: the selection is the desired state and every later step is an
   idempotent reconcile, so an interrupted apply is finished by the next
   `ax init`, `ax configure` or seed.
3. Reconcile files: activate = take the kept copy back from
   `policy-inactive/` if there is one, else write the template; deactivate =
   delete if unmodified, else move to `policy-inactive/`. Remove the
   `.cursor/skills/<name>` link that points at a removed skill.
4. Update `.ax/seeding.lock.json` and `policy-history.jsonl`.
5. Re-index policy once (not per item). The matcher cache is keyed on a
   generation query and refreshes by itself.

### Seeding paths after the change

| Path | New behaviour |
|---|---|
| S1, S2, S3 | write only components whose selection is `enabled` and that are missing and not recorded `removed` |
| S4 | the graph overlay stays core; its rules and skills follow the selection |
| S5–S7 | follow the machine selection |
| S9 | skip a bundled id that is `disabled` in the local selection |
| S10 | also sets the selection to `enabled` |

### Migration (first run of a new ax on an existing project)

When `policy.seeding` is absent: a catalog component whose file is under
`.agents/` (or whose DB row is enabled) becomes `enabled`; one in
`policy-inactive/` or with a DB row `enabled = 0` becomes `disabled`; one
the history records as `removed` becomes `disabled`; anything else stays
`available`. Files are not touched, so the effective state is unchanged.
`profile` becomes `existing`. A project with no `.ax/` at all gets the
profile from `ax init` (default `clean`). Running it again is a no-op.

## Interfaces

### CLI

```bash
ax init                                  # interactive picker on a terminal; Clean preselected for a new project
ax init --clean                          # same as --profile clean
ax init --profile recommended --non-interactive
ax init --profile custom --select rule:utf8-no-bom,skill:tdd --non-interactive
ax init --import seeding.json --non-interactive

ax configure                             # the picker alone, no index
ax configure --profile full --dry-run    # print what would change
ax configure --export seeding.json
ax configure --import seeding.json --yes

ax skills list [--enabled|--disabled|--available] [--json] [--machine]
ax skills enable <id>... [--with-deps]   |  ax skills enable --all
ax skills disable <id>... [--cascade]    |  ax skills disable --all
ax rules  list|enable|disable            # same flags
```

Non-interactive whenever stdin is not a terminal, `--non-interactive`, or
`--yes`; never blocks on input.

### Interactive picker

Profile row (Clean / Recommended / Full / Custom / Existing), then Rules and
Skills groups. Each row: checkbox, id, short description, `→ needs …`
dependency note, current state (`on`, `off`, `new`, `modified`, `missing`).
Keys: ↑↓ move, space toggle, `a` all, `n` none, `g` toggle the group,
`1`–`5` profile, `/` filter, enter review, esc cancel. Enter shows the
pending change (activate N, deactivate M, blocked …) and asks `Apply? [y/N]`.
Esc or `n` leaves everything as it was.

### MCP: `ax_seeding`

`action`: `list` (catalog with state, counts), `plan` (desired → change set,
no writes), `apply` (plan + apply), `export`, `import`. Admin tool on the
remote server; `list`, `plan` and `export` do not mutate.

### ax-admin

Settings → **Skills & Rules**: profile selector, two sections with counts
(`2 of 6 enabled`), search, group toggle, Select all / Deselect all,
description, version, origin, modified and dependency badges, a pending
changes bar (activate / deactivate), Reset, Cancel and Apply. All state
comes from `ax_seeding`; the page holds no rules of its own.

## Not in this spec

- Stack packs (S8) keep their own `ax policy stack` commands.
- The old Command Center (`ax web`) and `ax desktop`.
- Changing the content of any bundled rule or skill.

## Definition of done

The brief's §23, checked against this spec in `EVIDENCE.md`, with the
benchmark re-run through `bench.py` on a local build.
