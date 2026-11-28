# Second pass: platform crates

Branch `fix/review2-platform`, from `origin/main` at `6f21f473`. It covers the findings the first pass left open under the worklist key `platform`, the platform (ax-share) part of the owner decision "web-ui-014: GitHub share token", and the `FileLock::acquire_wait` follow-up from "Second-pass follow-ups".

Each finding was checked again against current `main` before it was fixed; all of them still held. RED means the new test was run and failed (or hung) before the fix.

## Findings

| Id | State | Tests | RED seen |
|---|---|---|---|
| platform-031 | fixed | `runners::tests::a_hanging_runner_is_stopped_at_the_timeout` (ax-ship) | yes (took the full 3 s and blocked the current-thread runtime) |
| platform-032 | fixed | `runners::tests::cargo_gets_several_filters_after_the_separator`, `configured_runner_fills_the_filter_placeholder`, `configured_runner_without_placeholder_gets_the_names_as_arguments` | yes |
| platform-033 | fixed | `tests::queue_trimming_never_splits_a_multibyte_character`, `tests::a_poisoned_lock_is_recovered` (ax-telemetry) | yes (panic at the byte slice; poisoned lock panicked) |
| platform-034 | fixed | `tests::an_opt_out_from_another_process_is_seen`, `tests::a_disabled_config_sends_nothing` | yes |
| platform-035 | fixed | `run::tests::steps_start_with_the_default_sigint_action` (ratatouille) | yes (the child ignored SIGINT and exited 0) |
| platform-036 | fixed | `chat::chunk_tests::chunks_smaller_than_a_character_never_split_it`, `chat::chunk_tests::a_zero_chunk_size_still_ends` | yes (panic; the zero-size test hung) |
| platform-037 | fixed | `config::tests::the_project_scan_is_reused_within_its_ttl` | yes |
| platform-038 | fixed | `cursor_auth::tests::missing_vscdb_keys_are_left_out_not_blank`, `an_empty_access_token_counts_as_missing`, `restoring_a_profile_never_blanks_a_live_value` | yes |
| platform-039 | fixed | `cursor_auth::tests::a_failed_key_write_leaves_every_key_unchanged` | yes (the first key stayed written) |
| platform-040 | fixed | the cursor_auth tests above (write_vscdb_keys against a temp SQLite file), `pages::logging::trace_tests::*`, `api::sse::tests::*`; the profiles tests asked for (empty id, `../x`, no delete outside the base) already exist in `profiles.rs` | yes for the new parser tests (`only_one_leading_space_is_removed` found a real bug: `trim_start` dropped every leading space) |
| platform-041 | fixed | `server::tests::ready_as_soon_as_the_probe_answers`, `server::tests::a_server_that_never_answers_times_out` | yes |
| platform-042 | fixed | `pages::logging::trace_tests::a_multibyte_first_token_does_not_panic`, `an_iso_timestamp_shows_the_clock_time` | yes |
| platform-043 | fixed | `pages::unresolved::tests::enrich_button_never_blocks_the_ui_thread` | yes (the handler waited 800 ms and fetched twice) |
| platform-044 | fixed | `server::tests::a_server_that_failed_to_start_is_an_error` | yes |
| platform-045 | fixed | `tests::g6b_graph_slice_never_exceeds_the_limit` (ax-global-db) | yes (5 nodes for limit 3) |
| platform-046 | fixed | `policy_level_tests::delete_waits_for_a_concurrent_writer_instead_of_failing` | yes ("database is locked" at once) |
| platform-047 | fixed | `providers::tests::git_never_prompts_for_credentials`, `a_hanging_command_is_killed_at_the_timeout`, `a_finished_command_returns_its_output`, `http_requests_give_up_at_the_total_timeout` | yes (except `a_finished_command_returns_its_output`, a guard for the new helper) |
| platform-048 | fixed | `sync::run_dir_tests::concurrent_runs_get_their_own_scratch_directories`; `push_refuses_a_subpath_that_would_delete_outside_the_clone` now runs in a temp work root instead of `~/.ax/share/cache` | yes |
| platform-049 | fixed | `bump::tests::a_body_that_only_mentions_a_breaking_change_is_not_major`, `bump::tests::breaking_footer_forms` | yes |
| web-ui-014 (ax-share part) | fixed | `config::tests::a_saved_token_goes_to_the_credential_store_only`, `tokens_are_kept_per_project_and_repo`, `a_token_in_ax_json_moves_to_the_credential_store_on_load`, `a_token_in_the_old_token_file_is_copied_to_the_credential_store`, `without_a_credential_store_tokens_are_read_but_never_written_in_plain_text`, `clear_token_removes_it_everywhere` | yes (all but `clear_token_removes_it_everywhere`, which the old file store already passed) |
| follow-up: `FileLock::acquire_wait` sleeps the thread in async code | fixed | `file_lock::tests::acquire_wait_async_lets_other_tasks_release_the_lock`, `acquire_wait_async_times_out_while_held` | yes (timed out after 3 s on a current-thread runtime) |

