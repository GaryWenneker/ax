# SPEC: replication in the headless ax

Status: **approved on 2026-11-29.** Written after the owner's report
"replication doet het niet" and their answer "Ja, concept-spec". The question
put to the owner was "Do you approve D1–D5 as recommended, including the three
changes to `slim-ax-only`?"; the owner's words: "Approve D1–D5". The
recommended option of each decision row is therefore the decision. Not
committed: the setup plan makes no commit unless the owner asks. Not stored in
the Ax spec registry (see the last line of the setup plan).

Tier 3 (authentication, credentials, data copied between machines).

This is the "separate decision" that
[remote-admin-access/SPEC-C.md](../remote-admin-access/SPEC-C.md) left open
(its row "Replication in the headless build").

## Problem

The only ax installed on the owner's machine is the headless ax (rule
`slim-ax-only`). Replication does not exist in that build:

| Observed on 2026-11-29, ax 10.1.4 | Where |
|---|---|
| `ax server --help` answers `unrecognized subcommand 'server'` | installed `~/.local/bin/ax` |
| The `Server` command and the eight `server_*.rs` modules compile only with the `web` feature | `crates/ax-cli/src/main.rs` lines 8 to 26, 761, 874, 3200 |
| The `ax_replication` tool compiles only with the `replication` feature of `ax-mcp`, and only `ax-web` switches that on | `crates/ax-mcp/Cargo.toml` line 54, `crates/ax-web/Cargo.toml` line 42 |
| `ax-replication-setup` is not in the headless dependency tree | `cargo tree -p ax-cli --no-default-features --features "minimal-grammars mimalloc"` |
| ax-admin shows "Not available on this server" and no **This node** card | `crates/ax-admin/web-ui/src/pages/settings.tsx` lines 191, 305 |

So ax-admin already has the whole Replication page, and the server behind it
can never answer it. The full ax that could is uninstalled and may not be built
or started.

Two findings from the same investigation are **not** part of this spec; see
"Not in this spec": the launch agent `dev.ax.remote-local` was not loaded, and
the project database has an open integrity finding.

## What exists and is reused

| Piece | Where | Lines | In the headless build today |
|---|---|---|---|
| Protocol 3 data layer | `crates/ax-db/src/replication.rs`, `crates/ax-usage/src/replication.rs` | 2,257 | yes |
| Node server: HTTP, exchange, snapshot, apply, push, replica sync, CLI | `crates/ax-cli/src/server_{apply,cli,data,exchange,http,push,replica,snapshot}.rs` | 5,148, with 47 unit tests | no, gated on `web` |
| Setup, credentials, discovery, the `ax_replication` tool | `crates/ax-replication-setup` | 2,165 | no, not linked |
| Tool gate and start-up in the remote server | `crates/ax-mcp/src/remote/server.rs`, `remote/replication.rs` | | compiled out |
| Replication page | `crates/ax-admin/web-ui/src/pages/settingsReplication.tsx`, `replicationModel.ts` | 425 | yes |

None of the eight server modules names `ax_web`. They reach `server_config` and
`server_discovery` through two `use ax_web::…` lines in `main.rs`, and `ax-web`
only re-exports those from `ax-replication-setup`
(`crates/ax-web/src/lib.rs` line 5).

Every third-party crate that `ax-replication-setup` needs (`keyring`, `fs2`,
`if-addrs`, `sha2` 0.10, `hex`, `tempfile`, `reqwest`) is already in the
headless tree. The only new node in that tree is `ax-replication-setup` itself.

## Decisions for the owner

Each row needs the owner's own words. The recommended option is first.

| # | Question | Recommended | Alternative, and why not |
|---|---|---|---|
| D1 | How does the node server reach the headless build? | **Change the gate, not the code.** A new feature `replication` in `ax-cli`. The eight modules and the `Server` command move from `cfg(feature = "web")` to `cfg(feature = "replication")`; `web` switches `replication` on. Only `main.rs` and `Cargo.toml` are edited. The eight files keep their bytes. | Write the node server anew in a slim crate: 5,148 lines and 47 tests a second time, and two implementations of protocol 3 that must stay wire-compatible with no rule allowing the old one to follow. |
| D2 | What is the command called in the headless build? | **`ax server`, unchanged.** `ax-replication-setup` starts the service as `ax server run --managed` and `ax server apply`; existing saved setups and the docs use that name. | A new name (`ax node`): needs changes in `setup.rs`, in every guide, and a second name for the same service. |
| D3 | Is replication part of the default headless build? | **Yes.** `replication` joins the feature list in `slim/build.sh`, `slim/Dockerfile`, `slim/Dockerfile.release`, `.github/workflows/ci.yml` and `release.yml`. The size difference is measured and reported in the evidence. | Opt-in feature: the installed ax would again lack it, and the admin page would stay empty by default. |
| D4 | Where do credentials live on a headless server? | **No change.** The OS credential store; or both `AX_COMMAND_CENTER_REPLICATION_TOKEN` and `AX_COMMAND_CENTER_NODE_CONTROL` in the environment, which is what a container uses. No plaintext file. | A file-based store for containers: a new secret at rest, a Tier 3 change of its own. |
| D5 | When is a saved, enabled service started again? | **As the full ax does:** when `ax mcp remote serve` starts and when `ax serve --mcp` starts, through `ax_replication_setup::setup::auto_start`. | Remote server only: a replica on a developer machine stops syncing when only an IDE is open. |

