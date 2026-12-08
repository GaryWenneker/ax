# Unified session lifecycle, persistence and recovery

Status: draft (needs owner review). Branch `feat/session-registry`, stacked on PR 429.

## Problem

An ax session has no record of its own. Every surface that lists sessions
(`ax sessions list|get`, `ax_sessions`, ax-admin) rebuilds them from three
stores that were never meant to be authoritative:

| Source | Table | Lifetime | Gap |
|---|---|---|---|
| Working notes | `mcp_working_context` (usage.db) | 30 days, 200 per project; `ax session end` deletes the row | A session without notes is invisible; ending a session erases it |
| MCP session index | `mcp_session_index` (usage.db) | 7-day TTL | Counted only with an `ax_preflight` or `user_prompt` row; turn counts are guessed from preflight boundaries |
| Activity log | `ax_activity_event` (usage.db) | 180 days / 50 MB | PR 429 lists a session only once it has a `turn.started` event |

CLI turn snapshots (`.ax/cli-turns/<session>/<turn>.json`) and turn memories
(`memories.kind = 'turn'`) hold the real record of a turn, but no session
query reads the snapshots.

### Reproduced defects (2026-12-02, installed `ax 2026.3.0 (headless)`)

| # | Defect | Reproduction | Root cause |
|---|---|---|---|
| D1 | A session started with `ax session start` is not listed | `ax session start` → `ax sessions list` total 0 | No registry; listing needs notes, a preflight row or a CLI turn |
| D2 | `ax sessions get` says the new session does not exist | `get` → "session not found in this project" | Same as D1 |
| D3 | Completed sessions disappear | Session with an objective, no turn → `ax session end` → gone from list and get | `end` maps to `ax_session clear`, which deletes the notes row, the only evidence |
| D4 | Turns on disk not represented | Snapshots exist; counts come from the 7-day index or pruned activity, never from the snapshots | Turn counts are derived, not stored |
| D5 | CLI is reported as degraded without MCP | Seeded instructions: "MCP unreachable → state `Mode: DEGRADED`" | Transport availability is conflated with functional degradation |
| D6 | Windows exe installed but not on PATH | Investigated in Phase 8 (see EVIDENCE.md) | See EVIDENCE.md |

## Decisions

- **S1. Registry.** Two tables in usage.db, the store that already holds notes,
  activity and durable transcripts: `ax_session` (one row per project and
  session) and `ax_session_turn` (one row per turn). Retention never prunes them.
  Project isolation: every row carries `project_id = project_scope(root)`, and
  every query filters on it.
- **S2. Register on creation.** `ax session start`, any `ax session` action,
  `ax turn begin`, MCP `ax_preflight` and `ax_session` register the session
  (idempotent upsert). Objective and notes are optional.
- **S3. Lifecycle.** Stored status: `active`, `completed`. Derived on read:
  `interrupted` (active with an open turn older than 6 hours) and `abandoned`
  (active, no activity for 7 days, no open turn). `ax session end` sets
  `completed` and keeps notes, turns and memories. `ax session resume` sets
  `active`. Ending twice or resuming an active session is a no-op. Deletion is
  separate: `ax_session clear` clears notes only; nothing deletes a registry row.
- **S4. Turn integrity.** `turn begin` writes the snapshot first, then the turn
  row with the next sequence number (one transaction, unique on
  `(project_id, session_id, turn_id)`, so a retry never duplicates). `turn
  finish|fail` updates state and `memory_id`. The snapshot is the source of
  truth; `ax sessions doctor` compares snapshots, rows and memories, and
  `repair` reconciles them. The session's `turn_count` is computed from
  `ax_session_turn` rows on read.
- **S5. Recovery.** `ax sessions doctor` (read-only) and `ax sessions repair
  [--dry-run]` discover sessions from snapshots, working notes, the activity
  log, turn memories and durable scopes. Repair backs up usage.db with
  `VACUUM INTO` first, keeps original ids and timestamps, marks recovered rows
  `origin = recovered`, records the run in `ax_session_migration`, and reports
  conflicts (a snapshot whose session or project differs from its folder,
  a finished snapshot whose memory is missing) without guessing.
- **S6. Parity.** One service in `ax-usage::session_registry`; CLI, MCP
  (`ax_sessions` list/get/doctor/repair), the remote API (`ax mcp remote
  serve`) and ax-admin all call it. List filters: status, agent, source, spec,
  plan, since, until. The legacy sources stay merged in, so nothing that is
  listed today disappears.
- **S7. Replication.** `ax_session` and `ax_session_turn` join the replicated
  usage tables, filtered by project. Merge rule: newest `updated_at_ms` wins;
  `completed` beats `active` at equal time; turn rows merge on their key.
- **S8. Transport vs function.** Without MCP the CLI is the full workflow and
  agents state `Mode: CLI`. `Mode: DEGRADED` is only for a capability that fails
  through both. `ax doctor --capabilities` reports transport, executable and
  features separately.

## Out of scope

Old ax (`crates/ax-web`, `crates/ax-desktop-client`) is not changed (rule
slim-ax-only). No cloud or AI dependency is added.

## Acceptance

The 15 scenarios of the request; evidence in `EVIDENCE.md`.
