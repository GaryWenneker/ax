# Evidence: fix/review2-index-core (second pass)

Branch `fix/review2-index-core`, cut from `origin/main` at `dc3183c8`, with `origin/main` merged in at `6e7b1022` (merge commit `a267d855`). This pass covers the 33 index-core findings that pass 1 left open, plus the owner decision for `mcp-remote-052` (index fingerprint), both parts.

Result: 32 findings fixed, 1 fixed by removing dead code (index-core-052), 0 not a defect, 0 deferred. `mcp-remote-052` is fixed (ax-db counter and ax-mcp use).

"RED seen" means the test was run against the old code and failed. "Compile RED" means the test uses an API the fix adds, so before the fix it did not build; that is recorded as not seen.

## Findings

| Finding | State | Tests | RED seen | Commit |
|---|---|---|---|---|
| index-core-043 | fixed | ax-resolution `import_resolver::alias_tests::{relative_imports_from_a_subdirectory_are_normalized, relative_imports_cannot_climb_above_the_project_root}` | yes | d89f724c |
| index-core-044 | fixed | ax-resolution `tests/name_fallback.rs::{a_call_never_resolves_to_a_doc_or_route_node, one_compatible_candidate_is_an_exact_match, several_candidates_make_a_fuzzy_low_confidence_match, the_nearest_directory_wins_over_a_far_candidate, too_many_candidates_stay_unresolved, extends_only_targets_type_like_nodes}` | yes (all 6) | cbc194ee |
| index-core-045 | fixed | ax-resolution `strip_comments::tests::{line_comments_go_on_every_line, block_comments_keep_their_newlines, comment_markers_inside_strings_are_code, python_hash_comments_go_but_strings_stay, rust_lifetimes_chars_and_raw_strings_are_not_strings, php_supports_all_three_comment_styles, multibyte_text_in_comments_keeps_byte_offsets}` | yes (6 of 7; the multibyte one passed before) | d276dbdd |
| index-core-046 | fixed | ax-sync `git_hooks::tests::{linked_worktree_gets_hooks_in_the_common_git_dir, hooks_managed_by_core_hooks_path_are_not_written, missing_hooks_dir_is_a_no_op}` | yes | 8ccaf6bf |
| index-core-047 | fixed | ax-sync `git_hooks::tests::unreadable_hook_is_never_overwritten` | yes | 8ccaf6bf |
| index-core-048 | fixed | ax-sync `watcher::tests::{lost_events_degrade_the_watcher_and_ask_for_one_rescan, start_uses_the_given_debounce}`; ax-core watch loop runs a full sync on a rescan request | compile RED (new API) | 491ab79d |
| index-core-049 | fixed | ax-tia `tests/impact.rs::{an_edited_test_file_selects_its_own_tests, a_changed_constant_selects_the_tests_that_use_it, an_edited_test_file_without_symbols_is_still_reported}` | yes (first two) | ae8d4012 |
| index-core-050 | fixed | ax-tia `reachability::tests::{rust_unit_test_hint_filters_by_name_without_exact, rust_integration_test_hint_names_the_target, hints_quote_names_for_the_shell}` | no (written with the fix) | ae8d4012 |
| index-core-051 | fixed | ax-core `tests/sync.rs::waiting_for_the_index_lock_does_not_block_the_runtime`; ax-utils `file_lock::tests::{async_wait_lets_other_tasks_run, only_contention_is_retried}` | yes (ax-core test: 6 ticks before, passes after) | 36539b9d |
| index-core-052 | fixed (dead code removed) | Workspace clippy builds without `kill_listening_on_port`. Pass 1 already moved ax-web to bind first and stop only an earlier `ax web` (`stop_previous_ax_web`); the kill-anything helper had no caller left and is deleted. | n/a | 82bff2a8 |
| index-core-053 | fixed | Same as 051: `index_all`, `sync` and `index_files_locked` now use `acquire_async` / `acquire_wait_async` | yes (via the 051 ax-core test) | 36539b9d |
| index-core-054 | fixed | ax-core `global_skill_cache_tests::global_skills_are_cached_until_the_file_changes` | no (written with the fix) | 36539b9d |
| index-core-055 | fixed | ax-core `okf::tests::{same_named_symbols_get_their_own_pages_and_links, a_new_export_removes_pages_of_deleted_symbols_only, links_survive_parentheses_and_brackets_in_names}` | yes (all 3) | bd057822 |
| index-core-056 | fixed | ax-core `tests/sync.rs::ax_uses_the_overridden_global_db_and_never_the_users`; every test in `tests/sync.rs` and `tests/build_writers.rs` now calls `isolate_global_db()` | compile RED (new API) | 36539b9d |
| index-core-057 | fixed | ax-db `tests/graph_history.rs::{concurrent_writers_never_collide_on_a_version_number, a_batch_commits_every_version_together}`; ax-memory capture uses the batch | yes (UNIQUE constraint failed) | 965d9fb5 |
| index-core-058 | fixed | ax-db `integrity::tests::{only_the_newest_backups_are_kept_with_their_sidecars, the_streamed_checksum_equals_the_whole_file_hash}` | compile RED (new fn) | 88c7ff17, 3c0d7a12 |
| index-core-059 | fixed | ax-db `tests/checkpoint_timeout.rs::cancelled_checkpoints_leave_pooled_connections_waiting_for_locks` | no: the cancellation race did not reproduce on the old code; the test guards the new detached-connection code | bb6e878b |
| index-core-060 | fixed | ax-db `tests/search_filters.rs::path_filters_apply_before_the_limit` | yes | b1156873 |
| index-core-061 | fixed | ax-db `tests/queries_integrity.rs::doc_extensions_come_from_the_last_dot_of_the_file_name` | yes | b1156873 |
| index-core-062 | fixed | ax-db `tests/queries_integrity.rs::clear_all_removes_everything_or_nothing` | yes | b1156873 |
| index-core-063 | fixed | ax-db `replication::tests::storing_many_chunks_scans_the_blob_folder_once` | no (helper written with the fix) | 7d5e179a |
| index-core-064 | fixed | ax-db `replication::tests::counts_reads_a_ledger_made_before_history_rows_existed` | yes (ColumnNotFound) | 3862c87c |
| index-core-065 | fixed | ax-db `tests/migration_v{17,18,19,20,23,45,46}.rs`. Proof: with the v19 migration SQL broken on purpose, `migration_v19` now fails; restored afterwards. | yes (broken-migration check) | 2e45037a |
| index-core-066 | fixed | ax-utils `node_id::tests::ids_are_pinned_across_builds`; ax-extraction `languages::common::node_id_tests::node_ids_come_from_the_pinned_hash`. `EXTRACTION_VERSION` 9 to 10. | yes | 8ec99413 |
| index-core-067 | fixed (refactor) | No behavior change; covered by the full ax-extraction and ax-core suites (index, sync, scoped re-index and doc-link tests) | n/a | 292a73b7 |
| index-core-068 | fixed | ax-git `tests/diff_paths.rs::option_like_refs_and_paths_are_never_git_options` | yes | b498ff8a |
| index-core-069 | fixed | ax-resolution `frameworks::nestjs::perf_shape_tests::{each_route_takes_the_prefix_of_its_own_controller, line_index_numbers_lines_from_one}` plus the full framework suites | no (performance refactor; tests lock behavior) | 89a5913c |
| index-core-070 | fixed | ax-sync `git_hooks::tests::binary_path_with_shell_metacharacters_is_quoted` | yes | 8ccaf6bf, c3df6934 |
| index-core-071 | fixed | ax-sync `git_hooks::tests::{remove_keeps_user_lines_that_only_mention_ax, remove_does_not_touch_a_hook_without_ax_lines, remove_strips_every_ax_line_and_keeps_the_rest}`; ax-cli `tests/uninit_confirm.rs` fixture now uses a managed line | yes | 8ccaf6bf, 391b38e7 |
| index-core-072 | fixed | ax-sync `watcher::tests::{nested_gitignore_and_info_exclude_are_respected, a_negated_nested_rule_overrides_the_root_rule}` | yes | 491ab79d |
| index-core-073 | fixed | ax-sync `watcher::tests::{watch_debounce_value_is_clamped, events_under_ax_dir_are_ignored}` (no env mutation; the .ax test now proves events flow) | n/a (test-quality finding) | 491ab79d |
| index-core-074 | fixed | ax-tia `tests/impact.rs::shared_callers_are_reported_once_and_depth_counts_from_the_nearest_change` (passed before and after; locks the multi-source BFS) | no | ae8d4012 |
| index-core-075 | fixed | ax-utils `memory::tests::{rss_is_read_in_process, starting_twice_runs_one_loop}` | no | d49631a6 |
| mcp-remote-052 | fixed (owner decision, both parts) | ax-db `tests/index_generation.rs` (7 tests: every write bumps, rollback does not, reads do not, two databases never share a fingerprint, hashes only for asked paths, an older database gains the counter, 16 hex digits that all move); ax-usage `reuse_cache::tests::{a_project_view_hits_until_any_indexed_file_changes, a_view_without_a_generation_row_is_an_error_not_a_hit}`; ax-mcp `server::reuse_integration::*` (all pass) | compile RED for ax-db (new module); the ax-mcp stale-hit race was seen once in `edit_then_sync_is_a_miss_with_the_new_code` during development and fixed by reading the view before the tool runs | 4fa1e0db, 831a612c |

