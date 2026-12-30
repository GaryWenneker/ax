---
name: startup
description: Runs the mandatory ax session-start sequence (ax_preflight with matched rules and skills). Use at the start of every new chat or user message when the project's policy (`.agents/rules`, `.agents/skills`) is indexed.
triggers: ["session start", "new message", "preflight", "startup", "turn start"]
tags: ["workflow", "preflight"]
priority: 100
seedVersion: 13
---
# ax Startup Protocol

> **ABSOLUTE — NO EXCEPTIONS.** Every user message starts with preflight when policy is enabled. Skipping preflight is a protocol violation.

## SS-00 — Preflight (unconditional, always first)

> **Run preflight exactly once per turn.** If you already called `ax_preflight` / `ax preflight` this turn, skip this step. Do not call preflight again after reading this skill.

**MCP connected:** run as the **very first MCP tool call** on every new user message, before reading files, searching code, or other work:

```json
ax_preflight({ "prompt": "<full user intent in English>", "files": ["<open or changed paths relative to project root>"] })
```

**CLI-only / MCP unavailable:** use the same engine via CLI (or the turn loop):

```bash
printf '%s' "$PROMPT" | ax preflight --prompt-stdin --json   # joins the current CLI session; --session <id> / AX_SESSION pick one
# preferred loop: ax turn begin … → work → ax turn finish
```

- Apply all **CRITICAL** rules from `inject` before editing files.
- If a skill matched (including this one), follow its workflow from `inject` — do not re-read `.agents/rules/` or `.agents/skills/` on disk.
- Preflight ends with `<ax_ctx id=…>`. Pass that id back as `ctx` (CLI `--ctx`) on the next preflight in the same context window: bodies you already have then come back as one-line references. After a compaction or `/clear`, and in every subagent, leave `ctx` out so the bodies come again.
- **Fallback:** If `inject` lacks `<ax_policy>` (some MCP clients filter it), this skill delivers the startup workflow — follow it.
- `ax_rules` / `ax_skill` are for on-demand loads — preflight already returns full bodies in `inject` on turn start.

## SS-00b — Model advice (after preflight, before substantive work)

Assess whether a lower-cost model can reliably handle the remaining work. For bounded routine work, recommend a verified cheaper available option once, with a short reason, only when expected savings outweigh handoff costs. Respect the user's model choice and host policy. Keep the current model for ambiguous, high-impact or complex work, or when pricing or availability is unknown. Advice alone does not authorize delegation or switching. Never claim a switch without host confirmation.

## SS-01b — Capture user directives (interview → confirm → save)

When the user gives a **durable** instruction (`je moet`, `always`, `never`, `@rule`, `#rule`):

```json
ax_policy_capture({ "action": "propose", "prompt": "<verbatim user message>", "files": ["<open paths>"] })
```

Show the preview. Ask the user **each question** from `questions[]` (level, alwaysApply, triggers, globs, priority, tags, body). Apply their answers to the rule.

Only after explicit user confirmation (`ja`, `yes`, `save`):

```json
ax_policy_capture({ "action": "save", "rule": { "frontmatter": { ... }, "body": "..." } })
```

Save writes to **ax.db** in database mode — not a disk-only file. Never auto-save without confirmation.

## SS-01c — Capture at the end of the turn

ax keeps every finished turn by itself and shows it in the next preflight as `<ax_section name="earlier_work">` (turns, commits, decisions, the topic note, artifacts). Read it before re-deriving. At the end of a turn, follow the `capture` skill: a decision, fix, lesson or convention → `ax_remember` with a trigger; topic knowledge or a user preference → `ax_project_memory`; a phase outcome → a dated line in the topic note; a plan or report → `ax_artifact`. Never store trivia or secrets.

## SS-01a — Reuse what this conversation already knows

From the second turn on, read `<ax_session_context>` in the preflight inject before exploring: it lists graph calls already answered in this conversation whose cited files are unchanged. A repeated graph call in this conversation returns a short `[ax cache hit]` reference; the answer is already in your context, or `ax_expand` with its id returns it. Pass `fresh: true` only when you need a new query.

