# Evidence: Phase 2, the task survives a compaction

Built on 2026-12-24 after the owner's "ga door met fase 2", in a cloud sandbox with no agent installed. This note says what the spec asked, what is there, and what is not shown.

## What the spec asked and what is there

| The spec | What is there |
|---|---|
| On `PreCompact`, `context-hook` also notes the session and its feature. | `ax context-hook` writes a capture to `.ax/ctx-captures.json`: the chat's id, its branch, the commit `HEAD` names, the folder, the event, the time, and the turn it was in with its request (redacted, one line, at most 600 characters). `PreCompact` and the `SessionStart` with source `compact` after it are one capture. A cleared or resumed chat leaves none. The newest 32 are kept. |
| The first preflight or prompt hook after the reset returns `<ax_recovery>`: the request, what is open, the decisions and the owner's standing instructions of this session, from the kept turns and the `ax_session` notes. | `crates/ax-mcp/src/recovery.rs` builds it. The request the chat was on, with whether it got an outcome. Open questions, decisions and the objective from the chat's `ax_session` notes. The directives the person stated in the chat's kept turns, in their words. The chat's last five turns with an outcome, oldest first. |
| Sent once, at most 4,000 characters. | The capture is claimed when the block is built, in one file both routes read. So the prompt hook and the agent's own preflight of the same prompt give it once between them. A test builds the block from 40 long turns and 24 long notes and checks the length at 4,000, 1,200 and 300 characters. |
| The block says whether `HEAD` moved since the capture. | One line: `HEAD` did not move, it moved from one commit to another, or that is not known (no git checkout, or no commit at the capture). A worktree is compared in its own folder. |
| An assistant's conclusion is marked as reported, not verified. | Every outcome line starts with `reported, not verified:`, and the block's first line says ax did not verify the outcomes. |
| Codex, Cursor and Copilot get the same block where their hooks report a compaction. | Cursor: `ax install` adds `ax context-hook` on `preCompact`. Copilot CLI: `ax context-hook preCompact` on `preCompact`; its payload names no event, so the command does. Both get the block from their own `ax_preflight`, which finds the chat by the prompt the turn hook just recorded. Codex: not built, see below. |

The phase adds no store of what a chat did. The capture holds where the chat was; everything in the block is read from the kept turns, the record of the feature (its spec, plan and step) and the `ax_session` notes when the block is built.

When MCP preflight already sends the chat's notes in `<ax_working_context>`, the block points to them and does not repeat them.

## Checks that were run

| Check | Outcome |
|---|---|
| `cargo test -p ax-usage --lib context_reset` | 7 passed (5 new) |
| `cargo test -p ax-mcp --lib recovery` | 7 passed (all new) |
| `cargo test -p ax-cli --test recovery_after_compaction` | 1 passed. It runs the real `ax context-hook`, `ax prompt-hook` and `ax preflight` on a git repository: a Claude Code compaction, the block once from the prompt hook and not again from preflight, then a Copilot CLI compaction after a new commit and the block from preflight with "HEAD moved". |

| `cargo fmt --all --check`; `cargo clippy -p ax-usage -p ax-mcp -p ax-cli -p ax-installer -p ax-memory --all-targets -- -D warnings` | Clean |
| `cargo test -p ax-mcp --release` | 886 passed, 0 failed |
| `cargo test -p ax-installer --release` | 127 passed, 0 failed |
| `cargo test -p ax-usage --release --lib` | 895 passed, 0 failed |
| `cargo test -p ax-cli --release` | 502 passed, 1 failed: `uninit_confirm::a_hook_that_cannot_be_cleaned_keeps_the_ax_directory` makes a file read-only and expects a write to fail; the sandbox runs as root |
| Site tests `docs-screenshots` and `evergreen-docs` | 11 of 12 passed; "every picture on the site is dark" needs the `sharp` package, which is not installed there |

Not run: the `ax-memory` tests (one helper there became public), the site build and the AX Admin UI tests.

## What is not shown

- **No real compaction.** Every test feeds the hook a payload written by hand. That Claude Code, Cursor and Copilot CLI send these payloads is taken from their documentation, not seen.
- **The measure.** "Prompts after a compaction that restate the task" needs the owner's sessions, before and after. `measure-on-real-sessions` asks for that replay before this is called better; it has not run.
- **Cursor's hook name.** `preCompact` is the name ax's own hook code already expected for Cursor. Cursor's documentation page could not be read from the sandbox (it redirected to another host), so the name is not confirmed there.
- **Copilot CLI.** GitHub's hook reference lists `preCompact` with `sessionId`, `cwd` and `trigger`; that page was read. Whether an older Copilot CLI accepts a hook file that names this event was not tried.
- **Codex is left out.** ax installs no turn hook for Codex, so nothing ties a Codex compaction to the chat that later calls preflight, and its chats reach ax only through the import, under another id. Its hook documentation could only be read as a summary. A block for Codex needs a turn hook first.
- **A compaction in the middle of a turn.** The spec gives the block to the next preflight or prompt hook. After an automatic compaction the agent goes on with the same turn, and neither runs until the person's next prompt. Claude Code adds what a `SessionStart` hook prints to the context, so `ax context-hook` now prints the block at once on `SessionStart` with source `compact`, and the next prompt gets none. This is outside the spec's text. It was built on 2026-12-24 after the owner answered the open question with "jij neemt mijn beslissingen." (you take my decisions); the choice was the assistant's. The end-to-end test replays it with a hand-written payload. No real Claude Code compaction was observed, so that Claude Code shows the printed block to the model after a compaction rests on its documentation. The block is sent whether or not the agent was in the middle of a turn.
- **Time of the hook.** The 30 ms the hooks guide gives for `context-hook` was measured before this change. On a compaction the hook now also asks git for `HEAD`, and on Claude Code's `SessionStart` after it reads the chat's kept turns to build the block; neither was timed.
- **An upgrade.** `ax upgrade` rewrites the hooks of Claude Code and Copilot CLI, so Copilot CLI gets the new entry. Cursor gets it with the next `ax install --target cursor`.