## Notes per finding

- **043**: relative imports are normalized lexically; a path that climbs above the root resolves to nothing.
- **044**: kinds are filtered per reference kind; same file, then nearest directory; one survivor is `ExactMatch`, two to eight are `Fuzzy` (edge `Ambiguous`, confidence 1/n), more than eight stay unresolved. The duplicate name query is gone.
- **045**: a per-language scanner replaces each comment byte with a space and keeps newlines; strings, chars, template literals, Rust raw strings and nested Rust block comments are handled.
- **046**: hooks go to `git rev-parse --git-common-dir`/hooks (fallback: parse `.git` and `commondir`). With `core.hooksPath` set, `install_git_sync_hooks` returns `HookInstall::ManagedElsewhere` and `ax init` prints a warning.
- **048**: notify errors and `need_rescan` events mark the watcher degraded and request one full `sync`; a failed catch-up asks again. `wait_until_ready` (unused, always true) is removed.
- **049**: edited test files select their own tests and are listed; constants, enums, type aliases, variables, interfaces and components are dirty kinds; the walk also follows references, instantiations and inheritance.
- **052**: no RED test is possible for deleted code; the live path was fixed in pass 1.
- **056**: the watch-loop failure path is covered at the watcher level (`a_failed_batch_stays_pending_and_retries_after_debounce`); no new ax-core test makes `index_files` fail.
- **060**: pagination still re-scores after `OFFSET`, so pages can overlap; filtering now happens before `LIMIT`. The LIKE branch also gained the parentheses its `OR` needed.
- **063**: the running total is per process; two processes writing chunks at once can still both pass the cap check.
- **066**: every node id changes once on upgrade (one full re-index), documented in the indexing guide.
- **mcp-remote-052**: SQLite triggers on `files` (insert, update, delete) bump `index_state.generation` in the same transaction, so every write path is covered, including `clear_all`, removals and replication. The fingerprint mixes a random per-database epoch with the generation (SplitMix64), so a rebuilt database never repeats one. ax-mcp reads one row per call and loads hashes only for cited files. Existing working-context notes show `stale=true` once after the upgrade because the fingerprint format changed.

