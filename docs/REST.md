# ax over REST

A configured remote ax host (`ax mcp remote serve --config <file>`) serves
ax tools over plain HTTP next to its MCP route. REST exists only on such a
host. Without one, REST is `unavailable`: use the local MCP server or the
CLI.

The agent instructions carry the same text, generated from the capability
registry (`ax_capability::CAPABILITIES`) for the ax you run:

```bash
ax instructions --transport rest
```

This page explains it for people. When the two differ, the generated text
is right for your build.

## Routes

`{project}` is the project id on the host, `{tool}` a tool id such as
`ax_explore`.

| Route | Methods | What it serves |
|---|---|---|
| `/v1/projects/{project}/tools/{tool}` | `POST`, `GET` | Every remotely served tool without a dedicated route. Same pipeline as the MCP route: token, grants, client scopes, project lock, rate limits and timeouts. |
| `/v1/projects/{project}/capabilities` | `GET` | What `ax_capabilities` reports: per capability and action its tier, scope, idempotency, error codes, mapping per transport, state on this host, and the resolved transport order, plus a `caller` block with the grants of your token. |
| `/v1/openapi.json` | `GET` | The OpenAPI document of the REST routes, generated from the registry, with the arguments of each tool. |
| `/projects/{project}/mcp` | `POST`, `DELETE` | MCP JSON-RPC over HTTP (`tools/list`, `tools/call`). |
| `/v1/projects/{project}/intelligence/{action}` | `POST`, `GET` | `ax_intelligence`, only on a host built with the `intelligence` feature. Its OpenAPI document is `/v1/openapi/intelligence.json`. |

Discovery only reports. When a transport is unavailable or forbidden, the
agent switches to the next one itself (MCP, CLI, REST, then the offline
spool); a refusal (`unauthorised`, `prohibited`) is blocked, never a reason
to switch.

## Authentication

Send `Authorization: Bearer <token>`. The token is an ax API key
(`ax mcp remote key --grant read|write|admin`), an access token from the
host's sign-in, or a client token. Read it from an environment variable or
the OS keyring. Never write its value into files, prompts or instructions.

Scopes: `ax:context` reads, `ax:write` also changes memory and policy, and
`ax:admin` also runs the admin tools. Each scope needs a grant on the
project.

## Calling a tool

`POST` sends the tool's arguments as a JSON object body
(`Content-Type: application/json`), under the argument names of its MCP
`inputSchema`. `GET` runs a tool or action that only reads, with the
arguments as query parameters. A call that writes needs `POST`. `HEAD` is
`GET` without a body: it never runs a write (a call that writes answers
405).

The reply is 200 with the tool's whole `structuredContent` (the REST
adapter always gets the full result, never the lean projection an MCP
client may get) plus the reply text as `text`. When the tool's own
structured result has a `text` field that differs, the reply text is in
`contentText` instead. The reply text carries the rule, skill, memory and
source bodies an MCP client reads. A tool without structured content
answers `{"text": "<text>"}`. A large reply can be a context-cache stub with
a `contextCacheId`: `ax_expand` with that id returns the rest.

```bash
# The token comes from the environment, never from this file.
curl -sS -X POST "$AX_BASE_URL/v1/projects/<project>/tools/ax_explore" \
  -H "Authorization: Bearer $AX_TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"query": "how is a turn started", "session": "<session id>"}'

curl -sS "$AX_BASE_URL/v1/projects/<project>/capabilities" \
  -H "Authorization: Bearer $AX_TOKEN"
```

### Session and chat

Pass the session id that preflight returns in the `session` argument, as
over MCP, on every call of the chat. The host also accepts `sessionId`,
`conversation`, `conversationId` or `chatId` (one per call) and reads it as
`session`. A tool whose own arguments declare one of these names (for
example `sessionId` of `ax_tool_economics` and `ax_optimization_advice`)
gets it as that argument: there it is not a chat alias, and only `session`
names the chat. A preflight without it starts a new chat. A REST call
without a chat id starts a new chat too: each REST call is stateless and
never continues the chat of another call. Keep the agent, session and turn
ids you have when you switch to REST from MCP or the CLI.

### Idempotency-Key

`Idempotency-Key: <key>` on the generic route holds 1 to 128 letters,
digits, `.`, `_` or `-`, the rule of an operation id. Any other key is
refused with 400 `invalid`.

