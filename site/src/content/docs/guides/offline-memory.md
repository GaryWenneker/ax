---
title: Offline memory
description: How agents keep their decisions, sessions and plans when ax is unreachable, and how ax imports, recovers and reports them.
---

An agent that cannot reach ax keeps working. What it decides, learns and
plans is written as small JSON files in the project, and ax imports each file
exactly once when it runs again. Nothing is lost silently, nothing is imported
twice, and nothing destructive happens without a person.

![The Project memory page](/screenshots/ax-admin-page-memory-notes.png)

This page explains when that happens, how to integrate with it, how to
recover, and what it does not do. The [memory guide](/guides/memory/#offline-events)
describes what an imported event becomes; the [CLI reference](/reference/cli/#ax-offline)
lists every `ax offline` command.

![ax offline --help](/screenshots/cli-help-offline.png)

## When ax falls back

An agent tries the ways to reach ax in this order and stops at the first that
works:

![Processing events](/screenshots/ax-admin-page-system-offline-tab-processing.png)

| Order | Mechanism | Status line the agent reports |
|---|---|---|
| 1 | The ax MCP tools | `AX: CONNECTED` |
| 2 | The `ax` command | `AX: DEGRADED` |
| 3 | A file in `.ax/offline/pending/` | `AX: OFFLINE` |
| 4 | Nothing could be written (for example a read-only disk) | `AX: UNPERSISTED` |

`AX: RECOVERING` means ax is importing what was written offline. A refusal by
policy or authorization is `AX: BLOCKED`, never a reason to fall back: the
offline folder is not a way around a rule. Agents report the line once, when
the mode changes.

![Synced events](/screenshots/ax-admin-page-system-offline-tab-synced.png)

The instructions ax installs for agents (the `degraded-continue` rule and the
IDE files) already describe step 3, so an agent needs nothing else.

![ax recall finds nothing for a Dutch question until the model is on; then it finds the English memory about the SQLite lock](/screenshots/cli-semantic-recall.png)

## What happens to an offline event

1. The agent writes `.ax/offline/pending/<id>.json` and, when it cannot
   rename files, `<id>.ready.json` next to it.
2. The next `ax_preflight` or `ax preflight` imports up to 25 events in at
   most 50 ms; a local MCP server also imports when it starts and every 30
   seconds; `ax offline sync` imports everything on demand.
3. Each event is checked (format, size, project, credentials) and applied
   through the same code as an online write. Its receipt in
   `.ax/offline/receipts/` says what happened.
4. Imported events move to `synced/` and are pruned after 30 days. Invalid
   ones wait in `rejected/`, ones that need a person in `conflicts/`, each with
   its reason. Nothing is deleted.

An event that holds something that looks like a credential is rejected and
its payload is never shown, copied or uploaded. A `memory.deleted` event is
never applied by itself: it waits in `conflicts/` until someone runs
`ax offline resolve ID --apply --yes`, and that authorization covers exactly
those bytes.

![ax offline resolve --help](/screenshots/cli-help-offline-resolve.png)

### What a session and its turns become

A session that an agent wrote as offline events is a session of the project
like one a hook or the CLI registered. `ax sessions list` and `ax_sessions`,
which AX Admin reads, show it with `source: offline`, named by what was asked
first, with the number of its turns. `ax sessions get <id> --json` gives each
turn: what was asked, whether it finished or failed, and when it began and
ended.

![A chat an agent wrote as offline events, listed and opened as a session of the project](/screenshots/cli-offline-session.png)

- **The times are the agent's.** The start of the session and each turn
  carry the time of their event (`created_at`), not the time ax imported
  it. Its `origin` is `recovered`, as for every session ax wrote after the
  fact. Working notes the events brought are dated at the import, so the
  list shows the import as the session's last activity.
- **A turn that ended is kept for the next chat.** It goes into the turns of
  [project intelligence](/guides/project-intelligence/), with the branch and
  the commits the event names, so a new chat is told where that one stopped.
- **A chat ax knows already keeps what it is.** An offline turn that names a
  registered session joins that session; its source, title and agent stay.
- **A deleted session stays deleted.** Events of a session someone removed
  with `ax sessions delete` are imported, and the session is not listed again.
- **A question about a period counts it.** The requests of the chat are
  among the work of their day in `ax history` and in a new chat's answer to
  "what did I do last week?".
- **No turn memory.** An imported turn is not a memory in the vault, so
  `ax recall` does not find how it ended; the decisions and lessons the agent
  wrote as events are memories, as before.

## Integrations

| How the agent reaches ax | What to use |
|---|---|
| MCP | Nothing to do: preflight imports. The `ax_offline` tool (status, list, inspect, validate, sync, retry, resolve, clients, settings) is opt-in: `AX_MCP_TOOLS=offline` |
| CLI | `ax offline …`, every subcommand with `--json` |
| Files only | Write events as described below; read `.ax/offline/context/latest.json` for what ax knew |
| Remote ax | `ax offline sync --remote URL` with a write key in `AX_REMOTE_KEY`: the server cannot read your files, so the client uploads them and keeps the receipts. On a machine without a local ax database, the first upload completes the folder an agent started and writes the remote's project id into `.ax/offline/manifest.json`; events written after that carry it |
| Browser | The **Offline & recovery** page of [ax-admin](/guides/remote-admin/#pages) |

### Writing an event without ax

The complete format is in `.ax/offline/protocol.md` in every project that has
a spool, with JSON Schemas in `.ax/offline/schemas/`. A decision, written by
an agent that can only create files:

![Rejected events](/screenshots/ax-admin-page-system-offline-tab-rejected.png)

```json
{
  "protocol": "ax.offline",
  "schema_version": 1,
  "event_id": "3f1c2a9e-7d4b-4c55-9a51-0e7f0a6b1c2d",
  "event_type": "decision.recorded",
  "publication": "marker",
  "project_id": "<project_id from .ax/offline/manifest.json>",
  "stream_id": "offline:my-agent-7k2",
  "sequence": 0,
  "source": { "agent": "my-agent" },
  "payload": { "title": "Use the spool for retries", "body": "Why and what was decided." }
}
```

Save it as `.ax/offline/pending/3f1c2a9e-7d4b-4c55-9a51-0e7f0a6b1c2d.json`,
then create `3f1c2a9e-7d4b-4c55-9a51-0e7f0a6b1c2d.ready.json` beside it:

![Conflicts](/screenshots/ax-admin-page-system-offline-tab-conflicts.png)

```json
{ "protocol": "ax.offline.ready", "schema_version": 1, "event_id": "3f1c2a9e-7d4b-4c55-9a51-0e7f0a6b1c2d" }
```

Rules for writers: one new id per event; `sequence` counts from 0 per
`stream_id`; reuse the session, turn, spec, plan and step ids you have and
prefix an id you invent with `offline:`; never edit a published event; never
put a credential in one. Supported types are memories (`memory.created`,
`decision.recorded`, `lesson.learned`, `memory.updated`, `memory.deleted`),
sessions and turns, specs and plans and their steps, working context and
checkpoints, test results and errors, and [agent bridge](/guides/bridge/#offline-bridge-events)
messages and receipts (`bridge.message`, `bridge.receipt`). A bridge event is
imported once into the bridge store; an approval in one is refused, because only
the user writes approvals, in AX Admin.

![A bridge.message event in the offline spool, imported once](/screenshots/cli-bridge-offline.png)

## Recovery and troubleshooting

![ax-admin: the Offline & recovery page](/screenshots/ax-admin-page-system-offline.png)

```bash
ax offline status
ax offline doctor
ax offline conflicts
```

| What you see | What it means | What to do |
|---|---|---|
| `pending` keeps growing | Imports do not run or fail | `ax offline status` shows the last import and failures in a row; `ax offline sync` runs one now |
| `project_mismatch` | The spool belongs to another project than this database | Copy the events into the right project, or remove the spool if it was copied by mistake |
| An event in `rejected/` with `credential_detected` | The agent wrote a secret | Remove the secret at its source; the event stays quarantined. `ax offline inspect ID` shows the reason, never the value |
| `unsupported_event_type` | A newer agent wrote a type this ax does not know | Upgrade ax, then `ax offline retry ID` |
| `destructive_change_needs_review` | A `memory.deleted` waits | `ax offline resolve ID --apply --yes` or `--dismiss --note "why"` |
| A stale revision of a spec or plan | Someone changed it online meanwhile | `ax offline resolve ID --dismiss --note "why"`, then write a new revision on top of the current one |
| Publishing fails because the spool is full | The spool holds `max_storage_mb` | Import, then `ax offline prune` |
| An event waits with `project_identity_unresolved` | It was written before the project id was known (`offline:unresolved-project`) | It is kept, but no command assigns it to a project yet. Write new events with the id from `.ax/offline/manifest.json` |
| Events stay in `processing/` | A worker stopped mid-import | Nothing to do: claims older than five minutes go back to `pending/` |

Every manual decision is kept in `.ax/offline/resolutions.jsonl`. Export
redacted diagnostics from the ax-admin page when you report a problem.

![Settings > Vault folders](/screenshots/ax-admin-page-system-settings-section-vault-folders.png)

## Migration

- **Existing projects.** Nothing to migrate by hand. The database gains two
  tables (`offline_applied`, `offline_id_map`) through the normal migrations
  the first time a new ax opens it. The spool is created by the first
  preflight in a project that has `.ax/`; `.ax/` is already ignored by Git.
- **Agent instructions.** `ax upgrade` refreshes the ax-managed IDE and rule
  files once per version, which adds the offline steps. A rule file someone
  edited is kept as it is: add the "No MCP and no CLI" paragraph of
  `degraded-continue` yourself, or reinstall it.
- **Configuration.** Defaults apply when `ax.json` has no `"offline"` key.
  `ax offline config` shows what is in force; see the
  [memory guide](/guides/memory/#recovering-and-configuring-offline-events)
  for every key. Switch it off with `"offline": {"enabled": false}`.
- **Events written before an upgrade.** They are imported by the new ax in
  their original order. Events of a type the old ax did not know wait in
  `rejected/` and are imported after `ax offline retry`.
- **Sessions imported by an earlier ax.** That ax kept an imported session
  in the project database only, so the session lists showed it as an
  unregistered session without turns, and its turns were not kept for
  project intelligence. The first preflight or `ax offline sync` of the new
  ax registers those sessions with their turns and keeps their finished
  turns, once per project (`.ax/offline/sessions-registered.json` says what
  it did). It takes the time of each event from its file in
  `synced/` (kept for 30 days); for an event whose file is gone, the session
  is registered with the time of the import and its turn is not kept.

## Compatibility

| | Supported | Notes |
|---|---|---|
| Protocol | `ax.offline` schema 1 | A higher `schema_version` is kept as `unsupported_version`, not discarded |
| Builds | Slim (headless) ax, ax-admin | The full edition links the same code |
| macOS | Tested | All suites and the benchmark |
| Linux | Expected | Same Unix code path; not run in this release cycle |
| Windows | Expected | No Unix file modes (the profile's permissions apply); event ids avoid reserved names and `:`; not run in this release cycle |
| Network file systems | Limited | Without hard links, publishing falls back to a checked rename, which is not atomic against a second writer |
| Agents | Any that can create files | Agents that cannot rename use marker publication |

## Limitations

- A file-only agent cannot flush to disk, so its events do not survive a
  power loss before the operating system writes them.
- Publishing an event costs one flushed write (about 14 ms in a debug build),
  and a full import handles tens of events per second in a debug build. An
  idle check adds well under a millisecond to preflight.
- The preflight budget is checked between events, so one import can run past
  it.
- `ax offline status` and filtered listings read the folders; with thousands
  of events waiting they take a noticeable fraction of a second. Preflight
  does not use them.
- A remote server knows what a client last reported, never its current state.
- Conflicts always wait for a person (`conflict_policy` is `defer`).
- An event written as `offline:unresolved-project` is kept but cannot be
  imported yet: there is no way to assign it to a project.
