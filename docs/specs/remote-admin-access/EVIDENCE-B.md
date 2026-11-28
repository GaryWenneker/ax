# EVIDENCE: Access management in the remote admin, slice B (API keys)

Spec: `docs/specs/remote-admin-access/SPEC.md`, revision 2, approved by the owner and committed as `afa0321d` before any code. The owner started this slice with "Start slice B".
Tier 3. Branch `feat/remote-admin-api-keys` in the worktree `/Users/gary/io/ax-wt/admin-settings`, on top of `feat/remote-admin-access` (slice A). Nothing of this slice is in the main working tree or in the owner's running admin.

Slice B adds the tool `ax_api_keys` and the **API keys** section of Settings. Slice C (local replication setup) is not started.

## Where the build differs from the spec

| Spec | Built | Why |
|---|---|---|
| "The configuration ... becomes a handle that can be swapped, which touches `remote/server.rs`, `remote/auth.rs` and `remote/oauth.rs`" | Only the **API keys** are swappable (`ApiKeyStore`, held by the token verifier). The rest of the configuration stays immutable. `oauth.rs` and `config.rs` are untouched | The tool changes nothing but keys. Swapping the whole configuration would let projects, origins and OAuth settings change under running sessions, which no rule in the spec asks for |
| Rules 1 to 3 only | Additionally: **nobody hands out or touches more than they hold.** Giving `write` needs write access, giving `admin` needs the admin grant, and a key that holds a grant the caller lacks cannot be changed or removed | The spec lets a client token with `admin:clients` manage keys. Without this it could create an admin key and so give itself the admin grant, and through decision 1 the whole machine's members |
| "list: id, projects, write, admin" | Lists only keys that open the project of the connection; adds `editable`, `current`, `project`, `writable` and `can` | Keys of other projects are not this project's business. The page needs the rest to lock rows before a call |
| Rule 6: "the tool says the configuration cannot be saved" | Without a file, `list` still works (`writable: false`); the three changing actions refuse | Reading is harmless and tells the admin why nothing can be changed |
| Not stated | The file is the record: each change reads it again. A key added by hand since the start is kept, and taken into use by the next change. A file that no longer loads is not rewritten | Rule 7 says the rewrite keeps every existing field and value; writing the server's memory over the file would drop hand edits |
| Not stated | At most 200 keys; a key id is 1 to 64 letters, digits, `-` or `_` | Every request is compared against each key |
| "256 random bits" | Three v4 UUIDs (366 random bits) hashed with SHA-256; the key is `axk_` and 64 hex characters | No new dependency (spec: "No new external dependency"); the existing tokens are made from UUIDs too |
| UI: "A banner on these sections says the change applies to the whole machine" | The API keys section says instead that the change is saved in the server's configuration file, applies at once, and covers this project only | The machine-wide sentence would be untrue here: rule 1 limits keys to one project |
| "Audited" (slice A wording) | Changes and rule refusals are written to the same audit table with the key id, grants, `actor` and `via: remote-mcp`; never a key or hash. Validation errors (bad id, unknown key) are not audited | Same convention as slice A |

Known limits:

- The audit row is best effort, as in slice A: if it cannot be written, the change stands.
- The publication catalogue keeps the configuration fingerprint taken at start. It differs from the file after a key change until the next restart. Nothing reads it for access decisions.
- A key that covers several projects, and the first admin key, are still made by hand in the file.

## Behaviors and their tests

Rust unit tests, `crates/ax-mcp/src/remote/api_keys.rs` (16):

| Behavior | Test |
|---|---|
| `list`: this project's keys, never a hash; other projects' keys hidden | `the_list_shows_this_projects_keys_without_any_hash` |
| `create`: returned once, hash in the file, live at once, audit without key or hash | `a_created_key_is_returned_once_saved_as_a_hash_and_works_at_once` |
| Rule 7: every other field, value and order kept; file still loads; no temporary file left | `the_rewrite_keeps_every_other_field_and_value_and_still_loads` |
| `set_grants` in file and memory | `grants_change_in_the_file_and_in_the_running_server` |
| `remove` in file and memory | `a_removed_key_is_gone_from_the_file_and_from_the_running_server` |
| Rule 1: other projects out of reach; a `projects` argument is ignored | `a_key_of_another_project_cannot_be_reached_from_here` |
| Rule 2 and 26 bad inputs, nothing saved | `input_is_validated_and_nothing_is_saved` |
| Rule 3: own key | `the_caller_cannot_remove_or_weaken_the_key_it_is_connected_with` |
| No escalation (9 cases, each audited as a denial) | `nobody_hands_out_or_touches_a_grant_they_do_not_hold` |
| Rule 4: stopped between temporary file and rename | `a_failed_save_changes_neither_the_file_nor_the_running_server` |
| Rule 6 | `without_a_configuration_file_keys_are_listed_but_not_changed` |
| Broken, non-object, unknown-field or missing file | `a_file_that_no_longer_loads_is_left_alone` |
| Hand edits survive | `a_key_added_by_hand_since_the_start_is_kept_and_taken_into_use` |
| Bound on the number of keys | `the_number_of_keys_is_bounded` |
| Two admins at once: 13 threads, file and memory agree | `changes_made_at_the_same_moment_all_land` |
| Tool definition | `the_definition_names_every_action` |

