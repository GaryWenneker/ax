---
name: ax-cli
description: Shared AX CLI-only agent workflow for session, turn, graph, policy guard/capture/skill, memory, and observability without MCP.
triggers: ["ax cli", "cli-only", "no mcp", "turn begin", "preflight", "policy guard"]
---

# AX CLI skill

## Required loop

```text
printf '%s' "$PROMPT" | ax turn begin --prompt-stdin --json   # or: ax preflight --prompt-stdin --json
# graph: ax explore / ax query / ax node
# before writes: ax policy guard <path>
# after edits: ax sync ; durable notes: ax remember / ax recall
printf '%s' '{"outcome":"..."}' | ax turn finish --outcome-stdin --json
```

## Session binding

Every CLI call is bound to a registered session, exactly like an MCP chat, so the
call log, verbose log, activity, session events and turns are filled:

- `--session <id>` on the command, else `AX_SESSION`, else the turn a hook opened,
  else the project's current CLI session (`.ax/cli-session.json`, reused while it was
  used in the last 4 hours, `AX_CLI_SESSION_IDLE_MINUTES`), else a new session.
- The id is printed in `<ax_chat session=…>` and by `ax turn begin`. Pass it with
  `--session` (or `export AX_SESSION=<id>`) when several chats share one project.
- `ax turn finish|fail|event|checkpoint` use the turn `ax turn begin` opened when
  `--turn` is omitted. `ax session start` makes its session current; `ax session end`
  closes it, and the next command starts a new one.
- `AX_AGENT=<name>` records the agent (Claude Code, Cursor, Codex and Gemini are detected).

## Rules

- Research-only turns (no file changes) must still call `ax turn finish`.
- Prefer `ax explore` over Grep/Read for structural questions.
- Call `ax policy guard <path>` before Write/Delete when CRITICAL rules exist.
- Durable directives: `ax policy capture` then `--yes` only after confirm; load skills with `ax policy skill <name>`.
- Never invent token or cost numbers; use measured or mark unknown.
- `ax doctor --mode cli --json` diagnoses CLI-only health.
- Optional hooks may call the same CLI commands but are not required.

**Memory:** Working notes for this chat stay in `ax session`. They do not go into the vault. A durable decision, fix, or convention is `ax remember --trigger <name>`. Before re-deriving, fetch that name with `ax recall --cue <name>`. If the user names a trigger, that fetch comes before explore. Free-text recall is the fallback. Questions about old graph changes, logs, or past turns use `--depth archive` on `ax recall` and `ax history`. Preflight will not contain those hits. A candidate long-term memory is confirmed with `ax remember --confirm <id>`. The old engram stays.
