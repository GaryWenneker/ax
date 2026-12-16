<!-- AX_CLI_START -->
## AX CLI-only

When MCP is not available, use the AX CLI for preflight, sessions, turns, memory, and codegraph:

- `ax preflight --prompt-stdin --json` (bound to a registered session automatically; `--session <id>` or `AX_SESSION` picks one)
- `ax session start|get|add|compact|…`
- `ax turn begin|event|finish|fail|status`
- `ax explore` / `ax query` / `ax node`
- `ax durable …`, `ax cache …`, `ax doctor --mode cli`

See `.agents/skills/ax-cli/SKILL.md`.

{{ax:cli_lifecycle}} Before writes, `ax policy guard <path>` runs the policy guard from the shell; `ax policy capture` and `ax policy skill <name>` capture a directive and load a skill body; `ax turn begin` opens a turn and `ax turn finish` closes it.

**Memory:** {{ax:memory_procedure}}

{{ax:offline_procedure}}
**Answer model:** when `ax preflight` prints `<ax_model_pending job=...>` (no rules yet), tell the user in one line that ax is still searching and they can say skip, keep your turn, and poll `ax preflight --model-job <job> --wait` (up to 7 s per call) until it prints the preflight; on skip run `--skip`. See `.agents/skills/ax-model-wait/SKILL.md`.
<!-- AX_CLI_END -->
