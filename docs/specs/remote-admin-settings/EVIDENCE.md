# EVIDENCE: Settings in the remote admin

Spec: `docs/specs/remote-admin-settings/SPEC.md`, approved by the owner ("Approve, use worktree") and committed as `667726bd` before any code.
Tier 2. Branch `feat/remote-admin-settings` in the worktree `/Users/gary/io/ax-wt/admin-settings`, cut from `5c5aadf4`.

## Where the spec was wrong, and what was built instead

| Spec | Built | Why |
|---|---|---|
| 1: `status` holds embeddings and remote MCP | `status` holds embeddings only | The tool runs inside the remote MCP server; "remote MCP status" there is the connection itself, which the page shows from the active environment |
| 4: an invalid IANA timezone fails | The zone is checked by shape (`Area/Location`, `UTC`, or empty) | No zone database is linked, and none was added (no new dependency). `Mars/Olympus` is accepted; the page offers the browser's own zone list |
| 10: `get` is annotated read-only | The tool is annotated not read-only | An annotation belongs to a tool, not to an action. A tool that can write must not claim to be read-only |
| 10: `set` joins `ADMIN_MUTATING_TOOLS` | `set` takes a process-wide write lock inside the tool | That list reserves one of four index slots for minutes. A settings write takes milliseconds and must not block an index run |
| 11: a non-admin client gets `Insufficient client scope` | A non-admin gets `Tool is unavailable remotely` (HTTP 403) | That is the existing answer for every admin tool without the grant. No new client scope was invented |
| 12-13: "This browser" section with the experience mode | Built in the port (see "Port onto the redesigned admin UI"); absent on the first branch | The experience mode only exists in the redesign |
| Setup: "No new dependency in any crate" | `ax-mcp` now names `ax-remote` | A workspace crate it already linked through `ax-ship`. No external package was added; `Cargo.lock` gained one edge |

One behavior beyond the spec: a `ship.toml` or `ax.json` that does not parse is never overwritten. `set` fails and `get` returns defaults with a `warnings` entry.

## Behaviors and their tests

| # | Behavior | Test |
|---|---|---|
| 1 | `get` returns every value, schema and status | `settings_tool::tests::get_returns_every_setting_with_its_default_and_schema`, `schema_lists_options_bounds_and_provider_condition` |
| 2 | `set` writes only named keys | `set_writes_only_the_named_key_and_keeps_the_rest`, `every_ship_setting_round_trips`, `set_to_the_current_value_changes_and_writes_nothing` |
| 3 | unknown key fails, nothing written | `unknown_key_fails_and_writes_nothing` |
| 4 | invalid value names the key, all or nothing | `invalid_values_name_the_key_and_write_nothing` (33 bad values), `boundary_values_are_accepted` |
| 5 | empty `values` fails | `set_without_values_fails` |
| 6 | unknown action fails | `unknown_action_fails` |
| 7 | token setting is a name, never a value | `token_setting_holds_the_variable_name_and_never_its_value` |
| 8 | review language is the one preflight reports | `review_language_is_the_one_preflight_reports`, `review_language_falls_back_to_the_global_config` |
| - | context budget stored and cleared | `context_budget_is_stored_where_the_engine_reads_it_and_null_clears_it` |
| - | broken files are not overwritten | `a_broken_config_file_is_reported_and_never_overwritten`, `a_nested_value_of_the_wrong_shape_is_an_error` |
| 9 | listed and callable only with the admin grant | `remote_admin.rs`: `e1_…`, `e2_admin_key_lists_…`, `e2_admin_tools_are_described_as_admin_scoped_…` (now include `ax_settings`), `settings_are_read_and_changed_by_an_admin_on_its_own_project_only` |
| 10, 11 | as revised above | same test; `read_only("ax_settings") == false` |
| 12 | page appears only with `ax_settings` | `pages.test.ts` "Settings needs ax_settings"; browser story A3 and A6 |
| 13-17 | sections, filter, markers, save bar, one request, server refusal, discard, leave question, read-only status | `settingsModel.test.ts` (11 tests), `leaveGuard.test.ts` (2), browser story "settings: an admin changes project settings…" |
| 18 | contrast, keyboard, 375px | Checked by hand in the browser: description text `rgb(189,189,189)` on `rgb(37,37,37)` (about 9:1), dark ink on the accent button, no horizontal scroll at 375px. Not automated |
| 19 | English strings | By reading; not automated |

Must-not-change clauses: existing tools and scopes are covered by the unchanged `remote_admin.rs` and `remote_mcp.rs` suites (all pass). Config format: `set_writes_only_the_named_key_and_keeps_the_rest` saves with `ax_settings` and loads with `ax_remote::load_ship_config`.

## Gauntlet

Rust layers ran on `eab4fb46`. After that only `settings.tsx`, `settings.css` (an icon on the unsaved-count chip) and the mutant script changed; the UI layers and the browser story ran again on that final state.

