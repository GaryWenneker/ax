# EVIDENCE: Slice L, four limits lifted

Spec: `SPEC-L.md` in this folder, on the owner's word of 2026-11-29 ("admin must be able to do anything", "Yes, lift them"). Date of the runs: 2026-11-29, macOS, worktree branch `feat/remote-admin-settings-l`.

## What was built

| Part | Where |
|---|---|
| L1 `ax_plugins`: `trust`, `untrust`, and `runs` in the list | `crates/ax-mcp/src/remote/plugins.rs`, `remote/server.rs`; admin: `pluginsModel.ts`, `pages/settingsPlugins.tsx` |
| L2 `policy.agentsDir` writable: the folder moves | `crates/ax-mcp/src/settings_tool.rs`; admin: a question before the save (`renameAsk` in `settingsModel.ts`) |
| L3 `ax_knowledge_export`: `publish`, with `dry_run` and `no_push` | `crates/ax-mcp/src/remote/knowledge_export.rs`; admin: Preview and Publish in `pages/settingsKnowledge.tsx` |
| L4 `ax_server`: `status`, `stop` with `confirm: true` | `remote/server.rs`; admin: `serverModel.ts`, the Stop button in the Status section |

## What an admin credential can now do, stated plainly

- **Run a program on the server.** Trusting a process plugin makes the server start that program, with its own rights, for every matching file at the next index run. The program must already be in the project's `.ax/plugins` folder; this slice does not upload one.
- **Push the project's knowledge to a wiki** with the git credentials of the server process.
- **Move the rules folder** of the project on the server's disk.
- **Stop the server** for every project and client. Nobody can start it again through the admin.

What stands against misuse in every case: only the project admin grant (never a client token), a question in the admin before the action, and an audit row with who asked. Trusting records what the plugin runs.

## Deviations from the spec

1. **The stop is always available on a served server.** Until now the shutdown channel existed only when the server was started with a local control credential. It is now set for every `ax mcp remote serve`, so `ax_server` works there; the local control address still needs its own credential.
2. **A refused folder name is checked twice.** The settings tool validates the name with the policy engine's rule, and the function that moves the folder validates it again. A mutant that removed the first check would not have been caught by a test of the refusal alone, so the mutant used instead replaces the name by any text and is killed.
3. **`no_push` then publish.** A publish with `no_push` commits in the server's clone. A later publish finds nothing new to commit and therefore pushes nothing; the earlier commit stays unpushed. This is how the Command Center's publish behaves as well; it is not changed here and not offered as a button in the admin.
4. **Order of work.** For L4 the remote test and the code were written in one step; RED was not observed for it. Its four mutants are killed.

## Runs

| Layer | Command | Result |
|---|---|---|
| Settings tool | `cargo test -p ax-mcp --lib settings_tool` | 29 passed (3 new, 1 replaced) |
| MCP unit tests | `cargo test -p ax-mcp --features replication --lib` | 376 passed |
| Remote server | `cargo test -p ax-mcp --features replication --test remote_admin --test remote_mcp` | 37 and 19 passed (2 new, 1 rewritten); 36 without the replication feature |
| Admin, Rust | `cargo test -p ax-admin` | 20 and 34 passed |
| Command Center | `cargo test -p ax-web` | 359 passed, 0 failed |
| Admin UI, unit | `npm test` in `crates/ax-admin/web-ui` | 269 passed (8 new) |
| Types | `npm run typecheck` | clean |
| Lint | `cargo clippy -p ax-mcp --features replication --tests -- -D warnings` | clean |
| Format | `rustfmt --check` on the five changed Rust files | clean |
| Browser story, release full build | `tools/ax-admin-e2e.sh` without the step named below | 24 of 24 passed, three runs |
| Browser story, headless server | same, headless `ax` | 24 of 24 passed |
| Mutation | `python3 tools/remote_admin_settings_mutants.py "L: "` | 26 of 26 killed |
| Look | Screenshots of Plugins, Knowledge export and Status, read by eye | heading spacing adjusted |

The browser story really does each thing in the sandbox: it trusts a plugin (the sandbox has its own home folder, and the test checks that it is not this computer's), renames the rules folder and back, publishes to a local bare git repository and counts the commits, and stops the sandbox server and waits until it no longer answers.

Mutants of earlier slices that this slice made wrong on purpose were removed (plugins read-only, the folder read-only, "no command in the answer") and two were repaired; every one of the 173 mutants now points at text that exists exactly once.

## Failure model, checked

| Guard | Test |
|---|---|
| Only the admin grant trusts, publishes, stops | `plugins_are_listed_and_trusted_by_the_admin_grant_only`, `knowledge_is_published_to_the_wiki_by_the_admin_grant_only`, `the_server_is_stopped_by_the_admin_grant_and_only_when_confirmed`; each refusal is in the audit table |
| The admin sees what runs before trusting | `runs` in the list and in the question; browser story |
| Trust ends when the plugin changes | unit test, remote test and browser story |
| Tests never write this computer's trust store | the remote test gives the server a temporary store and compares the real file before and after |
| A refused rename moves and saves nothing | `a_refused_rename_moves_and_saves_nothing`: `.ax`, `.git`, paths, an existing folder, a bad value next to it, a failing move next to other values |
| A publish cannot be aimed elsewhere | the remote test sends `remote` and `subdir` arguments: refused |
| The remote's address never shows | a remote with a made-up password in it: not in any answer, not in an audit row |
| The server stops only on purpose | six calls without a valid confirmation stop nothing |
| The stop is recorded | one `server.stopped` row, written before the channel is signalled |

## Not covered

- **A trusted plugin actually running.** Trust is recorded and the plugin host of the project loads it (checked); no index run was made with a trusted plugin, so no plugin program was started by these tests.
- **A real Azure DevOps wiki.** Publishing ran against a local bare repository. Authentication against a real remote, and a push that is rejected, were not exercised.
- **An index run in progress during a stop.** The stop uses the server's existing graceful shutdown, which waits for it; that was read, not tested.
- **Other clients during a stop.** One browser was connected.
- **A rename while agents use the rules.** The folder was moved in a quiet sandbox and moved back.
- **The focus-light step of the browser story** fails on `origin/main` without this slice and was left out with `--grep-invert`.
- **The owner's own admin** on port 58784 was not restarted on this build.
- The full mutation run (173 mutants) was not repeated; the 26 of this slice ran, plus the two repaired ones. No independent verification, no fuzzing, nothing on Windows or Linux.