### What D1 and D2 mean for the rule `slim-ax-only`

D1 and D2 cannot be carried out under the rule as written, and only the owner
changes it (its exception 3). The exact conflicts:

1. Its definition of old ax includes "the code in other crates that only
   compiles with the `web` or `desktop` feature". The eight modules are that
   today. D1 makes them compile in the headless build, after which they are
   slim ax. The move itself touches no byte of them, but it is a decision about
   old ax code and is asked here, not assumed.
2. "Check that `ax server --help` fails. When it works, the binary is a full
   ax" (also in `rebuild-headless-and-admin-after-feature`, step 3). With D2
   that check is wrong. Proposed replacement: **`ax web --help` fails**; `ax
   web` stays full-ax only.
3. "Forbidden: starting `ax web`, `ax desktop`, `ax server`, `ax share` or `ax
   ship --watch`". Proposed: `ax server` leaves that list.

If the owner answers D1 with the alternative, conflicts 1 to 3 change shape and
this spec is revised before approval.

## Revisions after approval

The spec is append-only. Each row says what changed and on whose words.

| # | Date | What was wrong or missing | Change | Approved by |
|---|---|---|---|---|
| R1 | 2026-11-29 | Conflict 2 above proposed "`ax web --help` fails" as the check for a headless binary. It does not work: the headless `ax web --help` prints the normal help and exits 0. Found on the installed binary before any code was written. | A build without the `web` feature prints `ax <version> (headless)` for `ax version`; `ax --version` is unchanged. The check is "`ax version` ends in `(headless)`". `install-slim.sh` treats a binary as a full ax when it does not say headless **and** has `ax server` (a headless build from before this change has neither). Scenario A2's first sentence is replaced by A7. | Owner, on the question "Which check should replace it": "`ax version` says headless (Recommended)" |
| R2 | 2026-11-29 | Files that name the headless feature set or use `ax server --help` as the full-build test were missing from Scope. | Added to Scope: `install-slim.sh` and its copy `site/public/install-slim.sh`; `tools/ax-admin-e2e.sh`; `tools/gauntlet-ax-admin.sh`, `tools/gauntlet-graph-history.sh`, `tools/gauntlet-preflight-quality.sh` (feature list only). | Not separately approved: same decision (D3, R1) applied to files the draft had missed. Listed here so the owner can object. |
| R3 | 2026-11-29 | D2 (admin) said the story's branch for a build without replication "is removed". Row D3 (admin) still needs that branch. | The branch stays and now means "a build without the `replication` feature". The switch is renamed from `AX_E2E_FULL_BUILD` to `AX_E2E_REPLICATION`. | Not separately approved: keeps a check the spec itself asks for. |

| R4 | 2026-11-29 | "Tests (named)" planned new tests for behavior the existing suites already check, and placed two in the wrong crate. | No duplicate is written. B3's answer: existing `status_before_setup_says_nothing_is_set_up`; the new `status_without_setup_writes_nothing` checks only that no file appears, and lives in `crates/ax-replication-setup/tests/tool.rs`. B8: existing unit tests `a_store_that_cannot_be_read_is_reported_before_anything_is_stored` and `credentials_use_secure_storage_without_plaintext_fallback` (`credentials.rs`, with a mock store); no new test, because one through the tool would read the owner's keychain. B9: every test in `tests/tool.rs` runs with both credentials from the environment and no store. B10: `no_answer_or_audit_row_holds_a_credential` lives in `tests/tool.rs`, at the tool, where answers, audit rows and saved files are all in reach. | Not separately approved: fewer tests than planned, each scenario still mapped. |
| R5 | 2026-11-29 | C1 as first written recalled the memory on the Replica by its cue name. Replication carries a memory but not its cue: `ax recall --cue` finds nothing on the Replica, a search by text finds it. Seen in the first green run; it is how the existing code behaves. | The test recalls by text and checks the body and that the source starts with `ax-replica:studio:knowledge:`. Scenario C1 is unchanged ("readable on the Replica under the Primary's node identity"). That cues do not replicate is reported to the owner as a finding, not changed here. | Not separately approved: the scenario text did not change. |

A7 (added by R1):

| # | Given | Then |
|---|---|---|
| A7 | A build without `web` | `ax version` prints exactly `ax <version> (headless)` and a newline. `install-slim.sh` replaces it without `--force`; a binary with `ax server` that does not say headless is refused without `--force`. |

Named test added: `version_names_the_headless_build` in
`crates/ax-cli/tests/server_command.rs`. The `install-slim.sh` rule is checked
in the gauntlet with two stand-in scripts (one that says headless, one that
has `server` and does not), kept in this folder.

## Scope

Files written, all slim ax or shared:

- `crates/ax-cli/Cargo.toml`: feature `replication = ["dep:ax-replication-setup", "ax-mcp/replication"]`; `web = ["dep:ax-web", "replication"]`; optional dependency `ax-replication-setup`.
- `crates/ax-cli/src/main.rs`: the `cfg` lines of the eight modules, of `Commands::Server`, `ServerAction`, the dispatch arm and the command-name arm; the two `use ax_web::…` lines become `use ax_replication_setup::…`; `start_replication` (D5).
- `crates/ax-cli/tests/server_command.rs`: new.
- `crates/ax-mcp/Cargo.toml`: the comment above `replication` (it says "off in the headless build").
- `slim/build.sh`, `slim/Dockerfile`, `slim/Dockerfile.release`, `slim/README.md`, `.github/workflows/ci.yml`, `.github/workflows/release.yml` (D3).
- `crates/ax-admin/web-ui/e2e/admin.spec.ts`: the comment and the headless branch of the replication story.
- `.agents/rules/slim-ax-only.mdc`, `.agents/rules/rebuild-headless-and-admin-after-feature.mdc`: only the lines named above, only after the owner's words.
- Docs, in the same change: `site/src/content/docs/reference/cli.md` (the "In headless ax" table and the `ax server` section), `guides/headless-ax.md` (the Included / Left out table), `guides/remote-admin.md` (the sentence under "This node"), `guides/standalone-ax.md` and `guides/phase-out.md` where they call the node full-ax only, `README.md`.

Not written: `crates/ax-web`, `crates/ax-desktop-client`, the eight
`server_*.rs` files, `crates/ax-replication-setup/src`, `crates/ax-db`,
`crates/ax-usage`, `crates/ax-admin/web-ui/src`. No migration, no new table,
no new third-party dependency, no new tool, no new admin page.

If step 1 of the work shows that one of the eight files needs an edit to
compile without `ax-web`, work stops and the owner is asked.

## Behavior

"Headless" below means `--no-default-features --features "minimal-grammars mimalloc replication"`.

### A. Build and command line

| # | Given | Then |
|---|---|---|
| A1 | The headless binary | `ax server --help` exits 0 and lists exactly `init`, `run`, `discover`, `sync`, `apply`, `status`. |
| A2 | The headless binary | `ax web --help` exits non-zero with `unrecognized subcommand 'web'`. `cargo tree` of the headless feature set has `ax-replication-setup` and has neither `ax-web` nor `ax-desktop-client`. |
| A3 | A build with `--no-default-features --features "minimal-grammars mimalloc"` (no `replication`) | It compiles. `ax server` is an unrecognized subcommand. The remote server does not list `ax_replication`. |
| A4 | The full feature set | `cargo metadata` resolves `web` to include `replication`. The command, its options and their defaults (`127.0.0.1:9070`, push port 9072) are the same source as before. |
| A5 | `ax server init --config c.json --role primary --cluster k --project p --path <root>` where `c.json` exists | Exits non-zero and leaves `c.json` unchanged (existing behavior; "will never overwrite"). |
| A6 | `ax server run --config c.json --managed` without `AX_COMMAND_CENTER_NODE_CONTROL` | Exits non-zero with `managed node control credential is missing`. |

### B. Remote server (`ax mcp remote serve` from the headless binary)

| # | Given | Then |
|---|---|---|
| B1 | A credential with the project admin grant asks `tools/list` | `ax_replication` is listed. The server's own facts report `"replication": true`. |
| B2 | A credential with neither the admin grant nor `admin:nodes` | `ax_replication` is not listed, and a call is refused as for an unknown tool (SPEC-C rule 1, unchanged). A client with `admin:nodes` and no admin grant gets every action except `credential` and `start` as a replica. |
| B3 | `ax_replication {}` on a project with no setup | `{"settings": null, "running": false, …}`; nothing is started, no file is written. |
| B4 | `{"action":"start","role":"primary","port":0}` | A free port of 1024 or higher is chosen; `ax server run --managed` runs as a child of its own lifetime; the answer carries the credential once; a following `status` has `running: true` and no credential. |
| B5 | `stop`, then `start`, then `credential`, then `remove` | As SPEC-C rules 1 to 7, unchanged. After `remove`, `status` is as in B3 and the saved settings file is gone. |
| B6 | A setup is saved and enabled, and the remote server is restarted | The service runs again without a call (D5). When its port is taken, the server still starts and logs `replication automatic startup failed: Replication service port is already in use`. |
| B7 | The server process is not named `ax` (for example a test binary) | The tool is not listed (existing gate `setup::executable`). |
| B8 | No usable OS credential store and no credential variables, `start` is called | The call fails with `The OS credential store on this machine cannot be used, so replication cannot be set up here`. Nothing is saved, nothing is started. |
| B9 | Both credential variables are set (container) | `start` and the restart in B6 work without an OS credential store (D4). |
| B10 | Any answer, audit row or log line from B1 to B9 | Holds no replication credential and no control credential, except the one answer in B4 and the answer of `credential` to an admin. |

### C. Two headless nodes

| # | Given | Then |
|---|---|---|
| C1 | Primary and Replica, both the headless binary, two temporary projects on one machine; a memory is stored on the Primary; the Replica runs `ax server apply` | The memory is readable on the Replica under the Primary's node identity. A rule and a skill of the Primary are staged for review and are not active. |
| C2 | The Replica presents a wrong credential | The Primary refuses; the Replica's database is unchanged; `ax server status` reports the failed attempt. |
| C3 | A Replica that is a full ax 10.1.x and a Primary that is the headless binary, or the reverse | Not tested here: the full ax may not be built or run. The wire format is the same source, so this is stated as unverified. |

### D. Admin

| # | Given | Then |
|---|---|---|
| D1 | ax-admin connected to a headless server, Settings, Replication | The card **This node** is shown above the trusted nodes. Status says "Can run on this server". |
| D2 | The browser story "replication: an admin makes this node a Primary, reads its credential, stops, starts and removes it" | Passes against the headless binary. Its branch "the headless build has no replication" is removed. |
| D3 | ax-admin connected to a build from A3 | The card is absent and the trusted nodes are shown, as today. |

## Must not change

- Protocol 3 on the wire, the dataset whitelist, the per-origin namespaces.
- The saved files `.ax/command-center-node.json`, `.ax/command-center-node-runtime.json`, `.ax/command-center-node.lock`, and the two environment variable names. A setup made earlier by a full ax is found and controlled.
- The bytes of the eight `server_*.rs` files, of `crates/ax-web` and of `crates/ax-desktop-client` (`git diff --stat` shows none of them).
- Who may call `ax_replication`, and that a Replica is connected only with the admin grant.
- The 47 unit tests in the server modules, `crates/ax-replication-setup/tests/tool.rs` and `replication_is_offered_only_where_it_can_run_and_only_to_the_right_credentials` in `crates/ax-mcp/tests/remote_admin.rs` pass unmodified.
- The headless build never depends on `ax-web` or `ax-desktop-client`.
- `ax web`, `ax share`, `ax desktop`, `ax ship --watch` and `ax upgrade` stay out of the headless build.

## Failure model

| Way this can hurt | What catches it |
|---|---|
| A credential leaks into an answer, the audit table or the server log | B10: a test that greps every answer and audit row of a full start, stop, credential, remove run for both secrets; the same grep over the log of the real run |
| The service listens on a public interface without the owner choosing it | B4: default bind stays loopback; a test that `start` without `advertise` binds `127.0.0.1` only |
| Two processes start the same service (the IDE's `ax serve --mcp` and the remote server, D5) | The existing operation lock; a test that two concurrent `auto_start` calls leave one child |
| The remote server stops and leaves a service nobody controls | By design the service outlives its starter; B5 and B6 show a restarted server finds and stops it |
| `ax` is replaced while the service runs (the install step copies a new file) | The running service keeps the old program until restarted. Stated in the evidence and added to the rebuild rule's restart step, after the owner's words |
| The full ax no longer compiles because of the gate move | A4 checks the feature graph only. A compile of the full feature set happens in CI on the pull request, not on this machine. Until then: unverified |
| A project database with an open integrity finding is replicated | Not covered. Known limit; see "Not in this spec" |
| A build without `replication` regresses | A3, kept as a CI check |

## Not in this spec

- **The launch agent.** On 2026-11-29 `dev.ax.remote-local` was not loaded and port 7081 did not answer. That is a state of this machine, fixed by loading the agent, not by code.
- **The database finding.** `.ax/integrity.json` reports one file-contents row without a file row and an uncheckpointed write-ahead log; the server logs `background watch skipped: database incident. Run ax db repair`. `ax db repair` is the owner's call.
- Replication of agents, schedules and runs: slice 10 of [agent-orchestration](../agent-orchestration/PLAN.md), which builds on this.
- Primary election or failover.
- A credential store for containers other than the two variables (D4).
- Starting the Command Center's remote host: the full ax did that in the same start-up call (`ax_web::replication_setup::auto_start`); it is old ax and is not taken over.
- Any change to the Replication page of ax-admin.

## Tests (named)

New, `crates/ax-cli/tests/server_command.rs`:

- `server_help_lists_the_six_actions` (A1), compiled with `replication`
- `server_is_unknown_without_the_replication_feature` (A3), compiled without it
- `init_refuses_to_overwrite_a_configuration` (A5)
- `managed_run_without_its_control_credential_is_refused` (A6)
- `two_nodes_apply_a_memory_and_stage_policy_for_review` (C1)
- `a_wrong_credential_changes_nothing_on_the_replica` (C2)

New, `crates/ax-mcp/tests/remote_admin.rs` (behind `replication`):

- `status_without_setup_writes_nothing` (B3)
- `no_answer_or_audit_row_holds_a_credential` (B10)

New, `crates/ax-replication-setup/tests/tool.rs`:

- `start_without_advertise_binds_loopback_only` (failure model)
- `concurrent_auto_starts_leave_one_service` (failure model, D5)
- `start_without_a_credential_store_saves_nothing` (B8)
- `credentials_from_the_environment_need_no_store` (B9)

Existing, run unmodified under the headless feature set: the 47 unit tests of
the server modules, `tests/tool.rs`, the remote admin tests (B1, B2, B4, B5,
B7). A new test that passes at once is proven with a throwaway mutant and
recorded as pre-existing behavior.

Browser: the replication story in `crates/ax-admin/web-ui/e2e/admin.spec.ts`
through `tools/ax-admin-e2e.sh`, against the headless binary (D1, D2), on the
sandbox port, never on 58784.

Checks that are not tests: `cargo tree` for A2, `cargo metadata` for A4, `git
diff --stat` for the unchanged files.

## Setup plan

- Isolation: a branch `feat/headless-replication` created in place with `git switch -c`, so the owner's uncommitted changes in `crates/ax-mcp` stay in the tree the tests run on. No worktree: it would lack those changes. No commit unless the owner asks.
- New dependencies: none from outside the workspace. `ax-replication-setup` becomes an optional dependency of `ax-cli`.
- Builds, each asked for separately with its disk estimate, output removed afterwards and the freed space reported:
  1. `cargo test --no-default-features --features "minimal-grammars mimalloc replication" -p ax-cli -p ax-mcp -p ax-replication-setup` (the last with `test-fake-node`).
  2. `cargo check -p ax-cli --no-default-features --features "minimal-grammars mimalloc"` for A3.
  3. `slim/build.sh native` and `ax-admin`, for the real run and for the owner to test.
  No build of the full ax, and no `cargo check` of it, on this machine.
- Gauntlet: the tests above; `cargo clippy` with warnings denied on the three crates; changed-line coverage where `cargo llvm-cov` is present; manual mutants on the gate (the tool listed without the feature, `auto_start` not called, the `web` feature no longer implying `replication`), script kept in this folder; the browser story; one real run of B4 to B6 and C1 on this machine with temporary projects; the credential grep over that run's log; the size of the headless binary before and after; review loop until a round has no findings.
- Real run and the rule: C1 and the real run start `ax server` from the headless binary. That is forbidden today and becomes allowed only with the owner's words on D2.
- Evidence: `docs/specs/headless-replication/EVIDENCE.md`.
- Stored in Ax: not yet. This draft is a file only; the project instructions for this session switch the ax tooling off. Storing it as a draft in the spec registry is one call once that is on again.
