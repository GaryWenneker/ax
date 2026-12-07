# Learned memory

Learned memory turns a project's authoritative facts into **derived
knowledge records**, each with the exact revision of every source it came
from. It is the first part of AX-SPEC-INTELLIGENCE-001 (phase P06: the
knowledge consolidation engine). Later phases build reflections, datasets and
an optional memory model on top of these records; none of that exists yet.

Learned memory is **advisory**. The sources stay the authority: a derived
record never confirms a memory, approves a spec or writes policy, and
deleting, disabling, rejecting or superseding a source invalidates every
record derived from it. Normal ax memory (`ax_remember`, `ax_recall`) and the
code graph work exactly the same with learned memory on or off.

## Turning it on

Learned memory is **off by default**. The machine decides; a project may only
switch it off.

Machine (`~/.ax/config.json`):

```json
{
  "memoryProviders": {
    "enabled": true,
    "providers": { "learned": true }
  }
}
```

Project (`ax.json`), to switch it off for one project:

```json
{ "memoryProviders": { "providers": { "learned": false } } }
```

A project file cannot switch it on when the machine has it off. A config file
that cannot be read or parsed counts as off, with a warning in `status`.

While learned memory is off, only `status` works. Every other action fails
with the error code `prohibited` (CLI exit 8), and nothing is created.

### Limits

Optional, under `learnedMemory.knowledge` in the same two files. The machine
sets them; a project may only lower them.

| Key | Default | Meaning |
|---|---|---|
| `maxRecords` | 100 000 | Records in one project's store; a write that would add more fails with `quota` |
| `maxDatabaseBytes` | 268 435 456 (256 MiB) | Size of the store; at or above it every write fails with `quota` |
| `invalidatedRetentionDays` | 90 | Invalidated and quarantined records (already without text) older than this are purged |
| `batchSize` | 200 | Source rows per transaction during a run |

## Where it is stored

One SQLite file per project:

```text
~/.ax/learned-memory/<project key>/knowledge/knowledge.db
```

- Not in the project `ax.db`, not under git and not replicated. The `ax.db`
  schema does not change.
- Directories are created `0700` and the file `0600` on Unix.
- The **project key** is the project's offline identity (a random id stored
  once in its `ax.db`). The checkout path is recorded as an alias only, so
  moving a checkout keeps its knowledge.
- One run at a time per project: a run holds a lock in the knowledge folder.
  A second run fails with `busy` (CLI exit 10, `conflict`). A run that was
  interrupted resumes from its last committed batch.

## Sources and what counts as verified

| Source | Becomes a record when | Verified when |
|---|---|---|
| Memory | kind `decision`, `architecture`, `convention`, `lesson`, `bug_fix` or `policy` | status `active`, enabled, trusted origin and not instruction-like |
| Spec or plan revision | any revision | status `approved` (a superseded revision is still verified, with a validity end) |
| Code relationship | a current graph edge | always (structural); see the limitations |
| Session or turn outcome | an agent's recorded outcome | never: it is an agent's claim |

A record is **verified** only when every one of its sources is authoritative.
A candidate memory, an untrusted origin, instruction-like text or an agent
claim makes it `unverified`. A rejected source makes it `rejected`.

A record is **training-eligible** only when it is active and verified, not in
a conflict, not stale, not instruction-like, holds no secret, is at most
`internal`, readable by the whole project, and every source permits training.
Nothing trains on records yet; the flag prepares later phases.

## Record states

| State | Meaning | Text kept |
|---|---|---|
| `active` | Supported by its sources | yes |
| `conflicted` | Part of an open conflict; never training-eligible | yes |
| `stale` | An anchor of a source is stale or orphaned | yes |
| `invalidated` | Every source was deleted, purged, disabled, rejected or disappeared | **no** |
| `quarantined` | A secret was found in the text | **no** |

**Invalidation.** Each run compares every source's current revision with the
lineage. A source that is gone, disabled or rejected is detached; a record
left without sources is invalidated, its statement is dropped and only the
id, the reason and the time remain. A record that keeps only unverified
sources is downgraded. Superseded memories and spec or plan revisions end the
old record's validity and link the new record to it.

**Quarantine.** Every statement is checked by ax's secret patterns and the
credential detector of the offline spool. A match puts the record in
quarantine: no text is stored, only its id, its source ids and the reason.

**Conflicts.** Two records whose directives contradict open a conflict, and
both become `conflicted`. Conflicts are never merged automatically; a person
resolves them (`conflicts resolve`), and ax then recomputes the two records.
Near-duplicates are linked, never merged.

Every transition is appended to an event log in the store.

## Who may read a record

A record's access is the intersection of its sources' access. Today sources
are readable by the whole project, except memories tagged `private`,
`noshare` or `local`, which are readable by their author only. A record with
such a source is readable only by that author; with private sources of
different or unknown authors it is readable by nobody.

Reads go through checked store calls. A record you may not read is reported
as not found, and its text is never returned. Memories written on this
machine record no author, so a record derived from a local private memory is
not shown to anyone until per-user access arrives.

## No external transfer

No learned-memory record leaves the machine. There is no export, upload or
replication path, and the engine opens no network connection.

## Commands

| CLI | MCP (`ax_learned_memory`) | Remote grant |
|---|---|---|
| `ax learned-memory status [--json]` | `action: "status"` | any project grant (`memory:read` for an OAuth client) |
| `ax learned-memory consolidate [--dry-run] [--refresh-all] [--json]` | `action: "consolidate"`, `dryRun`, `refreshAll` | admin |
| `ax learned-memory show <knowledge_id> [--json]` | `action: "show"`, `id` | any project grant |
| `ax learned-memory conflicts [--state open\|resolved] [--json]` | `action: "conflicts"`, `state` | any project grant |
| `ax learned-memory conflicts resolve <conflict_id> --resolution <text> [--json]` | `action: "resolve"`, `conflictId`, `resolution` | admin |

`ax_learned_memory` is not in the default MCP `tools/list`; it is callable by
name, listed with `AX_MCP_TOOLS=learned_memory`, and offered to remote
credentials with the admin grant. Remotely, a call without an action counts
as an admin call.

Runs happen only when asked; nothing schedules them yet.

### Errors

| Knowledge code | Taxonomy code | CLI exit |
|---|---|---|
| `prohibited` (off) | `prohibited` | 8 |
| `quota` | `prohibited` | 8 |
| `unauthorised` | `unauthorised` | 7 |
| `invalid`, `not_found` | `invalid` | 9 |
| `busy` (another run) | `conflict` | 10 |
| `storage`, `io` | `internal` | 1 |

The MCP error text starts with the knowledge code (`prohibited: ...`), and the
error data carries the taxonomy code.

## Limitations

- **Code relationships are empty for now.** The adapter reads the graph's
  edge history (`graph_edge_versions`), which the indexer does not record
  yet. Until it does, no record comes from the code graph.
- **The project key is local.** It is the project's offline identity. Mapping
  a checkout to its replication project id is a later phase (P12); until
  then two checkouts of the same project have separate stores.
- **Per-user access is coarse.** Records are project-wide or owner-only.
  Per-user memory permissions are a later phase (P14).
- **Session summaries in the machine's usage database are not read**; only
  the turn outcomes in the project `ax.db` are.
- **Resolving a conflict refreshes every record**, because the engine has no
  refresh of single records. On a large store this takes as long as
  `consolidate --refresh-all`. When another run holds the project, the
  resolution is kept and `--refresh-all` can be run later.
- **Supersession needs the old record first**: a superseding source that is
  consolidated before the record it supersedes exists may leave that record's
  validity open.
