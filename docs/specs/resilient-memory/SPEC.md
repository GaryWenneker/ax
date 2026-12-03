# SPEC: AX Resilient Memory, offline event protocol v1

Specification id: `AX-SPEC-RESILIENT-MEMORY`. Status: **draft**, written by the
agent from the owner's request of 2026-12-03 ([REQUEST.md](REQUEST.md)) and the
audit ([AUDIT.md](AUDIT.md)). Capture is not approval: only the owner approves
this document. Tier: data written by agents and imported into the project
database (untrusted input).

This document is the A.6 deliverable: it fixes the envelope, publication,
identity, ordering, receipt and conflict semantics that the code implements.

## 1. Where it lives

As built (Phases B to H):

| Piece | Location | Role |
|---|---|---|
| Protocol | `crates/ax-offline`: `model` (envelope, receipt, event types), `ids`, `limits`, `validate` (format, size, depth, project, credentials) | Depends only on `ax-utils`, `serde`, `serde_json`, `blake3`, `uuid` |
| Spool | `ax-offline::spool` (layout, atomic and marker publication, claims, receipts, relocation, pruning, audit trail), `writer` and `transport` (the MCP → CLI → spool → UNPERSISTED ladder) | Every state change is a rename or a no-clobber link |
| Recovery engine | `ax-offline::engine` (discover, claim, order per stream, decide, receipt), `reconstruct` (what an agent knows offline: the last snapshot plus the events still waiting, in import order) | Talks to the database only through the `Importer` trait |
| Operations | `ax-offline::ops` (status, list and filters, inspect, validate, retry, resolve, doctor, prune, upload), `config`, `metrics`, `clients` | Shared by CLI, MCP and ax-admin |
| Import | `ax-memory::offline` (`DbImporter`, `offline_applied`, `offline_id_map`, authorization of destructive events), `ax-usage::offline` (`FullImporter`: sessions, turns, specs, plans, working context; triggers, snapshot, remote import, status and settings JSON) | The same domain operations as online writes |
| Surfaces | `ax-cli` `ax offline …`; `ax-mcp` `ax_offline` (opt-in), preflight's import and the server's startup and periodic import; ax-admin **Offline & recovery** page | Slim build |
| Agent instructions | `ax-policy` templates: `degraded-continue` and the IDE files; `.ax/offline/protocol.md` and `schemas/` written into each spool | |

Nothing is written in `crates/ax-web` or `crates/ax-desktop-client`.
User documentation: the site guide `guides/offline-memory.md`; performance:
[PERFORMANCE.md](PERFORMANCE.md).

## 2. Spool layout

```
<project>/.ax/offline/
  manifest.json        written once by ax; identifies the project for agents
  protocol.md          the self-contained writing guide for agents
  schemas/             event-v1, receipt-v1, snapshot-v1 JSON Schemas (reference)
  staging/             atomic writers' temporary files
  pending/             published events  <event_id>.json  [+ <event_id>.ready.json]
  processing/          events claimed by one worker  <event_id>.json + <event_id>.claim.json
  synced/              imported events (pruned after retention)
  rejected/            permanently invalid events + <event_id>.reason.json
  conflicts/           valid events that cannot be applied safely + reason
  receipts/            <event_id>.json, one durable receipt per decided event
  context/             snapshots (Phase E)
  implementation/      offline spec, plan and progress records
  resolutions.jsonl    audit trail of manual decisions (Phase F)
  sync-state.json      metrics of the imports on this machine (Phase G)
  clients.json         server side: last report per uploading client (Phase G)
```

`sync-state.json` and `clients.json` are observability only. Nothing reads
them to decide what to import; losing them loses history, never events.

`.ax/` is already excluded from Git (except `.ax/policy/`), so no runtime file
can be committed by accident; `.gitignore` is not changed. Initialization
creates what is missing and never overwrites an existing file
(`preserve-user-policy`). On Unix, directories are `0700` and files ax writes
are `0600`.

## 3. Event envelope v1

