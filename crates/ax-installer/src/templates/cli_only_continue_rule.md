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

CLI lifecycle (no MCP): `ax preflight` or `ax turn begin` → `ax explore` / `ax query` / `ax node` → `ax policy guard <path>` before writes → `ax policy capture` / `ax policy skill` as needed → `ax sync` after edits → `ax remember` / `ax recall` as needed → `ax turn finish`.

**Memory:** {{ax:memory_procedure}}

{{ax:offline_procedure}}