### What changed

- **platform-031/032 (ax-ship).** `run_impacted_tests` is async and runs each runner with `tokio::process`, in its own process group, under a new `quality_gate.tests.timeout_secs` (default 1800, `0` = no limit). On timeout the whole group gets SIGKILL and the step fails. Cargo gets `cargo test -- --exact a b`. The configured runner accepts a `{filter}` placeholder (names joined with `|`); without it the names are appended as arguments, after `-- --exact` for a cargo runner. Documented in `guides/command-center.md`.
- **platform-033/034 (ax-telemetry).** The queue is trimmed to whole lines with `ax_utils::suffix_bytes`. `telemetry()` clears a poisoned mutex, so every caller (also in ax-cli and ax-mcp) keeps working after a panic. The config cache is keyed on the file's mtime and length, and `send_batch` drops a claimed batch when the config, `DO_NOT_TRACK` or `AX_TELEMETRY` says off. Documented in `reference/cli.md` (Telemetry).
- **platform-035/049 (ratatouille).** The child gets SIGINT back to SIG_DFL in `pre_exec`. Only `BREAKING CHANGE:` / `BREAKING-CHANGE:` footer lines and the `!` subject marker count as breaking.
- **platform-036..040 (ax-agent).** `chunk_text` clamps the size to 1 and steps over a whole char. The switcher's home scan is cached for 60 s per root and depth (ax-web already calls it through `spawn_blocking`). Missing or empty vscdb keys are left out; key writes run in one IMMEDIATE transaction with a 10 s busy timeout and skip empty values; auth.json is written only after the commit.
- **platform-041..044 (ax-desktop-client).** `EmbeddedServer::start` returns a failure channel; startup waits (up to 30 s) until the server answers `/api/usage/mcp-trace/path` with this project's root, and fails if the server thread reports a bind or serve error. Bootstrap fetches run through `spawn_fetch` and are applied in `update()`. The trace time uses `str::get`. The enrich button fetches the LSP status once, in the background. The SSE parser removes only one space after `data:`.
- **platform-045/046 (ax-global-db).** `graph_slice` uses one `INSERT ... SELECT` per project in one transaction and stops at `limit`. `delete_policy_item_from` opens `BEGIN IMMEDIATE`.
- **platform-047/048 (ax-share).** git runs through `git_command()` (`GIT_TERMINAL_PROMPT=0`, `GCM_INTERACTIVE=never`, null stdin) and `run_timed` (5 minutes per command). One shared reqwest client with 10 s connect and 60 s total timeouts replaces `Client::new()`; the GitLab client gets the same timeouts. Each sync gets its own `~/.ax/share/cache/run-XXXXXX` directory (a `TempDir`), also for the git push clone. Documented in `guides/policy-sharing.md`.
- **web-ui-014 (ax-share).** Implemented as the owner decided: the token lives in the OS credential store (`keyring`, service `io.wenneker.ax.share`, account = blake3 of project root + repo URL). A token in `ax.json` is moved into the store on load and removed from `ax.json` with an atomic write that keeps the other keys. A token in the older `~/.ax/auth/git-share.json` is copied into the store; that file is never written again except to remove an entry on clear. Without a credential store the older tokens are still read, a warning is logged once, and saving a new token fails instead of writing plain text. The API config now also carries `github.tokenSet` (next to the existing `hasToken`, which the current UI reads). The API route and the write-only UI field belong to the web-server and web-ui PRs. Documented in `guides/policy-sharing.md`.
- **FileLock follow-up (ax-utils, ax-core).** New `FileLock::acquire_async` / `acquire_wait_async` wait with `tokio::time::sleep`. The three async callers in `ax-core` (`index_all`, `sync`, `index_files_locked`) use them. The blocking `acquire_wait` stays for sync callers (`ax unlock` tests).

