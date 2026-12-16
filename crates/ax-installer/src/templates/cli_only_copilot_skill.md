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

**Answer model:** when `ax preflight` prints `<ax_model_pending job=...>` (no rules yet), tell the user in one line that ax is still searching and they can say skip, keep your turn, and poll `ax preflight --model-job <job> --wait` (up to 7 s per call) until it prints the preflight; on skip run `--skip`. See `.agents/skills/ax-model-wait/SKILL.md`.
