# EVIDENCE: replication in the headless ax

Spec: [SPEC.md](SPEC.md), approved by the owner on 2026-11-29 ("Approve
D1–D5"), with revisions R1 to R5. R1 was approved by the owner ("`ax version`
says headless (Recommended)"). R2 to R5 were **not separately approved**; they
are listed in the spec for the owner to object to.

Tier 3. Independent verification: **not performed** (declared downgrade).

## Read this first: what this report can and cannot claim

1. **The source state is not a commit.** The run was made on the working tree
   of branch `feat/headless-replication` at HEAD `5116d8f1`, with 92 files
   changed against HEAD. Other sessions were editing the same checkout during
   the work (the CLI's `ui/` modules, a `welcome` command, admin bulk
   selection, a rule `first-row-open`). Their changes are in the tree that was
   tested. The files this change owns, at the time of the run (SHA-256):

   | File | Hash |
   |---|---|
   | `crates/ax-cli/src/main.rs` (also edited by another session) | `1117bacda4b8…5770d3e7f` |
   | `crates/ax-cli/Cargo.toml` | `5d55d062da50…ba1894f` |
   | `crates/ax-cli/tests/server_command.rs` | `332b37a75d63…c1c4afd0` |
   | `crates/ax-replication-setup/tests/tool.rs` | `1ac4997652f0…f9901deb` |
   | `install-slim.sh` (and its copy in `site/public/`) | `67452f46a119…62e9022` |

2. **The full ax was not compiled.** The rules forbid it on this machine. That
   `web` still brings `replication` is checked on the feature graph only
   (scenario A4). Whether the full feature set compiles is unverified until CI
   runs on a pull request.
3. **A full ax and a headless ax were not run against each other** (C3).
4. **The installed binary was not built by this work.** Another session built
   and installed `~/.local/bin/ax` and `ax-admin` at 16:24 from this tree,
   with this change in it. The browser story below ran against those two
   binaries.

## One command

```bash
sh docs/specs/headless-replication/gauntlet.sh
```

It builds (debug) into `target-replication-gauntlet` and stops at the first
failing layer. All numbers below except the browser story come from one run of
it, made after the last code edit. Toolchain: `rustc 1.100.0 (0ef1bc386
2026-11-09)`, `cargo 1.100.0`.

Result: `gauntlet: every layer passed`, exit 0.

## Layers

| Layer | Command | Result |
|---|---|---|
| Old ax untouched | `git status --short` on `crates/ax-web`, `crates/ax-desktop-client` and the eight `server_*.rs` | none changed |
| Feature graph, dependency tree | `check-features.sh` | `web` brings `replication`; the headless tree has `ax-replication-setup`, not `ax-web`, not `ax-desktop-client`. Against the tree before the change: one crate added, `ax-replication-setup v10.1.2` |
| Installer rule | `check-install-slim.sh` | 6 of 6, for `install-slim.sh` and its copy |
| CLI suite, headless with replication | `cargo test -p ax-cli --no-default-features --features "minimal-grammars mimalloc replication"` | 342 passed, 0 failed |
| CLI, headless without replication | same without `replication`, `--test server_command` | 2 passed, 0 failed |
| Setup crate | `cargo test -p ax-replication-setup --features test-fake-node` | 31 passed, 0 failed |
| Remote server | `cargo test -p ax-mcp --features replication --test remote_admin` | 34 passed, 0 failed |
| Clippy, warnings denied | `cargo clippy --no-deps` on `ax-cli` (with and without `replication`) and `ax-replication-setup`, `--all-targets -- -D warnings` | clean |
| Mutants | `mutants.sh` | 9 of 9 killed |
| Browser story | `AX_E2E_PLAYWRIGHT_ARGS='--grep-invert "nested plans\|focus lap"' tools/ax-admin-e2e.sh ~/.local/bin/ax ~/.local/bin/ax-admin` | 20 passed, among them the replication story and slice D ("Can run on this server") |

### Not clean, and why it is not this change

| What | Detail |
|---|---|
| `ax-mcp` library tests | 4 fail, with and without the `replication` feature: `budget_reset_stores_the_moment_and_undo_removes_it`, `budget_reset_rejects_a_bad_undo_and_an_unknown_action_names_the_valid_ones`, `budget_month_json_reports_the_reset_and_the_spend_before_it`, `a_budget_reset_and_its_undo_are_changes_only_an_admin_may_make` (`unknown action "reset"`). They belong to uncommitted budget work in the tree. The gauntlet therefore runs the remote-server test target, not the library tests. |
| Clippy on dependencies | `crates/ax-usage/src/session_turns.rs` has two lints (`type_complexity`, `unnecessary_sort_by`) in uncommitted work. The gauntlet uses `--no-deps`. |
| Format | `cargo fmt --check` reports one difference, in a line of `crates/ax-replication-setup/tests/tool.rs` that predates this change. Left as it is. |
| Browser story | Two steps were skipped: "nested plans" and "focus lap". Both fail on the installed admin because a row is now opened by default (another session's `first-row-open` work). Neither touches replication. |
| One flake | In an earlier full run, `archive_history_lists_the_same_graph_changes_on_every_door` failed with `database is locked`. That test uses the real home folder, and another session's tests ran at the same time. Repeated three times with replication: 7 of 7 each time. It passed in the final run. |

## Scenario to check

| Scenario | Checked by |
|---|---|
| A1 six actions | `server_help_lists_the_six_actions` |
| A2 dependency tree | `check-features.sh` |
| A3 build without replication | `server_is_unknown_without_the_replication_feature`; clippy without the feature compiles it; `replication_is_offered_only_where_it_can_run…` (existing) for the tool |
| A4 full feature set | `check-features.sh` on the feature graph. **Not compiled.** |
| A5 init never overwrites | `init_refuses_to_overwrite_a_configuration` |
| A6 managed needs its credential | `managed_run_without_its_control_credential_is_refused` |
| A7 version says headless; installer rule | `version_names_the_headless_build`; `check-install-slim.sh` |
| B1 tool compiled in and listed | `the_remote_server_of_this_build_has_the_replication_tool`; browser story (the card is shown by a headless server) |
| B2 who may call | existing `replication_is_offered_only_where_it_can_run_and_only_to_the_right_credentials`, `the_credential_and_a_replica_need_the_admin_grant` |
| B3 status without setup | existing `status_before_setup_says_nothing_is_set_up`; new `status_without_setup_writes_nothing` |
| B4, B5 start, stop, credential, remove | existing `a_service_started_by_one_process_is_seen_and_stopped_by_another`; browser story against the real `ax server run --managed` |
| B6 restart brings it back | existing `auto_start_brings_back_a_saved_service_and_respects_a_stop`; new `serve_mcp_brings_a_saved_service_back` (real binary, D5). The log line for an occupied port is **not checked**. |
| B7 process not named `ax` | existing gate; remote test fixture without the capability |
| B8 no credential store | existing unit tests with a mock store (R4). Not run through the tool. |
| B9 credentials from the environment | every test in `tests/tool.rs` |
| B10 no credential in answers, audit rows, saved files | new `no_answer_or_audit_row_holds_a_credential`. The server log of a real run was **not** searched; the browser story's own leak checks cover API keys, not these two credentials. |
| C1 two headless nodes | `two_nodes_apply_a_memory_and_stage_policy_for_review` (real binary, real HTTP) |
| C2 wrong credential | `a_wrong_credential_changes_nothing_on_the_replica` |
| C3 mixed builds | **not tested** |
| D1, D2 admin card and story | browser story, step "replication: an admin makes this node a Primary…" |
| D3 admin against a build without replication | the story's other branch exists and was **not run**: no such binary was built |
| Must not change: old ax and the eight modules | first gauntlet layer |
| Must not change: existing tests unmodified | No existing Rust test was edited; four tests were appended to `tests/tool.rs`. In the browser story the switch was renamed (`AX_E2E_FULL_BUILD` to `AX_E2E_REPLICATION`, R3) and a comment changed; no assertion changed. |
| Failure model: loopback only | `start_without_advertise_binds_loopback_only` |
| Failure model: two starters | `concurrent_auto_starts_leave_one_service`, existing `two_starts_at_the_same_moment_leave_one_service` |
| Failure model: `ax` replaced while the service runs | not a test; one sentence added to the rebuild rule |

## Red before green

The first run of `server_command.rs` was made before the gate moved, with an
empty `replication` feature: 6 of 6 failed, five with `unrecognized subcommand
'server'` and one on the version line. After the change 4 passed; the other two
failed on my own tests (colour codes in the version line; recalling by cue
name, see R5) and were corrected without touching the implementation.

Tests written after that first green run were never seen failing on their own.
Each is covered by a mutant instead:

| Test | Mutant |
|---|---|
| `serve_mcp_brings_a_saved_service_back` | M1 |
| `the_remote_server_of_this_build_has_the_replication_tool` | M3 |
| `start_without_advertise_binds_loopback_only` | M7 |
| `no_answer_or_audit_row_holds_a_credential` | M8 |
| `concurrent_auto_starts_leave_one_service` | M9 |
| `status_without_setup_writes_nothing` | **none**: it passed at once and no mutant proves it can fail |

## Mutants

Hand-written, applied by `mutants.sh`, which fails when a mutant cannot be
applied or is not noticed and restores each file from a copy.

| # | Mutant | Noticed by |
|---|---|---|
| M1 | A saved service is not started again at MCP start | test failure |
| M2 | `ax version` does not say headless | test failure |
| M3 | The tool is not compiled into the remote server | compile error |
| M4 | `web` no longer brings `replication` | `check-features.sh` |
| M5 | The server command stays behind `web` | compile error |
| M6 | The installer treats every ax with `ax server` as the full ax | `check-install-slim.sh` |
| M7 | A Primary without an advertised address listens on every interface | test failure |
| M8 | The audit row of a start holds the control credential | test failure |
| M9 | Two automatic starts do not wait for each other | test failure |

M7 to M9 break code this change does not edit.

Negative control for `check-install-slim.sh`: run against the installer with
the old rule, it exits 1 on `new-headless` ("expected removed, installer said
kept"). M6 repeats that control on every run.

## Layers skipped

| Layer | Why |
|---|---|
| Changed-line coverage | `cargo llvm-cov` is installed but needs a second, instrumented build of about the same size. The executable lines this change adds are the body of `start_replication` and the version line; M1 and M2 show both are executed and asserted. Not measured as a percentage. |
| Property-based tests | No new parser, arithmetic or serialization. |
| Supply chain | No crate from outside the workspace was added (`Cargo.lock` gains `ax-replication-setup` under `ax-cli`; the `chrono` line there comes from other uncommitted work). No audit run. |
| Randomized test order | Not run. |
| Independent verification | Not performed. |

## Size

`~/.local/bin/ax` was 33,216,464 bytes (built 15:00, without replication) and
is 34,044,832 bytes (built 16:24 by another session, with replication):
828,368 bytes more. The second build also holds other sessions' changes, so
this is an upper bound for replication, not a measurement of it.

## Findings outside this change

1. **A memory's cue does not replicate.** On the Replica `ax recall --cue`
   finds nothing; a search by text finds the memory. Existing behavior.
2. **`ax init` in the headless build installs the Command Center extension**
   (`code --install-extension ax-command-center-<version>.vsix --force`). The
   rule `slim-ax-only` forbids installing that extension. In one test this
   call hung for 34 minutes until its process was stopped by hand.
3. **`archive_history_lists_the_same_graph_changes_on_every_door` uses the
   real home folder**, so it fails when another ax is busy.
4. Without `replication`, `if-addrs` is an unused dependency of `ax-cli`
   (cargo prints a warning). It was unused in the headless build before this
   change too.

## Review rounds

| Round | By | Findings | Fixed |
|---|---|---|---|
| 1 | The author, on the finished diff and on every doc and script that names `ax server` or the headless feature set | 0 | n/a |

One round, by the author, in the same context. The review skills of the
project were not loaded: the project instructions switch the ax tooling off for
this session. This is weaker than the review loop the rules ask for.

## Environment changes made

- Branch `feat/headless-replication` created in place. **This moved the shared checkout, and with it the other sessions, onto that branch.**
- No commit. Nothing pushed.
- Build folders `target-slim` (removed by another session) and `target-replication-gauntlet` (11 GB, removed at the end; 11.2 GB freed).
- `.agents/rules/slim-ax-only.mdc` and `rebuild-headless-and-admin-after-feature.mdc` changed on the owner's words (D2, R1).
- Nothing installed, no service started outside tests and the sandboxed browser story.