```json
{
  "protocol": "ax.offline",
  "schema_version": 1,
  "event_id": "7d0c1c9e-3f0a-4c55-9a51-2b7e5d0f4a11",
  "event_type": "decision.recorded",
  "publication": "atomic",
  "created_at": "2026-12-03T11:48:00Z",
  "project_id": "<manifest.json project_id>",
  "session_id": "axs_3f59fbb525654661",
  "agent_chat_id": "optional",
  "turn_id": "optional",
  "stream_id": "offline:claude-7d0c",
  "sequence": 4,
  "depends_on": ["<event_id>"],
  "source": { "agent": "claude", "transport": "offline", "reason": "mcp_and_cli_unavailable" },
  "references": { "work_item_id": null, "spec_id": "AX-SPEC-RESILIENT-MEMORY", "plan_id": null, "step_id": "B.5" },
  "payload": { "title": "…", "body": "…", "tags": [], "files": [] }
}
```

Required: `protocol`, `schema_version`, `event_id`, `event_type`,
`project_id`, `stream_id`, `sequence`, `source.agent`, `payload`.
Optional: `publication` (default `atomic`), `created_at`, `session_id`,
`agent_chat_id`, `turn_id`, `depends_on` (default empty, at most 64),
`source.transport` (default `offline`), `source.reason`, `references`.
Unknown top-level fields are rejected (a typo must not pass silently).

### 3.1 Identifiers

- An identifier (`event_id`, `stream_id`, any id in `depends_on`, session, turn,
  chat, spec, plan, step and work item ids) is 1 to 128 characters from
  `[A-Za-z0-9._:-]`, does not start with `.`, and contains no `..`. This keeps
  every id safe as a file name on Windows, macOS and Linux and rules out path
  traversal. `event_id` additionally must not contain `:` (Windows file names).
- `event_id` is chosen once by the writer and never changes: retries and
  replays reuse it. A UUID is recommended; ax generates UUID v4.
- An id that begins with `offline:` is **provisional**: the writer invented it
  because no authoritative id was available. Import maps it to a canonical id
  and keeps the original for provenance (Phase E). Any other id is an existing
  ax id and must not be invented.
- `project_id` must equal `project_id` in `manifest.json`. When the manifest has
  no project id (the project was never opened by an ax that knows its id), the
  event stays pending with reason `project_identity_unresolved`; it is never
  imported into a guessed project.
- A writer that cannot read a project id (no manifest, or `project_id: null`)
  writes `offline:unresolved-project`. Like any provisional `project_id`, it
  makes the event wait with `project_identity_unresolved` until the owner
  assigns the project; it is never rejected and never imported on a guess.
- The project id is created once per ax database (`project_metadata` key
  `offline_project_id`, a UUID). The first import fills a manifest without a
  project id; a manifest naming another id is never imported into this
  database (`project_mismatch`).

### 3.2 Ordering

- `sequence` is a non-negative integer, increasing within one `stream_id`. A
  stream is one writer (one agent chat). Sequences are not global.
- `depends_on` names events that must be applied first. An event whose
  dependency is neither applied nor present is **deferred**, not rejected.
- `created_at` is informational. Ordering never depends on wall-clock time.

### 3.3 Event types and payloads

| Type | Required payload fields | Maps to (Phase D) |
|---|---|---|
| `memory.created`, `decision.recorded`, `lesson.learned` | `body` (string); optional `title`, `kind`, `tags[]`, `files[]`, `triggers[]` | `remember_with_id` with the event-derived id |
| `memory.updated` | `memory_id`, `body` or `title`; optional `expected_updated_at` | memory update with revision check |
| `memory.deleted` | `memory_id` | destructive: conflict record, applied only after authorized resolution |
| `session.started`, `session.updated`, `session.completed` | none; optional `objective`, `summary` | session row (Phase E) |
| `turn.started`, `turn.completed`, `turn.failed` | none; optional `prompt`, `outcome`, `error`, `files[]` | turn row of the session (Phase E) |
| `spec.created` | `title`, `body` | spec draft |
| `spec.updated` | `body`, `based_on_revision` (integer), `references.spec_id` | spec draft revision; stale parent is a conflict |
| `plan.created` | `title`, `body`, `references.spec_id` | plan draft |
| `plan.updated` | `body`, `based_on_revision`, `references.plan_id` | plan draft revision |
| `plan.step.started`, `.completed`, `.failed`, `.blocked` | `references.plan_id`, `references.step_id`; optional `note`, `evidence[]` | progress record |
| `plan.completed` | `references.plan_id` | progress record |
| `context.updated` | at least one of `facts[]`, `decisions[]`, `files[]`, `symbols[]`, `open_questions[]`, `objective` | `ax_session` add |
| `context.checkpoint` | `summary` | checkpoint |
| `test.result` | `command`, `status` (`passed`, `failed`, `skipped`, `not_run`); optional `summary` | memory kind `note`, tag `test-result` |
| `error.recorded` | `message` | memory kind `note`, tag `error` |