The key is passed as `operationId` to a tool whose arguments have one
(`ax_remember`, `ax_spec_plan`, `ax_spec_revise`, `ax_spec_amend`, where
served). A retry with the same key and the same request then takes effect
once. The host binds a key to the first request that succeeded with it,
per credential and project. The same key with a different request is
refused with 409 `conflict`, and an `operationId` in the body that differs
from the key with 400 `invalid`. A call with `"action": "status"` and the
key only reads whether the write took effect, so it is not a different
request. The binding is kept in memory for the last 4096 keys; after a
restart of the host a reused key replays the first result, as the operation
ledger records it.

A tool without an `operationId` accepts the key only for a call that is
idempotent anyway. On any other call it answers 400 `invalid`: the header
gives no replay protection there, so never retry a write automatically.

### Transports setting

The host enforces the project's `transports` setting (`ax.json`, and
`~/.ax/config.json` on the host). When it forbids REST, the generic route,
the capabilities route and the dedicated REST routes of that project answer
403 `prohibited`. Discovery over MCP reports REST as forbidden there. The
MCP route is not affected.

## Admin log and governance (`ax_admin`)

`ax_admin` (P13 plan decisions 5 and 6) has no dedicated route: it is
called on the generic route `/v1/projects/{project}/tools/ax_admin`, and
only with the **admin grant** on the project. A context or write credential
gets the same 403 `unauthorised` over REST as over remote MCP, and the
refusal itself is written to the admin log (`admin.denied`). Both actions
only read, so `GET` with query parameters runs them as well as `POST`:

| Action | Arguments | Answer |
|---|---|---|
| `log` | `subjectType`, `event`, `before`, `limit` (1 to 200, default 50) | `rows`, newest first, and `next` (the `before` of the next page). The administrative actions of this project only: settings changes (the keys, never a value), seeding writes, learned-memory admin actions, the answer backend's `backend` and `test` actions (`answer.*`) and refused admin calls. Operational rows (plugins, server, vault, sign-in) and the call log are never in it. |
| `governance` | none | The project's governance state file named by `ax.json` `governance.stateFile`, read only: phases, owner decisions and warnings. Without the setting the answer is `disabled` (ADR-010). Pink Gate is always `PAUSED`, from code, whatever the file says. |

Any other action is `invalid` (400); there is no write path. A filter that
is not a lowercase name, or a `limit` or `before` below 1, is `invalid` as
well. The CLI equivalents are `ax admin log` and `ax admin governance`.

```bash
curl -sS "$AX_BASE_URL/v1/projects/<project>/tools/ax_admin?action=log&event=settings.set&limit=20" \
  -H "Authorization: Bearer $AX_TOKEN"
```

