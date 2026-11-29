# EVIDENCE-1B: agents as the third kind of policy

Spec: [SPEC-1B.md](SPEC-1B.md), approved by the owner on 2026-11-29 with the
recommended options P1 to P6. Runs on 2026-11-29, on the working tree of
`feat/headless-replication` (uncommitted; another piece of work is uncommitted
in the same tree).

Status: **partly verified.** Everything below ran. The gauntlet items listed
under "Not done" did not run, so no requirement box in [SPEC.md](SPEC.md) is
ticked by this report.

## How the tests were run

The `ax-policy` tests do not compile in this working tree: a test in
`crates/ax-policy/src/seed.rs` embeds `.agents/rules/author-skill-rule.mdc`,
which is deleted in the tree (not by this work). The Rust tests therefore ran on
a copy of `crates/`, `Cargo.toml`, `Cargo.lock`, `.cargo`, `benchmarks` and
`database` in a scratch folder, with that one file restored from `HEAD`. The
copy and its build output were deleted afterwards.

## Results

| Check | Command | Result |
|---|---|---|
| ax-policy | `cargo test -p ax-policy` | 413 of 413 unit tests, 1 of 1 integration test |
| ax-db | `cargo test -p ax-db` | all pass (`index_generation` 7 of 7, see "Existing tests changed") |
| ax-mcp, unit | `cargo test -p ax-mcp --lib` | 380 of 384; the 4 failures are not from this work (below) |
| ax-mcp, remote | `cargo test -p ax-mcp --test remote_admin` | 35 of 35 |
| ax-mcp, other targets | `cargo test -p ax-mcp` | all pass |
| ax-cli, headless | `cargo check -p ax-cli --no-default-features --features "minimal-grammars mimalloc replication"` | compiles |
| clippy | `cargo clippy -p ax-policy -p ax-db --all-targets -- -D warnings` | clean |
| clippy | `cargo clippy -p ax-mcp --lib --tests` and `-p ax-cli` (headless features), `-D warnings` | clean for every changed file; `type_complexity` and `unnecessary_sort_by` allowed for `crates/ax-usage/src/session_turns.rs`, a file this work does not touch |
| web-ui | `npm test` | 363 of 363 |
| web-ui | `npm run typecheck` | clean |
| browser story | `tools/ax-admin-e2e.sh ~/.local/bin/ax ~/.local/bin/ax-admin` with `--grep-invert "nested plans\|laps the border of every text box"` | 22 of 22, the agents story included; no key in ax-admin's files or log |
| real run | the owner's ax-admin on port 58784 against the slim ax on 7081 | the Agents page is in the Policy group after Skills; `ax_agents` answers 200; the owner's two files in `.claude/agents/` are listed under "Found in the IDE folder"; nothing was imported |

Installed: `~/.local/bin/ax` reports `ax 10.1.4 (headless)`, and
`~/.local/bin/ax-admin` reports `ax-admin 10.1.4`. Both were checked to contain
the new code before they were installed.

## Named tests of the spec

Rust, `crates/ax-policy/src/agents.rs`, all pass:

| Test | Spec |
|---|---|
| `an_agent_round_trips_through_its_file` | A1, A2, A5 |
| `agent_names_and_fields_are_validated` | A3, A4 |
| `a_rule_a_skill_and_an_agent_may_share_an_id` | A12 |
| `index_reports_a_broken_agent_file_and_keeps_the_rest` | A13 |
| `agents_follow_the_storage_mode` | A14 |
| `an_absent_ide_file_is_written_and_owned` | C1, C2 |
| `disable_and_delete_remove_only_an_owned_ide_file` | C3 |
| `an_edited_ide_file_is_a_conflict_and_is_left_alone` | C4 |
| `unmanaged_ide_files_are_listed_and_imported_on_request` | C5, C6 |
| `paths_outside_the_agents_folder_and_links_are_refused` | C7 |
| `nothing_is_written_without_a_claude_folder` | C8 |
| `save_then_get_returns_the_same_values` (property, 60 generated cases from a fixed seed) | A1, A5 |

Rust, `crates/ax-mcp`, all pass:

| Test | Spec |
|---|---|
| `policy_manage_handles_agents_like_rules_and_skills` | A1, A2, A6 to A9 |
| `ax_agents_lists_without_bodies_and_gets_one_with_its_body` | A10, A11, C1, C4 to C6 |
| `agents_need_the_admin_grant_to_change_and_not_to_read` (`tests/remote_admin.rs`) | B1, B2 |
| `preflight_is_unchanged_by_agents` | P6 |

TypeScript, all pass: `agentsFrom reads a full answer and survives malformed
fields` (D1, D4, D5), `agents filter by text and state ...`, `an agent draft
keeps the keys the form does not show ...` (`policyModel.test.ts`) and `the
navigation has Agents after Skills, in the Policy group` (D1, `pages.test.ts`).

Browser: `agents: an admin makes an agent, sees its IDE file, a hand edit is a
conflict, a found file is imported, and both are deleted` (D1, D3 to D5).

## Failures not from this work

- `ax-mcp`: `budget_reset_stores_the_moment_and_undo_removes_it`,
  `budget_reset_rejects_a_bad_undo_and_an_unknown_action_names_the_valid_ones`,
  `budget_month_json_reports_the_reset_and_the_spend_before_it` and
  `a_budget_reset_and_its_undo_are_changes_only_an_admin_may_make`. They test a
  budget `reset` action the tool does not have yet ("unknown action reset: use
  check or set"); the tests were in the uncommitted tree before this work.
- Browser story, `nested plans`: expects no spec to be open on arrival; the
  Specs page now opens its first row (rule `first-row-open`, uncommitted).
- Browser story, `focus lap: ... every text box on every page`: expects the
  address `#/shared/skills`; the Skills page opens its first row and the address
  becomes `#/shared/skills/startup`. Same cause.

## Existing tests changed

The spec says existing tests of `ax-policy`, `policy_manage` and `policyModel`
pass unmodified. These were changed, each because the spec requires the
behaviour the old test pinned to change:

- `crates/ax-mcp/tests/remote_admin.rs`, `RECORDED_WRITE_LIST`: gains
  `ax_agents` (B1: offered as `ax_skill` is).
- `crates/ax-mcp/tests/remote_admin.rs`,
  `f4_policy_manage_refuses_non_admins_other_scopes_roots_paths_and_bad_ids`:
  the action list of `ax_policy_manage` gains `import` (C6). This conflicts with
  the "must not change" line; C6 was followed.
- `crates/ax-db/tests/index_generation.rs`,
  `an_older_database_gains_the_counter_on_open`: it simulated a version-46
  database by deleting only the row of version 47. With migration 48 it now
  deletes every version from 47 up.
- `crates/ax-admin/web-ui/e2e/admin.spec.ts`, focus lap: the Agents page is
  added to the list of pages it walks.

## Where the work differs from the spec's file list

- The agent store is its own module, `crates/ax-policy/src/agents.rs`, with the
  IDE file logic in `crates/ax-policy/src/agent_export.rs`, instead of changes
  in `types.rs`, `paths.rs`, `parse.rs`, `index.rs` and `store.rs`. The rule and
  skill code paths are unchanged; `PolicyItemKind` gained `Agent`, and
  `PolicyStore::find_item` returns nothing for it.
- The admin page is its own file, `crates/ax-admin/web-ui/src/pages/agents.tsx`,
  instead of a third kind inside `pages/policy.tsx`.
- The Agents page shows from Pro mode up, not in Novice.
- Locally `ax_agents` is not in the default tool list (`AX_MCP_TOOLS=all` lists
  it, as it lists `ax_policy_manage`). Remotely it is listed for every
  credential, as B1 asks.
- The branch `feat/policy-agents` was not created: the work is uncommitted on
  `feat/headless-replication`, next to other uncommitted work.

## Not done

- Changed-line coverage (`cargo llvm-cov`).
- Manual mutants on the ownership check, with the script kept in this folder.
- The review loop until a round has no findings.
- A commit.

## Rerun

```bash
cd crates/ax-admin/web-ui && npm test && npm run typecheck
```

```bash
tools/ax-admin-e2e.sh ~/.local/bin/ax ~/.local/bin/ax-admin
```

The Rust tests need `.agents/rules/author-skill-rule.mdc` back in the tree (or
a copy as described above), then:

```bash
cargo test -p ax-policy -p ax-db -p ax-mcp
```