A well-formed envelope with any other type is **unsupported**: it is kept in
`rejected/` with reason `unsupported_event_type` and can be retried by a later
ax that knows the type. Nothing is discarded.

## 4. Publication

Two modes, stated in the event's `publication` field.

**atomic** (ax and any writer that can rename): write
`staging/<event_id>.<random>.tmp`, flush and close, then publish it to
`pending/<event_id>.json` with an operation that fails if the target exists
(ax uses a hard link followed by removing the temporary file; a plain rename
can replace a target on Unix). If the target exists with identical bytes the
publish is a no-op; with different bytes it is a **collision** and nothing is
overwritten.

**marker** (a writer that can only create files): write
`pending/<event_id>.json` first, then `pending/<event_id>.ready.json`:

```json
{ "protocol": "ax.offline.ready", "schema_version": 1, "event_id": "<same id>" }
```

A marker-mode event without its ready file is not consumed. An event whose
JSON does not parse is treated as still being written for a grace period (60
seconds after its last modification); after that it is rejected as
`malformed_json`. Writers must never edit a published event.

Durability: ax syncs the file before publishing (`fsync`). A file-only agent
cannot sync and does not claim power-loss durability.

## 5. Lifecycle and recovery semantics

```
pending ──claim (atomic rename)──▶ processing ──▶ synced     (receipt accepted | already_imported)
   ▲                                  │      ├──▶ rejected   (receipt rejected | unsupported_version | invalid_project | unauthorized)
   └──── defer / stale claim ◀────────┘      └──▶ conflicts  (receipt conflict)
```

- Claim: `rename(pending/<id>.json → processing/<id>.json)`; exactly one worker
  succeeds because the source disappears. The winner writes
  `processing/<id>.claim.json` with its worker id and time.
- A claim older than the claim timeout (default 300 s) is returned to
  `pending/` by the next worker.
- Deferred events go back to `pending/` with a `deferred` receipt that counts
  attempts.
- Delivery is at-least-once; application is idempotent: the database keeps an
  `offline_applied(event_id, content_hash, event_type, project_id, stream_id,
  sequence, canonical_ids, applied_at)` (migration 55)
  row written in the same transaction as the domain change where the domain
  operation allows it. A second delivery with the same hash yields
  `already_imported`; with a different hash it is a `conflict`
  (`event_id_reused`).
- Receipts are written after the database commit, atomically, never before.
- Prune deletes only `synced/` events whose receipt is `accepted` or
  `already_imported` and older than retention. It never touches `pending/`,
  `processing/`, `rejected/` or `conflicts/`.

Import (Phase D, `ax_offline::run` with `ax_memory::offline::DbImporter`):

- A batch is processed in `(stream_id, sequence)` order. An event whose
  dependency is in the same batch is postponed until the dependency is
  decided; a dependency cycle is deferred.
- Applied: `memory.created`, `decision.recorded`, `lesson.learned`,
  `test.result`, `error.recorded` (a new memory whose id is the event id,
  source `offline`, tag `offline`), and `memory.updated` (a stale
  `expected_updated_at` is a `stale_revision` conflict). `memory.deleted` is
  always a conflict (`destructive_change_needs_review`).
- A memory id that already exists or was purged is a `memory_id_taken`
  conflict; nothing is overwritten.
- A store failure (locked, full) defers the event and stops the run.
- Trigger: every preflight imports at most `preflight_max_events` (25)
  events in about `preflight_budget_ms` (50 ms; section 7) and reports
  the counts under `offline` in its reply when there was work.

