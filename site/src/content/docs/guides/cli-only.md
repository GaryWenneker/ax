---
title: CLI-only mode
description: Run the same ax preflight, session, turn, and graph engines without an MCP server, plugins, or daemons.
---

Use ax when your agent cannot (or must not) load an MCP server. The CLI talks to the **same shared engines** MCP uses: preflight, sessions, turns, memory, graph explore, and activity logging.

![ax sessions get with a page of three turns and the line that names the next page](/screenshots/cli-sessions-get-pages.png)

## Install instruction surfaces (no MCP configs)

```bash
# Every distinct IDE instruction surface + shared AGENTS skill
ax install --mode cli-only

# Or pick targets
ax install --mode cli-only --target cursor
ax install --mode cli-only --target vscode
ax install --mode cli-only --target windsurf
ax install --mode cli-only --target continue
ax install --mode cli-only --target claude
ax install --mode cli-only --target gemini
ax install --mode cli-only --target cline
ax install --mode cli-only --target zed   # shared AGENTS.md only
```

`--mode cli-only` never writes MCP server configs, plugins, or daemons. Claude Code and Cursor also get the same agent hooks as an MCP install (prompt hook, turn memory, read guard), which call the `ax` CLI; `AX_CLI_ONLY_NO_HOOKS=1` leaves them out.

![A turn recorded by the agent hooks](/screenshots/cli-chat-turn.png)

| Target | Files written |
|---|---|
| cursor | `.cursor/rules/ax-cli.mdc` |
| vscode / copilot | `.github/copilot-instructions.md`, `.github/skills/ax-cli/SKILL.md` |
| windsurf | `.windsurfrules` (`AX_CLI` markers) |
| continue | `.continue/rules/ax-cli.md` (no `mcpServers/ax.json`) |
| claude | `.claude/rules/ax-cli.md`, `.claude/CLAUDE.md` |
| gemini | `GEMINI.md` |
| cline / antigravity | `.clinerules` |
| zed / jetbrains / kiro / codex / hermes / opencode | `AGENTS.md` + `.agents/skills/ax-cli/SKILL.md` |
| always | `AGENTS.md`, `.agents/skills/ax-cli/SKILL.md` |

## Agent loop

![ax tool --list in a terminal](/screenshots/cli-tool-list.png)

```bash
SESSION=$(ax session start --json | jq -r .session)
TURN=$(printf '%s' "$PROMPT" | ax turn begin --session "$SESSION" --prompt-stdin --json | jq -r .turnId)
# … ax explore / ax query / ax node …
printf '%s' '{"outcome":"…","decisions":[]}' \
  | ax turn finish --session "$SESSION" --turn "$TURN" --outcome-stdin --json
```

### Session binding

Every agent-facing CLI command is bound to a registered session before it runs, just like an MCP chat, so **Logging**, **Sessions**, the call log, activity and session events fill without extra flags. The session is, in order: `--session <id>`, `AX_SESSION`, the turn an IDE hook opened, the project's current CLI session (`.ax/cli-session.json`, reused while it was used in the last 4 hours — `AX_CLI_SESSION_IDLE_MINUTES`), or a new one. A `--session` or `AX_SESSION` id that was never issued in this project is refused (`session not found in this project`) by every command except `ax preflight` and `ax session start`, which may name a new one. Its id is printed in `<ax_chat session=…>` and by `ax turn begin`. The shortest loop is therefore:

![ax turn begin --help](/screenshots/cli-help-turn-begin.png)

```bash
printf '%s' "$PROMPT" | ax turn begin --prompt-stdin --json   # opens a turn in the current session
# … ax explore / ax query / ax node …
printf '%s' '{"outcome":"…"}' | ax turn finish --outcome-stdin --json   # closes the open turn
```

**`ax preflight` is the turn boundary:** it finishes the turn still open in the session (its turn memory is written, also for research-only turns) and opens a new turn for its prompt, so an agent that only runs `ax preflight` once per turn still fills Sessions, turns and Memory. `ax turn finish --outcome-stdin` adds the outcome. `ax turn finish|fail|event|checkpoint` use the open turn when `--turn` is omitted; In multi-step work, `printf '%s' "$NOTE" | ax turn checkpoint --input-stdin` records a milestone; when the turn is never finished, its last checkpoint is what the next preflight shows of it. `AX_CLI_AUTO_TURN=0` switches the automatic turns off. An IDE hook's turn is left to the hook. `ax session start` makes its session current; `ax session end` closes it and the next command starts a new one. `ax index`, `ax sync` and `ax status` join the current session but never start one. Set `AX_AGENT=<name>` to record the agent (Claude Code, Cursor, Codex and Gemini are detected). Pass `--session` (or export `AX_SESSION`) when several chats work in one project at the same time.

![ax preflight](/screenshots/cli-run-preflight.png)

