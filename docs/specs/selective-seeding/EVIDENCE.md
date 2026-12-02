# EVIDENCE: selective and reversible skills and rules seeding

Checked against the brief's §23 Definition of Done and [SPEC.md](SPEC.md).
Measured on 2026-12-02 on a local build (macOS, Apple silicon), slim ax-cli
(`minimal-grammars mimalloc replication`), `target-seeding/`.

## Definition of done

| §23 item | Evidence |
|---|---|
| Every optional skill and rule can be enabled or disabled one by one | `ax skills enable/disable <id>`, `ax rules enable/disable <id>`, `ax configure --enable/--disable`, `ax_seeding` `apply`, ax-admin Settings → Skills & rules. Catalog: 32 project rules and 19 project skills plus the machine rules and skills (`seeding::catalog`). Tests: `seeding::tests::recommended_writes_exactly_the_recommended_files`, `disabling_an_unmodified_item_removes_it_and_enabling_writes_it_again`, `tools::tests::seeding_switches_bundled_items_in_and_out_of_context`. |
| Existing installs can be reconfigured without reinstalling | `ax configure` and `ax init` on an existing project only change the selection; memories, sessions, specs and the index stay. A project from ax 2026.3.0 migrated to profile `existing` (31 rules, 19 skills enabled), no file changed, a second run changed nothing. Tests: `migration_keeps_what_an_existing_project_has_and_is_idempotent`, `an_empty_existing_project_migrates_to_clean`. |
| A completely clean install is supported | `ax init` on a new project or without a terminal is Clean. See "Clean ax end to end" below: 0 files under `.agents/`, preflight returns 0 rules and 0 skills, `ax explore` works, `ax policy test` passes, and a skill enabled and disabled again comes and goes from preflight. Tests: `a_clean_project_has_no_optional_files_and_no_selection_entries`, `seed::tests::a_clean_project_gets_no_optional_files`, `a_clean_machine_gets_no_global_rules_or_skills`, `policy_cli::policy_test_passes_on_a_clean_project`. |
| Disabled components cannot leak into active context | A disabled item's file is not in the policy folder, so it is not indexed; database-mode rows are deleted on apply. Preflight, `ax_rules` and `ax_skill` read only indexed rows. `ax_skill("startup")` answers a core notice when the skill is off (D4). Replication skips a peer's copy of a bundled id disabled here (D9). Tests: `seeding_switches_bundled_items_in_and_out_of_context`, `only_startup_has_a_core_notice`, `server_apply::tests::a_replica_does_not_stage_a_bundled_rule_the_project_switched_off`, `a_replica_cannot_bring_back_a_disabled_bundled_item`. |
| Updates cannot silently reactivate disabled components | Never-selected and newly bundled items stay unselected (`autoEnableNew` is off by default). Passive reconcile never rewrites a file the user deleted (`[!]` in `ax skills list`). A safe upgrade only touches files recorded unchanged in `.ax/seeding.lock.json`. Tests: `a_file_the_user_deleted_stays_deleted_until_they_enable_it_again`, `new_components_stay_off_unless_auto_enable_new_is_set`, `an_unchanged_file_ax_wrote_is_upgraded_and_an_edited_one_is_not`. |
| User content and modifications are preserved | A modified file is moved to `.ax/policy-inactive/` (machine: `~/.ax/global_policy-inactive/`) with `enabled: false` and comes back unchanged; an earlier kept copy is never overwritten; files that are not in the catalog, or not written by ax, are never touched. Tests: `disabling_a_modified_item_keeps_the_users_text_and_enabling_brings_it_back`, `a_second_kept_copy_never_overwrites_the_first`, `never_selected_items_and_unmanaged_files_are_left_alone`, `switching_a_skill_off_removes_its_cursor_link_and_keeps_real_folders`. |
| One authoritative activation-state mechanism | `ax.json` → `policy.seeding` (machine: `~/.ax/config.json`) through `seeding::plan_request` → `apply`. CLI (`seeding_cmd.rs`), MCP (`ax_seeding`), ax-admin and `ax policy restore-item` all go through it; `ax policy disable` and the history ledger record the choice in the same selection (`note_user_choice`; test `a_choice_made_elsewhere_lands_in_the_selection`, `seed::tests::restore_item_switches_a_disabled_rule_on_in_the_selection`). Interrupted and concurrent applies: `an_interrupted_apply_is_finished_by_the_next_reconcile`, `concurrent_applies_end_in_one_consistent_state`. Dependencies: `enabling_without_a_dependency_is_blocked_and_with_deps_adds_it`, `disabling_a_dependency_is_blocked_and_cascade_disables_the_dependant`, `cycles_are_detected`. |
| Existing ax Core keeps working | The IDE bootstrap files stay core (D3). Full suites: see "Tests". `ax explore`, `ax sync`, preflight and `ax policy test` run on a Clean project. |
| Preflight does not regress | Clean (the default) is 23% faster than before at p50 and Recommended 11% faster. Full is slower, but the same slowdown appears with the old project layout and none with no policy; it comes from other uncommitted work on the import path, not from seeding. See "Performance". |
| Automated tests pass | See "Tests"; the failures that remain are listed with their cause. None is in seeding code. |
| Documentation is complete | Guide `site/src/content/docs/guides/skills-and-rules.md` (in the sidebar after Policy Engine), `reference/cli.md` (init flags, `ax configure`, `ax skills`, `ax rules`), `reference/mcp-server.md` (`ax_seeding`, admin and mutation lists), README feature row. |