Import (Phase E, `ax_usage::offline::FullImporter` over `DbImporter`):

- Provisional ids: a session, turn, spec or plan id that starts with
  `offline:` is mapped once to a canonical id in `offline_id_map`
  (migration 56): session `axs_<16 hex>`, turn `turn_<16 hex>`, spec and
  plan `<slug>-<8 hex>`. The first mapping wins; the offline id is kept.
  Any other id is used as given.
- `session.*` creates or updates the session row; `turn.*` creates or
  finishes a turn of that session (prompt at most 8,000 characters, outcome,
  files; `turn.failed` stores `failed: <error>`). A turn of another session
  is a `turn_belongs_to_another_session` conflict. A `summary` or
  `objective` also becomes a memory of the session.
- Every memory of an event with a `session_id` belongs to the canonical
  session.
- `spec.created`, `plan.created`, `spec.updated`, `plan.updated` go through
  the existing registry as drafts. A missing spec defers the plan
  (`dependency_pending`); an id that already exists with another body is a
  `spec_exists` or `plan_exists` conflict; a stale `based_on_revision` is
  `stale_revision`. A replay with the same body is `already_imported`.
- `plan.step.*` and `plan.completed` become memories tagged `plan-progress`,
  `plan:<id>`, `step:<id>`; `context.checkpoint` a memory tagged
  `checkpoint`.
- `context.updated` adds its fields to the working context of the canonical
  session; it is deferred while the index or the working context is off.

### 5.2 Context snapshot

Preflight writes `context/latest.json` (a snapshot with `kind` `context`) at
most every 300 s. `data` holds `generated_at`, `valid_until` (24 hours
later), the project, recent sessions, working contexts, specs and plans (ids,
titles, latest revisions), recent decisions, rule names and levels (never
bodies), the spool status, `completeness` and `limitations`. A snapshot in
which the credential check finds a secret is not written.

An agent without ax reconstructs its context as that snapshot plus the
events in `pending/` and `processing/` in `(stream_id, sequence)` order
(`ax_offline::reconstruct`). A missing snapshot, or one past `valid_until`,
is stale: rules, plans and authorization in it are checked again before they
are relied on. `protocol.md` section 6 tells agents this.

### 5.1 Receipt v1

```json
{
  "protocol": "ax.offline.receipt",
  "schema_version": 1,
  "event_id": "…",
  "project_id": "…",
  "status": "accepted",
  "decided_at": "2026-12-03T12:15:00Z",
  "content_hash": "blake3 hex of the event bytes",
  "canonical_ids": { "memory_id": "…" },
  "duplicate": false,
  "attempts": 1,
  "reason": null
}
```

`status` is one of `accepted`, `already_imported`, `deferred`, `conflict`,
`rejected`, `unauthorized`, `unsupported_version`, `invalid_project`. Only
`accepted` and `already_imported` allow cleanup. (Deviation: the request names
the timestamp `imported_at`; `decided_at` is used because a receipt also
records decisions that imported nothing.)

### 5.3 Remote upload

