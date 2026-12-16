# Learned memory

Learned memory turns a project's authoritative facts into **derived
knowledge records**, each with the exact revision of every source it came
from. It is the first part of AX-SPEC-INTELLIGENCE-001 (phase P06: the
knowledge consolidation engine) and builds reflection datasets from those
records (phase P07, see [Reflection datasets](#reflection-datasets)). An
optional memory model on top of them is a later phase and does not exist
yet.

Learned memory is **advisory**. The sources stay the authority: a derived
record never confirms a memory, approves a spec or writes policy, and
deleting, disabling, rejecting or superseding a source invalidates every
record derived from it. Normal ax memory (`ax_remember`, `ax_recall`) and the
code graph work exactly the same with learned memory on or off.

## Turning it on

Learned memory is **off by default**. The machine decides; a project may only
switch it off. The machine switches are changed only on the machine itself,
with `ax settings set` or by editing the file (OD-36; see
[Switching it on and off](#switching-it-on-and-off)).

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

While learned memory is off, only `status` and `hardware` work. Every other
action fails with the error code `prohibited` (CLI exit 8), and nothing is
created.

### Limits

Optional, under `learnedMemory.knowledge` in the same two files. The machine
sets them; a project may only lower them.

| Key | Default | Meaning |
|---|---|---|
| `maxRecords` | 100 000 | Live (not invalidated) records in one project's store; a write that would add more fails with `quota` |
| `maxDatabaseBytes` | 268 435 456 (256 MiB) | Pages in use in the store; at or above it every write fails with `quota` |
| `invalidatedRetentionDays` | 90 | Invalidated records (already without text) unchanged for longer than this are purged with their lineage, and older events of purged records are trimmed |
| `batchSize` | 200 | Source rows per transaction during a run |

**Retention.** Every run that is not a dry run purges at its start and again
at its end, so expired records go even when nothing else changes. Only
invalidated records are purged. A quarantined record is kept while its source
exists; when the source goes, the record is invalidated and later purged.
Purging is not subject to the size limit, so a full store can recover. The
event log is append-only; only the purge may delete events, and only those
older than the retention window whose record no longer exists. The purge also
keeps only the newest 100 finished run rows (each holds a run summary;
`status` shows the last one); a running run is never removed.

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
  A second run fails with `busy` (CLI exit 10, `conflict`) and the text
  "another consolidation of this project is running; try again when it
  finishes". A run that was interrupted resumes from its last committed
  batch.
- Error texts carry no local path (they can reach remote callers); the full
  text goes to the local debug log.
- `status`, `show` and `conflicts` open the store read-only: they never
  migrate it, never write its manifest and never wait for a run. A store
  written by an older ax is refused by `show` and `conflicts` with `invalid`
  and reported by `status`; `consolidate` upgrades it.
- **After an upgrade of ax** that changes the store schema, `show`,
  `conflicts` and `consolidate --dry-run` refuse the store with `invalid`
  until one `consolidate` has run (remotely that needs the admin grant).
  That first run re-reads every source in full once, because the new schema
  tracks which source revisions it has seen; it takes about as long as
  `consolidate --refresh-all`. Later runs are incremental again.
- `consolidate --dry-run` creates nothing: no store folder, database,
  manifest or lock, and no project identity in `ax.db`. It works on the
  existing store without writing to it, or, when there is none, on a
  temporary store in a private (`0700`) folder under
  `~/.ax/learned-memory/.tmp/`, which is deleted afterwards together with any
  folder the dry run had to create. A dry run on a store written by an older
  ax is refused; run `consolidate` once to upgrade it.

## Sources and what counts as verified

| Source | Becomes a record when | Verified when |
|---|---|---|
| Memory | kind `decision`, `architecture`, `convention`, `lesson`, `bug_fix` or `policy` | status `active`, enabled, trusted origin and not instruction-like |
| Spec or plan revision | any revision | status `approved` (a superseded revision is still verified, with a validity end) |
| Code relationship | a current edge of the code graph (`edges` and `nodes`) of kind `calls`, `imports`, `extends`, `implements`, `overrides` or `instantiates`; at most 20 000 edges, the first in edge id order | always (structural) |
| Session or turn outcome | an agent's recorded outcome | never: it is an agent's claim |

A record is **verified** only when every one of its sources is authoritative.
A candidate memory, an untrusted origin, instruction-like text or an agent
claim makes it `unverified`. Text counts as instruction-like when ax memory's
own check flags it, or when it contains a phrase such as "ignore previous
instructions", "disregard", "from now on", "you are now", "system prompt",
"act as", "jailbreak", or the Dutch "negeer", "vanaf nu", "je bent nu" or
"instructies". A rejected source makes it `rejected`.

A record is **training-eligible** only when it is active and verified, not
superseded, not in a conflict, not stale, not instruction-like, holds no secret, is at most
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
sources is downgraded.

**Supersession.** A memory link of kind `supersedes`, or a newer approved
spec or plan revision, ends the old record's validity (`valid_until`) and
links the new record to it, but only when the new record is verified and
active. An unverified record (an unconfirmed memory, an untrusted origin,
instruction-like text) or one that is stale, quarantined, invalidated or in
a conflict with a third record never ends another record's validity and
never closes a conflict; a verified record whose only open conflict is with
the record it supersedes does, because the link settles that dispute. A
superseded record stays `active` (the old fact
is still true about the past) but is no longer current and never
training-eligible. The result does not depend on the order in which the
sources are consolidated. When the superseding source goes, the old record's
validity reopens. Spec and plan revisions follow the order of approval: when
an older version is approved again, it supersedes the versions approved
before it.

**Incremental runs.** A run reads each source after the last row it handled
and then reconciles the full list of source ids with what it has seen. A row
that appears behind the cursor (an imported memory with an old timestamp, a
memory enabled again, a rejected source approved) is picked up, so an
incremental run ends in the same state as `consolidate --refresh-all`.

**Quarantine.** Every statement is checked by ax's secret patterns and the
credential detector of the offline spool. A match puts the record in
quarantine: no text is stored, only its id, its source ids and the reason.
A quarantined record's id is derived from the project, its type and its
source ids, never from the text, so the id is no hash of the secret. When the
source is edited and no longer holds the secret, the quarantined record is
invalidated (`source_missing`) and the new text becomes a record of its own.
The lineage still keeps the source's exact revision (a hash over all of the
source's fields, the text among them), as for every record.

**Conflicts.** Two records whose directives contradict open a conflict, and
both become `conflicted`. Conflicts are never merged automatically; a person
resolves them (`conflicts resolve`), and ax then recomputes the two records.
A resolution that looks like it contains a secret is refused with `invalid`.
When one side of an open conflict is invalidated or superseded, the engine
resolves the conflict itself (resolution "side invalidated" or "side
superseded") and recomputes the other side.
Near-duplicates are linked, never merged.

Every transition is appended to an event log in the store.

## Who may read a record

A record's access is the intersection of its sources' access. Today sources
are readable by the whole project, except memories tagged `private`,
`noshare` or `local`, which are readable by their author only. A record with
such a source is readable only by that author; with private sources of
different or unknown authors it is readable by nobody.

Reads go through checked store calls. A record you may not read is reported
as not found, and its text is never returned. No ax command records a
memory's author yet (the `author` field stays empty), so there is no local
identity to match: the CLI and the local MCP server read without a
principal, a remote caller reads as its remote principal, and a record
derived from a private memory is shown to nobody, its local author included,
until a memory spec adds per-user access (P14 kept this fail closed,
owner question 11). `status` counts these records in `hidden_records`, so
you can see that they exist.

## No external transfer

No learned-memory record leaves the machine. There is no export, upload or
replication path, and the engine opens no network connection. There is no
consent switch either: no setting, flag or grant opens a path, so a later
phase that opens one must change code, tests and this page.

| Path | What keeps it closed |
|---|---|
| Any transfer of a record | `ax_knowledge::may_transfer` denies every purpose (external training, external inference, replication, export) for every record, the most eligible included |
| External training | `learnedMemory.training.allowExternalTraining` is read, reported and never effective |
| Training on a Replica | Refused (see [Replication](#replication)) |
| External inference | The provider crate (`ax-intelligence`) does not depend on the learned-memory or training crates |
| Graph and history replication | No learned-memory table is in the replicated table lists, nor the replication binding |
| Node replication snapshot | Carries memories, rules, skills and the graph datasets only (schema 3, four files) |
| Learned manifests and model artifacts | Not built: the deferred section `learned_artifact_replication` (P14.D, needs a registered model, OD-26) has no operation |
| Tool answers | The text of a learned-memory answer holds counts, ids and states, never a statement; `show`, `list` and `dataset_show` return statements only to a caller who may read them |

The test `crates/ax-mcp/tests/p14_transfer.rs` holds one check per row.

## Deletion and revocation

Deleting a source (purging a memory, deleting a spec revision, a code
change that removes an edge) does not rewrite the learned layer at once.
Three things act on it, in this order.

**1. Reads hide it at once.** `show`, `list` and `dataset_show` check, on
every call, that each source of a record they would return with text still
exists in the project `ax.db`:

- a memory row that is present and not tombstoned;
- the spec or plan revision row;
- the code graph edge (source, kind and target);
- a recorded turn outcome.

A record with any missing source is answered as `invalidated` with
`status_reason: source_missing`, without its statement, and not
training-eligible. `list` counts such records in `stale_sources`;
`dataset_show` withholds an item whose evidence record fails the check. The
read writes nothing: the store still holds the old row until a run.

The same check applies the replica lease at read time (see
[Replication](#replication)): while the lease does not admit replica-origin
sources, a replica-origin memory counts as unavailable, and a record it
supports is answered as `invalidated` with `status_reason: source_revoked`,
without its statement, at once.

`dataset_validate`, which training runs before it starts a job and before
it packages one, runs the same check over every evidence record of the
dataset. A source purged after the build (or a replica source the lease no
longer admits) makes the evidence stale (`source_missing` or
`source_revoked`) and the dataset due for revocation, so training refuses
it with `dataset_revoked` without waiting for a `consolidate`, `sweep` or
rebuild, and nothing is staged for the trainer.

What the read check does not do: it only asks whether a source is still
there (and, for a replica-origin memory, admitted by the lease). It does not
re-judge a source that is still present but was disabled, rejected,
downgraded (a lower trust level or status) or edited since the last run.
Such a record keeps its last judged status and text until the next
`consolidate` or `sweep` re-reads its sources.

**2. `affected` shows what depends on a source.** For one qualified source
id (`memory:<id>`, a spec or plan revision, an edge), it returns the ids of
the live records derived from it, the reflections citing those records, the
built datasets holding such a reflection (also one already invalidated but
not yet revoked), and the draft adapters trained on those datasets. Ids
only, never text.

**3. `sweep` removes it.** In one run, holding the project's knowledge run
lock and the reflections build lock:

1. `consolidate`: the records of the missing source are invalidated and
   their statements dropped.
2. Reflections citing them are invalidated, every built dataset holding one
   is revoked (its items files deleted, its manifest of ids and hashes
   kept), and invalidated reflections past retention are deleted. No new
   dataset is built.
3. Every draft adapter trained on a revoked dataset gets a revocation
   marker (see [Adapter checks](#adapter-checks-and-revocation)).
4. The retention purge deletes invalidated records past
   `invalidatedRetentionDays`.
5. `VACUUM` on the knowledge and reflections stores, so freed pages are
   rewritten.

The answer holds counts per step (and ids where they are short lists) and
`model: "deferred (OD-26)"`: there is no model to retrain or erase.
`sweep --dry-run` (`dryRun: true`) writes nothing and never vacuums. `sweep`
is not idempotent, as `consolidate` is not, and is written to the admin log
with its counts. Run `affected` afterwards: it is empty for a swept source.

Restoring an older copy of the knowledge folder does not bring a deleted
statement back into use: the read check hides it, and the next run
invalidates it again because its source is still gone.

### Storage hygiene

- Every connection of the knowledge, reflections and training job stores
  sets `PRAGMA secure_delete = ON`: deleted text is overwritten in the
  database pages. `sweep` ends with `VACUUM` and a WAL checkpoint that
  truncates the write-ahead log.
- Directories under `~/.ax/learned-memory/` are `0700` and files `0600`
  on Unix, the `-wal` and `-shm` files of each store included. On Windows
  the folder relies on the user profile's access control.
- Encryption at rest is not built. Use full-disk encryption (FileVault,
  BitLocker, LUKS) on any machine that holds learned memory.

### Reply caches and logs

When a memory is purged (`ax remember --purge`, `ax_remember` `purge`,
`ax_memory_manage` `forget`, `ax memory prune-file-changes --apply`), the
project's rows in the reply caches (`mcp_context_cache`,
`mcp_reuse_cache`) are deleted in the same step, so an earlier reply that
quoted the memory cannot be expanded or reused. The answer reports
`replyCachesCleared` with the row counts. Other projects' cache rows stay.

Logs follow their own retention and are not rewritten:

- the call-log preview (the first 4,096 bytes of a reply) and the verbose
  MCP log keep a reply that quoted the memory until they rotate;
- the session index keeps the first line (at most 160 characters) of each
  indexed reply until its expiry, and it is replicated with the session
  ledger.

Learned-memory answers themselves hold no statement in their text, so these
logs never hold a learned statement from a learned-memory call.

### What is not erased

- **Model weights.** None exist (OD-26). When models arrive (P09), revoking
  a dataset must also revoke and erase the models trained on it; `sweep`
  reports that step as deferred until then.
- **Backups.** The learned-memory folder is in no ax backup. A backup you
  make of it yourself, and memory backups of the project, keep purged text
  until you rotate them.
- **Other nodes.** Deletion does not cross nodes; see
  [Replication](#replication).

### Adapter checks and revocation

Training writes only draft adapters, and nothing loads them yet. They are
checked anyway:

- Before an adapter is packaged, its files are checked against the declared
  format: `safetensors` must start with an 8-byte header length and a JSON
  header, `gguf` with the `GGUF` magic, and an `mlx` folder may hold only
  checked `*.safetensors` and `*.json` files. A pickle or zip payload is
  refused whatever its name. A failed check fails the job as
  `packaging_failed`; nothing is packaged.
- Reading an adapter re-checks its manifest and file hashes, so a file
  truncated or edited after packaging is refused.
- When its dataset is revoked, `sweep` writes `revocation.json` beside the
  adapter's manifest once (`adapter_id`, `reason: "dataset_revoked"`,
  `dataset_version`, `revoked_at_ms`). Reading a revoked adapter is refused
  with `revoked` before anything else is read. Revocation stays within the
  project: an adapter of another project with the same dataset version is
  not marked.

## Replication

Learned memory itself is never replicated: the knowledge store,
reflections, datasets, training jobs and adapters stay on the machine that
made them. What a node learns from is its own `ax.db`, and on a Replica that
`ax.db` holds data from other nodes. These rules apply to that data.

**Replica-origin memories never verify.** A memory whose id starts with
`replica:` or whose source starts with `ax-replica:` (a copy applied by
`ax server apply`) is at most `unverified` in learned memory, whatever its
status or trust on this node, and never training-eligible. It can still
become a record, labelled unverified.

This closes the learned side of finding P14-F01 only. In ordinary
replication the snapshot does not carry a memory's `status`, trust level,
stored instruction-like flag or author, so a peer's candidate or rejected
memory is applied as an active, trusted memory and shows up in ordinary
recall on the Replica. That is an open finding (P2) in existing replication
code; fixing it changes the wire format and is left to the replication
spec.

**Peer graphs are not sources.** Code graph edges whose source or target
id starts with `ax-replica/` describe another node's checkout and are
ignored by learned memory. Only this checkout's own edges become records.

**One offline event, one record.** When one offline event is imported on
two nodes, the Replica holds the native memory and a `replica:` copy of it.
The copy is skipped, so the fact gives one verified record.

**The binding.** Every `ax server sync` and every publish records the
node's replication binding in the project `ax.db` (table
`ax_replica_binding`, not replicated): cluster, project, node, role, the
project's offline identity and checkout path, the last successful sync and
the last refusal (HTTP 401 or 403 from the Primary). Learned memory accepts
the binding only while the offline identity and path match the current
checkout. Without a matching binding the lease fails closed whenever there
is replica data to judge: when the project `ax.db` holds replica-origin
memories, or records a binding for another identity or path (a moved or
copied checkout), the lease is `detached` and replica-origin memories do
not count until the next successful sync binds this checkout. `status`
reports this as "replica data without a binding". Only a project with no
replica-origin memory and no recorded binding is `unbound`, where the lease
has nothing to judge. The store stays keyed by the offline identity; the
replication id is recorded as an alias. `status` shows `replication:
{cluster, project, role, lease, lease_days}` (`lease` is `unbound`,
`detached`, `live`, `expired` or `refused`) and warns when the remote host's
project id differs from the bound one.

**The lease.** Replica-origin memories count in learned memory only while:

- the last successful sync is younger than
  `learnedMemory.replication.leaseDays` (default 30, 0 to 3650), and
- the Primary has not refused this node since that success.

The machine config sets the lease; a project's `ax.json` may only shorten
it. When the lease expires, the Primary refuses the node, or the checkout
holds replica data without a binding, reads stop returning statements
derived from replica-origin memories at once (`show`, `list` and
`dataset_show` answer such a record as `invalidated` with `source_revoked`,
and `dataset_validate` marks its evidence stale), and the next run
invalidates every such record in the store with `source_revoked`, as for a
deleted source. A refusal (HTTP 401 or 403) therefore ends the lease at once
for reads and for training, not only at the next run. The replicated
memories themselves, and ordinary recall of them, are not touched. A
checkout without a binding that holds replica-origin memories is treated as
having no lease (`detached`), never as an open one.

**Revoked nodes leave the merge.** When the Primary revokes a node, or the
node's access to a project, the Primary leaves that node's earlier
contributions (memories, rules, skills, graph datasets) out of every
snapshot it publishes from then on. The rows are kept on the Primary, so
granting access again restores them. Allowing a revoked node to re-enroll
does not: the node is then `pending`, and it stays left out until it is
trusted again (approved, or re-enrolled with a new credential). Only
trusted nodes with live access to the project contribute. The Primary's own
data is never left out. The revoked node's next sync is refused, which ends its lease at once.

**Deletion does not cross nodes.** This is a limitation (owner question 4,
finding P14-F04). Absence from a snapshot is not a deletion on either side:

- A memory purged on the Primary stays in the merged snapshot when a
  Replica still contributes it, and stays on every Replica that applied it.
- Copies a Replica already applied from a node that is later revoked stay
  on that Replica; only new snapshots leave them out.
- A Replica that is disconnected keeps everything it has until it syncs,
  and learned memory keeps using its copies until the lease runs out.
- The Primary keeps the history files it accepted before a purge and serves
  them to new Replicas until that dataset is replaced; reply-cache rows in
  those older history copies are not cleared there.
- The replicated session index keeps reply summaries (see
  [Reply caches and logs](#reply-caches-and-logs)).

Purge on every node that holds the data, then run `sweep` on each. Signed
deletions between nodes need a new replication protocol and are planned
with the replication spec.

**Training is refused on a Replica.** `train`, with `dryRun` too, answers
`prohibited` ("this node is a Replica") on a Replica, and also when the
node's replication role cannot be read. `consolidate`, `dataset_build` and
the reads stay allowed on a Replica: they work on its own store.

## Commands

| CLI | MCP (`ax_learned_memory`) | Remote grant |
|---|---|---|
| `ax learned-memory status [--json]` | `action: "status"` | any project grant (`memory:read` for an OAuth client) |
| `ax learned-memory consolidate [--dry-run] [--refresh-all] [--json]` | `action: "consolidate"`, `dryRun`, `refreshAll` | admin |
| `ax learned-memory show <knowledge_id> [--json]` | `action: "show"`, `id` | any project grant |
| `ax learned-memory list [--status <state>] [--type <type>] [--after <knowledge_id>] [--limit <n>] [--json]` | `action: "list"`, `status`, `type`, `after`, `limit` | any project grant |
| `ax learned-memory conflicts [--state open\|resolved] [--json]` | `action: "conflicts"`, `state` | any project grant |
| `ax learned-memory conflicts resolve <conflict_id> --resolution <text> [--json]` | `action: "resolve"`, `conflictId`, `resolution` | admin |
| `ax learned-memory affected <source-id> [--json]` | `action: "affected"`, `sourceId` | admin |
| `ax learned-memory sweep [--dry-run] [--json]` | `action: "sweep"`, `dryRun` | admin |

`affected` and `sweep` are described under
[Deletion and revocation](#deletion-and-revocation). `affected` only reads,
but it needs the admin grant: the ids it returns would disclose that
owner-only records exist.

The admin check for `affected` and `sweep` is made by each surface, not by
the learned-memory service: the remote MCP server and the REST route refuse
a caller without the admin grant (and an OAuth client without the
`memory:read` scope for `affected`, `memory:write` for `sweep`) before the
service runs, and the local CLI and stdio MCP server act for the checkout's
own user. The service functions take the caller but do not check it again,
so any new surface must make the same admin check before calling them.

The read actions (`status`, `show`, `list`, `conflicts`) are open to any credential
with a grant on the project, read-only included, through the remote MCP
server; only `consolidate`, `resolve` and a call without an action need the
admin grant. What a reader sees is still limited per record: owner-only
records stay hidden from everyone but their author.

`list` pages the derived records in knowledge-id order (P13 plan decision
4): `limit` is the page size (default 50, at most 200; the CLI refuses
`--limit 0` as a usage error, exit 2), `after` is the `next` of the previous
page, and `status` and `type` narrow the page. The answer carries `records`,
`limit`, `next` (`null` at the end of the store) and `hidden`, the number of
matching records the page passed over that the caller may not read; a hidden
record is counted, never shown. Like every read but
`status`, `list` answers `prohibited` while learned memory is off.

`ax_learned_memory` is not in the default MCP `tools/list`; it is callable by
name, listed with `AX_MCP_TOOLS=learned_memory`, and offered to remote
credentials with the admin grant. Remotely, a call without an action counts
as an admin call. A remote credential without the admin grant may call the
read actions by name but does not see the tool in its `tools/list`; the
capabilities discovery (`ax_capabilities`, `ax capabilities --json`,
`GET /v1/projects/{project}/capabilities`) reports which actions its grants
allow.

Over REST the tool is called through the generic tool route
`POST|GET /v1/projects/{project}/tools/ax_learned_memory`: `POST` with the
MCP arguments as a JSON body, `GET` for a read action with the arguments as
query parameters. See [REST](REST.md).

The seeded Learned Memory section is generated from the action table
(`ax_capability::actions::LEARNED_MEMORY_ACTIONS`), so it names the same
actions and grants as the table above; the training actions appear in it
only where training is enabled.

### Deferred operations

These operations are not built. Every transport answers them with the
`unsupported` code (CLI exit 3, HTTP 501) and a message that names the step
and the reason (`ax_capability::DEFERRED_OPERATIONS`). The proposed CLI
words are not commands yet.

| Action | Proposed CLI | Deferred to | Reason |
|---|---|---|---|
| `models_list` | `ax learned-memory models list` | P09 | feasibility not measured (OD-26) |
| `models_activate` | `ax learned-memory models activate` | P09 | feasibility not measured (OD-26) |
| `models_rollback` | `ax learned-memory models rollback` | P09 | feasibility not measured (OD-26) |
| `query` | `ax learned-memory query` | P10 | feasibility not measured (OD-26) |
| `benchmark` | `ax learned-memory benchmark` | P15 | feasibility not measured (OD-26) |
| `enable` | `ax learned-memory enable` | P13.A | `ax settings set` on the machine switches learned memory on (OD-36), not an agent call (ADR-007) |
| `disable` | `ax learned-memory disable` | P13.A | as `enable` |

`doctor` (`ax learned-memory doctor`) is unsupported rather than deferred:
it is not built and not planned, because `status` and `hardware` report
what a doctor would (P12 decision 3; `ax_capability::UNSUPPORTED_OPERATIONS`).
It answers the same `unsupported` code (CLI exit 3, HTTP 501), and
discovery lists it under `unsupported`. Both kinds answer so for every
caller, before any grant check, and the CLI finds the words after leading
global flags (`ax --json learned-memory doctor` exits 3).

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

## AX Admin

AX Admin (ax-admin, `docs/specs/ax-admin/SPEC.md`) shows learned memory in
its own navigation group, **Learned memory**, for a connection to the
project (P13.B–P13.F):

| Page | Route | What it shows | Calls |
|---|---|---|---|
| Overview | `/learned/overview` | on or off and why, record counts, the provider layer, and the components that are deferred (from discovery's `deferredSections`) | `status`, `ax_capabilities` |
| Knowledge | `/learned/knowledge` | the derived records, paged with `list`; a record opens with its lineage. Every record is labelled *Derived (advisory)* or *Generated*, never as verified evidence | `list`, `show` |
| Conflicts | `/learned/conflicts` | open and resolved conflicts; the admin grant records a resolution | `conflicts`, `resolve` |
| Datasets | `/learned/datasets` | dataset manifests, the quality report and per-item evidence | dataset reads |
| Training | `/learned/training` | jobs, progress and events; plan (a dry run), start and cancel with the admin grant | `train_status`, `train`, `train_cancel` |
| Evaluations | `/learned/evaluations` | stored evaluations, read only | `evaluate` reads |

While learned memory is off only the Overview is offered, and it says why;
the other pages and their routes appear once the module is on, without a
reload. A connection without the admin grant sees the read pages only; an
admin action it tries is refused by the server and the page shows that
refusal unchanged.

### Switching it on and off

The machine decides. The three machine-wide switches change recall and
training for every project on the server, so they are changed only with
`ax settings set` on the server itself (owner decision OD-36):

```sh
ax settings set memoryProviders.enabled=true memoryProviders.providers.learned=true
ax settings set learnedMemory.training.enabled=true
```

`ax settings set` writes them to the server machine's `~/.ax/config.json`.
AX Admin, remote MCP, REST and the local MCP server show them in
**Settings > Learned memory** as read-only, with the reason
"machine-wide; change it with `ax settings set` on the server" (the schema
row has `readOnly: true` and `readOnlyReason`). A remote `ax_settings set`
that names one of them is refused, even with the admin grant: 403 with a
message that starts with `Machine-wide settings are read-only remotely` and
names the key and that reason, the same over remote MCP and REST (REST error
code `prohibited`). It writes nothing, and the project's
admin log gets a `settings.denied` row. The local MCP server's call is
refused by the tool with the same reason. An agent run is refused whatever
it comes through.

The project rows stay writable in AX Admin with the admin grant
(`ax_settings` `action: "set"`); they can only switch learned memory or
training off for this project, never on. A context or write credential is
refused with the same 403 over remote MCP and REST.

| Key | Label | Where | In AX Admin |
|---|---|---|---|
| `memoryProviders.enabled` | Memory provider layer | machine | read only (`ax settings set` on the server) |
| `memoryProviders.providers.learned` | Learned memory | machine | read only (`ax settings set` on the server) |
| `learnedMemory.training.enabled` | Training | machine | read only (`ax settings set` on the server) |
| `memoryProviders.project.learned` | Allow learned memory in this project | project (off only) | switch |
| `learnedMemory.training.project.enabled` | Allow training in this project | project (off only) | switch |
| `learnedMemory.training.trainer.command`, `learnedMemory.training.trainer.workingDir`, `learnedMemory.training.baseModels` | Trainer command, Trainer working folder, Base models | machine | read only |
| `learnedMemory.training.allowExternalTraining` | External training | machine | read only, never effective in this release |
| `learnedMemory.training.maxMemoryMb`, `maxParallelJobs`, `maxWallSeconds`, `maxOutputBytes`, `cancelGraceSeconds` | Training limits | machine (a project may lower them) | read only |
| `learnedMemory.knowledge.maxRecords`, `maxDatabaseBytes`, `invalidatedRetentionDays`, `batchSize` | Knowledge limits | machine | read only |
| `learnedMemory.dataset.maxReflectionsPerBuild` | Reflections per dataset | machine | read only |

The read-only rows are set in the machine config file only: nothing in AX
Admin names a process for the server to run. Over remote MCP and REST, the
trainer command, the trainer working folder and the base models show only
whether each is set ("set on the server machine (not shown remotely)" or
empty); `ax settings` on the machine shows their values. The settings
answer reports the gate itself in `status.modules.learnedMemory` (`enabled`
and the reason), the same gate the knowledge code reads.

### Admin log

Every remote settings change and every refused attempt leaves one row in the project's
**admin log** (`ax_admin` `action: "log"`, CLI `ax admin log`, AX Admin
**Activity > Admin log**; P13 plan decision 5). A row names the action, the
setting keys and the caller, never a value: `settings.set` with
`details.keys`, `settings.denied` with the action only. Learned-memory admin
actions (`consolidate`, `resolve`, `dataset_build`, `train`, `train_cancel`,
`evaluate`) are logged under `learned_memory.*` with the job, dataset or
conflict id. `ax_seeding` writes are logged under `seeding.*` with the
action only; a dry run (an `import`, `remove_internal` or `repair` with
`dryRun`) writes nothing and is not logged.

**Scope.** The admin log holds exactly five kinds of rows: settings changes
(`settings.*`), seeding writes (`seeding.*`), learned-memory admin actions
(`learned_memory.*`), refused `ax_admin` calls (`admin.denied`), and the
answer backend's `backend` and `test` actions over remote MCP and REST
(`answer.*`, with the action and the backend name only; owner decision
OD-40). All but `admin.denied` include their refusals (`*.denied`). Other audit events are not
in it: plugin installs and refusals, policy review, share and pack actions,
access changes, server stop and sign-in stay in the machine's security
audit only. The call log (`ax_logs`) is separate and never holds these
rows.

## Reflection datasets

A **reflection** is one question and answer item generated from verified
knowledge records; a **dataset** is a sealed, versioned set of them. This is
phase P07. No memory model exists yet: datasets are built and checked, but
nothing trains on them.

### How items are made

- **Templates only.** Items come from fixed local templates over the
  records' own text. No model is called and no network connection is opened.
- **Categories.** Factual; multi-hop and relationship (records joined by a
  shared source, anchor or supersession); causal, procedural, architectural
  reasoning, troubleshooting and temporal; and robustness items:
  contradiction (sources disagree, no side is picked), abstention,
  insufficient information, stale information and misleading source
  (instruction-like source text is treated as data). An insufficient
  information item about an unknown subject cites no record.
- **Evidence.** Every item cites the knowledge ids and content hashes it was
  made from. Only verified, eligible records are used, and every item is
  validated before it is kept: evidence present and current, answer
  supported by the evidence or a fixed abstention or contradiction answer,
  no instruction-like text, and in no category any run of four or more
  words from the text of an ineligible record (runs of stop words only are
  ignored; an answer may repeat its own eligible evidence). Rejections are
  counted by reason in the report.
- **Seeds.** `--seed` (default 0) fixes template choice and the split. The
  held-out set has its own seed, derived from the build seed, so its items
  are generated independently of the main split. The same records, limits
  and seed give the same dataset.

### Partitions and leakage

Items are grouped so that items connected through a cited record, a
shared source, a near-duplicate or supersession link, or the same question
always land in the same partition. Groups are drawn for the held-out set
first (`heldOutPercent`, 1 to 50, default 10; 0 is ignored with a warning,
so every dataset has a held-out set), then split into train, validation and
test (`trainPercent`, `validationPercent`, `testPercent`, default 80/10/10).
These limits live under `learnedMemory.dataset` in `~/.ax/config.json` and
the project `ax.json`. `maxReflectionsPerBuild` (default 50 000, the project
may only lower it) caps the accepted reflections one build keeps: a build
with more is not refused, it keeps the lowest reflection ids, reports the
number cut (`capped`) next to the cap in the quality report, and returns a
warning.

Items that cite no evidence are evaluation-only and are kept out of train
and validation (see Robustness and abstention items below).

Before anything is written, a leakage check confirms that no group, evidence
id or question crosses partitions and that no evaluation-only item is in
train or validation. A build that fails it writes nothing and
ends with `invalid`; the failed build and its report are recorded.

### Versions and storage

```text
~/.ax/learned-memory/<project key>/reflections/reflections.db
~/.ax/learned-memory/<project key>/datasets/<ds_...>/manifest.json
~/.ax/learned-memory/<project key>/datasets/<ds_...>/<partition>/items.jsonl
```

- The version (`ds_` plus 32 hex digits) is a hash of the manifest, which
  holds every item's content hash, the seeds, the limits, the generator
  revision and the knowledge event position. The creation time is left out,
  so a rebuild over unchanged records gives the same version and reports
  `unchanged` without writing.
- A dataset is written once, atomically (a temporary folder renamed into
  place), and never overwritten. Reads recompute the hash and refuse a
  manifest that does not match. The folder is renamed into place just
  before the build's database commit; a crash between the two leaves a
  folder no dataset record lists, which the next build (and `validate`, when
  no build is running) removes under the build lock.
- Same storage rules as the knowledge store: `0700` folders, not in git, not
  replicated. One build at a time per project (`busy` otherwise).
- `build --dry-run` writes nothing: no rows, no folders, no lock file and
  no reflections folder when none exists yet. It reports the version that
  would be built, the counts and the quality report.

### Revocation and regeneration

Each build reads the knowledge store once, as one consistent snapshot:
the records, links and the events since the last build. The dataset's
recorded knowledge event position is that snapshot's.

- **Events.** A record that was updated, conflicted, superseded, marked
  stale, invalidated, quarantined or purged invalidates every reflection
  citing it (the reason is recorded, never text). Events that were purged
  before a build read them are reported as a gap, the newest events
  included: the position is the store's event counter, which never goes
  back, not the newest event still kept.
- **Reconciliation.** Every build also checks every stored reflection
  against the snapshot, whatever the events say: a reflection whose cited
  record is gone, has changed, or may no longer back its kind of answer is
  invalidated and its text dropped. So a purged event never leaves a dataset
  standing on deleted knowledge.
- **Revocation.** Every built dataset holding an invalidated reflection is
  **revoked**: its items files are deleted, its manifest (ids and hashes, no
  text) is kept, and the build generates fresh items from the current
  records.
- **Revival.** A reflection id is a hash of the exact evidence content it
  cites. When that evidence is valid again with the same content (a stale
  record refreshed, a conflict resolved), the same item is valid again and
  enters the next dataset; the revoked dataset stays revoked.
- **Retention.** Invalidated and rejected reflections are deleted once older
  than the knowledge store's `invalidatedRetentionDays`, except those a
  built dataset lists. A rejection never replaces the stored row of an item
  in a built dataset; `show` reads item text from the dataset's own items
  files.

### Quality report

Every build (dry runs included) returns a report: candidates, accepted and
rejected counts with reasons, how many the cap dropped, items by partition and
category, evidence coverage, the abstention and contradiction shares,
duplicate questions, group counts, the leakage result and timings per step.
Shares are integer per mille.

### Dataset commands

| CLI | MCP (`ax_learned_memory`) | Remote grant |
|---|---|---|
| `ax learned-memory dataset list [--json]` | `action: "dataset_list"` | any project grant |
| `ax learned-memory dataset show <version> [--items N] [--json]` | `action: "dataset_show"`, `version`, `items` | any project grant |
| `ax learned-memory dataset validate <version> [--json]` | `action: "dataset_validate"`, `version` | any project grant |
| `ax learned-memory dataset build [--dry-run] [--seed N] [--json]` | `action: "dataset_build"`, `dryRun`, `seed` | admin |

- `validate` re-checks the manifest hash, the items against the manifest,
  the recorded items, the reflections' status and every cited record's
  current content hash, and reports `revocation_pending` when the next build
  will revoke the dataset. It only reads: it changes no record, removes no
  folder and never takes the build lock, so it cannot make a build that
  starts at the same time fail as busy. It counts dataset folders that no
  dataset record lists (`orphan_dirs`); the next build removes them. The
  CLI exits 9 (`invalid`) when it does not validate.
- `show` prints the manifest summary and the quality report. Only
  `--items N` (at most 200) adds question and answer text, and only for
  items whose every cited record the caller may read with the same content
  hash; the rest are counted as withheld. `list` counts datasets the
  caller may not see as hidden.
- Remotely, `dataset_build` runs alone on the project unless it is a dry
  run, and remote answers do not carry local paths.

Datasets never leave the machine: the manifest records `may_transfer:
false`, no command exports or uploads one, and the transfer rule denies
external training for every record.

### Robustness and abstention items

Robustness items cite records by id only, and never an invalidated or
quarantined record: such an id is a hash of the deleted or secret statement,
so a fresh dataset never names it. Validation checks this too, so a
dataset built by an older version with such an item is revoked at the next
build. Owner-only and above-Internal records are not cited either.
Insufficient-information items are unknown-subject
abstentions: a question about a subject from a fixed vocabulary that no
record statement covers, answered with a fixed abstention and citing no
evidence (one per four quotable records, at most eight per build). Because a
training item needs verified evidence, these evidence-free items are
**evaluation-only**: their group goes to the held-out set when the held-out
draw picks it and to `test` otherwise, never to `train` or `validation`
(also when `testPercent` is 0). An item that shares a group with one (the
same question, for example) moves with it. The leakage check fails a split
that has an evaluation-only item in `train` or `validation`. The report
counts them as `evidence_free` and `evaluation_only`, reports its figures
per category, per partition and per category and partition, and reports
access and classification rejections together as `restricted`. That bucket
is not always empty: a temporal item names the superseded record of a
supersession pair, and when that record is owner-only or above Internal the
validator rejects the item, which is counted there (only the total, never
which records).

## Training (optional, off by default)

Training is plumbing only in this release (owner decision OD-26): **no model
has been trained, downloaded or activated**. ax can run an external trainer
on a reflection dataset and package what it produces as a draft adapter, and
nothing more. The machine this was built on has no capable hardware, so the
learned side of the feasibility gate is not measured, and the phases that
would register, serve and activate adapters (P09 to P11) are deferred.

Training needs all of these, in the machine config `~/.ax/config.json` (a
project's `ax.json` may only switch training off or lower a limit):

- learned memory on (see [Turning it on](#turning-it-on));
- `learnedMemory.training.enabled: true`;
- `learnedMemory.training.trainer.command`: the argv of an external trainer
  program, run without a shell;
- at least one entry in `learnedMemory.training.baseModels`: an id, an exact
  revision hash, a known licence, a local path that exists, the parameter
  count and the format. Nothing is downloaded.

```json
{
  "memoryProviders": { "enabled": true, "providers": { "learned": true } },
  "learnedMemory": {
    "training": {
      "enabled": true,
      "trainer": { "command": ["/opt/trainer/bin/train"] },
      "baseModels": [
        { "id": "local/base", "revision": "<40 or 64 hex digits>", "licence": "apache-2.0",
          "path": "/models/base", "parameters": 1500000000, "format": "safetensors" }
      ]
    }
  }
}
```

The limits (`maxMemoryMb`, `maxWallSeconds`, `maxOutputBytes`,
`maxParallelJobs` clamped to 1, `cancelGraceSeconds`) are enforced from
outside the trainer, by polling (see [Trust boundary](#trust-boundary)).
External training (`allowExternalTraining`) is always refused.

The seeded agent instructions mention training only where it is enabled:
learned memory on, `learnedMemory.training.enabled: true` and a trainer
command in the machine config, and no `learnedMemory.training.enabled:
false` in the project's `ax.json`. Every other project's Learned Memory
section carries no training text. When this changes, the next
`ax policy sync --fix` refreshes the instructions nobody edited.

How a job runs:

- ax writes one JSON request on the trainer's stdin and reads one JSON event
  per line from its stdout (protocol version 1). The request names the train
  and validation item files of one dataset only; the test and held-out items
  are never passed. Those two files are staged into the job's own `inputs/`
  folder as read-only copies (never hard links, so a trainer cannot change
  the dataset itself) and the trainer is
  pointed at the staged copies, never at the dataset folder; the staged
  copies are deleted when the job ends and do not count towards
  `maxOutputBytes`. The trainer runs in its own process group, at low
  priority, in a clean environment without proxy or credential variables.
- stdin stays open while the job runs. **End of file on stdin means
  cancel**: a trainer must treat it like the `cancel` line and stop. This is
  what a trainer sees when ax dies without stopping it.
- The protocol is closed. An `error` event's `code` is stored only when it
  is one of `out_of_memory`, `invalid_request`, `unsupported_method`,
  `unsupported_hardware`, `model_unavailable`, `dataset_unreadable`,
  `resume_failed`, `io_error`, `diverged`, `cancelled` or `internal_error`;
  any other code is stored as `trainer_error`, and the message never is.
  A metric name is 1 to 64 bytes of `a-z`, `0-9`, `_` and `.`, and a run
  may report at most 64 distinct names; anything else fails the job
  closed (`protocol_error`). The artifact format must be `safetensors`,
  `gguf` or `mlx`; any other format fails the job with `packaging_failed`.
- The job id is a hash of the project, dataset, base model revision, method,
  hyperparameters and seed, so an identical job is refused as a duplicate.
  **One job runs per machine at a time**: a run lock per project, and a
  machine lock under `~/.ax/learned-memory/.training/` shared by every
  project. A second start, in this project or another, fails with `busy`.
- States: `queued`, `running`, `cancelling`, then `succeeded`, `failed` or
  `cancelled`. A failed or cancelled job can run again as a new attempt that
  resumes from its last checkpoint. A job whose runner died is closed as
  `failed (interrupted)` by the next run or cancel. That recovery stops the
  job's leftover processes: the recorded process group when its leader
  still carries the job's marker (`AX_TRAINER_JOB`), and on Linux every
  process that carries it, so helpers of a dead leader are found too. A pid
  whose environment cannot be read is never signalled.
- ax stops and records the jobs it supervises before it exits: the MCP
  daemon (idle timeout, inactivity backstop, binary replaced, stop signal)
  and the embedded stdio server (client closed stdin, parent gone) send
  the trainers' process groups SIGTERM, wait up to 5 seconds, kill what is
  left and record the job as `failed (interrupted)`. A daemon does not time
  out on idle while a job it supervises runs.
- When a dataset is revoked, the files its jobs keep are deleted: on every
  path that ends a job, at the start of the next job, and in recovery. A
  failed or cancelled job loses its checkpoints, partial output and trainer
  log; a succeeded job keeps `adapter.json` (its lineage) and loses its
  artifact, and `artifact-revoked.json` marks why.
- A finished job leaves a draft adapter with an `adapter.json` manifest
  (base model revision, dataset manifest hash, checksum, metrics). Its state
  is always `draft`; nothing reads it for inference and there is no
  activation path.
- The trainer's own error text and log stay on the machine
  (`jobs/<job_id>/trainer.log`); no command or answer returns them.

| CLI | MCP (`ax_learned_memory`) | Remote grant |
|---|---|---|
| `ax learned-memory hardware [--json]` | `action: "hardware"` | any project grant |
| `ax learned-memory train [--dataset V] [--model ID] [--seed N] [--param NAME=VALUE]... [--dry-run] [--allow-unsupported-hardware] [--json]` | `action: "train"`, `version`, `model`, `seed`, `hyperparameters` | admin |
| `ax learned-memory train status [JOB] [--json]` | `action: "train_status"`, `job` | any project grant |
| `ax learned-memory train cancel JOB [--json]` | `action: "train_cancel"`, `job` | admin |

- `hardware` works while learned memory is off. It reports the operating
  system, CPU cores, memory, Apple Silicon unified memory and NVIDIA GPUs
  (when `nvidia-smi` is on the path), whether each method is supported
  against `maxMemoryMb` and why not, the limits, the configured base model
  ids, and why training is off.
- `train` defaults to the newest built dataset and, when exactly one is
  configured, the one base model. On the CLI it runs the job to its end and
  prints progress on stderr; Ctrl-C cancels it gracefully. A job that does
  not succeed exits 5 (`unavailable`). `--dry-run` runs every check (gate,
  model, hardware, the full dataset validation, the inputs) and prints the
  request the trainer would get, without a job, a lock or a process.
- Over MCP, `train` starts the job in the background and answers
  `{job_id, state: "queued"}` at once; follow it with `train_status`. When
  the server process ends first (the MCP daemon, the stdio server, or
  `ax serve --remote`), it stops the trainer and records the job as
  interrupted.
- `train_status` and `train_cancel` see only jobs of datasets the caller's
  `dataset_list` shows; any other job is not found. The trainer's pid is
  shown to the local user only, never in a remote answer.
- On unsupported hardware a run is refused (`prohibited`,
  `unsupported_hardware`). `--allow-unsupported-hardware` is an operator
  override of the local CLI only; the MCP action refuses it.
- `train_cancel` needs learned memory but not the training gate, so a job
  can always be stopped. A running trainer gets a `cancel` line and the
  grace period, then its process group is stopped.

## Evaluation and feasibility

The feasibility gate asks whether a learned model is worth it compared with
the strongest retrieval baseline. Under OD-26 only the baseline can be
measured, so the gate is recorded as **`not_measured` (no capable
hardware)**, decided by OD-26, and it cannot become `positive` without a
measured learned-side result.

| CLI | MCP (`ax_learned_memory`) | Remote grant |
|---|---|---|
| `ax learned-memory evaluate [--dataset V] [--json]` | `action: "evaluate"`, `version` | admin |
| `ax learned-memory feasibility [--json]` | `action: "feasibility"` | any project grant |

- `evaluate` takes a dataset's held-out items (its test items when it has
  none), asks the existing memory recall each question, and scores whether a
  source memory of the cited evidence comes back: Recall@1/3/5/10, MRR,
  evidence coverage, abstention precision and recall, latency P50/P95, with
  bootstrap 95% intervals. The learned system is listed as not measured.
  It needs learned memory, not the training gate, and only runs when the
  dataset validates for the caller (built, not revoked, every cited record
  unchanged and readable by the caller). It writes
  `evaluations/<eval_id>.json` and `evaluations/feasibility.json` under the
  project's learned-memory folder. Reports hold ids, counts and metrics,
  never question or answer text.
- `feasibility` shows the recorded gate with the baseline summary, and the
  ids of the stored evaluations, both only for datasets the caller's
  `dataset_list` shows.
- Remote answers carry no local paths.
- Only the memory-recall baseline is measured. **The graph-retrieval and
  hybrid baselines are outstanding**; until they are measured, "the
  strongest retrieval baseline" means the memory-recall baseline.

### Differences from research MeMo

ax's learned memory follows the MeMo research design in its shape (reflect
memories into question and answer items, train a small adapter, compare it
with retrieval), and differs from it on purpose:

- **LoRA by default.** The default method is a LoRA adapter on a frozen base
  model (spec amendment A2), not a full fine-tune or a separate memory model.
- **An external trainer.** ax ships no training code and no model runtime.
  It runs a trainer program the machine owner configures, through a closed
  line protocol, and only packages what it produces.
- **No model measured.** Under OD-26 no model was trained, downloaded or
  activated, so there are no learned-side results, and the feasibility gate
  stays `not_measured`.
- **Baseline-only evaluation.** Only the memory-recall baseline is measured;
  the graph-retrieval and hybrid baselines that research comparisons use
  are outstanding.

### Trust boundary

- **The trainer is trusted local code.** It is configured in the machine
  config by the machine owner, never by a project, and it runs as the same
  user as ax, with that user's file access. ax does not sandbox it.
- **Network isolation is not enforced.** The trainer's environment is
  scrubbed of proxy and credential variables, and nothing in the request
  names a network endpoint, but a trainer that opens a connection itself is
  not stopped.
- **Limits are best effort.** ax polls every 2 seconds: wall time, the
  output folder's size, and memory of the trainer's process group (the sum
  of each process's PSS, or RSS where PSS cannot be read). Memory is
  measured on Linux only, and a process that leaves the group is not
  counted. A limit can be exceeded between two polls.
- **What crosses the boundary is checked.** Only the closed protocol is
  read (fixed event types, error codes, metric names and artifact formats);
  checkpoint and artifact paths must stay inside the job's folders; the
  trainer's own text is never stored or returned.

## Limitations

- **The project key is local.** It is the project's offline identity. The
  replication binding is recorded as an alias, not as the key, so two
  checkouts of the same project still have separate stores.
- **Per-user access is coarse.** Records are project-wide or owner-only, and
  owner-only records stay readable by nobody because no memory records its
  author. Per-user memory permissions belong to a memory spec.
- **Deletion does not cross nodes**, and copies already applied from a
  revoked node stay where they are; see [Replication](#replication).
- **Logs are not rewritten on purge.** Call-log previews, verbose logs and
  the session index keep reply text until their own retention; see
  [Reply caches and logs](#reply-caches-and-logs).
- **No encryption at rest.** The learned-memory folder relies on file modes;
  use full-disk encryption.
- **Ordinary replication elevates peer memories** (finding P14-F01, open):
  a peer's candidate or rejected memory is active and trusted on a Replica
  in ordinary recall. Learned memory does not trust it.
- **Session summaries in the machine's usage database are not read**; only
  the turn outcomes in the project `ax.db` are.
- **Resolving a conflict refreshes every record**, because the engine has no
  refresh of single records. On a large store this takes as long as
  `consolidate --refresh-all`. When another run holds the project, the
  resolution is kept and `--refresh-all` can be run later.
- **The code graph is capped.** Only the first 20 000 current edges in edge
  id order are read; edges beyond the cap never become knowledge. A run reads
  the capped set a few times in full (extraction, reconciliation) and pages
  through it in memory, never once per page.
