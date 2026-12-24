# Evidence: Phase 3, what a turn did

Built on 2026-12-24 after the owner's "Continue", in a cloud sandbox. This note says what the spec asked, what is there, what was measured and what is not shown.

The phase needs decision 1 of the spec ("May ax keep commands and edit spans from an agent's transcript?"). The owner has not decided it. The phase is built to its proposal, which the spec says holds until he decides: opt-in per project, off by default, commands before edits.

## What the spec asked and what is there

| The spec | What is there |
|---|---|
| Off by default: `history.actions` is `off`, `commands` or `edits`. | A project setting in `ax.json`, set with `ax settings set history.actions=commands` or in `ax_settings`. Anything else than those three words is off. `edits` includes commands. |
| `commands`: the importer and the stop hook keep shell commands from an allowlist of build, test and version-control tools, each on one line, with the exit status. | `crates/ax-memory/src/intel/actions.rs`. The Claude Code stop hook reads the last 4 MiB of the transcript the hook names; the chat import reads the whole transcript of a Claude Code chat it places in the project. A shell call is split into its commands. A command is kept when its program is on the list (`cargo`, `npm`, `make`, `pytest`, `git`, `gh` and about fifty more), as one line with secrets masked, in `.ax/intel/commands.jsonl`. A call is kept once, however often its transcript is read. |
| The exit status. | The status is that of the shell call. A command gets it only where the shell's rules leave no doubt: the only command of a call, the last after `;`, every command of an `&&` chain that ended in 0. A command piped into another, run in the background or joined by `\|\|` is kept with status `unknown`. A call with a loop, a branch or a group is not read at all. |
| A handoff names the checks that passed and failed, from the exit status and not from what the agent said. | `ax intel feature <name>` (`ax_intel` `feature`) ends with the feature's checks: each test, build or lint command of its branch by its last run that has a status of its own. |
| `ax how <tool>` lists how a tool was run in this project. | `ax how cargo`: each distinct command line with its runs and how many passed and failed. Also `ax_intel` `how`. |
| `ax fix <error text>` lists the command that succeeded after the same failure. | `ax fix mismatched types`: kept failures whose error lines share most words with the text, each with the next run of the same check that passed in that session, and the files the session's turns changed in between. Also `ax_intel` `fix`. For this, up to three lines of a failed command's output that name the failure are kept, 200 characters each, secrets masked. |
| Neither proposes a destructive command. | A command that deletes, overwrites, rewrites history or publishes is never kept (`git reset`, `git push --force`, `git clean`, `git checkout -- file`, `cargo clean`, `npm publish`, `make deploy`, `gh pr merge` and the like), and a kept line is checked again before it is shown. The check is by words and errs to dropping. |
| `edits`: the path and the bytes an edit replaced are kept for 30 days. | `.ax/intel/edits.jsonl`: for `Edit` and `MultiEdit` the replaced text, for `Write` the file as it was. Files inside the project only, never a file whose name says it holds secrets (`.env`, `*.pem`, `*.key`), at most 64 KiB of one edit, secrets masked, 30 days. |
| `ax restore <path>` shows what an agent overwrote before a commit. It prints; it never writes the file. | `ax restore src/import.rs`: the replaced text of each kept edit, newest first, with whether the edit is after the file's newest commit. Also `ax_intel` `restore`. No code path of it writes the file. |
| A symbol knows the turns that changed it; `ax_node` can name the sessions, decisions and corrections behind a function. | With `edits`, `ax_node` ends each symbol with the turns whose edits wrote lines it still holds: the time, the session, the kept turn with its request, and whether that request was a correction. The tie is by content: an edit keeps a fingerprint of each line it wrote, and counts for a function with two of them in its source now. Decisions are not named. |

## Measured on a real transcript

The reader was run on the Claude Code transcript of the cloud session that built this phase (counts only; nothing of it is in the repository).