A remote ax cannot read the client's files. The client (`ax offline sync
--remote URL`, `ax_offline::ops::upload`) asks the remote's `ax_offline`
`status` for its project id, records it in a manifest that has none (a
manifest naming another project stops the upload), then sends ready events in
batches of `max_batch_size` (at most 100 per call) as `ax_offline` `import`
with `{eventId, body}` pairs, `body` being the event file's exact text. The
server publishes each into its own spool as untrusted input, imports with the
same engine, and answers with one receipt per event. The client applies a
receipt only when its `content_hash` matches the bytes it sent; anything else
stays pending (`no_remote_receipt`). A transport error returns every claimed
event to `pending/` (`remote_unreachable`). A resend after a lost answer gets
the stored receipt back, so nothing is imported twice. Events that could
never be accepted (invalid, unresolved project) are decided locally and never
sent. A remote without `ax_offline` (an older ax) fails the call; the events
stay pending.

Remotely, `status` and `import` need the write grant (an OAuth client:
`memory:write`); every other action needs the admin grant.

### 5.4 Manual resolution and triggers

`ax offline resolve ID --retry` (or `retry`) moves an event from `conflicts/`
or `rejected/` back to `pending/`. `--dismiss` moves a conflict to `rejected/`
with reason `dismissed`: ax stays as it is and the event file is kept.
`--apply --yes` is the authorization for a destructive event
(`memory.deleted`): it stores `offline_authorized:<event_id>` = the event's
content hash in `project_metadata` and queues the event; the importer applies
it only for exactly those bytes. Applying is CLI-only; `ax_offline resolve`
refuses it. Every decision is appended to `.ax/offline/resolutions.jsonl`
(event id, action, folders, previous reason, actor, note, time).

Triggers: preflight (bounded by `preflight_budget_ms` and
`preflight_max_events`); a local MCP server once after it opens the project
and its index catch-up is done (an agent's reconnect starts a new stdio
server, so startup and reconnect are the same moment; `sync_on_reconnect`
applies when `sync_on_startup` is off); every `sync_interval_seconds` while
that server runs; `ax offline sync`; `ax_offline sync`. The server worker
runs only when `pending/` or `processing/` holds an entry, so an idle project
costs one directory read per round. Every trigger except preflight prunes
acknowledged events past `retention_days` afterwards (right away when
`archive_synced_events` is false).

### 5.5 Observability and client visibility

Every import that reaches a spool (not `disabled`, not `no_spool`) is folded
into `sync-state.json`: runs, failures, failures in a row, last attempt, last
success, last failure, duration, trigger, outcome (`done`, `partial`, `idle`,
`store_unavailable`, `project_mismatch`, `error`), the last error (at most
300 characters) and the counts of the last run. An idle run (nothing waiting)
is folded in only when it ends a failure streak, so preflight's common case
writes nothing (Phase H, PERF-001). Logging is rate-limited on
that state: a failure is logged the first time, when its text changes, and
at 2, 4, 8, … repeats, each line saying how many were held back; the first
success after failures is logged once (`ax::offline` target). Nothing is
logged for a quiet success.

A remote server cannot read a client's spool. `ax offline sync --remote`
sends, with each `import` call, a `client` report: `client_id` (16 hex
characters, a hash of the spool path and the manifest's creation time; no
host name or path), an optional `label` (`AX_CLIENT_NAME`), and the
client's own `pending`, `processing`, `conflicts`, `rejected` and
`oldest_pending_age_seconds`. Unknown keys are refused; a missing count
stays missing. The server keeps the last report per client (at most 256,
oldest dropped) with its arrival time. `ax_offline clients` and
`ax offline clients` show each as `RECENT` (within 15 minutes) or
`LAST_KNOWN` with its age. A client that never reported is not listed and
its state is UNKNOWN; ax-admin never sums a count that one client did not
report (the total is UNKNOWN). `clients`, `settings` and `configure` are
admin actions remotely; a write key keeps `status` and `import` only, so it
cannot see other clients.

`list` takes exact-match filters (project, agent, session, turn, spec, plan,
step, event type, receipt status). A filtered listing reads at most the
oldest 5,000 files of a folder and reports `scan_truncated` when there were
more. `configure` (and `ax offline config --set/--unset`) writes keys of the
project's `"offline"` section under a lock, after checking every value
against the ranges of section 7; nothing is written when one is wrong, other
keys of `ax.json` are kept, and the user file is never changed.

## 6. Validation and security

Every event is untrusted. In this order, the first failure decides:

1. Path: the file is a regular file (not a symlink); `.ax/offline` and its
   subdirectories are not symlinks. Otherwise `unsafe_path`, the file is left
   where it is and reported.
2. Size: at most `max_event_size_bytes` (default 1 MiB): `too_large`.
3. UTF-8 JSON object: `malformed_json` (after the grace period).
4. `protocol` is `ax.offline`; `schema_version` is 1: `unsupported_version`.
5. Envelope fields and identifiers (3, 3.1): `invalid_envelope`.
6. `event_id` matches the file name: `invalid_envelope`.
7. `project_id` matches the manifest: `invalid_project` (or deferred while the
   manifest has no id).
8. Event type known: `unsupported_event_type`.
9. Payload fields (3.3): `invalid_payload`. String fields at most 256 KiB,
   arrays at most 1,000 items, nesting at most 16 levels.
10. Credentials: any object key that names a credential (`password`, `token`,
    `secret`, `api_key`, `authorization`, `*_key`) with a non-empty value, or
    any whitespace-separated token that the shared detector
    (`ax_utils::redact::looks_like_secret`) flags: `credential_detected`. The
    event is quarantined in `rejected/`; the reason file names the JSON path,
    never the value.

Logs and diagnostics name event ids, types and reason codes, never payload
text. Imported memory is data: it gets the existing provenance and trust level
of agent-written memory and never becomes a rule.

## 7. Limits and configuration

Under `"offline"` in `ax.json` (or `.ax.json`) and `~/.ax/config.json`
(`ax_offline::config`): `enabled` true, `auto_sync` true, `sync_on_startup`
true, `sync_on_preflight` true, `sync_on_reconnect` true,
`sync_interval_seconds` 30 (0 = off, else 5 to 86,400), `preflight_budget_ms`
50 (1 to 5,000), `preflight_max_events` 25, `max_batch_size` 100,
`max_event_size_bytes` 1,048,576 (1 KiB to 16 MiB), `max_storage_mb` 100,
`archive_synced_events` true, `retention_days` 30, `export_context_snapshots`
true, `conflict_policy` `"defer"` (the only value), `claim_timeout_seconds`
300, `malformed_grace_seconds` 60.

Precedence: project file, then user file, then default, with two security
exceptions: `enabled: false` in either file wins, and the smaller
`max_event_size_bytes` and `max_storage_mb` apply. Out-of-range values are
clamped, unknown keys and unreadable files reported (`ax offline status`,
`doctor`); none is fatal. `enabled` false stops every trigger, manual sync
and remote import. When a publish would exceed `max_storage_mb` it fails with
`storage_pressure`; nothing is deleted to make room. A policy that forbids
local plaintext memory sets `enabled` false and the agent reports
`AX: BLOCKED`.

## 8. Agent status lines

`AX: CONNECTED` (MCP acknowledged), `AX: DEGRADED` (CLI acknowledged),
`AX: OFFLINE` (local event published, synchronization pending),
`AX: RECOVERING`, `AX: UNPERSISTED` (no permitted mechanism, for example a
read-only filesystem), `AX: BLOCKED` (policy or authorization). Reported once
per turn when the mode changes.

## 9. Deviations from the request

| Request | This spec | Why |
|---|---|---|
| UUID v7-like ids in the example | Any file-safe id; UUID recommended | Agents without tools cannot make UUID v7; uniqueness plus the hash check is what matters |
| `imported_at` in receipts | `decided_at` | Receipts also record non-imports |
| `.gitignore` extended | unchanged | `.ax/` is already ignored; the spool is inside it |
| Unsupported events kept "explicitly classified" | kept in `rejected/` with `unsupported_event_type`, retryable | `rejected/` is the inspected quarantine; `retry` moves them back |
| MCP tools `ax_offline_status`, `_import`, `_validate`, `_receipts`, `_conflicts`, `_resolve` | One tool `ax_offline` with an `action`, hidden from the default list (`AX_MCP_TOOLS=offline`) | The request asks not to grow the default tool footprint; one grouped, opt-in tool costs one schema (under 3 KB). `receipts` is `inspect` |
| CLI startup trigger | Not done; MCP server start, preflight (`ax preflight` too) and `ax offline sync` | A short-lived CLI command would pay for an import on every invocation |
| UI "in the existing AX UI" | The Offline & recovery page in ax-admin | Rule `slim-ax-only`: new UI goes to the headless admin; the Command Center (`ax web`) is not changed |
| MCP and CLI availability on the dashboard | MCP shown as connected (the page uses it); CLI shown as UNKNOWN | A server cannot tell whether a client machine has a working CLI; it is not assumed |
| Full edition support | Slim and headless only | Rule `slim-ax-only` forbids writing old ax; Full links the same crates, so the shared code reaches it without changes there |
