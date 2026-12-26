---
name: import-chats
description: Bring the chats of every agent on this machine (Claude Code, Codex, Cursor CLI and IDE, Copilot CLI, VS Code Copilot Chat, Gemini CLI, opencode, Antigravity, Kiro, Continue, Zed, Hermes, JetBrains AI Assistant) into ax History, adding only what is not kept yet. Use when the user asks to import, recover or backfill old chats, or when History misses work done with another agent.
triggers: ["import chats", "import my chats", "chat history import", "backfill history", "old chats", "missing chats", "codex chats", "cursor chats", "copilot chats", "gemini chats", "vscode chats"]
tags: ["history", "import"]
priority: 40
seedVersion: 2
---
# Import agent chats into ax History

ax reads the chats each agent keeps on this machine and adds the requests and answers to History. Only conversation text is read: never the agent's settings, sign-in files, skills, rules, plans or memories. One setting widens that for a project that asks: with `history.actions` set to `commands` or `edits` (off by default), ax also reads the shell commands and file edits of that project's Claude Code transcripts. Importing again adds only new chats and turns; nothing is duplicated.

## Steps

1. Preview. Run `ax history import --vendor all --dry-run` (MCP: `ax_history` with `action=sources`). It writes nothing.
2. Show the user the counts per agent: chats found, new turns, already indexed, and chats that name no ax project.
3. Import. Run `ax history import --vendor all` (MCP: `ax_history` with `action=import`, `vendor=all`). A long run on MCP answers with a `jobId`; follow it with `action=import_status`.
4. Report the numbers the import printed.

One agent only: `--vendor codex` (or `claude`, `cursor-cli`, `copilot-cli`, `cursor-ide`, `vscode-copilot`, `gemini`, `opencode`, `antigravity`, `kiro`, `continue`, `zed`, `hermes`, `jetbrains`; a comma list names several). Only recent chats: `--since "last week"`. Only one project: `--project <path>`.

Chats that ran in a folder without an ax project wait in AX Admin > History > Import, where the user assigns them to a project or drops them (MCP: `ax_history action=unassigned`, then `assign` or `drop` with the id).
