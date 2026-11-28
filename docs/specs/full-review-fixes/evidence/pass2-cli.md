# Evidence: second pass, fix/review2b-cli (ax-cli)

Base: `origin/main` at `60c079dc`, with `origin/main` merged in at `218b9327`. Scope: `crates/ax-cli`, plus the replication pairing flow in `crates/ax-web` (`replication_setup.rs`, new `server_node_credential.rs`) and three node-credential queries in `crates/ax-global-db/src/access.rs` (owner decision cli-024).

RED means a test failed on the code before the fix. Where a test calls a helper that the fix introduced, the helper was first extracted with the old behavior, the test was run and failed, and then the fix was made.

## Owner decision: cli-024, replication node identity

| Item | State | RED seen | Test(s) | Commit |
|---|---|---|---|---|
| cli-024 | Fixed | yes | `server_http::tests::shared_key_only_enrolls_and_cannot_claim_a_paired_node`, `::bootstrap_requests_register_a_replica_grant_only_once` (rewritten for pairing), `::three_nodes_exchange_complete_graph_source_memory_logs_and_conversations_over_http` (now pairs each replica and checks that an unpaired replica is told to pair), `server_push::tests::only_a_paired_node_signs_a_heartbeat`; `ax-web server_node_credential::tests::pairing_stores_the_issued_credential_and_presents_it_next_time`, `::only_primary_issued_credentials_are_valid`, `::each_primary_and_node_has_its_own_file` | 377f9b77 |

How it works now:

- `POST /v1/enrollment` takes the project's shared key plus `x-ax-node-id`. A first pairing registers the node for every project that key opens and answers with `node_credential`, issued by the existing `issue_node_credential`. A node id that already holds a live credential can enroll again only when it also sends that credential (`x-ax-node-credential`); otherwise 409. A revoked node, or a revoked project grant, stays blocked (403).
- Snapshot, exchange and chunk routes accept only a node credential. The shared key gets 401 there, and the primary logs that the replica must pair again.
- The replica keeps the credential in `~/.ax/server/node-credentials/<hash of primary URL and node id>.token`, written with `atomic_write_private` (mode 0600). `ax server enroll --config <file>` pairs a CLI replica; the Command Center pairing flow (`replication_setup::enroll`) uses the same `server_node_credential::enroll`, and removing the local configuration removes the credential file.
- A replica without a credential, or one the primary no longer accepts, fails with "This node has no replication credential … Pair this node again: run `ax server enroll` … or reconnect it …". There is no transition window.
- UDP heartbeats and change hints are signed with a key derived from the node credential (`node_push_key`: the primary computes it from the stored verifier). The primary only records the sender socket of a trusted node with a live credential; UDP no longer registers or trusts nodes.
- Revoking a node revokes its credential (unchanged `revoke_node`). The shared key still pairs new node ids; the docs say to give the project a new pairing key when a node's operator should lose access.
- Documented on `site/src/content/docs/guides/standalone-ax.md` (new section "Pair a replica again", troubleshooting for 401/403/409) and `reference/cli.md` (`ax server enroll`).

## Worklist findings

