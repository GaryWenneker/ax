---
title: CLI-only mode
description: Run the same ax preflight, session, turn, and graph engines without an MCP server, plugins, or daemons.
---

Use ax when your agent cannot (or must not) load an MCP server. The CLI talks to the **same shared engines** MCP uses: preflight, sessions, turns, memory, graph explore, and activity logging.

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

In a folder that is already an ax project (it has `.ax/` or `ax.json`), the install also records `agents.mode = "cli-only"`, so `ax init`, `ax upgrade` and `ax policy sync --fix` keep the project CLI-only and remove ax's entry from the project's own MCP configs. Elsewhere nothing is recorded; run `ax init --mode cli-only` (or `ax configure --mode cli-only` later) to record the mode.

| Target | Files written |
|---|---|
| cursor | `.cursor/rules/ax-cli.mdc` |
| vscode / copilot | `.github/copilot-instructions.md`, `.github/skills/ax-cli/SKILL.md` |
| windsurf | `.windsurfrules` (`AX_CLI` markers) |
| continue | `.continue/rules/ax-cli.md` (no `mcpServers/ax.json`) |
| claude | `.claude/rules/ax-cli.md`, `.claude/CLAUDE.md` |
| gemini | `GEMINI.md` |
| cline (instructions only; no MCP target) | `.clinerules` (or `.clinerules/ax-cli.md` when `.clinerules` is a folder) |
| zed / jetbrains / kiro / codex / hermes / opencode / antigravity | `AGENTS.md` + `.agents/skills/ax-cli/SKILL.md` |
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

```bash
printf '%s' "$PROMPT" | ax turn begin --prompt-stdin --json   # opens a turn in the current session
# … ax explore / ax query / ax node …
printf '%s' '{"outcome":"…"}' | ax turn finish --outcome-stdin --json   # closes the open turn
```

**`ax preflight` is the turn boundary:** it finishes the turn still open in the session (its turn memory is written, also for research-only turns) and opens a new turn for its prompt, so an agent that only runs `ax preflight` once per turn still fills Sessions, turns and Memory. `ax turn finish --outcome-stdin` adds the outcome. `ax turn finish|fail|event|checkpoint` use the open turn when `--turn` is omitted; `AX_CLI_AUTO_TURN=0` switches the automatic turns off. An IDE hook's turn is left to the hook. `ax session start` makes its session current; `ax session end` closes it and the next command starts a new one. `ax index`, `ax sync` and `ax status` join the current session but never start one. Set `AX_AGENT=<name>` to record the agent (Claude Code, Cursor, Codex and Gemini are detected). Pass `--session` (or export `AX_SESSION`) when several chats work in one project at the same time.

### Every MCP tool from the CLI

Every MCP tool is also `ax tool <name> --args '<json>'` (`ax tool --list`): it runs the MCP server's own pipeline in-process, so replies, `[ax cache hit]` reuse, policy delivery, call log, session events and memory match an MCP call.

```bash
ax tool --list
ax tool ax_explore --args '{"query":"turn lifecycle"}'
printf '%s' '{"prompt":"…"}' | ax tool ax_preflight --args-stdin
```

The per-chat connection state an MCP server keeps (rule and skill bodies already delivered, the graph reuse namespace, preflight turns) is saved in `.ax/cli-state/<session>.json`, so consecutive CLI calls in one chat behave like one MCP connection.

Long actions (`ax index`, `ax sync`, `ax preflight`, `ax explore`, `ax recall`, `ax turn finish`, …) show a spinner on a terminal with a word such as *Percolating…* and the elapsed time. It is drawn on stderr only when stderr is a terminal, so agents and pipes never see it; `AX_NO_SPINNER=1` hides it.

Research turns with no file changes still finish and write a Memory row with `source=cli-turn`. Find it with `ax recall`, or on the **Memory** page of [ax-admin](/guides/remote-admin/).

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

Team rules (`prefer-mcp-ops`, `explore-before-grep`, `startup`, `subagents`) and IDE bootstrap templates document both paths.

## Logging parity with MCP

CLI graph and policy commands write the **same inbound / outbound shapes** MCP uses (branded `[ax]`, not `[ax-mcp]`), plus Internal domain lines (`cli` / `policy` / `memory`). After `ax explore`, `ax remember` / `ax recall`, `ax preflight`, or `ax policy match|index|guard|skill`, open today's `<project>/.ax/mcp-verbose-YYYY-MM-DD.log` — you should see inbound and outbound lines as well as Internal lines.

Requires **ax 8.4.4+**. Details: [MCP Logging & Quality — Directions](/guides/mcp-quality/#directions-inbound-outbound-internal).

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
