# Evidence: second pass, fix/review2-mcp-remote (MCP, remote MCP and ax-admin)

Base: `origin/main` at `f4d97c14`. Scope: `crates/ax-remote`, `crates/ax-remote-client`, `crates/ax-mcp` (remote server, preflight, tests), plus `crates/ax-ship/src/git_root.rs` (map type follows ship config) and the site pages for the changed behavior.

RED means a test failed on the code before the fix. Where a seam had to be added first (a base URL or a field the test needs), the seam kept the old behavior, so the RED is a real failure, not a compile error.

## Owner decisions

| Item | State | Notes |
|---|---|---|
| mcp-remote-052 (index fingerprint) | Moved to pass2-index-core | Done in the index-core pass; its PR may not be merged yet. Not touched here. |
| neural-002 (remove `beatsBaseline` / `regressionsClear` from the ax-mcp schema) | Not a defect here | Already gone from ax-mcp on the base: the only occurrences are in `crates/ax-neural/src/dispatch.rs`, which refuses the claims. No ax-mcp schema change needed. |

## Worklist findings

| Finding | State | RED seen | Test(s) | Commit |
|---|---|---|---|---|
| mcp-remote-050 | Fixed (pure refactor) | n/a: no behavior change | unchanged ax-mcp suites: lib (280), remote_mcp (18), remote_admin (16), remote_limits (4), preflight_standard_contract, ice_preflight, neural_preflight, context_budget_contract, project_context_isolation | 5de20e2f, c57c5dda, a954bcdf |
| mcp-remote-052 | Moved to pass2-index-core | n/a | n/a | n/a |
| mcp-remote-055 | Fixed | no: a timing flake has no reliable RED | `remote_admin::e7_logs_are_newest_first_paged_bounded_scoped_and_without_bodies`, `remote_admin::an_index_run_finishes_after_its_request_timed_out` | bc7724d7 |
| mcp-remote-056 | Fixed | yes | `project_context_isolation::the_tests_write_usage_records_to_a_temporary_database` | bc7724d7 |
| mcp-remote-057 | Fixed | yes | `client::tests::a_provider_error_without_iss_completes_the_sign_in_with_the_denial` | e00ce85c |
| mcp-remote-058 | Fixed | yes | `client::tests::finished_attempts_do_not_count_against_the_pending_limit`, `client::tests::a_finished_attempt_is_dropped_after_its_short_retention` | e00ce85c |
| mcp-remote-059 | Fixed | yes | `credentials::store_tests::save_checks_the_metadata_before_it_writes_the_secret`, `::logout_removes_a_secret_whose_metadata_entry_is_missing`, `::logout_removes_the_secret_and_the_metadata_entry` | e00ce85c |
| mcp-remote-060 | Fixed | yes | `client::proxy_tests::a_valid_token_is_looked_up_once_for_many_requests`, `::a_token_about_to_expire_is_looked_up_again` | e00ce85c |
| mcp-remote-061 | Fixed | yes | `client::proxy_tests::an_event_stream_reply_is_read_as_its_json_message`, `::the_access_check_accepts_an_event_stream_reply`, `::an_unreadable_mcp_reply_is_not_reported_as_an_oauth_error` | e00ce85c |
| mcp-remote-062 | Fixed | yes (unix part) | `credentials::store_tests::a_failed_metadata_replace_leaves_no_temporary_file`; `credentials::tests::connection_metadata_round_trips_privately_and_rejects_a_damaged_file` (mode 0600) | e00ce85c |
| mcp-remote-063 | Fixed | yes | `azure_devops::tests::create_draft_pr_returns_the_web_page_not_the_rest_url`, `::create_draft_pr_falls_back_to_a_built_web_url`, `::create_draft_pr_error_names_the_reason_from_the_body`, `::a_stalled_server_times_out_instead_of_hanging` | abbbc8f6 |
| mcp-remote-064 | Fixed | yes | `azure_devops::tests::request_reviewers_puts_each_reviewer_on_its_own_route`, `::request_reviewers_reports_a_rejected_reviewer` | abbbc8f6 |
| mcp-remote-065 | Fixed | yes | `config::tests::default_remote_config_uses_the_same_provider_as_serde`, `config::tests::an_empty_ship_toml_equals_the_default_ship_config` (guard; it passed before too) | abbbc8f6 |
| mcp-remote-066 | Fixed | yes | `github::tests::request_reviewers_reports_a_rejected_request`, `::request_reviewers_accepts_a_success_reply` | abbbc8f6 |
| mcp-remote-067 | Fixed | yes | `github::tests::list_comments_pages_through_conversation_and_review_comments`, `::list_comments_reports_an_http_error`, `azure_devops::tests::list_comments_reports_an_http_error_instead_of_no_comments`, `::list_comments_skips_system_and_deleted_comments` | abbbc8f6 |
| mcp-remote-068 | Fixed | n/a: API cleanup | compile of ax-ship, ax-web, ax-admin, ax-mcp; ax-remote tests | abbbc8f6 |
| mcp-remote-069 | Fixed | yes | `ship_config::tests::saving_writes_map_entries_in_a_stable_sorted_order`, `::saving_keeps_the_comments_of_the_seeded_template`, `::saving_removes_keys_the_config_no_longer_has`, `::saving_keeps_sections_that_other_parts_of_ax_read`, `::the_list_of_ship_config_sections_matches_the_struct` | 1ed97e7b |

