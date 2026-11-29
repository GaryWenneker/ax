# EVIDENCE: Local replication setup in the remote admin (slice C)

Spec: `docs/specs/remote-admin-access/SPEC-C.md`, revision 3 of slice C, approved by the owner ("Approve, limit it") and committed as `e40432a9` before any code.
Tier 3. Branch `feat/remote-admin-replication` in the worktree `/Users/gary/io/ax-wt/admin-settings`, on top of `feat/remote-admin-api-keys` (slice B). Nothing of this slice is in the main working tree or in the owner's running admin.

Built in the order the spec asks for: move the code (`738e361d`), the tool, the server gate, the UI.

## Step 1: the move, with no behavior change

`server_config`, `server_discovery`, `server_network`, the credential store module and the setup logic moved to the new crate `crates/ax-replication-setup`. `crates/ax-web/src/replication_setup.rs` is now the HTTP layer: the owner-at-the-machine check, then a call into the crate, then the same status codes and JSON as before.

| Check | Result |
|---|---|
| Tests before the move | `ax-web` lib 119, of which 11 test the moved code; `ax-mcp` 1 credential store test |
| Tests after the move | `ax-web` lib 107 + `ax-replication-setup` 13 = 120. The moved test bodies are unchanged; the owner-at-the-machine test stayed in `ax-web` |
| `ax-web` integration suites (13 files) | pass |
| Callers | `ax-cli` and `ax-web` compile without change through re-exports (`ax_web::server_config`, `ax_web::server_discovery`) |

Two differences in order, not in outcome: `status` and `remove` in `ax web` now open the access database before they read the saved settings. `remove` still fails on that database only when there is saved configuration, as before. `status` reports an unusable access database a few steps earlier than it did.

## Where the build differs from the spec

| Spec | Built | Why |
|---|---|---|
| "a capability the CLI switches on for a full build" | A build feature `replication` of `ax-mcp`, switched on by `ax-web`. The server offers the tool when that feature is built in **and** the process is the `ax` executable | The headless build has no `ax-web`, so it gets no replication code and no new dependency without the CLI having to say anything. Checked with `cargo tree`: the crate is absent from the headless build |
| `status` returns "last sync state, and `available`" | Also `can: {credential, replica}` | The page locks the two admin-only actions before a call |
| Rule 8: "`status` says so in plain words" when the credential store cannot be used | Done for a project that is not set up yet (`runtime_error`), through a read of an entry that does not exist. A set-up project reports it through the original's own check | Nothing is written to the store to find out |
| `discover` "refuses unknown fields" (implied by rule 2) | `discover` accepts and ignores unknown fields, as the original does | Found by a test I had written the other way. The original's request type is lenient; changing it would change `ax web` |
| Rule 5, "a `start` that fails after the service was spawned ..." | Unchanged original code. The request-cancel half is new: the whole action runs as its own task | See "Not covered" for what was not injected |

## Behaviors and their tests

Shared crate, against a stand-in service process (`tests/tool.rs`, 9; run with `--features test-fake-node`). The stand-in answers the local control address the way `ax server run --managed` does; it is built only for tests.

| Behavior | Test |
|---|---|
| `status` before setup; what each caller may do | `status_before_setup_says_nothing_is_set_up` |
| Rule 4: started by one process, seen and stopped by another, started by the second, removed by the first; the node keeps its identity; no credential, path or variable name in an answer or the settings file | `a_service_started_by_one_process_is_seen_and_stopped_by_another` |
| Rule 1 (the limit): `admin:nodes` alone gets neither the credential nor a replica, each refusal audited; it may set up a Primary, stop and remove; the admin grant reads the credential, in the structured part only | `the_credential_and_a_replica_need_the_admin_grant` |
| Rule 2: 13 bad inputs, nothing saved, nothing audited, a credential is never echoed | `bad_input_is_refused_and_nothing_is_saved_or_audited` |
| Rule 2: an occupied port is refused and its owner keeps running | `an_occupied_port_is_refused_and_its_service_is_left_running` |
| Rule 4: a change is refused while the lock is held; reading is not | `a_change_is_refused_while_another_process_is_changing_replication` |
| Rule 4: two starts at once leave one service | `two_starts_at_the_same_moment_leave_one_service` |
| Rule 9: automatic start reuses a running service, brings back a dead one, respects a deliberate stop, ignores a project without settings | `auto_start_brings_back_a_saved_service_and_respects_a_stop` |
| Without the access database | `without_the_access_database_status_fails_plainly` |

Unit tests in the crate (16): the 13 moved ones, plus a new credential goes only to the admin grant and never into the text, the tool definition, and a credential store that cannot be read is reported before anything is stored.

Remote server:

- `replication_is_offered_only_where_it_can_run_and_only_to_the_right_credentials` (`tests/remote_admin.rs`, needs `--features replication`): a server without the capability does not list or run the tool (rule 8); context and write keys neither; the admin key gets it as an admin tool that is not read-only; no server path in an answer; a project path argument is refused; a client token with `admin:nodes` gets the tool and no other admin tool, and is refused the credential and a replica; a client token with only `admin:clients` gets nothing; the two refusals are in the audit trail as that client, without the credential it sent.
- `work_finishes_after_the_request_that_started_it_is_gone` (rule 5): the action's task completes after its request was aborted.

