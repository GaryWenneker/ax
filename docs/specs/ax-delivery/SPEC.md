# SPEC: delivery manifest, original artifacts and replay

Status: **draft**. Gary Wenneker agreed on 2026-12-10 that ax may store a delivery
manifest and the original artifacts per turn in the project database ("Alles", in answer
to the question whether ax may store them). This text has not been reviewed.
Tier: 3 (ax keeps new data of a project)
Scope: `ax-usage` (store), `ax-mcp` (`ax_delivery`), `ax-cli` (`ax delivery`), the memory guide and both references.

## Goal

What a turn delivered can be read back exactly as it was, and rebuilt, long after the
chat, the working tree and the caches are gone.

## What is stored

When a turn finishes (`ax turn finish`), ax writes one manifest for it and never changes it.
The manifest covers the session up to that turn:

- `git.baseCommit`: the commit the session's first turn started from.
- `git.finalCommit`, `git.finalTree`: the commit and tree at the end of this turn.
- `status`: `committed`, `uncommitted` (no commit since the base) or `no_repository`.
- `turnIds`: the turns of the session so far, oldest first.
- `artifacts`: each with `role`, `index` (position within the role), `bytes` and `sha256`:
  - `user_request` and `assistant_output`, one per turn, as the turn record holds them.
    A credential the turn record redacted is redacted here as well.
  - `patch`: `git diff --binary --full-index --no-renames` from base to final, with the
    user's git configuration left out, so the bytes are the same on every machine.
  - `changes`: the changed paths with modes and object ids, as JSON.
  - `file`: every added or changed file at the final commit, with `path` and `mode`.

Bytes are kept in `delivery_objects` under their sha256; manifests in `delivery_manifests`
with a digest of their text. Both tables are in the project database (`.ax/ax.db`).

## Limits

- One artifact is kept up to 8 MB, a delivery up to 500 changed files. What is left out
  is named in the manifest with `stored: false` and a reason, never silently.
- A turn that ended before this build has no manifest. ax does not make one afterwards:
  it would have to guess what was delivered.
- A commit made after the turn ended is not in that turn's manifest (`uncommitted`).
  `ax history` names such commits as *Commits after the turn*.

## Reading it back

| | CLI | MCP `ax_delivery` |
|---|---|---|
| Manifest | `ax delivery manifest --session S --turn T [--json]` | `action: manifest` |
| Original bytes | `ax delivery artifact --session S --turn T --role R [--index N] [--sha256 H] [--out FILE\|--json]` | `action: artifact`, `encoding: text\|base64` |
| Rebuild | `ax delivery replay --session S --turn T [--base C] [--final C] --destination DIR` | `action: replay`, local only |

Every read checks the stored bytes against their sha256 and the manifest against its
digest. A missing or changed object is an error and exit code 1.

`replay` reads and checks every object before it writes, places the base commit and then
the stored files in a new or empty directory, and has git hash the result: another tree id
than the manifest names is an error. A directory left by an interrupted attempt is replaced.
A directory that already holds exactly the delivered tree answers success with
`alreadyRebuilt: true` and nothing is written; any other directory with content is refused. The session, its turns and the project's
working tree are not touched.

Remote MCP offers `manifest` and `artifact` to a credential with the admin grant. `replay`
writes a directory and is refused remotely.

## Open (not built)

- The REST server (`ax server run`) has no delivery routes; it only replicates.
- Replication of the two tables to a Replica.
- Manifests for turns closed by IDE hooks instead of `ax turn finish`.
- `agent.execute` in a separate workspace and resuming from a checkpoint.
- Retention: when stored deliveries may be removed.
