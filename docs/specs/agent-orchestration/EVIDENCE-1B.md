# EVIDENCE-1B: agents as the third kind of policy

Spec: [SPEC-1B.md](SPEC-1B.md), approved by the owner on 2026-11-29 with the
recommended options P1 to P6. All runs on 2026-11-29, on the working tree of
`feat/headless-replication` (uncommitted; other uncommitted work is in the same
tree).

Status: **verified.** Tests, clippy, 23 mutants and five review rounds (the
last with no findings) ran on the current code, and the browser story ran on
`ax` and `ax-admin` built from it and installed in `~/.local/bin` at 19:07. Not
done: changed-line coverage and a test for D6 (below). No requirement box in
[SPEC.md](SPEC.md) is ticked.

## How the Rust tests were run

The `ax-policy` tests do not compile in this working tree: a test in
`crates/ax-policy/src/seed.rs` embeds `.agents/rules/author-skill-rule.mdc`,
which is deleted in the tree (not by this work). The Rust tests, clippy and the
mutants therefore ran on a copy of `crates/`, `Cargo.toml`, `Cargo.lock`,
`.cargo`, `benchmarks`, `database` and this folder in a scratch folder, with
that one file restored from `HEAD`. The copy and every build file the runs
created were deleted afterwards.

## Results on the current code

| Check | Result |
|---|---|
| `cargo test -p ax-policy` | 429 of 429 unit tests, 1 of 1 integration test |
| `cargo test -p ax-db` | all pass |
| `cargo test -p ax-mcp --lib` | all agent tests pass; 4 failures that are not from this work (below) |
| `cargo test -p ax-mcp --test remote_admin` | 35 of 35 |
| `cargo check -p ax-cli` with the headless features | compiles |
| clippy, `-D warnings`, on `ax-policy`, `ax-db`, `ax-mcp`, headless `ax-cli` | clean for every changed file; `type_complexity` and `unnecessary_sort_by` allowed for `crates/ax-usage/src/session_turns.rs`, which this work does not touch |
| web-ui `npm test` | 364 of 364 |
| web-ui `npm run typecheck` | clean |
| [mutants-1b.sh](mutants-1b.sh) | 23 of 23 killed, each by a failing test; the script first checks that the unchanged code passes |
| review loop | five rounds by a separate reviewer without this author's conclusions; round 5: "No findings." |

## Results on the installed build