Remote server over HTTP, `crates/ax-mcp/tests/remote_admin.rs`:

- `api_keys_are_managed_for_this_project_and_apply_without_a_restart`: context and write keys neither see nor can call the tool; the admin key sees alpha's keys only; a new key is not in the text part, works on the next request for alpha and gets 403 on beta; a grant change reaches the key's **already open session** in both directions; a removed key gets 401 on its open session while the other sessions keep working (rule 5); beta's key and the caller's own key are refused; a project path argument is refused; a client token with `admin:clients` is offered the tool, cannot create an admin key or remove one, can create a write key; a client token with only `admin:team` is not offered it; the audit trail has the 11 expected rows and holds no key or hash; the file loads again with the expected keys.
- `api_keys_cannot_be_saved_without_a_configuration_file`.
- Existing suites: `ax_api_keys` is in the admin list of `e1` (non-admin credentials cannot call it) and `e2` (admin-scoped, not read-only). The recorded tool lists for context and write credentials are unchanged.

Admin UI:

- `apiKeysModel.test.ts` (9 tests): reading answers (truthy is not true), levels and grants, lock reasons, which level may be chosen, removal, the name check, ordering.
- `pages.test.ts`: Settings is offered to a credential that only has `ax_api_keys`.
- Browser story "api keys: an admin makes a key, sees it once, uses it at once, changes its access and removes it", against a real server started with `--config`: only this project's keys; own key protected; three form errors; the key dialog; the key is in neither the page nor browser storage, also after a reload; no sideways scroll at 375px; the key opens alpha, not beta; the file has the new entry with only a hash and the other fields unchanged; admin access asks first and Cancel changes nothing; each saved level changes the tools the key is offered, on the running server; removal asks first, then the key gets 401; the key is in neither process log.

## Failure model against the spec

| Failure mode | Result |
|---|---|
| A key for project A reaches project B | Unit test, remote test (403 on beta), browser story |
| A key leaks | Tested: later answers, the text part, audit rows, the configuration file, page content, browser storage, the server's log and the admin's log |
| Lockout | Own key: unit, remote, and disabled controls in the browser story |
| A weaker credential sees or calls the tool | Remote test: context key, write key, client token without `admin:clients` |
| Escalation through a key | Unit test (9 cases) and remote test with a real client token |
| The file is left half-written | Unit test with the save stopped before the rename |
| A removed key keeps working | Remote test (401 on an open session), browser story |
| A reload drops open sessions | Remote test: three other sessions answer after the change |
| Two admins change the same thing | Unit test with 13 concurrent changes |

## Gauntlet

| Layer | Command | Result |
|---|---|---|
| Rust tests | `cargo test -p ax-mcp -p ax-admin -p ax-remote --no-fail-fast` | 1 failure, the baseline test `preflight_returns_exact_indexed_manifest_line` (fails without this work too). ax-mcp lib 249 passed, `remote_admin` 29 passed, `remote_mcp` 15 passed |
| UI unit tests | `npm test` | 166 tests, 166 pass |
| UI types and build | `npx tsc --noEmit`, `npx vite build` | clean, built |
| Browser story | `tools/ax-admin-e2e.sh target-dev/headless/debug/ax target-dev/debug/ax-admin` | 14 passed, on the sandbox port 7099 |
| Mutation | `python3 tools/remote_admin_settings_mutants.py` | 54 of 54 killed (26 new for this slice: 16 in the key store, 4 in the server gate and verifier, 6 in the UI model). Run before the final formatting of `auth.rs` and one CSS margin; no logic changed after it |
| Format | `rustfmt --check` on `api_keys.rs` and `auth.rs` | clean. `server.rs` was not reformatted: it had format differences before this work |
| Clippy | `cargo clippy -p ax-mcp --lib` | no finding in the new or changed code; one warning elsewhere in the crate, present before |
| Adversarial pass | Hostile inputs are in the unit tests (control characters, path-like and non-ASCII ids, 5000-character ids, 9000-character action, wrong types, ghosts, a `projects` argument) | No separate fuzzing |
| Independent verification | not performed | Declared downgrade for a Tier 3 change |

RED was observed: 14 of the 16 unit tests failed against a stubbed save, and both remote tests failed before the server gate existed. The UI model and its tests were written together; mutation is what shows those tests bite.

## Not covered

- Coverage on changed lines was not measured.
- A crash of the server process between the rename and the swap in memory was not simulated. The file would hold the change and a restarted server would load it.
- The file is replaced by rename, so a configuration file that is a symbolic link becomes a regular file. Not tested.
- Windows: the rename over an existing file was not run there.
- Contrast of the new level picker was judged by eye in the screenshot (`api-keys.png`), not measured.
- Slice B is not applied to the main working tree. The owner's admin does not show it.
