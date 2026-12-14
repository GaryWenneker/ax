# Evidence: global policy managers

Spec: `docs/specs/global-policy-managers/SPEC.md`. Spec approval: **not obtained** (autonomous run; the owner has not reviewed the spec).

Base: `origin/main` at `8a3f9dae`. All numbers below come from one final run on the rebased branch, 2026-12-10, macOS, own target directory.

## Checks

| Check | Command | Result |
|---|---|---|
| Format | `cargo fmt --all -- --check` | clean |
| Lint | `cargo clippy -j 4 -p ax-global-db -p ax-policy -p ax-mcp -p ax-web -p ax-admin --all-targets -- -D warnings` | clean |
| Rust tests | `cargo test -j 4 -p ax-global-db -p ax-policy -p ax-mcp -p ax-web -p ax-admin -p ax-remote-client --no-fail-fast` | 95 test binaries, 1766 passed, 0 failed, 1 ignored |
| ax-admin UI | `npm run typecheck`, `npm test` in `crates/ax-admin/web-ui` | typecheck clean; 733 passed, 0 failed |
| Browser story | `AX_E2E_PLAYWRIGHT_ARGS="e2e/global-policy.spec.ts" tools/ax-admin-e2e.sh <headless ax> <ax-admin>` | 2 passed |
| Docs pictures | `node --experimental-strip-types --test tests/docs-screenshots.test.ts` in `site` | 3 passed |

## Where each part of the spec is tested

- Access model and migration of an existing `global.db`: `crates/ax-global-db/src/global_policy_access_tests.rs`.
- Remote tool, through the remote server: `global_policy_is_read_by_all_and_changed_by_owners_and_appointed_managers` in `crates/ax-mcp/tests/remote_admin.rs` (owner allowed, manager allowed, others refused, only an owner appoints and revokes, revoke is immediate, audit order).
- Command Center: `crates/ax-web/tests/global_policy_guard.rs` (8 tests: local owner without configuration, share link and tunnel refused, signed-in owner and manager allowed, member refused and audited, every write path, project rules untouched, manager endpoints).
- ax-admin: `globalPolicyModel.test.ts`, `accessModel.test.ts`, `pages.test.ts`, and the browser story `e2e/global-policy.spec.ts`.

## Mutation checks

- `global_policy_guard::require` made to always allow: 4 of the Command Center tests failed. Restored.

## Deviations, stated plainly

- Tests were not written strictly before the code for every part; the mutation check above is the compensation.
- `crates/ax-web/tests/dav_links.rs`: the request helper now sends requests as the person at this computer (loopback peer). Without it the existing global vault tests are refused by the new guard, which is the intended behaviour for a request with no known peer. No assertion was weakened.
- `access_tool::tests::describe_...`: the expected number of scopes went from 9 to 10, because `admin:global-policy` is a new scope.
- In an earlier full run (on base `cb1eca5f`), `access_is_managed_with_the_admin_grant_or_a_client_token_with_admin_scopes` (remote_admin) failed once. It passed in 10 repeated runs of that suite afterwards and in the final run. The cause was not found.
- The docs picture was taken with only the new detail selected (`-g global-policy`), so the other pictures were not retaken. The harness needs a `timeout` command, which this Mac lacks; a small stand-in on `PATH` was used for that run only.
- Not run: the existing browser stories of ax-admin other than the new one, the full site build, and the test suites of crates this change does not touch.

## Not built

- No screen in the Command Center to appoint managers (the REST endpoints exist).
- No CLI command to appoint managers. The local CLI and stdio MCP have no principal and are unchanged.
- `expected_version` on save and delete is compared before the write, not in one transaction with it.

## Follow-ups (2026-12-11, branch next/policy-weighting)

- `expected_version` on save and delete is now compared inside the write transaction (`upsert_policy_item_expecting`, `delete_global_policy_item_expecting`, `BEGIN IMMEDIATE`). Test: `b8_two_writers_on_the_same_version_cannot_both_win` in `crates/ax-global-db/src/global_policy_access_tests.rs` (six concurrent writers on version 1: exactly one wins).
- CLI: `ax policy managers list|grant|revoke` (`crates/ax-cli/src/commands/policy_managers.rs`, 2 tests), audited as the remote tool is, with `"via": "cli"`.
- The Command Center gets no screen: it is old ax (rule slim-ax-only). Appointing is in ax-admin, Settings, Global policy (part D), which already shipped.
- Validator: `V08-GP-MCP-005` (version race over MCP), `V08-GP-CLI-001` (managers CLI).
