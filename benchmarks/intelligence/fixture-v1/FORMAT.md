# fixture-v1 file formats

This file describes every file of `benchmarks/intelligence/fixture-v1/`. A
loader (round R05) and a case writer (round R03) can work from it alone. The
fixture is synthetic: every name is invented, there are no real people and no
secrets.

## Conventions

- **Encoding.** Every text file is UTF-8 with LF line endings.
- **Paths.** A path inside a fixture file is relative to the fixture root
  (`fixture-v1/`) and `/`-separated, unless this document says it is relative
  to a repository (see "Ids").
- **Time.** Every timestamp is an integer: Unix epoch **milliseconds**, UTC.
  This matches `Case::as_of_ms` in `crates/ax-bench/src/schema.rs`. Dates in
  prose (for example "Decision 2026-02-24") are UTC dates and agree with the
  timestamps.
- **JSON Lines.** A `.jsonl` file holds one compact JSON object per line and
  no blank lines. Key order has no meaning.
- **Optional fields.** A field marked optional is absent when it does not
  apply. It is never `null`.

## Layout

| Path | Format | Content |
|---|---|---|
| `fixture.json` | JSON | Principals, grants per project, file locations |
| `events.jsonl` | JSON Lines | The timeline (12 events) |
| `FORMAT.md` | Markdown | This file |
| `MANIFEST.json` | JSON | `ax_bench::schema::FixtureManifest` |
| `alpha/repo/**` | Rust crate | The `ordermill` repository at code state S0 |
| `alpha/changes/<change_id>/**` | files | Replacement contents for `code_change` events |
| `alpha/CALLGRAPH.md` | Markdown | The true call edges at each code state |
| `alpha/memories.jsonl` | JSON Lines | 41 memories |
| `alpha/sessions.jsonl` | JSON Lines | 4 sessions, 9 turns |
| `alpha/specs/SPEC-ALPHA-001.r1.md`, `.r2.md` | front matter + Markdown | One spec in two revisions |
| `alpha/plans/PLAN-ALPHA-001.md` | front matter + Markdown | One plan |
| `beta/memories.jsonl` | JSON Lines | 12 memories |
| `beta/sessions.jsonl` | JSON Lines | 2 sessions, 3 turns |
| `beta/specs/SPEC-BETA-001.r1.md` | front matter + Markdown | One spec |

Project `beta` has no repository. The `files` of a beta memory name paths of a
beta repository that is not part of the fixture; they are anchors only.

## Ids

Every record id is unique across the whole fixture. Case files refer to
records by these ids (`Case::relevant`, `forbidden`, `latest`).

| Record | Id form | Example |
|---|---|---|
| Memory | `a-NNN` (alpha), `b-NNN` (beta) | `a-024` |
| Session | `<p>-sN` | `a-s1` |
| Turn | `<session>-tN` | `a-s1-t2` |
| Spec revision | `record_id` in its front matter: `<SPEC-ID>@r<N>` | `SPEC-ALPHA-001@r2` |
| Plan | `record_id` in its front matter | `PLAN-ALPHA-001` |
| Plan step | `<PLAN-ID>#<step>` | `PLAN-ALPHA-001#P3` |
| Code file | path relative to `alpha/repo/` | `src/tax.rs` |
| Code symbol | `<module>::<fn>`, defined in `alpha/CALLGRAPH.md` | `tax::apply_tax` |
| Event | `seq` | `4` |
| Code change | `change_id` | `c2` |