| | |
|---|---|
| Shell calls in the transcript | 401 |
| Calls with at least one kept command | 106 |
| Kept commands | 236 (129 `git`, 86 `cargo`, 17 `gh`, 4 `node --test`) |
| Checks (test, build, lint) among them | 90 |
| Checks with a status of their own | 16, all passed |
| Checks kept as `unknown` | 74 |
| Failed commands with a sure status | 0 |
| Edits seen | 13, all new files |

Two things follow, and both are limits of the idea and not of the code:

- **18% of the checks have an exit status of their own.** That session piped almost every check through `grep` or `tail`, and the shell then reports the last command's status. The session had failing tests; none shows as a sure failure. A handoff built from exit status alone says little for a session that works this way. What would raise the share is not in the spec: a rule that tells agents to run a check unpiped or after `set -o pipefail` (which this reader honours), or reading the test runner's own summary line as a second, weaker source.
- **Edits made through the shell are not seen.** That session changed files with scripts run in the shell; only its 13 `Write` calls are edits to the reader.

## Checks that were run

| Check | Outcome |
|---|---|
| `cargo fmt --all --check`; `cargo clippy -p ax-memory -p ax-usage -p ax-mcp -p ax-cli --all-targets -- -D warnings` | Clean |
| `cargo test -p ax-memory --release` | 443 passed, 1 failed: `folder_sync` test `s7` expects a file without read permission to be unreadable; the sandbox runs as root. 17 of the passes are new, in `intel::actions` |
| `cargo test -p ax-usage --release --lib` | 892 passed, 0 failed (2 new: the import keeps commands for a project that asks, and reads no tool call otherwise) |
| `cargo test -p ax-mcp --release` | First run 877 passed, 2 failed, both caused by this change: a count of the settings, and the generated tool catalogue, which was regenerated. After that the library tests (607) and the `catalog_payload_size` and `remote_admin` tests (51) pass |
| `cargo test -p ax-cli --release` | 500 passed, 1 failed: `uninit_confirm::a_hook_that_cannot_be_cleaned_keeps_the_ax_directory`, which also only fails as root |
| `cargo test -p ax-cli --test what_a_turn_did` | 1 passed. It runs the real `ax stop-hook`, `ax settings set`, `ax how`, `ax fix`, `ax restore` and `ax intel feature` on a git repository with an invented transcript: nothing is read while the setting is off, `commands` keeps no edit, a call read twice is kept once, the forced push is not kept, the file is unchanged after `ax restore`, and the handoff stops naming checks when the setting goes off again |
| Site tests `docs-screenshots` and `evergreen-docs` | 11 of 12 passed; "every picture on the site is dark" needs the `sharp` package, which is not installed there |

The full suites ran before three style fixes clippy asked for in `actions.rs`; after them the `intel` tests of `ax-memory` (75), the library tests of `ax-mcp`, the importer tests of `ax-usage` (36), the stop hook's tests (10) and the end-to-end test were run again and pass.

Not run: the site build, the AX Admin UI tests, other crates' tests.

## What is not shown or not built

- **Only Claude Code.** The stop hook and the import read Claude Code transcripts. Codex, Cursor, Copilot CLI and the agents of Phase 1 keep their tool calls in other shapes; none is read. Copilot in VS Code runs the same stop hook; whether its transcript has the same shape was not looked at.
- **`Edit` and `MultiEdit` on a real file.** The measured transcript has `Bash` and `Write` calls only. The fields of `Edit` are read as the tool's own description names them.
- **No backfill.** A chat imported before the setting was turned on is not read again until its transcript grows: the import skips an unchanged file.
- **Decisions behind a function.** `ax_node` names sessions, turns and corrections. A memory a turn left is not joined.
- **The measure on real session starts.** With the setting off, nothing ax sends an agent changes. With it on, the feature record and `ax_node` gain lines; `measure-on-real-sessions` asks for a replay of real sessions before that is called better. It has not run.
- **Time of the stop hook.** With the setting on, the hook reads up to 4 MiB of transcript and the kept commands. That was not timed.
- **AX Admin.** The setting is in the settings schema, in the group of agent settings. The page was not opened.
- **Windows.** Paths are compared as the transcript writes them; not run on Windows.
