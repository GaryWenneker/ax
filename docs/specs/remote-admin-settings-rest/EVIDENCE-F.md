# EVIDENCE: Slice F of the remaining settings

Spec: `SPEC-F.md` in this folder, approved by the owner on 2026-11-29. Date of the runs: 2026-11-29, macOS, worktree branch `feat/remote-admin-settings-f`.

## What was built

| Part | Where |
|---|---|
| F1 `ax_plugins`: the plugins of the project, read-only | `crates/ax-mcp/src/remote/plugins.rs`, wiring in `remote/server.rs` |
| The **Plugins** section in the admin | `pluginsModel.ts`, `pages/settingsPlugins.tsx` |
| No Sharing section (slice G dropped, as approved) | the Status section names it under "Managed on the machine itself" |

## Deviations from the spec

1. **The chat id is accepted.** The spec says the tool takes no argument. The remote server adds a `session` property to every tool, so a client may send it; the tool ignores that one key and refuses every other. The same flaw was in `ax_knowledge_export` from slice E (it refused a call that carried `session`); that is fixed here, with a test.
2. **A new internal dependency.** `ax-mcp` now depends on `ax-plugins`, a workspace crate that `ax-extraction` already brought in, also in the headless build. No external crate was added.
3. **Order of work in the UI.** The model `pluginsModel.ts` and its tests were written together, not test first. The four mutants on that file are all killed.

## Runs

| Layer | Command | Result |
|---|---|---|
| Plugins tool | `cargo test -p ax-mcp --lib remote::plugins` | 3 passed (new) |
| MCP unit tests | `cargo test -p ax-mcp --features replication --lib` | 368 passed |
| Remote server | `cargo test -p ax-mcp --features replication --test remote_admin --test remote_mcp` | 34 and 19 passed (1 new); 33 without the replication feature |
| Admin, Rust | `cargo test -p ax-admin` | 20 and 34 passed |
| Admin UI, unit | `npm test` in `crates/ax-admin/web-ui` | 255 passed (3 new) |
| Types | `npm run typecheck` | clean |
| Lint | `cargo clippy -p ax-mcp --features replication --tests -- -D warnings` | clean |
| Format | `rustfmt --check` | clean on the lines of this slice; two differences remain in `remote/server.rs` that are on `origin/main` as well |
| Browser story, release full build | `tools/ax-admin-e2e.sh` without the step named below | 22 of 22 passed |
| Browser story, headless server | same, headless `ax` | 22 of 22 passed; the plugins list works there too |
| Mutation | `python3 tools/remote_admin_settings_mutants.py "F: "` | 11 of 11 killed |
| Look | A screenshot of the section with one plugin, read by eye | no defect seen |

RED was observed for the remote test before the tool existed (403, tool unavailable).

## Failure model, checked

| Guard | Test |
|---|---|
| A weaker credential cannot read the list | `plugins_are_listed_for_the_admin_grant_without_commands_or_paths` (context key, write key, another project) |
| No command, module file or path in an answer | the same test, with a command and arguments that hold a path and a made-up token; unit test `each_plugin_says_whether_it_may_run_and_nothing_about_the_machine` |
| A call cannot change trust | `it_takes_no_argument_and_changes_nothing`: the trust store is not written |
| Trusted and untrusted are told apart | unit test with a temporary trust store; a changed plugin loses its trust |
| `ax web` unchanged | no file of `ax-web` was changed |

## Not covered

- **A trusted plugin through the server and in the browser.** The remote test and the browser story only show untrusted plugins: trusting one would write to the trust store of this computer (`~/.ax/plugin-trust.json`). Trusted and untrusted are told apart in a unit test with a temporary store.
- **The focus-light step of the browser story** fails on `origin/main` without this slice and was left out with `--grep-invert`.
- **The owner's own admin** on port 58784 was not restarted on this build.
- The full mutation run (132 mutants) was not repeated; the 11 of this slice ran, plus the one slice E mutant whose line changed. No independent verification, no fuzzing, nothing on Windows or Linux.
