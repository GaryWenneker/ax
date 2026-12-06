<!-- AX_CLI_START -->
## AX CLI-only

When MCP is not available, use the AX CLI for preflight, sessions, turns, memory, and codegraph:

- `ax preflight --prompt-stdin --json` (bound to a registered session automatically; `--session <id>` or `AX_SESSION` picks one)
- `ax session start|get|add|compact|…`
- `ax turn begin|event|finish|fail|status`
- `ax explore` / `ax query` / `ax node`
- `ax durable …`, `ax cache …`, `ax doctor --mode cli`

See `.agents/skills/ax-cli/SKILL.md`.

CLI lifecycle (no MCP): `ax preflight` or `ax turn begin` → `ax explore` / `ax query` / `ax node` → `ax policy guard <path>` before writes → `ax policy capture` / `ax policy skill` as needed → `ax sync` after edits → `ax remember` / `ax recall` as needed → `ax turn finish`.

**Memory:** {{ax:memory_procedure}}

{{ax:offline_procedure}}
<!-- AX_CLI_END -->
