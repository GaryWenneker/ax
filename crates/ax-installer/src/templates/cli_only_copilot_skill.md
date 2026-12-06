---
name: ax-cli
description: AX CLI-only session and turn lifecycle for agents without MCP.
---

# AX CLI skill

Follow the AX CLI-only workflow in `.github/copilot-instructions.md` and the shared `.agents/skills/ax-cli/SKILL.md`.

Always: `ax session` → `ax turn begin` → honor preflight → `ax explore` / work → `ax turn finish`.

{{ax:cli_lifecycle}} Before writes, `ax policy guard <path>` runs the policy guard from the shell; `ax policy capture` and `ax policy skill <name>` capture a directive and load a skill body; `ax turn begin` opens a turn and `ax turn finish` closes it.

**Memory:** {{ax:memory_procedure}}

{{ax:offline_procedure}}
