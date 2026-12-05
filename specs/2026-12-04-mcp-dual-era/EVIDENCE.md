# Evidence: MCP dual-era protocol support

Branch `ccr-bad84ccb-npdhgw`, commits `112d26f4` (implementation) and `47040483` (stack fix).

## Test runs

- `cargo test -p ax-mcp`: 621 passed, 0 failed. This covers all unit tests and every integration binary, including the new `remote_modern`.
- `cargo test -p ax-remote-client -p ax-admin`: every suite ok. `tests/admin.rs` (37) includes the legacy connection test of Behavior 14.
- `cargo test -p ax-cli --test daemon_lifecycle`: 4 passed (Behavior 12).
- `cargo clippy -p ax-remote-client -p ax-mcp -p ax-admin --all-targets`: no warnings in these crates. The one warning is in `ax-neural/src/predict.rs` and existed before this change.
- `cargo fmt --check`: clean for the changed crates.

## Behaviors

| # | Test |
|---|---|
| 1 | `server::dual_era::stateless_tools_list_needs_no_initialize` |
| 2 | `server::dual_era::discover_matches_initialize`, `remote_modern::discover_lists_every_version_and_matches_initialize_instructions`, `protocol::tests::discover_shape` |
| 3 | `server::dual_era::unsupported_version_lists_supported_ones`, `remote_modern::unsupported_version_lists_supported_ones` |
| 4 | `remote_modern::stateless_tools_list_and_call_need_no_handshake`, `remote_modern::stateless_calls_keep_principal_permissions` |
| 5 | `remote_modern::headers_that_disagree_with_the_body_are_refused` |
| 6 | `remote_modern::missing_transport_headers_are_refused` |
| 7 | `remote_modern::stale_session_header_is_ignored_on_stateless_requests` |
| 8 | `remote_modern::get_and_modern_delete_are_not_allowed` (a legacy DELETE still answers 204) |
| 9 | The existing `remote_mcp`, `remote_admin`, `remote_limits` and `remote_client_db` suites, unchanged and passing; `remote_modern::protocol_matrix` |
| 10 | `server::dual_era::legacy_initialize_never_offers_the_stateless_era`, `remote_modern::legacy_initialize_never_negotiates_the_stateless_era`, `protocol::tests::legacy_negotiation_never_offers_modern` |
| 11 | `remote_modern::request_without_session_or_version_gets_the_modern_error` |
| 12 | `protocol::tests::old_http_sse_era_is_dropped`, `ax-cli` `daemon_lifecycle` (now expects `2025-11-25`) |
| 13 | `proxy_pump::tests::a_stateless_request_reaches_a_new_daemon_without_a_handshake` |
| 14 | `ax-admin` uses `ax_remote_client::mcp_versions::LEGACY_VERSIONS`; `tests/admin.rs` connection test |
| 15 | `.github/workflows/mcp-spec-monitor.yml`. Dry-run locally with a stubbed `gh`: no action when the newest revision is supported, one `gh issue create` otherwise. Not yet run on GitHub. |
| 16 | `protocol::tests::no_version_outlives_its_sunset` |
| 17 | `remote_modern::stateless_rate_limit_leaves_legacy_sessions_alone` (limit 600 per principal per minute; configurable through `RemoteState::with_modern_rate_limit`) |

## Deviations from the design text

- **Registry location.** The version table is `ax_remote_client::mcp_versions`, re-exported by `ax_mcp::protocol`. It is not defined in `protocol.rs` itself. ax-admin links ax-mcp only as a dev-dependency, and `ax-remote-client` exists so that small tools share code without linking the indexing engine. There is still exactly one list, and the `ax login` connection check now uses it as well.
- **Spec MUST outside the listed behaviors.** A modern request that names no `io.modelcontextprotocol/logLevel` gets no `notifications/message` lines on stdio or through the daemon. The 2026-07-28 specification requires this. Test: `server::dual_era::log_notifications_only_when_asked`.
- **Remote replies built outside `handle_request`.** Permission refusals and unknown-id errors also get `resultType: "complete"` for modern requests (`complete_result` in `remote/server.rs`).
- **Stack fix.** `handle_request` boxes the dispatch future. Without it, nesting the dispatch future overflowed the 2 MiB test-thread stack in `reuse_integration::fork_copies_notes_not_the_graph_cache_and_handoff_keeps_the_parent`.

## Not covered

MRTR, `subscriptions/listen`, extensions and tasks are deferred (Decision 4). Before a follow-up spec, their field shapes still need to be confirmed against the 2026-07-28 schema.
