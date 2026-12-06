---
name: ax CLI-only
alwaysApply: true
description: AX CLI-only parity workflow (no MCP required)
---
# AX CLI-only

When AX MCP is unavailable or the project is CLI-only, use the AX CLI exclusively.

1. Session: every CLI call joins a registered session automatically (id in `<ax_chat session=…>`); `ax session start --json`, `--session <id>` or `AX_SESSION` pick one explicitly.
2. `printf '%s' "$PROMPT" | ax turn begin --prompt-stdin --json`.
3. Honor returned preflight rules/skills/memories.
4. Prefer `ax explore` / `ax query` / `ax node` over Grep/Read for structural questions.
5. Record decisions with `ax turn event` and finish with `ax turn finish` even when no files change.

Do not install or start MCP, plugins, daemons, or network listeners for this workflow.
See `.agents/skills/ax-cli/SKILL.md`.

{{ax:cli_lifecycle}} Before writes, `ax policy guard <path>` runs the policy guard from the shell; `ax policy capture` and `ax policy skill <name>` capture a directive and load a skill body; `ax turn begin` opens a turn and `ax turn finish` closes it.

**Memory:** {{ax:memory_procedure}}

{{ax:offline_procedure}}
