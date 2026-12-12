# AX CLI-only

When AX MCP is unavailable, use the AX CLI exclusively.

1. `ax turn begin --prompt-stdin --json` (or `ax preflight --prompt-stdin`). Every CLI call joins a registered session (id in `<ax_chat session=…>`); pass `--session <id>` or set `AX_SESSION` to pick one.
2. Prefer `ax explore` / `ax query` / `ax node` for structural questions.
3. Before Write/Delete with CRITICAL rules: `ax policy guard <path>`.
4. Durable directives: `ax policy capture` (propose) then `--yes` only after confirm; load skills with `ax policy skill <name>`.
5. After edits: `ax sync`. Memory: `ax remember` / `ax recall`. Any other MCP tool: `ax tool <name> --args '<json>'` (`ax tool --list`).
6. Finish with `ax turn finish --outcome-stdin` even when no files change (it closes the turn `ax turn begin` opened).

**Memory:** Working notes for this chat stay in `ax session`. They do not go into the vault. A durable decision, fix, or convention is `ax remember --trigger <name>`. Before re-deriving, fetch that name with `ax recall --cue <name>`. If the user names a trigger, that fetch comes before explore. Free-text recall is the fallback. Questions about old graph changes, logs, or past turns use `--depth archive` on `ax recall` and `ax history`. Preflight will not contain those hits. A candidate long-term memory is confirmed with `ax remember --confirm <id>`. The old engram stays.

**Answer model:** when `ax preflight` prints `<ax_model_pending job=...>` (no rules yet), tell the user in one line that ax is still searching and they can say skip, keep your turn, and poll `ax preflight --model-job <job> --wait` (up to 7 s per call) until it prints the preflight; on skip run `--skip`. See `.agents/skills/ax-model-wait/SKILL.md`.