## Docs (same PR)

- `reference/cli.md`: hook location, quoting, UTF-8 safety, `core.hooksPath`; uninit removes only managed lines; test-impact selection and runner hints; repair backups (streamed checksum, five kept).
- `guides/indexing.md`: watcher ignore rules and degraded catch-up; node ids and the one-time re-index.
- `guides/affected-tests.md`: an edited test file is affected.
- `guides/okf.md`: page names on collisions, stale page removal, plain-text links to unexported symbols.
- `reference/mcp-server.md`: the reuse check costs one row plus cited-file hashes; `graph=` changes with any indexed file.

## Test runs (one fresh run after merging origin/main)

| Command | Result |
|---|---|
| `cargo test -p ax-resolution -p ax-sync -p ax-tia -p ax-utils -p ax-core -p ax-db -p ax-usage -p ax-memory -p ax-extraction -p ax-git` | 1235 passed, 0 failed (93 test targets) |
| `cargo test -p ax-mcp --no-fail-fast` | 367 passed, 0 failed (15 targets). An earlier run failed `neural_preflight::absent_and_disabled_preflights_match` once: the two preflights differed only in the "% of monthly budget consumed" line, which that test reads from the real home usage database while other sessions write to it. Not related to this branch. |
| `cargo test -p ax-cli --no-fail-fast` | 312 passed, 1 failed (`uninit_confirm::a_hook_that_cannot_be_cleaned_keeps_the_ax_directory`, its fixture used a non-managed line); fixed in 391b38e7 and rerun: 3 passed |
| `cargo clippy --workspace --all-targets -- -D warnings` | clean |
| `cargo fmt --all --check` | clean for every file this branch touches; `crates/ax-cli/src/main.rs` (from origin/main, not changed here) has a formatting diff |

Not run: `cargo test -p ax-web` (free disk was at the 20 GB guard). ax-web builds and passes clippy with these changes.

