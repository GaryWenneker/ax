# EVIDENCE-04: one agent registry

Spec: [SPEC-04.md](SPEC-04.md) · Plan: [PLAN-04.md](PLAN-04.md)

Base: `df99b72f` (end of phase 03). Slices 04-A to 04-F are commits `72ecc664`, `703e1516`, `9a86a06e`, `70828d19`, `4d7fb681`, `1108cc41` and `5918b93e`. Review rounds 1–8 are `3b13f83b`, `514f5978`, `638d7a77`, `f791eb59`, `b1797b4b`, `41dadcf0`, `2f973b49` and `1b65e762`. Everything was built in this cloud container under the owner's "Allow all". The slim `ax-cli` is the headless build (`--no-default-features --features "minimal-grammars mimalloc replication"`).

## Tests

| Suite | Result |
|---|---|
| `cargo test -p ax-policy -p ax-mcp -p ax-orchestrator -p ax-db --no-fail-fast` | **1279 passed, 1 failed.** The failure is `ax-policy` `a_policy_file_that_cannot_be_removed_is_named`. It predates this phase and fails because the container runs as root, so a read-only folder does not stop a delete. |
| `crates/ax-mcp/tests/one_registry.rs` | **13 of 13**: both interfaces, adoption, overrides, migration with rollback, conflict, history and restore, safe rollback, concurrent migrations, history mixing, three failed-import tests, and two refresh-warning tests |
| `crates/ax-orchestrator/tests/policy_agents.rs` | p1–p4: a policy agent is a registry agent, it runs, a disabled or pending one does not, and a wrong key is named |
| `crates/ax-orchestrator/tests/schema.rs` | s1–s6, with the fixture `tests/fixtures/orch_schema_2026_3_0.sql` |
| `crates/ax-orchestrator/tests/registry.rs` | 58 of 58, the narrowing and resolution cases, unchanged except that the table count is 20 (the new `orch_schema_version`) |
| `policy_view` property test | `any_definition_survives_the_round_trip`, 512 cases |
| `cargo clippy --all-targets -D warnings` (ax-policy, ax-mcp, ax-orchestrator) | clean. Clippy errors outside these crates (`ax-neural` `predict.rs`, `ax-cli` `server_http.rs`) predate this phase. |

### RED before GREEN

| Test | RED on | Failure seen |
|---|---|---|
| p1–p4 | `df99b72f` | A policy agent was "not found" (OD-01) |
| s3 | before 04-F | A missing column was never added |
| s6 | the old by-name check | `no such column: idempotency_key` in `create_run` |
| `r6` (ax-policy) | before 04-F | 20 of 25 agent revisions kept |
| R1-5 merged | round 1 | An agent with an empty description migrated as a conflict |
| `r2_versions_continue_after_a_delete`, `r2_the_current_version_always_has_its_revision` | round 2 | Version numbers reused, and a current version without a revision |
| `an_import_never_mixes_histories_and_a_failed_one_leaves_nothing` | round 3 | Two histories under one id |
| `a_failed_save_step_keeps_nothing_and_the_next_run_imports`, `an_error_answer_carries_the_failed_refresh` | round 4 code (`f791eb59`) | `injected` error with an orphan file; "agent by-hand was not found" with no warning |

These tests were not shown RED:
- `two_migrations_at_once_import_once`: the race window is too small to hit on demand.
- `e3_a_disabled_agent_loses_only_the_copy_ax_owns`: written for coverage, and the behaviour was already there.

### Real binary (headless `ax`)

- An agent file added by hand shows in `ax agent list` and `ax agent show` with the module off, and 0 `orch_*` tables are created.
- clap refuses `ax agent migrate --dry-run --rollback`.

## Review rounds

| Round | Reviewer | Findings | Fixed |
|---|---|---|---|
| 1 | independent read-only subagent, slices 04-A to 04-F | 8 | 8 |
| 2 | independent read-only subagent, the round-1 fixes | 5 | 5 |
| 3 | independent read-only subagent, the round-2 fixes | 5 | 5 |
| 4 | independent read-only subagent, the round-3 fixes | 3 (minor) | 3 |
| 5 | independent read-only subagent, the round-4 fixes | 4 (1 major, 3 minor) | 4 |
| 6 | independent read-only subagent, the round-5 fixes | 2 (minor), 0 critical or major | 2 |
| 7 | independent read-only subagent, the round-6 fixes | 1 (major: the Windows test build) | 1 |
| 8 | independent read-only subagent, rounds 5–7 together | 1 (major: two tests fail on Windows) | 1 |
| 9 | independent read-only subagent, the round-8 fix plus every phase 04 test and change for Windows and macOS assumptions | **0** | — |

Round 5 fixes:
- **A failed import, at any step, takes back what it wrote.** Before, only a failure in the history step was cleaned up. A file is removed only when Ax owns it, or when it was not there before the import and holds exactly the text the import writes. A link is never followed. The row and its revisions are deleted in one transaction.
- **A failed cleanup is reported** and names the agent to remove.
- **Remote error answers carry the refresh warning too.**
- **ENOLCK comes from `libc`** for the platform. `libc` is a new dependency of `ax-policy`; it was already in `Cargo.lock` through other crates.

