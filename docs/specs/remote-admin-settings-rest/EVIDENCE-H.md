# EVIDENCE: Slice H of the remaining settings

Spec: `SPEC-H.md` in this folder, with the owner's decision of 2026-11-29 ("admin must be able to do anything": option C). Date of the runs: 2026-11-29, macOS, worktree branch `feat/remote-admin-settings-h`.

## What was built

| Part | Where |
|---|---|
| The folder list, shared | `crates/ax-memory/src/vault_folders.rs` (moved out of `ax-web`); `ax-web` re-exports it |
| `ax_vault_folders`: list, add, sync, set_index, remove | `crates/ax-mcp/src/remote/vault_folders.rs`, wiring in `remote/server.rs` |
| The **Vault folders** section in the admin | `vaultModel.ts`, `pages/settingsVault.tsx` |

## What this lets an admin do, stated plainly

A credential with the project admin grant can add any absolute path of a folder the server process can read, switch importing on, and read the text files of that folder back with an archive recall. That is the owner's decision. What stands against misuse: only the admin grant (never a client token), and an audit row for every add, sync, switch and removal with the folder's path and who asked.

## Deviations from the spec

1. **Where the memories are found.** The draft said agents "can recall" imported files. Folder documents are stored in the archive: `ax_recall` finds them with `depth: "archive"` only, and preflight never injects them. The spec, the tool description, the admin and the docs now say so.
2. **No memory count in the list.** The draft listed "the number of memories that came from it". The memory store has no public count per folder; the answers of `sync`, `set_index` and `remove` give the counts of that run instead.
3. **A change of one folder does not re-check the others.** The Command Center replaces the whole list and validates every folder each time, so one vanished folder blocks every change. The tool's `set_index` and `remove` change one entry and save; `add` validates the whole list, as the Command Center does.
4. **The last sync time is not shown.** The Command Center keeps it in the memory of its own process; the server does not have it.

## Runs

| Layer | Command | Result |
|---|---|---|
| Command Center after the move | `cargo test -p ax-web` | 359 passed, 0 failed (the same tests as before the move) |
| Memory crate | `cargo test -p ax-memory --lib` | 62 passed |
| Vault tool | `cargo test -p ax-mcp --lib remote::vault_folders` | 3 passed (new) |
| MCP unit tests | `cargo test -p ax-mcp --features replication --lib` | 371 passed |
| Remote server | `cargo test -p ax-mcp --features replication --test remote_admin --test remote_mcp` | 35 and 19 passed (1 new); 34 without the replication feature |
| Admin, Rust | `cargo test -p ax-admin` | 20 and 34 passed |
| Admin UI, unit | `npm test` in `crates/ax-admin/web-ui` | 261 passed (6 new) |
| Types | `npm run typecheck` | clean |
| Lint | `cargo clippy -p ax-mcp -p ax-memory -p ax-web --features ax-mcp/replication --tests -- -D warnings` | clean |
| Format | `rustfmt --check` | clean on the files of this slice; two differences remain in `remote/server.rs` that are on `origin/main` as well |
| Browser story, release full build | `tools/ax-admin-e2e.sh` without the step named below | 23 of 23 passed |
| Browser story, headless server | same, headless `ax` | 23 of 23 passed |
| Mutation | `python3 tools/remote_admin_settings_mutants.py "H: "` | 19 of 19 killed |
| Look | A screenshot of the section with one imported folder, read by eye | one spacing defect fixed |

RED was observed before the code: the remote test failed with "Tool is unavailable remotely", the UI model test with a missing module.

Two things in the first runs were mine to correct, and neither weakened a check: the remote test searched recall with the secret word itself, which the "no match" answer echoes back, so it now searches by another phrase; and one mutant did not compile, so it was replaced by one that does (a name used twice in another case) and is killed.

## After the rebase

`origin/main` moved by 66 commits while this slice was built, among them a rewrite of the tools list in `remote/server.rs`. The slice was rebased; one conflict in that file was resolved by taking main's code and adding the vault tool to it again. On the rebased tree: format clean (main's own differences are gone), lint clean, MCP unit 371, remote 35, 19 and 34, admin 20 and 34, Command Center 359, UI 261, all passing. The browser story on a new release build passed 23 of 23 in two of three runs; the third stopped in the step "A6, E9" on a focus check of the Connections dialog, the same check that failed once in slice C and that this work does not touch.

Main's rewrite had left four mutants of earlier slices pointing at text that no longer exists (one of them stale since slice E, my own miss). They are repaired; a check that every mutant's target occurs exactly once now passes for all 151, and the four repaired ones are killed.

## Failure model, checked

| Guard | Test |
|---|---|
| Only the admin grant | `vault_folders_are_managed_by_the_admin_grant_and_every_change_is_recorded`: the context key and the write key are refused for `list` and for `add`, nothing is saved, nothing is imported |
| A folder is never added unnoticed | the same test reads the audit table: nine rows in order, the path in the row of the add, `via: remote-mcp`, and a refusal per weaker credential |
| The Command Center's rules hold | relative path, missing folder, a file, a bad name, an empty name, a name used twice in another case: each refused, the list file unchanged |
| The two sides read one list | the test reads the saved list back through `ax_memory::vault_folders::load` |
| Memories follow the list | imported text is found; after indexing off and after remove it is not; the file on disk stays |
| A vanished folder is shown as such | `exists: false` in the remote test and a unit test |
| `ax web` unchanged | its 359 tests pass after the move |

## Not covered

- **A change that outlives its request.** The change runs in its own task, by construction; no test cancels a request during an import.
- **Two changes at once through the server**, and a change from the Command Center at the same moment. The per-project lock is the one unit-tested in slice E; the two processes do not share a lock, only the atomic write of the file.
- **A large or deep folder.** Every import ran on one small file. The limits of the import (file size, file count) are the memory crate's and were not exercised.
- **Windows paths.** The form accepts `C:\...` and `\\server\share`; nothing ran on Windows.
- **The 64-folder limit through the server** is covered by the Command Center's own unit test of `validate`, not by a remote test.
- **The focus-light step of the browser story** fails on `origin/main` without this slice and was left out with `--grep-invert`.
- **The owner's own admin** on port 58784 was not restarted on this build.
- The full mutation run (151 mutants) was not repeated; the 19 of this slice ran, plus the one slice F mutant whose line moved. No independent verification, no fuzzing, nothing on Linux.