| Layer | Command | Result |
|---|---|---|
| Rust tests | `cargo test -p ax-mcp -p ax-admin -p ax-remote --no-fail-fast` | 19 test binaries. 1 test fails: `ice_preflight::preflight_returns_exact_indexed_manifest_line`. It fails the same way on the untouched base `5c5aadf4` (run there to confirm), so there are 0 new failures. ax-mcp lib: 197 passed. `remote_admin`: 17 passed |
| Lint | `cargo clippy -p ax-mcp -p ax-admin --all-targets -- -D warnings` | Finished, no errors |
| Format | `cargo fmt --check -p ax-mcp -p ax-admin` | exit 0 |
| UI types | `npm run typecheck` in `crates/ax-admin/web-ui` | no errors |
| UI unit tests | `npm test` | 48 tests, 48 pass |
| UI build | `npx vite build` | built |
| Mutation | `python3 tools/remote_admin_settings_mutants.py` | 13/13 killed (7 in the tool, 2 in the remote gate, 4 in the UI model). The script first proves every test command passes unmodified, and counts a build error as a survivor |
| Real execution | `tools/ax-admin-e2e.sh target-dev/headless/debug/ax target-dev/debug/ax-admin` | 10 passed, including the new Settings scenario, against a real headless Ax and a real ax-admin. "e2e ok: no key in ax-admin's files or log" |
| Encoding | BOM and UTF-8 check over every changed file | clean |
| Supply chain | none needed | no external dependency added, `package.json` gained only two test files in the `test` script |

RED was observed for each group: 15 tool tests failed against a stub, 4 remote tests failed before the tool was wired, and the wrapped-error test failed before `errorDetail` existed.

Toolchain: rustc 1.100.0, node v26.13.1.

## Not covered

- Coverage on changed lines was not measured (no coverage tool is set up for this crate). Mutation testing stands in for it.
- Two admins saving at the same moment from two server processes: the write lock is per process.
- If writing `ship.toml` succeeds and writing `ax.json` then fails on I/O, the first file keeps its change. Validation errors cannot cause this; a full disk can.
- The owner's own ax-admin on port 58784 was not restarted or touched. The browser story ran in its throwaway sandbox.

## Port onto the redesigned admin UI

Branch `port/remote-admin-settings` in the same worktree. The redesign was still uncommitted in the main working tree (another session's work, 183 paths), so the port sits on a **local snapshot commit** of those files (`dad5ad79`, "not for merge"). The main working tree was not touched. The three commits after the snapshot are the feature.

What changed in the port:

| Area | Change |
|---|---|
| Page registry | `system-settings` in `pages.ts`: System group, path `#/system/settings`, Pro mode and up, needs `ax_settings` |
| Shell | One guard in the hash handler: leaving a page with unsaved changes asks first |
| Leave guard | Pages now stay mounted once visited, so the guard names its page and only holds when the user leaves that page. Choosing Leave drops the edits |
| This browser | New section with the experience mode (spec 12-13), using the shell's own mode state. A mode that hides Settings cannot be chosen while changes are unsaved |
| Look | The page uses the redesign's `PageShell` / `PageHero`, icons, toasts, radius, fonts and motion tokens |
| Gear button | Unchanged: it still opens the mode dialog. The existing story (F1-F3) fixes that behavior; routing it to the page broke that test, so it was put back |

Gauntlet on the port (final state):

| Layer | Result |
|---|---|
| Rust tests, `cargo test -p ax-mcp -p ax-admin -p ax-remote --no-fail-fast` | 1 failure, the same baseline test (`preflight_returns_exact_indexed_manifest_line`). ax-mcp lib 221 passed, `remote_admin` 26 passed |
| UI unit tests, `npm test` | 147 tests, 147 pass |
| UI types | Application: clean. Tools config: 2 errors, both in `exclusionsModel.test.ts`, a file of the snapshot that this change does not touch |
| Browser story, `tools/ax-admin-e2e.sh` (sandbox on port 7099) | 12 passed, including the adapted Settings scenario and the unchanged F1-F3 modes scenario |
| Mutation, `python3 tools/remote_admin_settings_mutants.py` | 14/14 killed |
| Clippy | Fails on `tools.rs:2271` (`sort_by_key`). The same error is in the snapshot before this change; not touched |
| Format | `cargo fmt --check` reports `discover.rs`, `remote/server.rs`, `tools.rs`. The same three files are reported on the snapshot before this change; none of the reported hunks are lines of this change |

Known rough edge: the command palette now lists two entries named "Settings", the page (hint "Project settings on the server") and the existing mode dialog (hint "Experience mode").

## Open

- The port depends on the other session committing its redesign. When it does, rebase the three feature commits onto that commit (`git rebase --onto <their commit> dad5ad79 port/remote-admin-settings`) and drop the snapshot. Files it changed after the snapshot was taken may conflict.
- `feat/remote-admin-settings` (the first version, on the old admin UI) is superseded by the port.
- Users, clients and tokens, and replication remain out of scope by the approved spec.