Round 6 fixes:
- **The IDE copy is written atomically** (`ax_utils::fs_safe::atomic_write`: a temporary file, then a rename). A write cut off half way no longer leaves a truncated copy that Ax does not own. No test: a short write cannot be forced in this container, which runs as root.
- **The docs say exactly which answers read `.agents/agents` in.** On the remote tool, that is every action past the module gate except `module`. On the CLI, it is every command in an indexed project.

Round 7 fix:
- **e2 is unix-only again.** The round-6 test e3 was inserted between e2's doc comment plus `#[cfg(unix)]` and e2 itself. e2, which makes a symbolic link, then compiled on Windows too, and the `ax-policy` test binary no longer built in the Windows CI job. No Windows target is installed here, so the fix was checked by reading the diff: e2 has its gate back, and e3 has none and needs none.

Round 8 fix:
- **The two refresh-warning tests work on every platform.** They made `.ax/agents.lock` a directory. On Windows, opening a directory gives "access denied", which the read path rightly takes for a read-only checkout, so no warning came. Now a hand-added agent file whose row a trigger refuses makes the read-in fail, and the tests check that the warning carries the injected error.

The loop ends here: round 9 found no defects. It ran `one_registry` (13 of 13) and read every phase 04 test and change for Windows and macOS assumptions. The checks covered symlinks and permissions behind `cfg(unix)`, path separators, rename over existing files, locks, line endings, case-insensitive file systems and temporary paths. The final numbers above come from one fresh run after round 8: 1279 passed, 1 known failure, and clippy clean.

## Plan rows

| Row | State | Evidence or reason |
|---|---|---|
| AOO-04-01 | **not ticked: replaced** | SPEC-04 R14 replaces it with a lazy, versioned orchestrator schema (s1–s6). The acceptance as written would create `orch_*` tables in every project database while the module is off, which breaks phase 02. **The owner decides.** |
| AOO-04-02 | ticked | s2, s3, s6 with the 2026.3.0 fixture: rows are counted before and after, and `create_run` succeeds |
| AOO-04-03 | ticked | The 512-case property test; mapping unit tests keep unknown keys |
| AOO-04-04 | **not ticked: deviation** | `Registry::get` and `resolve` read `policy_agents`, and a policy agent runs (p1–p2, RED on base). But writes go through an injected `DefinitionWriter` that the host implements, not through a dependency of `ax-orchestrator` on `ax-policy`. **The owner decides.** |
| AOO-04-05 | ticked | 58 of 58 `registry.rs` cases pass. Saves through `ax_policy_manage` run the same narrowing check (`one_store_for_both_interfaces` u4), and a widening save is refused on both interfaces. |
| AOO-04-06 | **not ticked: deviation** | Idempotent (a second run is all `merged` and writes no backup), `importedFrom`, and a JSON report are all tested. Flattening is not done, because the owner's phase 04 instruction keeps inheritance (Q3). **The owner decides.** |
| AOO-04-07 | **not ticked: deviation** | Old-table writes are refused with `Error::Invalid("… run ax agent migrate first")`, not `Error::Moved("policy")`. Stops (disable, archive) still reach the old tables (R13). `ax agent create`, `update` and `delete` write policy. |
| AOO-04-08 | ticked | `files_the_old_writer_left_are_adopted_and_edited_ones_are_left_alone`: 1 adopted, 1 conflict, 0 bytes changed. `ax agent sync` calls policy export. |
| AOO-04-09 | ticked | `one_store_for_both_interfaces` u5: a paused schedule blocks delete on both interfaces, and the refusal names it |
| AOO-04-10 | ticked | `e2_sync_writes_only_what_ax_owns` (a link at the target is a conflict, and its target is unchanged even with `--force`); `e3_a_disabled_agent_loses_only_the_copy_ax_owns` |
| AOO-04-11 | **not ticked: answered differently** | Q2 was answered "keep global agents" (R4), so there is no doctor report of dropped tables. Global agents keep their model, resolution and narrowing (`a_project_override_of_a_global_agent_is_a_policy_file`). |
| AOO-04-12 | ticked | `one_store_for_both_interfaces`: a save on either side is seen at once on the other |
| AOO-04-13 | ticked | The 58 narrowing cases, the override test, `resolve` through the parent chain and the override (p1, `one_registry`). `ax agent show --resolved` and the remote `agent` action with `resolved` call the same `resolve`. |
| AOO-04-14 | **not ticked: partly verified** | Dry run, backup, rollback, ids, history, schedule references and vendor files are tested (`migrate_moves_stored_agents_into_policy_and_rollback_puts_them_back`, `rollback_leaves_edited_files_and_links_alone`). The data comes from the old tables written by this build's code, not from a 2026.3.0 data fixture. |
| AOO-04-15 | ticked | `e2`, the adoption test, `rollback_leaves_edited_files_and_links_alone`: a foreign file is never written without `--force`, and a link never |

## Limitations and unresolved issues

1. **Four plan rows need the owner's decision** (01, 04, 06, 11), and two are only partly verified (07, 14). See the table above.
2. **The site was not built:** there are no `node_modules` in the container. The Markdown was checked by reading.
3. **File systems without advisory locks:** reads go on under the in-process lock, but saves fail there with the lock error.
4. **Global agents** cannot be exported to Claude Code. To use one there, clone it into the project (R4).
5. **Round 1 finding R1-6** was fixed without a test of its own.