`ax 10.1.4 (headless)` and `ax-admin 10.1.4`, built from the current code at
19:07 and checked to contain the review fixes (migration 49, the "could not be
removed" answer, the "Files Ax could not use" card) before they were installed.
The owner's database is at schema version 49.

| Check | Result |
|---|---|
| browser story, `tools/ax-admin-e2e.sh ~/.local/bin/ax ~/.local/bin/ax-admin` with `--grep-invert "nested plans\|laps the border of every text box"` | 22 of 22, the agents story included; no key in ax-admin's files or log |
| real run in the owner's ax-admin on port 58784 against the slim ax on 7081 | earlier build: Agents in the Policy group after Skills, `ax_agents` 200, the owner's two files in `.claude/agents/` listed under "Found in the IDE folder", nothing imported. New build: `ax_agents` 200; the page waits on the macOS keychain prompt for the new binary, which only the owner can answer |

## The review loop

| Round | Findings | Fixed |
|---|---|---|
| 1 | 9: a switch from database to files deleted every agent; import or save could write over a policy file Ax did not write; writes followed symbolic links in `.agents/agents`; a failed IDE write reported a stored save as failed; delete left no history; import of a disabled agent left its IDE file; toasts ignored what happened to the IDE file; import offered for names that cannot be agents; null-valued keys and list-form tools lost on a round trip | all |
| 2 | 8, all where database and files mode meet (a write-out over a changed file, one bad file stopping every call, deletes through a linked folder, a forced index losing database edits, an agent deleted in database mode coming back) | all, by recording the hash of the policy file (migration 49) and one ownership rule |
| 3 | 6: a pulled change did not reach the IDE folder; a folder that cannot be listed pruned every agent; a forced index in database mode took a file over a newer save; delete did not say it left a file; rows from before migration 49 owned no file; files just written were read back | all |
| 4 | 3: a database save took the ownership hash of its own new text; a policy file that cannot be removed failed the delete; the admin toast named only one of two files left | all |
| 5 | none | |

The rule the rounds converged on: Ax writes, replaces or removes a policy file
in `.agents/agents/` or an IDE file in `.claude/agents/` only while that file is
absent or still exactly what Ax last wrote or read. Everything else is
reported (`problems` in `ax_agents`, "Files Ax could not use" in ax-admin,
`policyFileLeft` on delete) and left as it is.

## Named tests

Rust, `crates/ax-policy/src/agents.rs`, all pass:

| Test | Spec or review finding |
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
| `save_then_get_returns_the_same_values` (property, 60 cases from a fixed seed) | A1, A5 |
| `a_switch_from_database_to_files_keeps_every_agent` | round 1 |
| `a_broken_or_unknown_policy_file_is_never_written_over` | round 1 |
| `a_link_in_the_policy_folder_is_not_followed` | round 1 |
| `a_failed_ide_write_does_not_fail_the_save` | round 1 |
| `delete_import_and_listing_follow_the_spec` | round 1 |
| `database_and_file_changes_never_overwrite_each_other` | round 2 |
| `one_bad_file_does_not_stop_the_rest` | round 2 |
| `a_linked_policy_folder_keeps_every_agent_and_loses_no_file` | round 2 |
| `removed_files_and_deleted_agents_stay_gone` | round 2 |
| `a_pulled_change_reaches_the_ide_folder` | round 3 |
| `a_folder_that_cannot_be_listed_removes_nothing` | round 3 |
| `a_forced_index_holds_a_file_and_a_row_that_both_changed` | round 3 |
| `delete_reports_a_file_it_leaves_and_owns_files_from_older_rows` | round 3 |
| `an_unchanged_file_is_not_indexed_again` | found by mutant M16 |
| `database_saves_keep_the_ownership_they_had` | round 4 |
| `a_policy_file_that_cannot_be_removed_is_named` | round 4 |

Rust, `crates/ax-mcp`, all pass: `policy_manage_handles_agents_like_rules_and_skills`
(A1, A2, A6 to A9), `ax_agents_lists_without_bodies_and_gets_one_with_its_body`
(A10, A11, C1, C4 to C6), `agents_need_the_admin_grant_to_change_and_not_to_read`
in `tests/remote_admin.rs` (B1, B2), `preflight_is_unchanged_by_agents` (P6).

TypeScript, all pass: the agents tests in `policyModel.test.ts` (D1, D4, D5,
the tools list, the change notes) and `the navigation has Agents after Skills,
in the Policy group` in `pages.test.ts` (D1). Browser: `agents: an admin makes
an agent, ...` (D1, D3 to D5).

## Failures not from this work

- `ax-mcp`: four `budget_reset_*` tests. They test a budget `reset` action the
  tool does not have yet; the tests were in the uncommitted tree before this
  work.
- Browser story, `nested plans` and `focus lap: ... every text box on every
  page`: both expect a list page to open with no row; the pages now open their
  first row (rule `first-row-open`, uncommitted).

## Existing tests changed

The spec says existing tests of `ax-policy`, `policy_manage` and `policyModel`
pass unmodified. These were changed because the spec requires the behaviour
they pinned to change:

- `crates/ax-mcp/tests/remote_admin.rs`, `RECORDED_WRITE_LIST`: gains
  `ax_agents` (B1).
- `crates/ax-mcp/tests/remote_admin.rs`, `f4_policy_manage_...`: the action list
  of `ax_policy_manage` gains `import` (C6). This conflicts with the "must not
  change" line; C6 was followed.
- `crates/ax-db/tests/index_generation.rs`, `an_older_database_gains_the_counter_on_open`:
  it now drops every schema version from 47 up, not only 47.
- `crates/ax-admin/web-ui/e2e/admin.spec.ts`, focus lap: the Agents page is in
  the list of pages it walks.

## Where the work differs from the spec

- Two migrations, 48 (`policy_agents`) and 49 (`file_hash`), instead of one:
  48 was already applied to the owner's database by the first installed build
  when the review showed the column was needed.
- `ax_agents` and `ax policy agents` also list `problems`, and a delete answer
  carries `policyFileLeft`. The spec did not have these; the review showed a
  file Ax leaves alone must be visible.
- The agent store is its own module (`agents.rs`, `agent_export.rs`); the rule
  and skill code paths are unchanged apart from `PolicyItemKind::Agent` and the
  early return in `PolicyStore::find_item`.
- The admin page is its own file, `pages/agents.tsx`, shown from Pro mode up.
- Locally `ax_agents` is not in the default tool list (`AX_MCP_TOOLS=all` lists
  it, as it lists `ax_policy_manage`); remotely every credential has it (B1).
- B2 holds as written ("as a rule change is"), but the review found no audit row
  for any `ax_policy_manage` save, rules included.
- No branch `feat/policy-agents`: the work is uncommitted on
  `feat/headless-replication`.

## Not done

- Changed-line coverage (`cargo llvm-cov`).
- D6 (badge look, contrast, phone width) is not checked by a test.
- A commit.

## Rerun

```bash
cd crates/ax-admin/web-ui && npm test && npm run typecheck
```

```bash
tools/ax-admin-e2e.sh ~/.local/bin/ax ~/.local/bin/ax-admin
```

With `.agents/rules/author-skill-rule.mdc` back in the tree (or a copy as
described above):

```bash
cargo test -p ax-policy -p ax-db -p ax-mcp
```

```bash
sh docs/specs/agent-orchestration/mutants-1b.sh
```
