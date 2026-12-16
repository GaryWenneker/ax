# A read API over REST

Status: draft

## Why

`ax server` speaks REST for one purpose: replication between machines. A client that has no
MCP and no `ax` binary cannot ask the server what a session held, what a turn delivered, or
which memories match a text. The AX Validator names these as contracts over REST
(`session.get`, `memory.recall`, `memory.count`, `transcript.get`, `delivery.manifest.get`,
`artifact.get`) and reports them as a missing capability today.

This is a new network surface. It serves memories, requests and answers, so it is specified
before it is built.

## What

Read-only routes below `/v1/projects/{id}/`, on the listener that serves replication:

| Route | Answer | Same engine as |
|---|---|---|
| `GET sessions/{session}` | The session with its ordered turns | `ax sessions get` |
| `GET sessions/{session}/transcript` | The session's conversation entries in order | `ax durable read` |
| `GET memories?query=&session=&limit=` | Ranked matches with `sessionId` and `turnId` | `ax recall` |
| `GET memories/count?text=` | `{ "count": n }` | `ax recall` with `countText` |
| `GET deliveries/{session}/{turn}` | The delivery manifest | `ax delivery manifest` |
| `GET deliveries/{session}/{turn}/artifacts/{role}/{index}?sha256=` | The original bytes, `application/octet-stream` | `ax delivery artifact` |

- Every route answers from the server's copy of the project. What replication has not brought
  to the server is not there: the answer is `404`, never an empty success.
- An artifact is served only when its bytes match its sha256; a missing or changed object is
  `409` with the reason.
- Nothing is written. There is no route that rebuilds a tree, starts a run or stores a memory.
- `/openapi.json` names every route.

## Access

- A credential of the project is required on every route: the replication node credential, or
  an API key with a read grant. No route answers without one, on loopback too.
- A grant is per project. A credential of one project gets `404` for another, so the answer
  does not say whether that project exists.
- Requests are rate limited per credential, and an artifact answer is bounded by the size the
  delivery store keeps (8 MB per object).
- Plain HTTP stays limited to loopback and private addresses, as for replication; TLS ends at
  the reverse proxy.
- Every read is in the audit trail with the credential, the route and the ids asked for, never
  the bodies.

## Needed first

- The delivery tables (`delivery_manifests`, `delivery_objects`) and the conversation entries
  are not replicated today. Without that the server holds nothing to serve for the last two
  rows and the transcript.
- A decision on which grant may read conversations. A memory may be shared with a team while
  the full exchange of a session is not.

## Not in this draft

- Writing over REST (`memory.write`), agent runs and replay.
- Searching the code graph over REST.

## Open questions

1. Is the replication node credential enough, or does a reader need its own key with its own
   grant?
2. Are conversations (`transcript`) served at all, or only to the session's own user?
3. Is the same API wanted on the remote MCP server's listener, where grants already exist?
