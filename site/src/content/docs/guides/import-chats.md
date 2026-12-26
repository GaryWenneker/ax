---
title: Import agent chats
description: Bring the chats of every coding agent on this machine (Claude Code, Codex, Cursor, Copilot, Gemini, opencode, Antigravity, Kiro, Continue, Zed, Hermes, JetBrains) into ax History, adding only what is not there yet.
---

ax History shows what you and your agents did. Chats you had before ax ran, or in an agent ax does not hook, can join it. ax reads the requests and answers each agent keeps on this machine and adds the ones History does not have yet. If you import again, ax adds only new chats and new turns. Nothing is added twice.

![AX Admin: History › Import chats, one card per agent with its new chats](/screenshots/ax-admin-detail-history-import-agents.png)

## What is read

| Agent | Where its chats are | One turn is |
|---|---|---|
| Claude Code | `~/.claude/projects/*/*.jsonl` | a request and its answer (sidechains left out) |
| Codex | `~/.codex/sessions/**/rollout-*.jsonl` (also `.jsonl.zst`), titles from `state_5.sqlite` | a task: `user_message` and `agent_message` |
| Cursor CLI | `~/.cursor/projects/*/agent-transcripts/<id>/<id>.jsonl` | a user line and the assistant lines after it |
| Cursor IDE | `Cursor/User/globalStorage/state.vscdb` (composers and bubbles) | a user bubble and the answers after it (subagent chats left out) |
| Copilot CLI | `~/.copilot/session-state/<id>/events.jsonl` (older: `<id>.jsonl`), and VS Code's `github.copilot-chat/session-store.db` | `user.message` and `assistant.message` |
| VS Code Copilot Chat | `Code/User/workspaceStorage/*/chatSessions/*.jsonl` and `emptyWindowChatSessions` | a request and its markdown answer |
| Gemini CLI | `~/.gemini/tmp/<project>/chats/session-*.jsonl` (older: `.json`) | a `user` message and the `gemini` text after it |
| opencode | `~/.local/share/opencode/opencode.db` (or under `$XDG_DATA_HOME`), opencode 1 and 2 | a user message and the `text` parts of the assistant messages after it (subagent sessions left out) |
| Antigravity | `~/.gemini/antigravity*/brain/<id>/.system_generated/logs/transcript.jsonl`, titles from `conversation_summaries.db` | a `USER_EXPLICIT` step and the `PLANNER_RESPONSE` text after it (subagent chats left out) |
| Kiro | `~/.kiro/sessions/cli/<id>.jsonl`, `~/.kiro/sessions/<workspace>/sess_<id>/messages.jsonl`, and `kiro-cli/data.sqlite3` | a prompt and the assistant text after it (subagent chats left out) |
| Continue | `~/.continue/sessions/<id>.json`, start times from `sessions.json` | a `user` message and the `assistant` text after it |
| Zed | `Zed/threads/threads.db` (`zed/threads/threads.db` on Linux) | a `User` message and the `Text` of the `Agent` messages after it (subagent threads left out) |
| Hermes Agent | `~/.hermes/state.db` and `~/.hermes/profiles/<profile>/state.db` | a `user` row and the `assistant` text after it (subagent chats and scheduled runs left out) |
| JetBrains AI Assistant | `JetBrains/<IDE>/workspace/*.xml`, agent chats from `aia-task-history/<id>.events` | a message of yours and the assistant's text after it |

`Cursor/…`, `Code/…` and `JetBrains/…` live under `~/Library/Application Support` on macOS, `%APPDATA%` on Windows and `~/.config` on Linux. Zed's threads and `kiro-cli/data.sqlite3` live under `~/Library/Application Support` on macOS, `%LOCALAPPDATA%` on Windows and `~/.local/share` on Linux. Continue, Zed and JetBrains keep no time per message, so ax spreads the messages of such a chat from the time the chat began. Windsurf keeps each conversation sealed, and ax does not open it.

![ax history today --limit 1 shows one request and the line with the cursor of the earlier page](/screenshots/cli-history-pages.png)