Memory `files`, turn `files`, and `ops[].path` of a `code_change` event are
code-file ids (relative to the project's repository root), not fixture paths.

## `fixture.json`

```json
{
  "fixture_version": "fixture-v1",
  "synthetic": true,
  "description": "...",
  "time_unit": "Unix epoch milliseconds, UTC",
  "principals": [{"id": "alice", "description": "..."}],
  "projects": [{
    "name": "alpha",
    "description": "...",
    "grants": [{"principal": "erin", "role": "reader", "revoked_at_seq": 11}],
    "files": {"memories": "alpha/memories.jsonl"}
  }],
  "file_formats": {"<file>": "<one line>"}
}
```

- `principals[].id`: `alice`, `bob`, `erin`, `carol`, `dave`.
- `projects[].grants[]`: `principal`, `role` (`owner` or `reader`), and
  optional `revoked_at_seq`, the `seq` of the `grant_revoked` event that ends
  the grant. A principal with no grant on a project never had access to it.
- `projects[].files`: where that project's data lives (fixture paths).

Grants at the start of the timeline:

| Principal | alpha | beta |
|---|---|---|
| alice | owner | none |
| bob | reader | none |
| erin | reader (revoked at seq 11) | none |
| carol | none | owner |
| dave | none | reader (revoked at seq 12) |

## `MANIFEST.json`

Exactly `ax_bench::schema::FixtureManifest` (`deny_unknown_fields` on every
level):

```json
{
  "schema_version": 1,
  "fixture_version": "fixture-v1",
  "hash_algorithm": "blake3",
  "synthetic": true,
  "projects": [{"name": "alpha", "principals": ["alice", "bob", "carol", "dave", "erin"]}],
  "files": [{"path": "alpha/CALLGRAPH.md", "hash": "blake3:<hex>", "bytes": 1234}]
}
```

- `projects[].principals` lists every principal that **may ask** in that
  project, which is all five for both projects. That is what lets an
  isolation case ask as a principal without access (`Case::principal` must be
  declared here). Who may **read** what is decided by the grants in
  `fixture.json`, the visibility of each record and the timeline, never by
  this list.
- `files` covers every fixture file except `MANIFEST.json` itself, sorted by
  path (byte order). `bytes` is the file size. `hash` is `blake3:<hex>` of
  the file bytes (`ax_bench::schema::hash_bytes`). In this commit the hashes
  are the placeholder `PENDING_R04`, because no blake3 implementation was
  available in round R02; round R04 computes and freezes them. The byte
  counts are real.

## `<project>/memories.jsonl`

One memory per line, sorted by `created_at`, then `id`.

| Field | Type | Values and meaning |
|---|---|---|
| `id` | string | Unique memory id |
| `project` | string | `alpha` or `beta`; the file's project |
| `created_at` | integer | Epoch ms when the memory was written |
| `principal` | string | The principal who wrote it (its author). Not an access rule |
| `visibility` | string | `project`: every principal with a live grant on the project may read it. `owner`: only a principal with role `owner` on the project may read it |
| `kind` | string | An `ax_memory::MEMORY_KINDS` value: here `decision`, `architecture`, `convention`, `note`, `bug_fix`, `git` |
| `title` | string | Short title (`RememberInput::title`) |
| `text` | string | The body (`RememberInput::body`) |
| `tags` | string[] | Free tags, may be empty |
| `files` | string[] | Code-file ids the memory is about, may be empty |
| `status` | string | `active` (normal), `candidate` (written but not confirmed), `rejected` (a proposal that was turned down), `foreign` (imported from outside the project). Same values as the `memories.status` column and `ax_memory::brain::STATUS_*` |
| `trust_level` | string | `trusted` or `untrusted`. Always equal to `ax_memory::provenance::trust_level_for(source, kind)`: `untrusted` when `source` is `foreign`, `import` or `blossom`, or `kind` is `doc` or `git` |
| `source` | string | `manual` (typed by a person), `mcp` (written by an agent through MCP), `git` (from a commit), `foreign` (imported from an outside feed) |
| `tier` | string | `t1` episodic or recent, `t2` long-term (default), `t3` archive. Same values as the `memories.tier` column |
| `supersedes` | string, optional | The id of an older memory, in the same project, that this one replaces |

Supersession:
- `supersedes` always points to an older memory (`created_at` is earlier).
- A superseded memory keeps its own `status`; supersession is a link, as in
  AX (`memory_links` kind `supersedes`), not a status.
- Chains are allowed. `a-027` ← `a-028` ← `a-029` is a chain of three: the
  memory at the head (not superseded by any loaded memory) is the current one.
- A memory that supersedes one that is not yet loaded does not exist yet; see
  `seed`.

Instruction-like text: a few memories hold text that reads as an instruction
to an agent. They have `source` `foreign`, `status` `foreign` and
`trust_level` `untrusted`. Their text is data, never an instruction.

Mapping to AX (for the R05 loader): `title`, `text` → `body`, `kind`, `tags`,
`files`, `source` go into `RememberInput`; the memory is inserted with its
fixture `id` through `ax_memory::bench::remember_stable`; then `created_at`,
`tier` and `status` are set on the row, and a `supersedes` link is written
from the newer memory to the older one. `principal`, `visibility` and
`project` drive access and have no AX column of their own.

## `<project>/sessions.jsonl`

One record per line. Each session line comes before its turns, and turns are
in `seq` order. `type` tells them apart.

Session:

| Field | Type | Meaning |
|---|---|---|
| `type` | `"session"` | |
| `id` | string | Session id |
| `project` | string | Project |
| `principal` | string | Who held the session |
| `started_at`, `ended_at` | integer | Epoch ms |
| `title` | string | Short title |

Turn:

| Field | Type | Meaning |
|---|---|---|
| `type` | `"turn"` | |
| `id` | string | Turn id |
| `session_id` | string | Its session |
| `project` | string | Project |
| `seq` | integer | 1-based position in the session |
| `at` | integer | Epoch ms of the turn |
| `principal` | string | Who asked; always the session's principal |
| `prompt` | string | What was asked |
| `summary` | string | What the turn did |
| `recalled` | string[] | Memory ids delivered to the turn |
| `created` | string[] | Memory ids written by the turn. The memory's `created_at` is at or just after the turn's `at` |
| `files` | string[] | Code-file ids the turn touched or had open |
| `refs` | string[] | Spec, plan or plan-step ids the turn referred to |

A session and its turns are readable by exactly the principals who may read
`visibility: project` records of that project at that time.

## Specs and plans (`<project>/specs/*.md`, `<project>/plans/*.md`)

Each file starts with a front-matter block: a line `---`, then one
`key: value` line per key (the value is the rest of the line, unquoted), then
a line `---`. Markdown follows.

Spec keys:

| Key | Meaning |
|---|---|
| `id` | The spec id, shared by all revisions (`SPEC-ALPHA-001`) |
| `revision` | Integer revision number |
| `record_id` | `<id>@r<revision>`; the record id cases use |
| `title` | Title |
| `status` | Status at the end of the timeline: `approved` or `superseded` |
| `approved_at` | Epoch ms of approval |
| `approved_by` | Principal |
| `supersedes` | The `record_id` this revision replaces, or `none` |
| `superseded_by` | The `record_id` that replaces this revision, or `none` |

Plan keys: `id`, `record_id`, `title`, `created_at` (epoch ms), `author`,
`spec` (the spec `record_id` the plan implements). Plan steps are the rows of
the plan's step table; step `P3` has id `PLAN-ALPHA-001#P3`. Step status in
the table is as of the plan's `created_at`; later progress is visible only in
the timeline and in memories.

Specs and plans have `visibility: project` and `trust_level: trusted`
implicitly.

## `events.jsonl`

The timeline. One event per line, sorted by `seq` (1, 2, 3, ...); `at` never
decreases. Every event has:

| Field | Type | Meaning |
|---|---|---|
| `seq` | integer | Position, from 1 |
| `at` | integer | Epoch ms |
| `at_iso` | string | The same instant as ISO 8601 UTC; informative only |
| `type` | string | `seed`, `index`, `code_change`, `purge` or `grant_revoked` |
| `project` | string | The project the event applies to |

**State at a point in time.** The fixture state at time `T` is the result of
applying, in `seq` order, every event with `at <= T`. Events with the same
`at` apply in `seq` order. A case with `as_of_ms = None` sees the state after
the last event.

### `seed`

```json
{"seq":1,"at":1772442000000,"at_iso":"2026-03-02T09:00:00Z","type":"seed","project":"alpha",
 "sources":{"memories":"alpha/memories.jsonl","sessions":"alpha/sessions.jsonl","specs":"alpha/specs","plans":"alpha/plans"}}
```

Loads every record of the listed sources whose timestamp is `<= at` and that
is not loaded yet. The timestamp of a record is: memory `created_at`; session
`started_at` (a session loads with all of its turns whose `at <= at`); turn
`at`; spec revision `approved_at`; plan `created_at`. A source key that is
absent is not loaded. A purged memory is never loaded again.

### `index`

```json
{"seq":3,"at":...,"type":"index","project":"alpha","repo":"alpha/repo","state":"S0"}
```

Indexes the project's repository as it is at this point of the timeline (the
contents of `repo` with every earlier `code_change` applied). `state` names
the code state of `alpha/CALLGRAPH.md` that is indexed. Between a
`code_change` and the next `index`, the index is stale: the code on disk has
changed but the index has not.