Admin UI:

- `replicationModel.test.ts` (9 tests): reading answers (odd values grant nothing), interfaces and discovered Primaries, where a credential may come from, both forms, the arguments sent, the state word, who can connect.
- Browser story "replication: an admin makes this node a Primary, reads its credential, stops, starts and removes it", against the **real** `ax server run --managed` of a full build: the form refuses port 80 before a call; after Start the real service answers on its control address; the credential dialog; the credential and the control credential are in neither the page nor browser storage; no sideways scroll at 375px; a reload shows the same state; Stop and Remove ask first, and afterwards the service is gone; the settings file never holds the credential; neither credential is in a process log.
- The same story on the headless build: the section shows the trusted nodes and no card (C2).

## Failure model against the spec

| Failure mode | Result |
|---|---|
| A weaker credential sees or calls the tool | Remote test: context key, write key, client token without `admin:nodes` |
| `admin:nodes` alone reads the credential or connects a replica | Unit test per action, remote test with a real client token |
| A caller binds the service to a public interface | Test with `http://8.8.8.8:9070`: refused by the original's check |
| A credential leaks | Tested: answers, text part, audit rows, settings file, page, browser storage, both process logs |
| A service with no saved settings | Request cancel: tested. Save failure after the spawn: **not injected** (original code, unchanged) |
| Two controllers at once | Lock held, and two simultaneous starts: tested |
| Cannot be stopped from the other side | Tested with two independent hosts over the shared code. **Not tested through `ax web` itself**: its handlers need a signed-in owner session; they call the same functions |
| An unrelated service on the port is stopped | Tested |
| Gone after a server restart | `auto_start` tested at the function. That `ax mcp remote serve` calls it at start was **read, not tested** |
| Offered where it cannot work | Remote test without the capability; browser story on the headless build |
| `ax web` changed by the move | 120 tests before and after; integration suites pass |
| A long replica sync outlives the request | The task runs detached (tested). A real replica sync was **not run** |

## Gauntlet

| Layer | Command | Result |
|---|---|---|
| Shared crate | `cargo test -p ax-replication-setup --features test-fake-node` | 16 + 9 pass. The 9 were run five times in a row |
| Rust suites | `cargo test -p ax-mcp --features replication -p ax-admin -p ax-remote -p ax-web --no-fail-fast` | 1 failure, the baseline test `preflight_returns_exact_indexed_manifest_line`. `ax-mcp` lib 250, `remote_admin` 30, `ax-web` lib 107 and its 13 integration files pass |
| Headless build | `cargo build -p ax-cli --no-default-features --features "minimal-grammars mimalloc"`; `cargo tree` | builds; `ax-replication-setup` is not in its dependency tree |
| UI unit tests | `npm test` | 175 tests, 175 pass |
| UI types and build | `npx tsc --noEmit`, `npx vite build` | clean, built |
| Browser story, full build | `tools/ax-admin-e2e.sh target-dev/debug/ax target-dev/debug/ax-admin` | 15 passed, in 3 of 4 runs. One run failed in step "A6, E9" (a focus check in the Connections panel, untouched by this work) and passed on the next two |
| Browser story, headless build | same script with `target-dev/headless/debug/ax` | 15 passed |
| Mutation | `python3 tools/remote_admin_settings_mutants.py` | 74 of 74 killed: 20 new for this slice (9 in the tool and setup, 5 in the server gate and the detached task, 6 in the UI model) |
| Format | `rustfmt --check` on every new or changed Rust file except `server.rs` | clean. `server.rs` had format differences before this work |
| Clippy | `cargo clippy -p ax-replication-setup --all-targets` | no finding |
| Adversarial pass | Hostile inputs are in the unit tests | No separate fuzzing |
| Independent verification | not performed | Declared downgrade for a Tier 3 change |

RED was observed for the tool: 9 of 9 service tests failed against a stub. The server gate was written before its remote test; the four mutants on that gate are what show the test bites. The UI model and its tests were written together.

## Not covered

- **A real Replica was never connected.** `start` as a replica is tested for its refusals and input checks only; enrolling at a real Primary and the first sync were not run, in tests or by hand.
- **The OS credential store was not exercised.** Every test, and the browser story, takes both credentials from the environment so that nothing is written to this computer's keychain. So the open point of the spec ("the remote server reads what `ax web` saved, no prompt expected") is still open, and the path that returns a newly generated Primary credential ran only in a unit test of the answer shaping.
- Network discovery (`discover`) was not run in a test; it listens on UDP 9071 for 12 seconds.
- A rare race in the original lock: starting a service forks, and for a moment the new process holds the lock file of another change in the same process. A change for a second project of the same server at that instant can be refused with "another Ax process" and succeeds on retry. The tests of this crate run one at a time for that reason.
- Coverage on changed lines was not measured. Windows was not run.
- Contrast of the new card was judged by eye (`replication-node.png`), not measured.
- Slice C is not applied to the main working tree.