## Review rounds

| Round | Finding | State | Tests | RED seen |
|---|---|---|---|---|
| 1 | `crates/ax-sync/src/watcher.rs` `IgnoreMatcher::is_kept` panicked (`path is expected to be under the root` in `ignore`) for an event path outside the root once the root `.gitignore` or global excludes were non-empty, killing the event task | fixed: `relative()` returns `None` for a path outside the root (it also tries the canonical root, so a symlinked root still maps), the event loop drops such paths, and `is_kept` rejects absolute or `..` paths before matching | `watcher::tests::a_path_outside_the_root_is_dropped_without_a_panic`, `watcher::tests::relative_maps_a_differently_spelled_root_and_drops_outside_paths` | yes (panic in `ignore-0.4.34/src/gitignore.rs:243`) |
| 1 | `crates/ax-extraction/src/orchestrator.rs` doc line of `parse_with_plugins` sat on `prepare_task` | fixed: moved back above `parse_with_plugins` | n/a (doc only) | n/a |
| 1 | `crates/ax-tia/src/reachability.rs` `runner_hint_for` used `--exact <name>` for every fn in `tests/<name>.rs`, which runs zero tests for a test inside a `mod` | fixed: integration tests get `cargo test --test <target> <name>` (name filter, no `--exact`); `reference/cli.md` updated | `reachability::tests::rust_integration_test_in_a_mod_still_runs`, `reachability::tests::rust_integration_test_hint_names_the_target` | yes |
| 1 | `crates/ax-sync/src/git_hooks.rs` `is_binary_word` accepted any absolute or quoted path, so `/usr/local/bin/mytool sync --quiet` counted as an ax line | fixed: a path or quoted path counts only when its last component is an ax program (`ax`, `ax-*`, `ax_*`, optional `.exe`); `reference/cli.md` uninit text matches the code | `git_hooks::tests::a_line_from_another_program_with_the_same_arguments_is_not_ax` | yes |
| 1 | `crates/ax-cli/src/main.rs:1169` fmt diff (pre-existing on origin/main) | fixed: `cargo fmt` | `cargo fmt --all -- --check` clean | n/a |

Round 1 runs: `cargo test -p ax-sync -p ax-tia -p ax-extraction` all passed; `cargo test -p ax-cli hook` and `cargo test -p ax-cli uninit` passed; `cargo clippy -p ax-sync -p ax-tia -p ax-extraction --all-targets -- -D warnings` clean; `cargo fmt --all -- --check` clean.

| Round | Finding | State | Tests | RED seen |
|---|---|---|---|---|
| 2 | `crates/ax-sync/src/git_hooks.rs` `remove_git_sync_hooks` stripped the shared common-dir hooks when `ax uninit` ran in one worktree while another checkout of the repo was still initialized | fixed: `other_initialized_worktree` reads `git worktree list --porcelain`; when another worktree (main checkout included) has `.ax/`, the hooks stay and the new `HookRemoval::KeptShared(path)` is returned; `ax uninit` prints which checkout still uses ax. `reference/cli.md` uninit section documents it | `git_hooks::tests::{uninit_in_a_worktree_keeps_hooks_another_initialized_checkout_shares, uninit_in_the_main_checkout_keeps_hooks_an_initialized_worktree_shares, uninit_in_a_worktree_removes_shared_hooks_when_no_other_checkout_uses_ax}`; end-to-end with the debug `ax uninit --yes` in a linked worktree (hook kept, `.ax/` removed, message printed) | yes (2 of 3 failed with `Removed` before the fix) |
| 2 | `crates/ax-git/src/diff.rs` `--end-of-options` needs Git 2.30 (rev-parse) / 2.24 (diff) | fixed: dropped from the rev-parse and diff calls; `checked_ref` already refuses refs starting with '-'; the trailing `--` on diff stays | ax-git `tests/diff_paths.rs::option_like_refs_and_paths_are_never_git_options` and the full ax-git suite still pass | no (needs an old Git to reproduce) |
| 2 | `crates/ax-core/src/lib.rs` failed catch-up sync re-requested a full sync on the next 200 ms poll | fixed in `crates/ax-sync/src/watcher.rs`: a failed `rescan_done` sets a retry time; `take_rescan_request` hands out nothing before it. Wait = debounce window doubled per failure in a row, capped at 5 minutes; success resets it. `guides/indexing.md` documents it | `watcher::tests::a_failed_rescan_waits_with_backoff_before_asking_again`, `watcher::tests::lost_events_degrade_the_watcher_and_ask_for_one_rescan` | yes |
| 2 | `crates/ax-core/src/okf.rs` `remove_stale_pages` followed directory symlinks (could delete OKF pages outside `--out`, loop overflow) | fixed: `collect_md_files` uses `entry.file_type()` and skips symlinks (dirs and files) | `okf::tests::stale_page_cleanup_never_follows_a_symlinked_folder` (symlink outside plus a loop back to the output folder) | yes (foreign page was deleted) |
| 2 | `crates/ax-tia/src/reachability.rs` helpers in an edited test file were reported as tests even with `include_test_files` false | fixed: only `NodeKind::Test` goes to `direct_tests`, Function/Method only with `include_test_files`; all stay in `dirty_ids` | ax-tia `tests/impact.rs::without_test_files_an_edited_test_file_reports_only_its_tests` | yes (`setup` was listed) |
| 2 | `crates/ax-core/src/lib.rs` `dedup_policy` doc sat on `global_db_path` | fixed: moved back | n/a (doc only) | n/a |
| 2 | `crates/ax-db/src/queries.rs` duplicate doc summary on `count_doc_extensions` | fixed: old line removed | n/a (doc only) | n/a |