ax imports only what was said in the conversation. It never reads an agent's settings, sign-in files, skills, rules, plans, checkpoints, memories, tool calls, tool output or thinking. One setting widens that for a project that asks: with `history.actions` set to `commands` or `edits` (off by default), ax also reads the shell commands and file edits of that project's Claude Code transcripts; see [what a turn did](/guides/project-intelligence/). Some files are refused by name: `~/.codex/auth.json`, `config.toml` and `logs_2.sqlite`, `~/.copilot/config.json`, `~/.cursor/mcp.json`, `cli-config.json` and `agent-cli-state.json`, `~/.gemini/oauth_creds.json`, `~/.claude/.credentials*`, opencode's `auth.json`, `~/.hermes/.env` and `config.yaml`, and `~/.continue/.env`, `config.json` and `config.yaml`. ax never queries `ItemTable` in a `.vscdb` file, because it holds sign-in tokens. Vendor databases are opened read-only and immutable, and ax reads them a page or a chat at a time. A JetBrains agent chat that ran Claude Code, Codex, Copilot or opencode is left to that agent's own store, so it is not imported twice. Chat text is redacted the same way as every other turn ax keeps.

![A turn recorded by the agent hooks](/screenshots/cli-chat-turn.png)

## Where a chat lands

Each chat goes to the ax project of the folder it ran in. A chat whose folder is in no ax project waits under **Unassigned** on the same panel. From there you can assign it to a project or remove it. Imported turns carry the agent's name (`codex`, `cursor`, `copilot`, `gemini`, `claude`, `opencode`, `antigravity`, `kiro`, `continue`, `zed`, `hermes`, `jetbrains`), `source` `import:<vendor>` and `origin` `recovered`. Session ids get a prefix per agent: `cx_`, `cur_`, `curide_`, `cpl_`, `vsc_`, `gem_`, `oc_`, `agy_`, `kiro_`, `cont_`, `zed_`, `her_` and `jb_`. Claude Code keeps its own session id, so a chat the hooks already recorded matches the imported one. For the other agents, ax first looks for a session in the project that already carries the chat's own id (`external_chat_id`), for example the `copilot-<id>` session a Copilot hook registered. When it finds one, the imported turns join that session, and a request the hook already logged is not added again. Only when no such session exists does the import start a prefixed one, and it records the chat id on it.

![ax policy import --from-host copilot --dry-run: a Copilot agent found in .github/agents](/screenshots/cli-policy-import-host.png)

Copilot's prompt hook also fires for the prompts the agent sends to its own subagents. After importing a Copilot chat, ax marks the hook turns of that chat whose prompt the transcript does not have (inside the transcript's time span) as `origin` `agent`. They are never deleted, History leaves them out of the requests, and the import report says how many it marked.

![A chat with your own requests](/screenshots/ax-admin-detail-history-chat-gary.png)

## A default project for chats without one

A chat that ran outside any ax project (a VS Code empty window, a Copilot chat of the VS Code Agents window in `~/.copilot/chats/<id>`, a terminal in your home folder) has no project of its own. By default it waits under Unassigned. You can name one project that takes such chats instead, so they reach History at once:

![ax history today --all lists per day the chats of every folder with their requests and answers, and the commits](/screenshots/cli-history-period.png)

```bash
ax history default-project ~/notes     # chats without a project go to ~/notes
ax history default-project             # show where they go now
ax history default-project --clear     # park them under Unassigned again
```

The setting is `history.defaultProject` in `~/.ax/config.json`. It is off until you set it, and the folder must be an ax project (`ax init` there first). A chat written there keeps the folder it ran in as its source folder, so History still shows where it ran. Chats parked before you set it stay under Unassigned until you assign them, and a chat you assigned keeps its project.

![ax init --help](/screenshots/cli-help-init.png)

## Titles of chats without a workspace

A Copilot CLI session gets its title from the `summary` in its `session-state/<id>/workspace.yaml`. A chat of the VS Code Agents window (its folder is `~/.copilot/chats/<chat id>`) gets the title VS Code keeps for it in `<app data>/Code/agentSessionData/<chat id>/session.db`. A chat with neither is named after its first request.