`ax_settings`, which switches learned memory and the other settings, is
called the same way with the admin grant; see
[Learned memory](LEARNED_MEMORY.md#ax-admin).

## Answer backend (`ax_answer` `backend` and `test`)

`ax_answer` has no dedicated route: call
`/v1/projects/{project}/tools/ax_answer` with `POST` and an `action`. Its
actions read with any project grant, except two (owner decision OD-40):
`backend` chooses the answer CLI of this machine for every project on it,
and `test` runs a vendor CLI probe on the server. Over REST and remote MCP
alike they need the **admin grant** on the project. A context or write
credential gets 403 `unauthorised`, the same refusal as over remote MCP,
and the refusal is written to the admin log (`answer.denied`); a call that
succeeds is written as `answer.backend` or `answer.test`, with the backend
name only. A client token never holds the admin grant. Discovery lists the
two under `adminActions` of `ax_answer`, and the OpenAPI document under
`x-ax-admin-actions`. Local MCP and the CLI (`ax answer`) are unchanged.

## Learned memory (`ax_learned_memory`)

`ax_learned_memory` has no dedicated route either: call
`/v1/projects/{project}/tools/ax_learned_memory` with an `action`. The
actions, their grants and their arguments follow the action table
`ax_capability::actions::LEARNED_MEMORY_ACTIONS` (the same table that
generates the agent instructions and discovery). A read action runs over
`GET` or `POST`; a write action needs `POST`. A call without an action
needs the admin grant.

| Action | Grant | Writes | Arguments |
|---|---|---|---|
| `status` | any project grant | no | none |
| `consolidate` | admin | yes | `dryRun`, `refreshAll` |
| `show` | any project grant | no | `id` |
| `conflicts` | any project grant | no | `state` |
| `resolve` | admin | yes | `conflictId`, `resolution` |
| `dataset_list` | any project grant | no | none |
| `dataset_show` | any project grant | no | `version`, `items` |
| `dataset_validate` | any project grant | no | `version` |
| `dataset_build` | admin | yes | `dryRun`, `seed` |
| `hardware` | any project grant | no | none |
| `train` | admin | yes | `dryRun`, `version`, `model`, `seed`, `hyperparameters` |
| `train_status` | any project grant | no | `job` (optional) |
| `train_cancel` | admin | yes | `job` |
| `evaluate` | admin | yes | `version` |
| `feasibility` | any project grant | no | none |
| `list` | any project grant | no | `status`, `type`, `after`, `limit` |
| `affected` | admin | no | `sourceId` (`<kind>:<id>`, for example `memory:<id>`) |
| `sweep` | admin | yes | `dryRun` |

`affected` only reads but needs the admin grant: its ids would disclose
that owner-only records exist. `sweep` consolidates, revokes datasets and
adapters, purges past retention and vacuums in one run; `dryRun: true`
writes nothing. `train` answers 403 `prohibited` on a Replica. Answers
carry counts, ids and states; a statement is returned only by `show`,
`list` and `dataset_show`, to a caller who may read it, and never for a
record whose source is gone. A caller without the grant gets 403
`unauthorised`, the same refusal as over remote MCP. See
[Learned memory](LEARNED_MEMORY.md#commands) and
[Deletion and revocation](LEARNED_MEMORY.md#deletion-and-revocation).

```bash
curl -sS "$AX_BASE_URL/v1/projects/<project>/tools/ax_learned_memory?action=status" \
  -H "Authorization: Bearer $AX_TOKEN"

curl -sS -X POST "$AX_BASE_URL/v1/projects/<project>/tools/ax_learned_memory" \
  -H "Authorization: Bearer $AX_TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"action": "sweep", "dryRun": true}'
```

## Status codes

A failed call on the generic route answers
`{"error": {"code": "<code>", "message": "<text>"}}`, with the HTTP status
of its code from the stable error taxonomy (`ErrorCode::http_status`):

| Code | HTTP | CLI exit |
|---|---|---|
| `unsupported` | 501 | 3 |
| `disabled` | 503 | 4 |
| `unavailable` | 503 | 5 |
| `unauthenticated` | 401 | 6 |
| `unauthorised` | 403 | 7 |
| `prohibited` | 403 | 8 |
| `invalid` | 400 | 9 |
| `conflict` | 409 | 10 |
| `timeout_uncertain` | 504 | 11 |
| `internal` | 500 | 1 |

A tool the host does not serve answers 404 with `unsupported`. A deferred
operation answers 501 `unsupported` with the step it is deferred to, and an
unsupported operation with why it is not built. Both answer so for every
caller, before any grant check. A refusal before the tool runs (token,
grant, client scope, origin, project, rate, re-index) answers as on the MCP
route. The MCP route keeps its own
statuses: a failed tool there is `isError: true` in a 200 reply. The
intelligence route keeps its own status table for compatibility.

Retry only an idempotent call (a read over `GET`, or a tool the reference
lists as idempotent). Retry only on 429, on a 503 whose `error.code` is
`unavailable` (or a 503 with `"reindexing": true`), or on 504 without
`"running": true`, with exponential backoff. `disabled` and `unavailable`
share 503, so the code decides: never retry a 503 `disabled`, because the
capability is switched off by configuration. After 504
`timeout_uncertain`, read the state before you do anything else.

## Operations that are not built

These `ax_learned_memory` operations are not built. Every transport answers
them with `unsupported` (CLI exit 3, HTTP 501) and the reason, for every
caller and before any grant check.

Deferred operations, planned for a later step:

| Action | Proposed CLI | Deferred to | Reason |
|---|---|---|---|
| `models_list`, `models_activate`, `models_rollback` | `ax learned-memory models list\|activate\|rollback` | P09 | feasibility not measured (OD-26) |
| `query` | `ax learned-memory query` | P10 | feasibility not measured (OD-26) |
| `benchmark` | `ax learned-memory benchmark` | P15 | feasibility not measured (OD-26) |
| `enable`, `disable` | `ax learned-memory enable\|disable` | P13.A | learned memory is switched on with `ax settings set` on the machine (OD-36), and AX Admin can switch it off for a project; not an agent call (ADR-007) |

Unsupported operations, not built and not planned (discovery lists them as
`unsupported`, not `deferred`):

| Action | Proposed CLI | Reason |
|---|---|---|
| `doctor` | `ax learned-memory doctor` | `status` and `hardware` report what a doctor would (P12 decision 3) |

The proposed CLI words are not commands yet.