Round 2 runs: `cargo test -p ax-sync -p ax-git -p ax-tia -p ax-db` all passed; `cargo test -p ax-core` all passed (60 + 16 + 1 + 1); `cargo test -p ax-cli uninit` passed; `cargo clippy -p ax-sync -p ax-git -p ax-core -p ax-tia -p ax-db -p ax-cli --all-targets -- -D warnings` clean; `cargo fmt --all --check` clean.

| Round | Finding | State | Tests | RED seen |
|---|---|---|---|---|
| 3 | `crates/ax-sync/src/watcher.rs` `IgnoreMatcher::is_kept` let a nested `.gitignore` `!pattern` re-include a file under a folder a parent `.gitignore` excludes (root `generated/` plus `generated/.gitignore` `!keep.ts` kept `generated/keep.ts`), unlike Git and the full walker | fixed: `is_kept` first checks each ancestor folder from the root down with the new `is_ignored` (rules of the folders above it, deepest first, then global excludes) and drops the path when one is ignored; only then does the path's own deepest-first match decide. `guides/indexing.md` states that `!pattern` never brings back a file inside an ignored folder | `watcher::tests::a_nested_whitelist_does_not_reinclude_a_file_under_an_ignored_folder` (also a two-level `generated/deep/.gitignore` `!*.ts`), `watcher::tests::a_negated_nested_rule_overrides_the_root_rule` still passes | yes (`generated/keep.ts` was kept) |

Round 3 runs: `cargo test -p ax-sync` all passed (49); `cargo clippy -p ax-sync --all-targets -- -D warnings` clean; `cargo fmt -p ax-sync --check` clean.

| Round | Finding | State | Tests | RED seen |
|---|---|---|---|---|
| 4 | `crates/ax-core/src/okf.rs` `page_paths` ignored the second `taken.insert`, so a duplicate's hashed name could equal another symbol's plain name and two symbols shared one page | fixed: the stem is retried in a loop (plain, then `_<hash>`, then `_<hash>_<n>`) until `taken.insert` returns true. `guides/okf.md` mentions the counter | `okf::tests::page_paths_never_share_a_page_when_a_hashed_name_is_already_taken` | yes (2 unique pages for 3 symbols) |
| 4 | `crates/ax-sync/src/git_hooks.rs` `custom_hooks_path` treated any `core.hooksPath` as another tool's folder (also `.git/hooks`) and did not expand `~` | fixed: the value is read with `git config --path` (Git's own `~` expansion) and returns `ManagedElsewhere` only when its canonical path differs from the canonical default hooks folder. `reference/cli.md` init text documents both | `git_hooks::tests::core_hooks_path_set_to_the_default_folder_still_installs`, `git_hooks::tests::core_hooks_path_with_a_tilde_is_expanded_like_git_does`, `git_hooks::tests::hooks_managed_by_core_hooks_path_are_not_written` still passes | yes (both new tests failed: `ManagedElsewhere(.git/hooks)` and `<root>/~/ax-test-hooks`) |

Round 4 runs: `cargo test -p ax-core -p ax-sync` all passed (ax-core 61 + 16 + 1 + 1, ax-sync 51); `cargo clippy -p ax-core -p ax-sync --all-targets -- -D warnings` clean; `cargo fmt -p ax-core -p ax-sync --check` clean.