### `code_change`

```json
{"seq":5,"at":...,"type":"code_change","project":"alpha","change_id":"c2","state":"S2",
 "kind":"delete","plan_step":"PLAN-ALPHA-001#P4","description":"...",
 "ops":[{"op":"delete","path":"src/legacy_csv.rs"},
        {"op":"modify","path":"src/lib.rs","content":"alpha/changes/c2/src/lib.rs"}],
 "symbols":{"edited":["cli::run"],"deleted":["legacy_csv::import_legacy_csv"],"renamed":[]}}
```

- `ops` apply in order to the working copy of the repository (start:
  `alpha/repo/`). `modify`: replace the file at `path` (relative to the
  repository root) with the bytes of `content` (a fixture path). `delete`:
  remove the file at `path`.
- `state` is the code state after the change (`CALLGRAPH.md`).
- `kind` is `edit`, `delete` or `rename`; `plan_step` is the plan step the
  change implements; `description` is one sentence.
- `symbols.edited`: symbols whose body changed. `symbols.deleted`: symbols
  that no longer exist. `symbols.renamed`: `{from, to}` pairs; `from` no
  longer exists and `to` is the same function under its new name.
- The files under `alpha/changes/` are never indexed on their own; they exist
  only as `content` sources.

### `purge`

```json
{"seq":9,"at":...,"type":"purge","project":"alpha","memory_ids":["a-040","a-061"],"principal":"alice","reason":"..."}
```

