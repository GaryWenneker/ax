# EVIDENCE: Access management in the remote admin, slice A

Spec: `docs/specs/remote-admin-access/SPEC.md`, revision 2, approved by the owner ("Yes, approve") and committed as `afa0321d` before any code.
Tier 3. Branch `feat/remote-admin-access` in the worktree `/Users/gary/io/ax-wt/admin-settings`, on top of `port/remote-admin-settings`. Nothing of this slice is in the main working tree or in the owner's running admin.

Slice A covers members, clients, tokens and the replication node list. Slices B (API keys) and C (local replication setup) are not started.

## Where the build differs from the spec

| Spec | Built | Why |
|---|---|---|
| Rule 5 names "the client or token it is calling with" | A client-token caller cannot revoke **any** token of its own client, nor rotate that client's tokens | The server knows the calling client, not which of its tokens was used. Refusing all of that client's tokens is the safe reading |
| Only "last active owner" protects owners | Additionally: **only an owner** gives the owner role or changes an owner, an owner's clients or their tokens. An API key or OAuth subject is no member and never counts as an owner | The original already says "Only an owner can assign ownership". Decision 1 lets a project admin key manage people; without this, that key could demote every owner but one, or mint a token for an owner's client and act as owner |
| Not in the action table | `describe` (the default action) | The page must know which sections the credential may open, and the role, scope and client type catalog |
| "Audited" | Audit rows carry `actor` (`key:<id>`, `oauth:<sub>` or `client:<id>`) and `via: remote-mcp` in their details | An API key has no member id to put in the actor columns |
| Not stated | `ax_access` calls do not appear in the Call log page | The tool is answered before the project engine, so a new token can never reach a trace or the call log. The audit table is the record |

Known limit carried over from the original: writing the audit row is best effort. If that write fails, the change stands and no row exists. The original's handlers behave the same way.

## Behaviors and their tests

Rust unit tests, `crates/ax-mcp/src/access_tool.rs` (12):

| Behavior | Test |
|---|---|
| `describe`: what the caller may manage, catalog | `describe_says_what_the_caller_may_manage_and_lists_the_catalog` |
| Each area needs its permission; a denial is audited | `each_area_needs_its_own_permission_and_a_denial_is_audited` |
| Members: add, roles, status, remove, audit trail; roles and status do not disturb each other | `members_are_added_changed_disabled_and_removed_with_an_audit_trail` |
| Member input validation (15 bad inputs, nothing recorded) | `member_input_is_validated` |
| Ownership is an owner's business (7 actions x 2 non-owner callers, 4 client actions) | `only_an_owner_gives_takes_or_touches_ownership` |
| Rule 1: the last active owner stays | `the_last_active_owner_stays` |
| Rule 5: a caller cannot cut off itself | `a_caller_cannot_cut_off_itself` |
| Rule 2: scopes within the role; client validation; revoke | `clients_carry_scopes_within_the_role_and_can_be_revoked` |
| Rules 3 and 6: token returned once, works, stops when revoked, rotated or its member is disabled; never in a later answer or the audit | `a_token_is_returned_once_works_and_stops_working_when_revoked` |
| Nodes: block, allow re-enrollment, remove, and their preconditions | `nodes_are_blocked_allowed_back_and_removed` |
| Rule 4: a client token is audited as its member and client | `a_client_token_is_audited_as_its_member_and_client` |
| Tool definition | `the_definition_names_every_action` |

Remote server over HTTP, `crates/ax-mcp/tests/remote_admin.rs`:

- `access_is_managed_with_the_admin_grant_or_a_client_token_with_admin_scopes`: context and write keys neither see nor can call the tool; the admin key manages all areas but cannot assign ownership; an issued token is not repeated in the text part or any later answer; a client token with `admin:clients` is offered the tool, limited to that area, gains no other admin tool and cannot revoke its own client; a client token without an admin scope is refused; revoking a client stops its token on the next request (401); the audit trail lists the five changes under `key:adm` and holds no token; a project path argument is refused.
- The existing suites now include `ax_access` in the admin list: `e1` (non-admin credentials cannot call it), `e2` (listed for admin, admin-scoped, not read-only).
- Unchanged and passing: the recorded tool lists for context and write credentials, so nothing leaked to weaker credentials.

Admin UI:

- `accessModel.test.ts` (9 tests): reading answers, scopes limited by role, owner rows locked for non-owners, self and last owner, role toggling, times, the add-member form.
- `pages.test.ts`: Settings is offered to a credential that only has `ax_access`.
- Browser story "access: an admin adds a member and a client, sees a new token once, and takes it all back": form validation; the Owner role is disabled for an API key; role change as a saved draft; client with default permissions; the token dialog; afterwards the token is in neither the page nor browser storage, also after a reload; revoking asks first and names the environment; removing the member removes her client.

## Failure model against the spec

| Failure mode | Result |
|---|---|
| A project admin changes people host-wide | Accepted by decision 1. Banner in every Access section; audited under the key id (remote test) |
| A token leaks | Tested: later answers, audit rows, page content and browser storage. **Not tested**: the server's log files (the tool writes none; argued by construction, see the last row of the first table) |
| Lockout | Last owner, self, own client: unit tests, plus remote test for own client |
| Scope escalation through a client | Unit test over three scope cases on add and on change |
| A weaker credential sees or calls the tool | Remote test for context key, write key and a client token without admin scopes |
| A disabled member's token still works | Unit test |
| Two admins change the same thing | **Not tested here.** Each action is one transaction in the data layer; no concurrency test was written for this slice |

## Gauntlet

| Layer | Command | Result |
|---|---|---|
| Rust tests | `cargo test -p ax-mcp -p ax-admin -p ax-remote --no-fail-fast` | 1 failure, the baseline test `preflight_returns_exact_indexed_manifest_line`. ax-mcp lib 233 passed, `remote_admin` 27 passed |
| UI unit tests | `npm test` | 157 tests, 157 pass |
| UI types and build | `npx tsc`, `npx vite build` | clean, built |
| Browser story | `AX_E2E_ADMIN_PORT=7098 tools/ax-admin-e2e.sh …` | 13 passed. Port 7098 instead of the usual 7099: another session's sandbox was holding 7099 at that moment |
| Mutation | `python3 tools/remote_admin_settings_mutants.py` | Full run: 27 of 28 killed. The survivor ("a status change resets the roles") showed a real gap: the test only changed status on a member whose role was the mutant's value. The test now checks roles after disabling; the mutant was applied again by hand and is killed. The full script was not rerun after that one-line test change |
| Format | `rustfmt --check` on the two new Rust files | clean. The crate-wide check still reports files of the snapshot this branch sits on |
| Clippy | not rerun | It fails on `tools.rs:2271` in the snapshot before any of this work |
| Adversarial pass | Hostile inputs are in the unit tests (control characters, oversized names, unknown roles, scopes and client types, wrong types, missing ids, ghosts) | No separate fuzzing |
| Independent verification | not performed | Declared downgrade for a Tier 3 change |

RED was observed for the tool (11 of 12 failed against a stub) and for the remote gate (4 tests failed before it existed). The UI model and its tests were written together; mutation is what shows those tests bite.

## Not covered

- Coverage on changed lines was not measured.
- The Access panels were checked in one screenshot at 1280px; contrast and the 375px layout were not rechecked for the new panels.
- Slice A is not applied to the main working tree. The owner's admin does not show it.