Record a durable fact, file, symbol, decision, or open question with `ax_session` (actions `add`, `update`, `compact`, `clear`, `fork`, `handoff`). Preflight shows `<ax_working_context>`; pass its hash as `known_context` and an unchanged snapshot comes back as one line. Pass the `session` id from `<ax_chat>` to every ax call in this chat; a preflight without it starts a new chat. A changed index marks it stale; `compact` confirms the notes against the current index. fork copies these notes to a new session. handoff starts a new session from the note you send. The old session stays readable, and the graph cache is not copied. `ax_durable` stores this chat's transcript, documents, and checkpointed tasks.

Working notes for this chat stay in `ax_session` / `ax session`. They do not go into the vault. A durable decision, fix, or convention is `ax_remember` / `ax remember` with a trigger name (`triggers` / `--trigger`). Before re-deriving, fetch that name with `ax_recall` `cue` / `ax recall --cue`. If the user names a trigger, that fetch comes before explore. Free-text recall is the fallback. Questions about old graph changes, logs, or past turns use `depth=archive` on `ax_recall` / `ax recall` and on `ax_history` / `ax history`. Preflight will not contain those hits. A candidate long-term memory is confirmed with `ax_remember` `action=confirm` / `ax remember --confirm`. The old engram stays. For what was done in a period ("vorige week", "gisteren", "eergisteren", a date), call `ax_history` / `ax history` with only that period: it lists every chat (what was asked and answered, from any folder) and every commit per day. Pass the user's words; ax turns relative dates into dates in local time.

## SS-01c — Ask ax about the past before feature or UI work

Before you design or build a feature, a page, a control or a text box, find out what was decided and done before on that topic. Preflight brings the closest part by itself in `<ax_earlier>` (approved specs with their approval, as Vault decisions) and `<ax_turn_history>`; it is a start, not all of it. For the topic in a few words:

- `ax_specs` (`action: "list"`, then `get`) and `docs/specs/*/SPEC.md`: an approved spec is the agreement — follow it;
- `ax_recall` with the topic words (decisions, conventions, fixes);
- `ax_history` with the topic words: earlier requests from the user, with date and session.

Read what you find before writing code, build on it instead of designing from scratch, and ask the user when something is unclear or seems to conflict. A rule that names the topic is the safety net, not the source.

## SS-01 — Code context (after preflight)

> **ABSOLUTE**: For structural questions — how code works, call paths, blast radius, architecture — call **`ax_explore`** (or `ax_search` / `ax_node` / graph tools) **before** broad `Grep` / `Read`. Do not open with repo-wide Grep/Read while ax MCP is available. `GetMcpTools` / schema lookup is **not** explore. Skipping explore burns tokens and fails MCP quality (`ExploreBeforeGrep`).

```json
ax_explore({ "query": "<question or symbol names>" })
```

Use `ax_search`, `ax_node`, `ax_callers`, `ax_callees`, `ax_impact` for focused graph queries. Treat numbered explore source as already read — then `Read` / `Grep` only the files the graph already pointed to.

For a whole-graph overview — subsystems (Leiden communities), god nodes, and surprising cross-community links — use `ax_insights`, or `ax_report` for a full Markdown architecture report. Edges carry a confidence tag (extracted / inferred / ambiguous), and Markdown docs are indexed as `Doc` nodes linked to the code they reference.

**Policy vs code:** `ax_preflight` = rules/skills. `ax_explore` / `ax_context` = code graph — different tools.

## SS-02 — Pre-write guard

Before Write/StrReplace/Delete on project files when CRITICAL policy rules exist:

```json
ax_guard({ "path": "<relative file path>", "operation": "write" })
```

Preferred shape: **`path`** (string) + **`operation`** (`write` | `delete`).

Also accepted (avoids `path required` retries):

- `paths`: string array — guards each path
- `file` / `filepath`: aliases for `path`
- `action`: alias for `operation` (`edit` / `write` / `create` -> write; `delete` -> delete)

Do **not** call `ax_guard({ "action": "edit", "paths": [...] })` without also satisfying `path`/`paths` — prefer one call per file with `path` + `operation`.

Any CRITICAL rule can opt into a static check without code changes by adding a directive line to its body: `guard: forbid-path: "<glob>"`, `guard: forbid-content: "<substring or /regex/>"`, or `guard: require-content: "<substring or /regex/>"`. Both content directives honour the rule's `globs`; `forbid-content` falls back to project-wide when the rule declares none.

## SS-02b — Diagnostics correlation

