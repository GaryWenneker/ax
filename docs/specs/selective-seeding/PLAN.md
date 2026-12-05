# PLAN: selective and reversible skills and rules seeding

Spec: [SPEC.md](SPEC.md) (draft, 2026-12-02). A box is ticked only when the
code is written **and** its test passed on a local build. Progress and
measurements go in [EVIDENCE.md](EVIDENCE.md).

## Phase 1 — discovery and specification

- [x] Audit every seeding, restore and injection path (SPEC "What exists today", S1–S10)
- [x] Baseline preflight latency and inject size (`bench.py --profiles legacy`)
- [x] Write SPEC.md and PLAN.md; register both in the ax spec registry as drafts

## Phase 2 — core (`crates/ax-policy/src/seeding.rs`)

- [x] Catalog: one list of components built from `TEMPLATES`, project bundles, architecture-seed rules/skills (project) and global rules/bundles (machine); description, version and dependencies read from frontmatter
- [x] Selection read/write in `ax.json` `policy.seeding` through `update_config` (machine: `~/.ax/config.json`)
- [x] Ownership lock `.ax/seeding.lock.json` with content hashes
- [x] State: activation + `modified` / `missing` / `conflict`
- [x] Profiles: clean, recommended, full, custom, existing
- [x] Dependency validation: missing, cycle, needed-by, `--with-deps`, `--cascade`
- [x] `plan()` and `apply()`; selection first, idempotent reconcile, one re-index
- [x] Migration from an existing install (disk + DB + history), idempotent
- [x] Export / import of a selection (JSON)
- [x] Safe upgrades: an unchanged file ax recorded in the lock gets the newer template; `force` keeps the seedVersion upgrade for pre-lock files

## Phase 3 — seeding paths follow the selection

- [x] S1 `seed_default_policy`, S2 `seed_project_cursor_skills`, S3 `sync_instructions` / `verify_instructions`
- [x] S4 `bootstrap::apply`: rules and skills only when enabled
- [x] S5–S7 machine seeding (`ax install`, `ax init`), including the `~/.ax/global.db` skill rows
- [x] S10 `restore-item` sets the selection to enabled
- [x] `.cursor/skills/<name>` link removed with its skill

## Phase 4 — CLI

- [x] `ax init --clean | --profile <p> | --select | --import | --non-interactive` (`tests/seeding_cli.rs`)
- [x] Interactive picker: profiles, groups, all/none, filter, descriptions, deps, state, review + confirm, cancel (find and group toggle unit-tested; the terminal key loop itself is not automated)
- [x] `ax configure [--profile] [--dry-run] [--export] [--import] [--yes]`
- [x] `ax skills` / `ax rules`: `list [--enabled|--disabled|--available] [--json] [--machine]`, `enable`, `disable`, `--all`

## Phase 5 — context

- [x] Preflight, `ax_rules`, `ax_skill`, matcher: disabled never returned (`seeding_switches_bundled_items_in_and_out_of_context`, clean end to end)
- [x] `ax_skill("startup")` core notice when the skill is not enabled (D4)
- [x] Clean project: zero optional rules/skills in preflight

## Phase 6 — MCP and ax-admin

- [x] `ax_seeding` tool (list, plan, apply, export, import) in `crates/ax-mcp`
- [x] Remote server: admin tool, mutating only for apply/import
- [x] ax-admin Settings → Skills & Rules page on `ax_seeding`

## Phase 7 — replication

- [x] `stage_policies` skips a bundled id disabled in the local selection (D9)

## Phase 8 — validation and delivery

- [x] Unit tests (ax-policy), CLI tests (ax-cli), MCP tests (ax-mcp), admin model tests (`node --test`); remaining failures are outside seeding, see EVIDENCE.md
- [x] `bench.py` clean / recommended / full, concurrency 1 and 4, on the local build (plus `cross.py` to separate code from content)
- [x] Docs: guide `site/src/content/docs/guides/skills-and-rules.md`, `reference/cli.md`, `reference/mcp-server.md`, README, sidebar
- [x] EVIDENCE.md against the brief's Definition of Done
- [ ] Rebuild headless ax + ax-admin after the owner's yes (rule `rebuild-headless-and-admin-after-feature`)