## Checks run

- `cargo test -p ax-utils -p ax-telemetry -p ratatouille -p ax-agent -p ax-global-db -p ax-share -p ax-ship -p ax-desktop-client -p ax-remote -p ax-core`: all pass.
- The timing-sensitive tests (`acquire_wait_async_*`, `delete_waits_*`, the ax-telemetry suite) passed 5 runs in a row.
- `cargo clippy -p <each crate above> --all-targets -- -D warnings`: clean (only the existing manifest warnings about unused dependencies).
- `cargo fmt --all -- --check`: clean.
- `cargo check -p ax-cli -p ax-web -p ax-mcp` (callers of the changed APIs): clean.

## Review rounds

| Round | Finding | State | Tests | RED seen |
|---|---|---|---|---|
| 1 | ax-share `sync.rs:145` blocking credential-store calls on async threads | fixed: `run_sync` loads the config through `spawn_blocking(load_share_config_for_sync)`; the ax-web GET and PUT `/api/policy/share/config` handlers run the load and save through a `blocking` helper (`spawn_blocking`). Keychain prompt behavior documented in `guides/policy-sharing.md`. No vault cache: the read path no longer writes, and a cache would hide a token changed by another ax process. | covered by the existing ax-share and ax-web suites | no (a Keychain prompt or a stalled D-Bus cannot be produced in a unit test) |
| 1 | ax-share `config.rs:359` migration on the read path | fixed: `load_share_config_in` is read-only (never `vault.set`, never rewrites `ax.json`). The move of an older token is `migrate_share_token_in`, called only on sync (`load_share_config_for_sync`) and on save. | `reading_the_config_writes_nothing`; `a_token_in_ax_json_moves_to_the_credential_store_on_sync` (renamed from `..._on_load`); `a_token_in_the_old_token_file_is_copied_to_the_credential_store` (now through the migration) | yes |
| 1 | ax-share `config.rs:495` token lost on save without a store | fixed: a save with an empty token first tries to move an `ax.json` token into the store; when the store is unavailable, the token is kept in `ax.json` if `repoUrl` is unchanged (it is not carried to another repository). Clearing still removes it from `ax.json` even without a store, and then reports the store error. | `saving_other_settings_without_a_store_keeps_the_older_token`; `saving_other_settings_moves_the_older_token_to_the_store` | yes |
| 1 | ax-ship `runners.rs:71` runner group survives a cancel | fixed: a `RunnerGroup` drop guard sends SIGKILL to the runner's process group when `run_family` is dropped before the runner finished (timeout or cancel); it is disarmed after the runner was reaped. `ax ship --evaluate/--ci` drops the evaluate on Ctrl+C (`tokio::select!` with `ctrl_c`), so the guard runs before ax exits. Documented in `guides/command-center.md`. | `a_cancelled_evaluate_stops_the_runners_children`; `a_hanging_runner_is_stopped_at_the_timeout` | yes |
| 1 | ax-share `providers/mod.rs:67` timeout leaves git helpers running | fixed: `run_timed` starts the command in its own process group (unix) and sends SIGKILL to the group at the timeout, so helpers that hold the pipes stop and the reader threads end. Documented in `guides/policy-sharing.md` (helpers stopped too; use `ssh-agent` because `ssh` cannot prompt from a background group). | `a_timeout_stops_the_helpers_that_hold_the_output_pipes` | yes |

Checks for round 1: `cargo test -p ax-share -p ax-ship -p ax-web` all pass; `cargo test -p ax-cli ship` pass; `cargo clippy -p ax-share -p ax-ship -p ax-web -p ax-cli --all-targets -- -D warnings` clean; `cargo fmt --check` on those crates clean.
