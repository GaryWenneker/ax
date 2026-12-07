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
arguments as query parameters. A call that writes needs `POST`. The reply
is 200 with the tool's `structuredContent`, or `{"text": "<text>"}` when the
tool has none.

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
`session`. A preflight without it starts a new chat. Keep the agent,
session and turn ids you have when you switch to REST from MCP or the CLI.

### Idempotency-Key

`Idempotency-Key: <key>` on the generic route is passed as `operationId` to
a tool whose arguments have one (`ax_remember`, `ax_spec_plan`,
`ax_spec_revise`, `ax_spec_amend`, where served). A retry with the same key
then takes effect once. An `operationId` in the body that differs from the
key is refused with 400 `invalid`. On other tools the header gives no
replay protection, so never retry a write automatically.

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

A tool the host does not serve answers 404 with `unsupported`; a deferred
operation answers 501 `unsupported` with the step it is deferred to. A
refusal before the tool runs (token, grant, client scope, origin, project,
rate, re-index) answers as on the MCP route. The MCP route keeps its own
statuses: a failed tool there is `isError: true` in a 200 reply. The
intelligence route keeps its own status table for compatibility.

Retry only an idempotent call (a read over `GET`, or a tool the reference
lists as idempotent) and only on 429, 503, or 504 without
`"running": true`, with exponential backoff. After 504 `timeout_uncertain`,
read the state before you do anything else.

## Deferred operations

These `ax_learned_memory` operations are not built. Every transport answers
them with `unsupported` (CLI exit 3, HTTP 501) and the reason:

| Action | Proposed CLI | Deferred to | Reason |
|---|---|---|---|
| `models_list`, `models_activate`, `models_rollback` | `ax learned-memory models list\|activate\|rollback` | P09 | feasibility not measured (OD-26) |
| `query` | `ax learned-memory query` | P10 | feasibility not measured (OD-26) |
| `benchmark` | `ax learned-memory benchmark` | P15 | feasibility not measured (OD-26) |
| `enable`, `disable` | `ax learned-memory enable\|disable` | P13.A | the machine configuration and AX Admin switch learned memory on, not an agent call (ADR-007) |
| `doctor` | `ax learned-memory doctor` | P12.A | not built: `status` and `hardware` report what a doctor would |

The proposed CLI words are not commands yet.