ax cannot read editor/LSP state itself. If the IDE surfaces linter/compiler diagnostics (e.g. a Problems panel or lint tool output) for files you touched, feed them in to get graph-correlated context — which files intersect CRITICAL-guarded paths, and which tests the graph says are impacted:

```json
ax_diagnostics({ "diagnostics": [{ "path": "<relative path>", "line": 42, "severity": "error", "message": "<text>", "source": "<tool name>" }] })
```

## SS-02c — Prefer MCP ops (not shell CLI)

When ax MCP is connected, call MCP tools for session ops — do **not** shell out to the CLI:

| Need | MCP tool |
|------|----------|
| Incremental re-index | `ax_sync` |
| Full rebuild | `ax_index({ "force": true })` |
| LSP status / enrich | `ax_lsp({ "action": "status"\|"enrich" })` |
| Quality gate | `ax_ship({ "mode": "evaluate"\|"ci" })` |
| Refresh policy from disk | `ax_policy_index` |
| Memories | `ax_remember` / `ax_recall` |

A tool that is not in your tool list still runs: through `ax_tool` (`name`, `arguments`), or by its own name where your client allows that. `ax_tool({})` lists those tools.

When MCP is **unavailable** or the project is **CLI-only**, use the matching CLI — do not skip the workflow:

| Need | CLI |
|------|-----|
| Preflight / turn | `ax preflight` / `ax turn begin` |
| Code graph | `ax explore` / `ax query` / `ax node` |
| Guard | `ax policy guard <path>` |
| Capture directive | `ax policy capture` |
| Load skill body | `ax policy skill <name>` |
| Re-index / memory | `ax sync`, `ax remember` / `ax recall` |
| Cache expand | `ax cache expand` |

Shell `ax …` is also allowed for ops with no MCP tool (`install`, `upgrade`, `web`, `share`, `ship --watch`).

## SS-03 — Language rule (CRITICAL)

- **All agent responses to the user MUST be in English.**
- Translate non-English user input for your own reasoning; respond in English.

## SS-04 — MCP failure / CLI-only

If the MCP **server is unreachable** (connection error, no tools listed) **or** the project is CLI-only:

1. Report once: `ax MCP unreachable: [error]` and `Mode: CLI` (skip the unreachable line for intentional CLI-only installs). Losing the MCP transport is not a degradation: the CLI gives the full workflow.
2. Continue with the CLI table in SS-02c — **not** editor Grep/Read as the first choice for structural work.
3. Prefer `ax explore` / `ax turn begin` over skipping graph/policy.
4. State `Mode: DEGRADED` only when a required ax capability fails through the CLI too: the `ax` executable cannot be found, or the CLI command errors. `ax doctor --capabilities` separates transport, executable and features.

**No MCP and no CLI:** If neither the ax MCP tools nor the `ax` command work, keep the work as offline events instead of losing it. Read `.ax/offline/protocol.md` when it exists. Take `project_id` from `.ax/offline/manifest.json` (use `offline:unresolved-project` when it is missing or null). For each decision, lesson, plan step, test result you actually ran, or session note, create `.ax/offline/pending/<uuid>.json` with `"protocol": "ax.offline"`, `"schema_version": 1`, `"event_id": "<uuid>"`, `"event_type"` (for example `decision.recorded`), `"publication": "marker"`, `project_id`, `"stream_id": "offline:<agent>-<random>"`, `"sequence"` counting from 0, `"source": {"agent": "<agent>"}` and `payload` (`body` for a decision), then create `.ax/offline/pending/<uuid>.ready.json` with `{"protocol": "ax.offline.ready", "schema_version": 1, "event_id": "<uuid>"}`. Reuse the session, turn, spec, plan and step ids you have; prefix an id you invent with `offline:`. Never put credentials in an event and never edit a published one. Report `AX: OFFLINE` once; if the folder cannot be written, report `AX: UNPERSISTED`. A policy or authorization refusal is `AX: BLOCKED` and never a reason to fall back. ax imports each event once when it runs again.

If `ax_preflight` **returns a payload** (including empty inject or `policyError`): continue the turn. Graph and memory tools remain available. Do **not** invent `Mode: PARTIAL` or skip `ax_explore` / `ax explore` because policy files failed to parse.

Session-start clients may call `ax_preflight` with no `prompt`; that is valid (`prompt` defaults to empty).

## SS-05 — Status line

After successful preflight (one line):

```
ax policy active — N rules, N skills matched
```

Summarise matched counts from the preflight response.