### Every MCP tool from the CLI

Every MCP tool is also `ax tool <name> --args '<json>'` (`ax tool --list`): it runs the MCP server's own pipeline in-process, so replies, `[ax cache hit]` reuse, policy delivery, call log, session events and memory match an MCP call.

![ax tool --help](/screenshots/cli-help-tool.png)

`ax tool <name> --schema` prints a tool's arguments (types, required, allowed values) before you call it.

![A tool call in ax logs](/screenshots/cli-logs-tool.png)

```bash
ax tool --list
ax tool ax_durable --schema
ax tool ax_explore --args '{"query":"turn lifecycle"}'
printf '%s' '{"prompt":"…"}' | ax tool ax_preflight --args-stdin
```

The per-chat connection state an MCP server keeps (rule and skill bodies already delivered, the graph reuse namespace, preflight turns) is saved in `.ax/cli-state/<session>.json`, so consecutive CLI calls in one chat behave like one MCP connection.

![ax mcp remote init without flags writes .ax/remote-mcp.json and prints the key once and the serve command](/screenshots/cli-remote-init-defaults.png)

Long actions (`ax index`, `ax sync`, `ax preflight`, `ax explore`, `ax recall`, `ax turn finish`, …) show a spinner on a terminal with a word such as *Percolating…* and the elapsed time. It is drawn on stderr only when stderr is a terminal, so agents and pipes never see it; `AX_NO_SPINNER=1` hides it.

![ax turn finish --help](/screenshots/cli-help-turn-finish.png)

Research turns with no file changes still finish and write a Memory row with `source=cli-turn`. Find it with `ax recall`, or on the **Memory** page of [ax-admin](/guides/remote-admin/).

![ax recall --help: one of the reasoning queries](/screenshots/cli-help-recall.png)

| Need | CLI |
|---|---|
| Preflight / policy | `ax preflight` or `ax turn begin` |
| Code graph | `ax explore`, `ax query`, `ax node` |
| Guard | `ax policy guard <path>` |
| Capture directive | `ax policy capture` |
| Load skill | `ax policy skill <name>` |
| Re-index / memory | `ax sync`, `ax remember` / `ax recall` |
| Cache expand | `ax cache expand` |

## Dual-path with MCP

Prefer MCP tools when the ax MCP server is connected. When MCP is down or the project is CLI-only, use the table above — do not skip graph/policy work or fall back to Grep-first structural searches.

![Initialize a project: MCP or CLI, no extras ticked](/screenshots/ax-admin-init-blade.png)

Team rules (`prefer-mcp-ops`, `explore-before-grep`, `startup`, `subagents`) and IDE bootstrap templates document both paths.

![A rule opened, with the rules and skills it names](/screenshots/ax-admin-shared-policy-item.png)

## Logging parity with MCP

CLI graph and policy commands write the **same inbound / outbound shapes** MCP uses (branded `[ax]`, not `[ax-mcp]`), plus Internal domain lines (`cli` / `policy` / `memory`). After `ax explore`, `ax remember` / `ax recall`, `ax preflight`, or `ax policy match|index|guard|skill`, open today's `<project>/.ax/mcp-verbose-YYYY-MM-DD.log` — you should see inbound and outbound lines as well as Internal lines.

![ax preflight --help](/screenshots/cli-help-preflight.png)

Requires **ax 8.4.4+**. Details: [MCP Logging & Quality — Directions](/guides/mcp-quality/#directions-inbound-outbound-internal).

![Preflight quality: the trend per agent and every preflight call of the period](/screenshots/ax-admin-preflight-quality.png)

## A run that records nothing

A validation or test round calls ax many times in a real project. Set `AX_NO_RECORD=1` for those calls (CLI, or the environment of an MCP server) and they leave no call-log row, no activity event and no session-index row, and a session that already exists is not touched: its status and last-update time stay as they were. The answers are the same. What a command is asked to store (a memory, a turn, a new session) is still stored, so use a copy of the project for a round that writes.

![A chat picked up again from its project](/screenshots/cli-session-resume.png)

```bash
AX_NO_RECORD=1 ax recall "late fees"
AX_NO_RECORD=1 ax history today --json
```

![ax recall with AX_NO_RECORD=1 answers as usual, and the call log that follows has no row for it](/screenshots/cli-no-record.png)

## Diagnostics

```bash
ax doctor --mode cli --json
```

## See also

- [CLI reference — sessions & turns](/reference/cli/#sessions-turns--cli-only-parity)
- [Policy Engine](/guides/policy-engine/)
- [Agent hooks](/guides/agent-hooks/) — the hooks a CLI-only install adds, and how to leave them out
- [MCP Logging & Quality](/guides/mcp-quality/)
- Repo guide: [`docs/CLI_ONLY.md`](https://github.com/GaryWenneker/ax/blob/main/docs/CLI_ONLY.md)