## Tests

`cargo test --no-fail-fast -p ax-policy -p ax-mcp` and
`cargo test --no-fail-fast -p ax-cli --no-default-features --features "minimal-grammars mimalloc replication"`:

| crate | passed | failed |
|---|---:|---:|
| ax-policy (lib + tests) | 476 | 0 |
| ax-cli (slim features; includes `tests/seeding_cli.rs`, `tests/policy_cli.rs`) | 355 | 0 |
| ax-mcp | 515 | 5 |

The five ax-mcp failures are outside seeding:

- `tools::tests::budget_reset_*` (2), `budget_month_json_reports_the_reset_and_the_spend_before_it`
  and `remote::server::client_scope_tests::a_budget_reset_and_its_undo_are_changes_only_an_admin_may_make`
  test an `ax_budget` `reset` action that is not implemented yet ("unknown
  action \"reset\": use check or set"). No seeding code is involved.
- `neural_preflight::absent_and_disabled_preflights_match` differs by one
  token: the context budget counts `indexStats.dbSizeBytes`, which grew from
  626,688 to 1,056,768 bytes between the two preflights (six digits to
  seven). The inject is identical.

ax-admin: `node --experimental-strip-types --test src/seedingModel.test.ts`
6/6 pass; `npx tsc --noEmit -p .` clean.

## Performance

`python3 docs/specs/selective-seeding/bench.py --runs 60`, isolated HOME, one
throwaway project per profile, four prompts in turn, warm-up runs dropped.
Same session, same machine. `legacy` is HEAD (`d169749a`, before this
change: every bundled item seeded) built with the same features into
`target-seeding-head/`; the others are the working tree. `--runs 60`:

| profile | conc | p50 ms | p95 ms | p99 ms | inject B | rules | skills |
|---|---:|---:|---:|---:|---:|---:|---:|
| legacy (HEAD) | 1 | 85.6 | 91.7 | 94.7 | 50,367 | 19 | 3 |
| clean | 1 | 65.5 | 69.0 | 71.9 | 917 | 0 | 0 |
| recommended | 1 | 76.1 | 81.1 | 83.7 | 16,548 | 5 | 2 |
| full | 1 | 91.8 | 96.7 | 98.0 | 46,646 | 17 | 3 |
| legacy (HEAD) | 4 | 92.8 | 106.4 | 119.2 | 50,367 | 19 | 3 |
| clean | 4 | 75.0 | 82.4 | 86.9 | 917 | 0 | 0 |
| recommended | 4 | 87.6 | 99.4 | 103.3 | 16,548 | 5 | 2 |
| full | 4 | 105.2 | 113.1 | 121.2 | 46,646 | 17 | 3 |