| Finding | State | RED seen | Test(s) | Commit |
|---|---|---|---|---|
| cli-031 | Fixed (clear early error; paging not done) | yes | `server_snapshot::tests::oversized_knowledge_is_named_before_any_dataset_work` | ebf5f2de |
| cli-032 | Fixed | yes | `ui::terminal::tests::disabled_colors_write_no_escape_sequences`, `::a_redirected_stream_gets_no_colors` (the second was written with the fix: `decide` did not exist), `commands::init::tests::stack_menu_text_is_stable` (expectation corrected, see notes) | 3ffc1878, e0e1bc8a, b1bef675 |
| cli-033 | Fixed | yes | `version_check::tests::a_failed_check_is_not_retried_by_every_command`, `::the_passive_check_has_one_overall_deadline` | 84dc39f0, e0e1bc8a |
| cli-034 | Fixed | yes | `tests/test_isolation.rs::every_test_that_starts_ax_uses_a_temporary_home` (guard over all integration test files); memory_parity, cli_parity_turn, cli_parity_gaps and spec_approve now run with a temporary home | cb33c7ff, 10fe7bb7 |
| cli-035 | Fixed | yes | `commands::costs::tests::the_summary_title_has_no_dangling_to`, `::an_unknown_period_is_refused_not_replaced` (covers `ax savings`, which uses the same `parse_period`); `--strategy` in `ax budget simulate` refuses unknown values the same way | 7e2a00e3 |
| cli-036 | Not a defect | n/a | `commands::costs::tests::run_imports_a_cursor_transcript_before_the_report` | n/a |
| cli-037 | Fixed | yes | `commands::durable_cmd::tests::the_typed_subcommand_wins_over_an_action_in_stdin`, `::a_stdin_payload_that_is_not_an_object_is_refused`, `commands::session_cmd::action_tests::get_never_turns_into_clear_from_stdin`, `::a_stdin_payload_that_is_not_an_object_is_refused` | 5f0c11fc |
| cli-038 | Fixed | yes | `commands::export::tests::cypher_keeps_both_directions_of_a_mutual_call`, `::plantuml_ids_of_different_nodes_never_collide`; `god_cutoff` removed (dead code, covered by clippy) | 24995198 |
| cli-039 | Fixed | yes | `tests/init_all.rs::init_all_fails_when_a_project_cannot_be_refreshed`, `::init_reports_a_seed_step_it_could_not_do` | dea45191 |
| cli-040 | Fixed | yes | `tests/policy_cli.rs::a_blocked_guard_fails_with_and_without_json` | 79cfa4db |
| cli-041 | Fixed | yes | `commands::pricing::tests::truncation_keeps_the_column_width_and_whole_characters` (panicked before), `commands::savings::short_id_tests::short_session_ids_never_split_a_character` | bca07700 |
| cli-042 | Fixed | yes | `commands::query::tests::kind_filters_the_search`, `option_value_tests::options_that_were_ignored_are_refused` | 5c19736a |

## Notes

- cli-031: the snapshot is still one document with an 8 MiB limit. The fix proposed either paging or a clear, actionable error; this pass does the second. The limits are now checked right after the records are read, before the legacy log migration and the dataset export and pin, and the error lists memories, rules and skills with their sizes and names the largest kind to reduce. The record-count errors name their counts. Paging changes the replication protocol and is left for a separate change.
- cli-032: all styling goes through one `Tint` trait in `ui/terminal.rs`; it writes escapes only when colors are on. Colors are decided per stream (stdout and stderr each only when that stream is a terminal, `NO_COLOR` and `FORCE_COLOR=0` turn them off, `AX_FORCE_COLOR`/`CLICOLOR_FORCE`/`FORCE_COLOR=1` force them). `Tint` strings may go to either stream, so they are colored only when both are terminals. clap uses `ColorChoice::Auto` (per stream) unless forced or disabled. owo-colors is no longer a dependency of ax-cli. The stack menu test had captured unaligned text: the width counted escape codes, so ids were never padded. Ids are now padded before styling and the test expects aligned columns.
- cli-033: one 3-second deadline around the whole passive check; a failure or timeout is written to `~/.ax/update-check.json` (`failed_at`) and passive checks skip the network for an hour. `ax upgrade --check` and forced checks still go to the network. The passive path already skipped `gh auth token`.
- cli-036: already fixed before this pass. The test now takes `crate::test_env::scoped_env`, which holds one process-wide lock for the whole test and restores the variables in `Drop`, also on a panic. No other test in ax-cli calls `set_var`/`remove_var` outside that helper (the two remaining calls in `main.rs` are production code for `--allow-anonymous-lan`).
- cli-039: the five "Seeded N file(s)" blocks share `print_files`, each seed step goes through `seed_step`, which prints "<step> skipped: <reason>", the progress bar is closed before an index error is returned, and `ax init --all` returns an error (exit 1) when any project failed. `ax upgrade` already treats a failing `init --all` as a warning. A full split of `run_inner` into separate step functions was not done; the behavior the finding describes is fixed.
- cli-040: commands that must fail after printing their result call `commands::exit_with_status`; `main` applies it after telemetry and usage records are flushed. `ax policy sync` uses it too instead of a `process::exit` in the middle of the command.
- cli-042: `--kind` is parsed as a `NodeKind` and passed to `SearchOptions.kinds`; an unknown kind is an error. `ax files --format` and `ax index --verbose` are removed. The `policy.rs` part of the finding no longer applied (`run_storage_set` has no `migrate` parameter).

