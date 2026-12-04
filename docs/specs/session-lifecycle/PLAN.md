# Plan: unified session lifecycle

Spec: `SPEC.md` (same folder). Checklist; `[x]` when done with evidence in `EVIDENCE.md`.

## Phase 1: audit
- [x] Reproduce D1–D3 on the installed headless ax (scratch projects, isolated usage DB)
- [x] Trace storage: notes, MCP index, activity log, snapshots, turn memories
- [x] Root causes recorded in SPEC.md

## Phase 2–3: registry and lifecycle (`crates/ax-usage/src/session_registry.rs`)
- [x] Schema `ax_session`, `ax_session_turn`, `ax_session_migration` in usage.db
- [x] `register_session` (idempotent upsert, keeps earliest created_at)
- [x] `end_session`, `resume_session` (idempotent), derived interrupted/abandoned
- [x] `list_sessions(filter)`, `get_session`
- [x] Hook: `ax session *` registers; `end` completes instead of clearing notes
- [x] Hook: MCP `ax_preflight` / `ax_session` register the chat session

## Phase 4: turns
- [x] `turn begin` records the turn row with sequence number
- [x] `turn finish|fail` records state and memory id
- [x] Retries never duplicate (unique key, receipt reuse)

## Phase 5: recovery
- [x] `doctor` scan: snapshots, notes, activity, memories, durable scopes
- [x] `repair --dry-run` plan; `repair` with backup, migration record, idempotent
- [x] CLI `ax sessions doctor|repair`, MCP `ax_sessions` actions

## Phase 6: parity
- [x] `ax_sessions` list/get read the registry first, merge legacy sources
- [x] Filters: status, agent, source, spec, plan, since, until
- [x] CLI flags for the filters

## Phase 7: ax-admin
- [x] Sessions view: all sessions by default, status, source, agent, title, turn count
- [x] Session detail: timeline of turns, links to memories/specs/plans, integrity warnings

## Phase 8: install and capabilities
- [x] Seeded instructions: `Mode: CLI` vs `Mode: DEGRADED`
- [x] Windows PATH fix in `install-slim.ps1`; absolute-path fallback for hooks
- [x] `ax doctor --capabilities`

## Phase 9: replication
- [x] Add registry tables to replicated usage tables with project filter and merge rule

## Phase 10: validation
- [x] Unit tests written: registry, lifecycle, recovery idempotency, isolation, concurrency, replication, admin model
- [x] `cargo test` for ax-usage, ax-mcp, ax-cli, ax-installer, ax-policy (pass)
- [x] ax-admin model tests (33/33) and `tsc --noEmit` pass
- [x] D1–D4 re-verified against the new build (e2e 1–8, doctor on the owner's project)
- [ ] D6 on a real Windows machine
- [x] End-to-end script `scripts/test-session-lifecycle.sh` for the 15 scenarios (CLI only, no MCP) written
- [x] End-to-end script run against a new headless build
- [x] Docs: CLI reference, MCP reference, README, troubleshooting guide