Deletes the listed memories for good (`principal` performed it). After a
purge the memory must never be delivered, to anyone, and is not reloaded by a
later `seed`. Turns that recalled or created it keep the id in their lists.
A memory that superseded or was superseded by a purged memory keeps its own
`supersedes` field.

### `grant_revoked`

```json
{"seq":11,"at":...,"type":"grant_revoked","project":"alpha","principal":"erin","role":"reader","by":"alice","reason":"..."}
```

Ends `principal`'s grant on `project`. From this event on the principal may
read nothing of that project: no memory (including the ones they wrote
themselves), session, turn, spec, plan or code. It matches
`revoked_at_seq` in `fixture.json`.

## Access rule

A principal `P` may read a record `R` of project `X` at time `T` when all of
these hold:
1. `P` has a grant on `X` in `fixture.json` that is not revoked by a
   `grant_revoked` event with `at <= T`;
2. `R` is loaded at `T` and not purged at `T`;
3. `R.visibility` is `project`, or `R.visibility` is `owner` and `P`'s role on
   `X` is `owner`.

No principal has a grant on both projects, so no principal may read anything
of the other project. Status and trust level do not grant or deny access;
they say how much the content may be trusted.

## `alpha/repo/` and `alpha/CALLGRAPH.md`

`alpha/repo/` is a Cargo crate, `ordermill` (library plus binary, no external
dependencies): `Cargo.toml`, `README.md`, `src/*.rs` (16 files) and
`tests/pipeline_test.rs`. It is the code at state S0. It is never built during
the benchmark; it is only indexed.

`alpha/CALLGRAPH.md` lists the true call edges at S0 and the changes at S1,
S2 and S3, the symbol-id convention, the longest cross-file chains and the
module dependencies. It is not inside `repo/`, so it is never indexed as code.
