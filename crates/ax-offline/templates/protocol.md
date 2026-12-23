# ax offline memory: how to write an event

Use this only when **both** the ax MCP tools **and** the `ax` command are
unavailable (or the command fails to start). If either works, use it instead.
You need nothing but the ability to create files. ax imports what you write
the next time it runs, exactly once.
Read section 6 first to know what ax last knew.

## 1. Find the values

- Spool folder: this file's folder, `<project>/.ax/offline/`.
- `project_id`: copy it from `manifest.json` in this folder. If the manifest
  is missing or its `project_id` is `null`, write `offline:unresolved-project`;
  the events wait until ax knows the project.
- `session_id`, `turn_id`, `agent_chat_id`: use the ax ids you already have
  (for example the session id preflight gave you). If you have none, invent
  one that starts with `offline:` and reuse it for the whole chat. Never
  invent an id without that prefix.
- `stream_id`: one per chat, for example `offline:<your agent>-<random>`.
  `sequence` starts at 0 in each stream and goes up by 1 per event.

## 2. Write one file per event

Choose a new `event_id` (a UUID is best; letters, digits, `.`, `_`, `-` only,
no `:`). Then, in this order:

1. Create `pending/<event_id>.json` with the event below. Set
   `"publication": "marker"`.
2. After that file is completely written, create
   `pending/<event_id>.ready.json`:

   ```json
   { "protocol": "ax.offline.ready", "schema_version": 1, "event_id": "<event_id>" }
   ```

If you can rename files, you may instead write the event to
`staging/<event_id>.tmp` with `"publication": "atomic"` and rename it to
`pending/<event_id>.json`; then no ready file is needed.

Never change or overwrite a file in `pending/` after writing it. To correct
something, write a new event. Never touch `processing/`, `synced/`,
`rejected/`, `conflicts/` or `receipts/`.

## 3. The event

```json
{
  "protocol": "ax.offline",
  "schema_version": 1,
  "event_id": "7d0c1c9e-3f0a-4c55-9a51-2b7e5d0f4a11",
  "event_type": "decision.recorded",
  "publication": "marker",
  "created_at": "2026-12-03T11:48:00Z",
  "project_id": "<from manifest.json>",
  "session_id": "<your ax session id, or offline:…>",
  "stream_id": "offline:claude-7d0c",
  "sequence": 0,
  "source": { "agent": "claude", "transport": "offline", "reason": "mcp_and_cli_unavailable" },
  "references": { "spec_id": "<optional>", "plan_id": "<optional>", "step_id": "<optional>" },
  "payload": {
    "title": "Shared configuration provider",
    "body": "Use one configuration provider for all services because …",
    "tags": ["architecture"],
    "files": ["src/config/provider.rs"]
  }
}
```

`created_at` is optional. `depends_on` (a list of earlier `event_id`s) is
optional. Unknown top-level fields make the event invalid.

## 4. Event types and their payloads

| event_type | payload needs |
|---|---|
| `decision.recorded`, `lesson.learned`, `memory.created` | `body`; optional `title`, `kind`, `tags`, `files`, `triggers` |
| `memory.updated` | `memory_id` and `body` or `title` |
| `memory.deleted` | `memory_id` (held for a person to confirm) |
| `session.started`, `session.updated`, `session.completed` | optional `objective`, `summary` |
| `turn.started`, `turn.completed`, `turn.failed` | optional `prompt`, `outcome`, `error`, `files`, `branch` (the git branch you worked on), `commits` (the commits the turn made: `<hash> <subject>` each). The spec, plan and step in `references` are kept with the turn: for a spec folder of the project give its folder name as `spec_id` (`2026-12-19-ledger` for `specs/2026-12-19-ledger`), and a step as `phase-2` |
| `spec.created` | `title`, `body` |
| `spec.updated` | `body`, `based_on_revision`; `references.spec_id` |
| `plan.created` | `title`, `body`; `references.spec_id` |
| `plan.updated` | `body`, `based_on_revision`; `references.plan_id` |
| `plan.step.started`, `.completed`, `.failed`, `.blocked` | `references.plan_id`, `references.step_id`; optional `note`, `evidence` |
| `plan.completed` | `references.plan_id` |
| `context.updated` | `objective` or a non-empty `facts`, `decisions`, `files`, `symbols`, `open_questions` |
| `context.checkpoint` | `summary` |
| `test.result` | `command`, `status` (`passed`, `failed`, `skipped`, `not_run`); optional `summary` — only results you actually ran |
| `error.recorded` | `message` |
| `bridge.message` | an ax.bridge v1 message envelope (see 4.1) |
| `bridge.receipt` | `message_id`, `agent`; optional `read_at`, `note` |

### 4.1 Bridge messages

When agents work together through `ax bridge` and neither the ax MCP tools nor
the `ax` command work, write the bridge message as a `bridge.message` event:
the payload is the whole v1 envelope (`protocol: "ax.bridge"`,
`schema_version: 1`, `message_id`, `thread_id`, `created_at`, `from`, `to`,
`type`, `payload`, and the optional fields). ax checks it like `ax bridge send`
and stores it once, by `message_id`. `approval.grant`, `approval.deny` and
`task.move` are refused: only the user writes them, in AX Admin. Attachments
cannot travel in an event; mention the file in the payload instead. A
`bridge.receipt` event says that `agent` has read `message_id`.

## 5. Rules

- Never put passwords, tokens, API keys, cookies or other credentials in an
  event. An event that contains one is quarantined, not imported.
- One event is at most 1 MiB.
- Report your state to the user once: `AX: OFFLINE` — memory persistence:
  local event published; synchronization: pending. If you cannot write here
  either, say `AX: UNPERSISTED`.
- Writing an event does not give you permission for anything. Rules, plans and
  approvals you read earlier may be stale while ax is offline.

## 6. What ax last knew

`context/latest.json` in this folder is the last context ax wrote: recent
sessions with their objectives, decisions and open questions, specs and their
status, recent decisions, and the names of the project rules. Read it when you
start or resume work offline, together with the events still in `pending/`
(yours and other agents'): together they are the current state.

- Treat it as stale after `data.valid_until`, and when `completeness` is
  `partial` read `limitations` for what is missing. Stale rules, plans and
  approvals must be checked again before you rely on them.
- It never contains rule bodies; read `.agents/` for those.
- To continue a session, reuse its `session_id`. To start one, invent an
  `offline:` session id and write `session.started` (an `objective` is
  optional). ax gives offline ids a permanent id on import and keeps your id
  as their origin, so keep using your offline id until then.
