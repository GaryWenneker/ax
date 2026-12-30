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
# milestone: printf '%s' "$NOTE" | ax turn checkpoint --input-stdin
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
- `ax turn finish|fail|event|checkpoint` use the open turn when `--turn` is omitted.
  `AX_CLI_AUTO_TURN=0` stops `ax preflight` from opening and closing turns. `ax session start` makes its session current; `ax session end`
  closes it, and the next command starts a new one.
- `AX_AGENT=<name>` records the agent (Claude Code, Cursor, Codex and Gemini are detected).

## Progress

Keep one ax session per chat. Correlate progress with the active turn. During multi-step work, checkpoint meaningful milestones, failed approaches that affect the next action, and blockers before a risky handoff. Record the action, observable result, evidence reference and next step. Finish once with a concise outcome, checks actually run, unresolved issues and next action. Mark failed work accurately. Report persistence failures. Do not copy raw tool output, credentials, personal data or private reasoning. Keep temporary state in the session. Promote only verified reusable knowledge through the existing memory approval process.

## Rules

- `ax preflight` is the turn boundary: it finishes the turn still open (writing its memory, also for research-only turns) and opens the next one. `ax turn finish --outcome-stdin` records the outcome; call it when you can.
- Prefer `ax explore` over Grep/Read for structural questions.
- Call `ax policy guard <path>` before Write/Delete when CRITICAL rules exist.
- Durable directives: `ax policy capture` then `--yes` only after confirm; load skills with `ax policy skill <name>`.
- Never invent token or cost numbers; use measured or mark unknown.
- `ax doctor --mode cli --json` diagnoses CLI-only health.
- Long actions show a spinner on a terminal (never in pipes); `AX_NO_SPINNER=1` hides it.
- Claude Code and Cursor get the same agent hooks as an MCP install (turn memory, prompt hook, read guard); other agents rely on `ax preflight` as the turn boundary.
- Any MCP tool without its own command: `ax tool <name> --args '<json>'` (`ax tool --list`). Same pipeline, replies and records as an MCP call.

**Memory:** Working notes for this chat stay in `ax session`. They do not go into the vault. A durable decision, fix, or convention is `ax remember --trigger <name>`. Before re-deriving, fetch that name with `ax recall --cue <name>`. If the user names a trigger, that fetch comes before explore. Free-text recall is the fallback. Questions about old graph changes, logs, or past turns use `--depth archive` on `ax recall` and `ax history`. Preflight will not contain those hits. A candidate long-term memory is confirmed with `ax remember --confirm <id>`. The old engram stays.

**Answer model:** when `ax preflight` prints `<ax_model_pending job=...>` (no rules yet), tell the user in one line that ax is still searching and they can say skip, keep your turn, and poll `ax preflight --model-job <job> --wait` (up to 7 s per call) until it prints the preflight; on skip run `--skip`. See `.agents/skills/ax-model-wait/SKILL.md`.