## Notes per finding

- **050.** `remote/server.rs` `post()` went from 520 to 292 lines: transport checks, request parsing, `initialize`, session lookup, `tools/call` argument validation, the `tools/list` rewrite and handle registration are separate functions (error replies are boxed, as `authorize` already did). `tools.rs` `preflight()` went from 630 to about 370 lines: optional policy blocks, index block, memory blocks, turn history, session/cache context, source evidence (ICE) and policy provenance are block builders. The policy rows read for link expansion are reused for provenance, so `policy_rows()` runs at most once per preflight. The tool schemas moved to `src/tool_schemas.rs` (one module, not one per tool: the handlers are still in `tools.rs`, and a per-tool split would be a much larger move with no gain for these findings). The chat-id const from pass 1 stays.
- **055.** The two fixed polling loops (100 x 50 ms and 200 x 50 ms) and the 20 s lock timeout now use one shared `WAIT_DEADLINE` (120 s) measured with `Instant`; each wait still ends as soon as its condition holds. remote_admin ran in 4.4 s.
- **056.** `common::isolate_process()` (temporary `AX_HOME_DIR` and `AX_USAGE_DB`, `AX_MCP_TOOLS` removed) is now called first in every test of all seven ax-mcp test binaries that call tools: project_context_isolation, context_budget_contract, guard_paths, index_force, neural_preflight, new_tools_smoke, remote_limits (remote_mcp, remote_admin and ice_preflight already did). The new test checks that `AX_USAGE_DB` is under the temp dir and `AX_MCP_TOOLS` is unset; RED with the variable unset.
- **057.** A reply with valid state and `error` completes the attempt with the denial even without `iss`. A wrong `iss` is still refused, and a reply with a code still needs `iss` when the provider advertises it.
- **058.** Attempts record when they finished. Only pending ones count against the limit of 16; finished ones are dropped after 120 s (`FINISHED_RETENTION`), pending ones after 900 s as before.
- **059.** `logout` removes the keychain entry even without a metadata row (it then has no provider to revoke at) and runs the lookup, token read and removal in `spawn_blocking`. `save` reads and merges the metadata list before it writes the secret. Tests use an in-memory keyring builder and a temporary `AX_HOME_DIR`, serialized by a mutex. A logout of an address with nothing stored now succeeds (documented).
- **060.** The proxy keeps the access token with its expiry and asks the store again only within the 30 s margin or after a 401; `TokenSource` now returns the token with its expiry.
- **061.** The `Accept` header stays (the ax server requires both types). Replies with `text/event-stream` are parsed from their `data:` lines (the first JSON-RPC response, else the last JSON event). `bounded_json_limit` takes the service name, so MCP replies say "Remote MCP", not "OAuth".
- **062.** The Windows remove-before-rename is gone (`rename` replaces on Windows too), a failed rename removes the temp file, and the temp file is created `0600` with `create_new` at open time. The Windows path itself was not run here (macOS); CI covers it.
- **063.** 30 s request timeout (10 s connect), the PR link is `_links.web.href`, else `repository.webUrl/pullrequest/{id}`, else a built `https://dev.azure.com/{org}/{project}/_git/{repo}/pullrequest/{id}`; errors include up to 300 characters of the server's reason.
- **064.** `PUT .../pullrequests/{id}/reviewers/{reviewerId}?api-version=7.1` with `{"vote":0}` (the reviewer id is a percent-encoded path segment), status checked.
- **066.** `request_reviewers` uses octocrab `post`, which maps 4xx/5xx to errors; GitHub errors now show status and message (octocrab's `Display` only says "GitHub").
- **067.** GitHub reads the issue comments and the pull review comments, 100 per page, up to 50 pages, and maps `path` and `line` (`original_line` as fallback). Azure returns `Err` for non-2xx and skips `system` and deleted comments.
- **068.** The methods were finished (064, 066, 067) instead of removed; the never-implemented `suggest_reviewers` default was removed. `UiSection` and `AutoCommitSection` are re-exported, and `ship_config_path` is now a re-export of `config_path`.
- **069.** `save_ship_config` edits the existing file with `toml_edit`: comments, key order and decor stay, unchanged values are not rewritten, keys the config no longer has are removed, new keys are added. Top-level tables `ShipConfig` does not own (for example `[retention]`, read by ax-usage) are never removed; before this change every save dropped them. `reviewers` and `ship.target_branches` are `BTreeMap`s (`ax-ship` `diff_all_repos` / `resolve_repo_base_branch` follow). The write stays atomic (`ax_utils::atomic_write`, already in place).

## Documentation

- `site/src/content/docs/getting-started/configuration.md`: saving keeps comments and other sections, sorted map entries, atomic write; draft PR link is the web page; 30 s Azure timeout and error reason.
- `site/src/content/docs/guides/remote-mcp.md`: denial without `iss`, pending-sign-in limit and retention, logout without metadata, token reuse in the bridge, event-stream replies.

## Checks run

- `cargo test -p ax-remote` 29 passed; `-p ax-remote-client` 35 passed; `-p ax-ship` 21 passed; `-p ax-admin` 10 passed; `-p ax-mcp` all binaries passed (lib 280, plus 15 integration binaries), run with `AX_USAGE_DB` and `AX_MCP_TOOLS` unset; `-p ax-web --test ship_guard --test sonar_proxy_guard` passed.
- `cargo clippy -p ax-remote -p ax-remote-client -p ax-ship -p ax-mcp -p ax-admin -p ax-web --all-targets -- -D warnings`: clean.
- `cargo fmt -p ax-remote -p ax-remote-client -p ax-mcp -p ax-ship --check`: clean. `cargo fmt --all --check` reports one difference in `crates/ax-cli/src/main.rs` that is already on the base and outside this area.
- Not run: `cargo test -p ax-cli` (no ax-cli source changed; the public APIs it calls are unchanged), Windows.

## Review rounds

| Round | File | Finding | State | Test | RED seen |
|---|---|---|---|---|---|
| 1 | `crates/ax-remote/src/github.rs` | An outdated inline comment (`"line": null`) lost its `original_line` | fixed: skip a null `line` before falling back | `github::tests::list_comments_pages_through_conversation_and_review_comments` (new case `"line":null,"original_line":12`) | yes (`left: None, right: Some(12)`) |
| 1 | `crates/ax-remote-client/src/credentials.rs` | A failed metadata write after `write_tokens` left an unlisted secret behind | fixed: `save` deletes the new secret again (best effort) when the address had no entry; a listed address keeps its secret; `remote-mcp.md` reworded | `credentials::store_tests::save_removes_the_new_secret_again_when_the_metadata_write_fails` (unix, read-only metadata directory) | yes |
| 1 | `site/src/content/docs/getting-started/configuration.md` | Docs claimed `[reviewers]` / `[ship.target_branches]` are always sorted | fixed (docs): sorted only when ax creates the file; later saves keep the existing order and append new entries | `ship_config::tests::saving_an_existing_file_keeps_its_entry_order_and_appends_new_entries` (pins the documented behavior) | n/a (docs; test passes on the current code) |
| 2 | `crates/ax-remote-client/src/client.rs` | `event_stream_message` fell back to the last JSON event, so a stream holding only a notification or a server-to-client request was passed to the IDE as the reply and the request hung | fixed: only a response (`result` or `error`) whose `id` matches the request is taken; otherwise `None`, and `forward` returns a JSON-RPC error for the request id; `remote-mcp.md` updated | `client::proxy_tests::an_event_stream_without_a_response_becomes_a_json_rpc_error`, `client::proxy_tests::an_event_stream_response_for_another_request_is_not_taken_as_the_reply` | yes (proxy test: reply had `id: "s1"` from the `sampling/createMessage` request instead of an error for id 2) |
| 3 | `crates/ax-remote-client/src/client.rs` | `mcp_reply` read the whole event stream before looking for the response, so a server that keeps the stream open ran into the 15 s timeout and a valid reply was dropped | fixed: an incremental `EventStream` parser reads chunk by chunk and `mcp_reply` returns as soon as the matching event is complete; the byte limit counts all bytes read so far; `remote-mcp.md` updated | `client::proxy_tests::an_event_stream_held_open_after_the_response_returns_the_response` (raw server sends the response, then only keep-alives), `client::proxy_tests::an_event_split_across_chunks_is_parsed_once_it_is_complete` | yes (`Elapsed(())` after 5 s) |
| 3 | `crates/ax-remote-client/src/client.rs` | An error with `id: null` was skipped, and a stream with bare `\r` line ends was not parsed | fixed: an error with `id` `null` is the reply and gets the request id (returned when its event is complete, since a server that cannot tell the id sends nothing else for that request); the parser ends lines on `\r\n`, `\n` or a bare `\r`, also across chunks; `remote-mcp.md` updated | `client::proxy_tests::an_event_stream_error_with_id_null_is_the_reply_to_the_request`, `client::proxy_tests::an_event_stream_with_bare_carriage_returns_is_parsed` | yes (both returned `None`) |
| 3 | `crates/ax-remote-client/src/credentials.rs` | The failed-metadata-write test relied on mode 0o555, which root ignores | fixed (test): a test-only thread-local switch makes `write_connections` fail, so the test no longer depends on file modes or the user and runs on every platform | `credentials::store_tests::save_removes_the_new_secret_again_when_the_metadata_write_fails` | n/a (environment-dependent test; passes as non-root before and after) |
| 3 | `crates/ax-remote/Cargo.toml` | `toml_edit` pinned in the crate instead of the workspace | fixed: `toml_edit = "0.25"` in `[workspace.dependencies]`, `toml_edit = { workspace = true }` in the crate; `Cargo.lock` unchanged | `cargo test -p ax-remote` | n/a (manifest) |
| 4 | `site/src/content/docs/guides/remote-mcp.md` | Capitalised word after a semicolon ("; The bridge") | fixed (docs): "; the bridge" | n/a | n/a (docs) |
| 4 | `site/src/content/docs/getting-started/configuration.md` | `RemoteConfig::default()` now gives provider `azure_devops` (was `""`) without docs | fixed (docs): a missing `[remote]` table defaults to `azure_devops` like a table without the key; the `missing [remote.azure_devops] config` error and the `[remote]` table written on save are named | `config::tests::default_remote_config_uses_the_same_provider_as_serde` (already on the branch) | n/a (docs; test passes on the current code) |

Round 1 checks: `cargo test -p ax-remote` 30 passed; `-p ax-remote-client` 36 passed; `cargo clippy -p ax-remote -p ax-remote-client --all-targets -- -D warnings` clean; `cargo fmt -p ax-remote -p ax-remote-client -- --check` clean.

Round 2 checks: `cargo test -p ax-remote-client` 38 passed; `cargo clippy -p ax-remote-client --all-targets -- -D warnings` clean; `cargo fmt -p ax-remote-client -- --check` clean.

Round 3 checks: `cargo test -p ax-remote-client` 42 passed; `cargo test -p ax-remote` 30 passed; `cargo clippy -p ax-remote-client -p ax-remote --all-targets -- -D warnings` clean; `cargo fmt -p ax-remote-client -p ax-remote -- --check` clean.

Round 4 checks: `cargo test -p ax-remote` 30 passed (includes `config::tests::default_remote_config_uses_the_same_provider_as_serde`); `cargo clippy -p ax-remote --all-targets -- -D warnings` clean; `cargo fmt -p ax-remote -- --check` clean. Docs-only round, no code changed.