What it shows:

- The new default (Clean) is 23% faster at p50 than legacy (65.5 vs 85.6 ms)
  and its inject is 98% smaller (917 vs 50,367 bytes). Recommended is 11%
  faster with a third of the inject.
- Full is slower than legacy (91.8 vs 85.6 ms p50, repeated: 91.3/91.5 vs
  83.5/83.2). This is **not** from seeding. Crossing binaries and projects
  (`cross.py` in this folder, same HOME, 60 runs each):

  | binary / project | p50 ms | inject B |
  |---|---:|---:|
  | HEAD / legacy project | 82.2, 83.2 | 50,362 |
  | working tree / legacy project | 89.7 | 50,362 |
  | HEAD / full project | 82.5 | 50,360 |
  | working tree / full project | 90.8, 91.7 | 50,360 |
  | HEAD / clean project | 61.6, 62.6 | 912 |
  | working tree / clean project | 62.5, 62.8 | 912 |

  The same project and inject cost about 8 ms more with the working-tree
  binary, but only when policy files exist; with no policy the two binaries
  are equal. The preflight path calls no seeding code (the only seeding call
  on a read path is the `ax_skill("startup")` core notice). The working tree
  also holds other, uncommitted work on that path: the per-preflight policy
  import in `crates/ax-policy/src/index.rs` (`import_changes`,
  `prune_hybrid`) and the policy refresh in `crates/ax-mcp/src/engine.rs`.
  That is where the per-file cost lies; it should be measured by the owner
  of that change before release.

The earlier Phase 1 baseline (83.4 / 84.9 / 85.7 ms, 50,722 B, conc 4:
89.5 / 97.0 / 102.2) agrees with the HEAD row above.

## Clean ax end to end

`clean_e2e.sh` against the release build, isolated HOME, a new git project
with one Rust file, `AX_INIT_IDES=claude`:

| Step | Result |
|---|---|
| `ax init --non-interactive` | exit 0; "Skills and rules: clean (0 rules, 0 skills enabled)"; IDE bootstrap files seeded (core, D3) |
| files under `.agents/` | 0 |
| `ax.json` `policy.seeding.profile` | `clean` |
| `ax sync --quiet` | exit 0 |
| `ax skills list` / `ax rules list --json` | exit 0; 0 of 32 rules, 0 of 19 skills enabled, all `[ ]` |
| `ax preflight --json --prompt "fix the parser"` | exit 0; 0 rules, 0 skills |
| `ax policy test` | exit 0; 11 OK (rule and startup checks report "no bundled rule selected" / "startup skill not selected") |
| `ax explore parse` | exit 0; finds `main.rs::parse` and its caller |
| `ax skills enable tdd`, then a TDD prompt | preflight skills: `["tdd"]` |
| `ax skills disable tdd`, same prompt | preflight skills: `[]`; files under `.agents/`: 0 |

## Limitations

- Files written by an ax older than the seeding lock have no recorded hash.
  When their text differs from today's bundled version they count as
  modified: never overwritten, and kept in `.ax/policy-inactive/` when
  switched off. To take today's version, delete the file and enable the item
  (documented in the guide).
- Stack packs (S8) keep their own `ax policy stack` mechanism and are not in
  the picker.
- Remote `ax_seeding` changes only project scope; machine scope is refused
  over the network.
- The ax-admin page uses Clean / Recommended / Full and Undo for the spec's
  "Deselect all / Select all / Reset / Cancel".
