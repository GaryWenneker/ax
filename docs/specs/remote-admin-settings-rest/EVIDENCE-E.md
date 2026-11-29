# EVIDENCE: Slice E of the remaining settings

Spec: `SPEC-E.md` in this folder, approved by the owner on 2026-11-29. Date of the runs: 2026-11-29, macOS, worktree branch `feat/remote-admin-settings-e`.

## What was built

| Part | Where |
|---|---|
| E1 `policy.sync`, `policy.requireReview`, `policy.storage`, read-only `policy.agentsDir` | `crates/ax-mcp/src/settings_tool.rs`, section **Policy** in the admin |
| E2 `ax_knowledge_export`: status, export, validate | `crates/ax-mcp/src/remote/knowledge_export.rs`, wiring in `remote/server.rs`, section **Knowledge export** (`pages/settingsKnowledge.tsx`, `knowledgeModel.ts`) |
| E3 Neural status in the Status section | `neuralModel.ts`, `pages/settings.tsx`; `ax_neural_status` added to the tools of the admin grant |

## Deviations from the spec

1. **How policy settings are written.** The spec names `ax_policy::write_project_policy_sync` and its siblings. Built: the settings tool edits the same keys of `ax.json` itself (`policySync`, `policy.requireReview`, `policy.storage`) in the one write it already does. Reason: all values of one `set` are then saved together or not at all, which the spec asks for; three separate writers could save one and fail on the next. The tests read the result back through `ax_policy` to show both agree.
2. **Neural status had to be offered.** The spec says the section shows what `ax_neural_status` reports "when the server offers that tool". The remote server offered it to nobody. It is now offered to the admin grant, read-only. Its answer holds no path and no secret (checked by a remote test).
3. **A new internal dependency.** `ax-mcp` now depends on `ax-db` for the graph queries the export needs. It is a workspace crate that `ax-core` already brought in; no external crate was added.
4. **No code moved.** The export and policy logic already lives in `ax-core` and `ax-policy`, so nothing was moved out of `ax-web` and its handlers are untouched.
5. **Refusals in the audit.** "Every refusal" is built as: a call by a credential without the admin grant is recorded as `knowledge.denied` with the action name. A refusal for another reason (bad argument, folder outside the project, export already running) is answered but not recorded.

## Runs

| Layer | Command | Result |
|---|---|---|
| Settings tool | `cargo test -p ax-mcp --lib settings_tool` | 27 passed (6 new) |
| MCP unit tests | `cargo test -p ax-mcp --features replication --lib` | 365 passed (4 new for the export tool) |
| Remote server | `cargo test -p ax-mcp --features replication --test remote_admin --test remote_mcp` | 33 and 19 passed (2 new); also 32 without the replication feature |
| Admin, Rust | `cargo test -p ax-admin` | 20 and 34 passed |
| Admin UI, unit | `npm test` in `crates/ax-admin/web-ui` | 252 passed (7 new) |
| Types | `npm run typecheck` | clean |
| Lint | `cargo clippy -p ax-mcp --features replication --tests -- -D warnings` | clean |
| Format | `rustfmt --check` | clean on the lines of this slice; the differences that remain in `ax-mcp` are on `origin/main` as well |
| Browser story, release full build | `tools/ax-admin-e2e.sh` without the step named below | 21 of 21 passed |
| Browser story, headless server | same, `ax` built with `--no-default-features --features "minimal-grammars mimalloc"` | 21 of 21 passed; the export and the neural status work there too |
| Mutation | `python3 tools/remote_admin_settings_mutants.py "E: "` | 24 of 24 killed |
| Look | Screenshots of Policy, Knowledge export and Status, read by eye | no defect seen |

RED was observed for each group before its code. One mutant survived the first run (the folder check before an export): the export code refuses an outside folder by itself, so only the wording depended on that line. The remote test now asserts the wording, and the mutant is killed.

Two existing remote tests list the tools of the admin grant exactly; `ax_knowledge_export` and `ax_neural_status` were added to that list, and the count of settings went from 14 to 18.

## Failure model, checked

| Guard | Test |
|---|---|
| A weaker credential cannot export or read the neural status | `knowledge_export_is_for_the_admin_grant_and_names_no_server_path`, `neural_status_is_read_by_the_admin_grant_only` |
| The rules folder is never moved | `the_rules_folder_is_shown_and_never_moved` |
| A bad policy value saves nothing | `a_bad_policy_value_names_the_key_and_writes_nothing` |
| An export stays in the project | remote test with `../outside`; unit test of `status` with `..` and an absolute path |
| No server path in an answer or audit row | the remote test scans every answer and every audit row for the project folder; `a_message_never_names_the_project_folder` |
| One export per project | `a_second_export_of_one_project_waits_for_nothing_and_is_refused` (the lock itself) |
| `ax web` unchanged | no file of `ax-web` was changed |

## Not covered

- **An export that outlives its request.** The export runs in its own task, by construction; no test cancels a request during an export, and no mutant checks it.
- **Two exports at once through the server.** The lock is unit-tested; two concurrent calls against a running server were not made.
- **A large project.** Every export ran on a one-file project; duration and memory on a real index are unknown. The export loads every node and edge into memory, as the Command Center does.
- **The `ax.json` alias.** The settings tool reads and writes `ax.json` only; a project that uses the alias file name is not handled, for these settings or the older ones.
- **The focus-light step of the browser story** fails on `origin/main` without this slice and was left out with `--grep-invert`.
- **A disk-full incident during the runs.** Two browser runs failed because the disk was full (135 MB free). I removed the build cache of the old slice A to C worktree (37 GB, `/Users/gary/io/ax-wt/admin-settings/target-dev`); the runs passed afterwards.
- **The owner's own admin** on port 58784 was not restarted on this build.
- The full mutation run (121 mutants) was not repeated; only the 24 of this slice ran. No independent verification, no fuzzing, nothing on Windows or Linux.