## Checks run

- `cargo test -p ax-cli` (unit tests: 282 passed; every integration test binary passed), `cargo test -p ax-global-db` (41 passed), `cargo test -p ax-web` (375 passed over 45 test binaries and doctests).
- `cargo clippy -p ax-global-db -p ax-web -p ax-cli --all-targets -- -D warnings`: clean. `cargo clippy -p ax-cli --no-default-features --all-targets -- -D warnings` (headless build): clean.
- `cargo fmt --check -p ax-cli -p ax-web -p ax-global-db`: clean.
- Builds used `CARGO_TARGET_DIR=/Users/gary/io/ax-wt/target-pass2`; after the disk dropped below the guard, the target directory was removed once and the rest was built with `CARGO_INCREMENTAL=0` and no debug info.

## Review rounds

| Round | File | Finding | State | Test | RED seen |
|---|---|---|---|---|---|
| 1 | `crates/ax-web/src/server_node_credential.rs` | A damaged stored credential blocked `ax server enroll`, the remedy its own error names | fixed: `enroll_in` logs the load error, removes the file and pairs as a new node; if the file cannot be removed the error names it | `server_node_credential::tests::pairing_again_replaces_a_corrupt_stored_credential` | yes |
| 1 | `crates/ax-cli/src/server_http.rs`, `crates/ax-global-db/src/access.rs` | First-pairing race: check, then issue, so two pairings under one node id both got a credential | fixed: new `issue_first_node_credential` inserts with `WHERE NOT EXISTS (live credential)` as the first statement of its write transaction; `enroll_node` answers 409 when it returns `None`. `node_push_key_for_project` became `node_push_keys_for_project` (every live verifier, ordered by `created_at`, `rowid`); `accept_registration` accepts a heartbeat signed with any of them | `access::tests::concurrent_first_pairings_issue_one_credential` (20 rounds of 6 concurrent pairings; the check-then-issue version issued 6 credentials in round 0) | yes |
| 1 | `crates/ax-cli/src/commands/mod.rs` | `EXIT_STATUS` sat between `resolve_project_root` and its doc comment | fixed: the doc comment is back on `resolve_project_root`; `EXIT_STATUS` has its own | none (documentation) | n/a |
| 1 | `crates/ax-cli/src/server_push.rs` | `primary`'s doc comment merged into `accept_registration`'s | fixed: each function has its own doc comment again | none (documentation) | n/a |
| 1 | `crates/ax-cli/tests/common/mod.rs` | `isolated_home()` set the environment lazily while other test threads ran | fixed: a platform constructor (`__mod_init_func` / `.init_array` / `.CRT$XCU`, no new dependency) creates the home and sets the variables before `main`, while the process has one thread; `isolated_home()` returns it | `memory_parity::the_home_is_isolated_before_any_test_runs` (reads the environment without calling `isolated_home()` first) | yes |

Round 1 checks: `cargo test -p ax-global-db` (42 passed), `cargo test -p ax-web --lib` (197 passed), `cargo test -p ax-cli --bins server_` (51 passed), the ax-cli integration binaries that use `common` (`memory_parity` 8, `cli_parity_gaps` 3, `cli_parity_turn` 1, `init_all` 2) and `test_isolation` (1): all passed. The race test passed five reruns. `cargo clippy -p ax-global-db -p ax-web -p ax-cli --all-targets -- -D warnings` and `cargo fmt --check` on the three crates: clean. The troubleshooting list in `site/src/content/docs/guides/standalone-ax.md` now covers a damaged credential file. The target directory was removed once under the disk guard (17 GB free) and rebuilt.
