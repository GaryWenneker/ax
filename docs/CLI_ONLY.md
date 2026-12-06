# AX CLI-only mode

Use AX without an MCP server, plugins, daemons, or network listeners. The CLI talks to the same shared engines MCP uses (preflight, sessions, durable context, memory, activity, cache).

## Install

```bash
# All distinct IDE instruction surfaces + shared AGENTS skill
ax install --mode cli-only

# Or pick targets
ax install --mode cli-only --target vscode
ax install --mode cli-only --target cursor
ax install --mode cli-only --target windsurf
ax install --mode cli-only --target continue
ax install --mode cli-only --target claude
ax install --mode cli-only --target gemini
ax install --mode cli-only --target cline
ax install --mode cli-only --target zed   # shared AGENTS.md only
```

This writes IDE instruction files and the shared `.agents/skills/ax-cli` skill. It does **not** write MCP configs. Claude Code and Cursor also get the same agent hooks as an MCP install (prompt hook, turn memory, read guard), which call the `ax` CLI; `AX_CLI_ONLY_NO_HOOKS=1` leaves them out.

| Target | Files |
|---|---|
| cursor | `.cursor/rules/ax-cli.mdc` |
| vscode / copilot | `.github/copilot-instructions.md`, `.github/skills/ax-cli/SKILL.md` |
| windsurf | `.windsurfrules` (AX_CLI markers) |
| continue | `.continue/rules/ax-cli.md` (no `mcpServers/ax.json`) |
| claude | `.claude/rules/ax-cli.md`, `.claude/CLAUDE.md` |
| gemini | `GEMINI.md` |
| cline / antigravity | `.clinerules` |
| zed / jetbrains / kiro / codex / hermes / opencode | `AGENTS.md` + `.agents/skills/ax-cli/SKILL.md` |
| always | `AGENTS.md`, `.agents/skills/ax-cli/SKILL.md` |

Switch a project between modes with `ax configure --mode cli-only|mcp`, print the exact text for one integration with `ax instructions --integration <name> --mode cli-only`, and see [INSTRUCTIONS.md](./INSTRUCTIONS.md) for the full vendor table and how `ax uninit` removes these files.


## Agent loop

```bash
SESSION=$(ax session start --json | jq -r .session)
ax preflight --prompt "$PROMPT" --json >/dev/null
TURN=$(printf '%s' "$PROMPT" | ax turn begin --session "$SESSION" --prompt-stdin --json | jq -r .turnId)
# … ax explore / ax query / ax node …
printf '%s' '{"outcome":"…","decisions":[]}' \
  | ax turn finish --session "$SESSION" --turn "$TURN" --outcome-stdin --json
```

### Session binding

Every agent-facing CLI command is bound to a registered session before it runs, just like an MCP chat, so **Logging**, **Sessions**, the call log, activity and session events fill without extra flags. The session is, in order: `--session <id>`, `AX_SESSION`, the turn an IDE hook opened, the project's current CLI session (`.ax/cli-session.json`, reused while it was used in the last 4 hours — `AX_CLI_SESSION_IDLE_MINUTES`), or a new one. Its id is printed in `<ax_chat session=…>` and by `ax turn begin`. The shortest loop is therefore:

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

Research turns with no file changes still produce history and a Memory row with `source=cli-turn` (Command Center shows a **cli** badge).

Optional durable transcript / handoff:

```bash
ax durable append --session "$SESSION" --kind user --body-stdin <<<'Continue auth'
ax durable fork --session "$SESSION" --json
ax cache status
```

## Diagnostics

```bash
ax doctor --mode cli --json
```

## Windows

See `docs/specs/cli-mcp-parity/examples/cli-only-turn.ps1`.

## Command Center

Logging shows CLI activity under the `CLI` / `Hook` / `Agent` filters alongside MCP events. Provenance is never rewritten to look like MCP.