![Chats ax keeps per project](/screenshots/cli-history-conversations.png)

## How far the import reached

```bash
ax history coverage           # per agent: chats in History, parked, last import
ax history coverage --json
```

`ax doctor` runs the same check as `chat_coverage` (the separate `chat_import` check says when each agent was last imported). From 10 parked chats on, the check is degraded, and `ax_preflight` adds a short `<ax_history_parked>` note with what to do: assign them, or set a default project.

![ax doctor --help: checks after any way of installing](/screenshots/cli-help-doctor.png)

## Only what is new

A ledger in `~/.ax/usage.db` (`ax_chat_import_ledger`) keeps, per chat, the last turn imported, the turn count, a hash of the turns and the file's size and time. A chat whose file did not change is skipped without reading it. A chat that grew is read after its last imported turn. If the turns before that point changed, ax checks the chat turn by turn and still adds only the turns History lacks. The first run reads everything, with no 30-day limit.

![Files changed in a chat](/screenshots/ax-admin-detail-history-chat-files.png)

## In AX Admin

Open **History**, then **Import chats**. Each agent has a card with what is new, its folder and the time of the last import. **Preview** shows every chat the import would add, in one list: the scrollbar spans all of them, and only the rows in view are read. **Import** adds them and shows its progress. The claude.ai export import is on the same panel.

![AX Admin: the preview of the chats to import](/screenshots/ax-admin-detail-history-import-preview.png)

## From the terminal

```bash
ax history import --vendor all --dry-run   # what would be added, per agent
ax history import --vendor all             # add it
ax history import --vendor codex,gemini --since "last week" --json
```

A chat under Unassigned can also be assigned from the terminal: `ax history unassigned` lists them, `ax history assign <id> --project <folder>` writes one into that project, and the chat's later turns follow it there.

![ax history --help](/screenshots/cli-help-history.png)

`--vendor` takes `all`, or one or more of `claude`, `codex`, `cursor-cli`, `cursor-ide`, `copilot-cli`, `vscode-copilot`, `gemini`, `opencode`, `antigravity`, `kiro`, `continue`, `zed`, `hermes` and `jetbrains`, separated by commas. `--sources` only counts. `--project <path>` imports only the chats of that project, and `--quiet` prints nothing. `ax history --import-chats` is the same as `--vendor all`.

![A question about a period with nothing in it](/screenshots/ax-admin-detail-history-period-fallback.png)

## From an agent

`ax_history` has the same fields:

![The files of a chat as a list](/screenshots/ax-admin-detail-history-chat-list.png)

- `action: "sources"` counts per agent: `detected`, `path`, `sessionsFound`, `newSessions`, `newTurns` and `alreadyIndexed`.
- `action: "import"` takes `vendor`, `dryRun`, `since` and `project`. It answers within 5 seconds with the report. A longer run answers with a `jobId`.
- `action: "import_status"` with that `jobId` gives the progress, then the report. With `offset` and `limit` it also gives a range of the chats the run imported, or would import.
- `action: "default_project"` shows the default project; `path` sets it and `clear: true` unsets it. The answer has `defaultProject`, `configured`, `config` and `changed`.
- `action: "coverage"` gives per agent `vendor`, `label`, `imported`, `parked` and `lastImportMs`, with `parkedTotal`, `defaultProject` and `warning`.

The `import-chats` skill tells an agent to run the dry run first, show the counts, and then import. It is part of the recommended profile (`ax init --profile recommended`).

![ax sessions repair --dry-run](/screenshots/cli-sessions-repair-dry-run.png)

## On its own

History also imports new chats without being asked. A History read in an agent, or `ax history`, starts an import of every agent at most every 5 minutes, across all ax processes on the machine. The CLI gives that run 15 seconds, and a run that does not finish continues next time.

![ax bridge import: messages, receipts, attachments and agents read from a v1 folder](/screenshots/cli-bridge-import.png)
