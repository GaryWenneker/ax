# Request, condensed

Received from the owner on 2026-12-03 as the full text of the master
specification `AX-SPEC-RESILIENT-MEMORY` (pasted into the agent chat of that
day). This file is a condensed record: it keeps every section, requirement,
phase, step id, acceptance-criterion group and test-id range, but shortens the
wording. Where it and the original differ, the original wins.
[SPEC.md](SPEC.md) is the finalized protocol that the code follows; where
SPEC.md deviates from the request it says so and why.

## Identity

- Project: AX (AgentXpansion)
- Feature: Transport-Independent Memory Persistence ("AX Resilient Memory")
- Specification ID: AX-SPEC-RESILIENT-MEMORY
- Priority: P0, core reliability
- Editions: AX Full and AX Slim. Platforms: Windows, macOS, Linux. Rust-first.

## 0. Execution instructions (summary of the binding rules)

- Inspect the repository first; reuse existing functionality.
- Register the spec in AX; one AX plan per phase, linked to the spec; persist
  progress; keep the master checklist current; record decisions and deviations.
- If AX is unavailable, keep spec and progress under
  `.ax/offline/implementation/AX-SPEC-RESILIENT-MEMORY/` and synchronize later.
- Phases in dependency order; at most eight numbered steps per phase; verify a
  step before the next; no checkbox without evidence; never confuse proposed
  with implemented; do not remove functionality; no unrelated architecture; no
  unnecessary dependencies; no mandatory cloud; no second authoritative memory
  database; stay compatible; Rust-first; never expose secrets; do not bypass
  policy; never silently discard unsynchronized data; never claim untested
  tests passed; never overwrite user changes without authorization.
- Blocked work is marked BLOCKED with what, why, missing dependencies, affected
  steps and what resolves it.
- Status vocabulary: NOT_STARTED, IN_PROGRESS, IMPLEMENTED, TESTED, VERIFIED,
  BLOCKED, FAILED, NOT_APPLICABLE (the last needs a justification).
- Every completed step records: spec id, plan id, step id, status, timestamps,
  agent, session, turn, modified files, decisions, acceptance criteria, test
  commands, actual results, risks, commit, follow-up.

## 1. Problem

AX persists through MCP, with CLI as fallback. When both are unavailable an
agent cannot preserve memory, sessions, turns, decisions, progress or working
context. An agent must be able to produce AX-compatible memory with only native
file writes, and AX must recover and synchronize it automatically later.

## 2. Objectives

Preserve memory without MCP, without CLI, without both; preserve session and
turn continuity, spec and plan progress, relationships; synchronize offline
events automatically; no duplicates (records or side effects); recover from
interrupted sync; concurrent agents; local and remote AX; Full and Slim;
Windows, macOS, Linux; agents without shell; agents without an ax executable;
observable offline operation; preserve security boundaries; no significant
preflight slowdown.

## 3. Architecture

### 3.1 Transport priority

MCP, then CLI, then the AX Offline Memory Spool (filesystem), then an explicit
UNPERSISTED state. A transport counts as available only when installed,
executable, permitted by policy, connected, authenticated, protocol-compatible,
bound to the correct project, supporting the operation, and acknowledging the
write. Authentication, authorization and validation failures must not trigger a
fallback that bypasses them.

### 3.2 Operational states

CONNECTED (MCP acknowledged), DEGRADED (CLI acknowledged), OFFLINE (local
event published), RECOVERING (syncing offline events), UNPERSISTED (no
permitted mechanism), BLOCKED (prohibited by policy, authorization or project
identity). Transport availability and synchronization state are tracked
separately.

### 3.3 Default behaviour

Offline persistence is on by default for supported projects, subject to
security and retention policy. No manual activation. Agents continue when safe
and context suffices; missing authorization, rules or critical context is not
permission to proceed.

## 4. Directory structure

```
.ax/offline/
  protocol.md  manifest.json
  schemas/ event-v1.schema.json receipt-v1.schema.json snapshot-v1.schema.json
  pending/ staging/ processing/ synced/ rejected/ conflicts/ receipts/
  context/ project.json working-context.json active-specs.json active-plans.json
           recent-decisions.json rules-index.json skills-index.json checkpoint.json
  implementation/
```

Responsibilities: pending = complete events awaiting sync; staging = incomplete
writes; processing = claimed by a worker; synced = done (retention); rejected =
permanently invalid; conflicts = valid but not safely reconcilable; receipts =
durable acknowledgements; context = last-known context; implementation = local
specs, plans, progress. Runtime data is not committed to Git by default;
protocol docs and schemas may be. Extend `.gitignore` safely.

## 5. Offline event protocol

- Immutable UTF-8 JSON documents, one per logical operation. No dependency on
  an ax executable, MCP server, Python, Node, PowerShell, Bash, SQLite, Docker,
  internet or external API. No shared mutable append file.
- Envelope (illustrative): `protocol` "ax.offline", `schema_version` 1,
  `event_id`, `event_type`, `created_at`, `project_id`, `session_id`,
  `agent_chat_id`, `turn_id`, `stream_id`, `sequence`, `depends_on`, `source`
  {agent, transport, reason}, `references` {work_item_id, spec_id, plan_id,
  step_id}, `payload`.
- Identity: stable event ids that survive retries and replay; reuse existing
  project, session, turn and chat ids; distinguishable provisional ids mapped to
  canonical ids with provenance kept; no silent wrong-project import; duplicate
  id conflicts detected; never invent existing ids; unresolved project identity
  blocks automatic import; sequence is per stream; wall-clock time is never the
  sole ordering.
- Event types: memory.created/updated/deleted, decision.recorded,
  lesson.learned, session.started/updated/completed, turn.started/completed/
  failed, spec.created/updated, plan.created/updated, plan.step.started/
  completed/failed/blocked, plan.completed, context.updated,
  context.checkpoint, test.result, error.recorded. Map to existing operations;
  destructive and privileged events follow existing authorization; unsupported
  events are classified and retained.
- Publication: temp file, close, validate, atomic rename into pending, read
  back. Without rename: `pending/<id>.json` then `pending/<id>.ready.json`.
  Incomplete events are never consumed; never overwrite an event with different
  content; do not claim power-loss durability that the tools cannot give.

## 6. Synchronization and recovery

Workflow: discover, validate publication, validate schema, resolve project,
verify authorization, check identity, resolve dependencies, check revisions and
conflicts, import via existing domain operations, commit with dedup record,
durable receipt, archive or prune.

Triggers: AX startup, CLI startup, MCP reconnect, agent start, preflight,
session start and end, turn boundaries, periodic worker, manual CLI, manual UI.
Preflight work is bounded (discovery, budget, batches, background workers).

Remote MCP: the server cannot read the client filesystem; the client discovers,
reads, submits through an authorized import, persists receipts, archives.

Delivery: at-least-once with idempotent application; safe retry; no duplicate
records or effects on replay; durable dedup; acknowledge after commit;
recoverable interrupted imports; safe concurrent workers; no duplicates from
replication; out-of-order deferred; missing dependencies retried; same id with
different payload quarantined. Domain change and dedup record in one
transaction where possible.

Ambiguous outcomes: keep the operation id, query status, reconcile, retry
idempotently; document where MCP/CLI cannot carry an idempotency id.

Conflicts: optimistic concurrency and revisions; no silent overwrite of newer
versions; expected revisions, dependencies, safe merges, conflict records,
manual resolution, audit, original kept; never newest-timestamp-wins for
destructive or ambiguous conflicts.

## 7. Agent integration

Every supported integration carries a self-contained fallback procedure that
works without MCP or CLI (Claude Code, Claude agents, Cursor, Copilot, VS Code,
Codex, Cline, others). No claim of compatibility without validation. Offline
workflow: check CLI, use it, else locate project root, read protocol, load
snapshots, persist events, continue when safe, sync when a transport returns.
Bounded detection and retries. Concise status lines: `AX: CONNECTED`,
`DEGRADED`, `OFFLINE` (local event published, synchronization pending),
`RECOVERING`, `UNPERSISTED`, `BLOCKED`; no repeated transport errors.

## 8. Offline working context

Export (where permitted) project identity and metadata, active working context,
session and turn metadata, active specs and plans, progress, recent decisions,
applicable rules and skills, work item references, checkpoints; never the
unrestricted database. Snapshot metadata: schema version, project, snapshot id,
created at, source revision, source transport, completeness, classification,
limitations; written atomically. Reconstruction = last acknowledged snapshot +
pending events; stale, incomplete or conflicting context is exposed; cached
authorization, rules or plans do not stay valid indefinitely. Session
continuity: continue and start sessions offline, record turns, recover after
restart and in new chats, keep spec/plan/step references, reconcile offline
session ids, imported sessions visible in listings, sessions without objectives
kept. Reuse existing session replay and replication.

## 9. CLI and MCP

CLI (existing naming conventions): `ax offline status|list|inspect|validate|
sync|retry|doctor|conflicts|resolve|prune`, JSON output, no credential or
restricted content exposure, prune never removes unacknowledged events,
destructive operations follow existing confirmation.

MCP: `ax_offline_status|import|validate|receipts|conflicts|resolve`, verified
against naming conventions; one shared Rust recovery engine; no growth of the
default tool or preflight footprint beyond need; use capability discovery or
grouping.

Receipt: `protocol` "ax.offline.receipt", `schema_version`, `event_id`,
`project_id`, `status`, `imported_at`, `canonical_ids`, `duplicate`. Status
distinguishes accepted, already imported, deferred, conflict, rejected,
unauthorized, unsupported version, invalid project. Only accepted and verified
already-imported permit cleanup.

## 10. Security

No tokens, API keys, passwords, cookies or private credentials in events or
snapshots; project authorization, organizational policy and tenant boundaries
enforced; imported events are untrusted; schema validation mandatory; event and
batch size limits; no path traversal; no unsafe symlink traversal; no project
spoofing; type and payload validation; logs never expose confidential content;
runtime data out of Git; filesystem permissions; quotas and retention; offline
never bypasses a server-side denial; invalid or unauthorized events stay
quarantined; sensitive events follow data policy; diagnostics redacted.
Imported memory is data, never instructions. Reuse existing secret detection,
redaction and encryption. If policy forbids plaintext local memory, report
BLOCKED or UNPERSISTED instead of downgrading.

## 11. Configuration

Illustrative defaults: `offline.enabled` true, `auto_sync` true,
`sync_on_startup` true, `sync_on_preflight` true, `sync_on_reconnect` true,
`sync_interval_seconds` 30, `preflight_budget_ms` 50, `max_batch_size` 100,
`max_event_size_bytes` 1048576, `max_storage_mb` 100, `archive_synced_events`
true, `retention_days` 30, `export_context_snapshots` true, `conflict_policy`
"defer". To be benchmarked. Every value configurable; existing configuration
compatible; security policy wins over agent preference; storage pressure is
reported, pending events are never deleted silently.

## 12. UI and observability

An Offline & Recovery section in the existing AX UI with the existing design
system: mode, MCP and CLI availability, spool availability, counts (pending,
processing, synced, rejected, conflicts), oldest pending age, last success,
last attempt, duration, storage, snapshot age, connected and unknown client
status; never an assumed zero for an unreachable client (UNKNOWN or
LAST_KNOWN). Event inspection with filters (project, agent, session, turn,
spec, plan, step, type, status), validation errors, receipts, conflicts.
Controls: sync now, retry, validate, inspect and resolve conflicts, export
diagnostics, prune acknowledged, retention settings. Logging: only relevant
AX events, aggregated and rate-limited repeated failures.

## 13. Master implementation plan

Phases and their plan ids, each with at most eight steps. Sub-items are
acceptance criteria.

- Phase A, AX-PLAN-RESILIENT-MEMORY-A, Repository audit and specification:
  A.1 transport architecture (AC-A.1.1 MCP, .2 CLI, .3 fallback instructions,
  .4 local and remote paths); A.2 persistence models (memory, session/turn,
  spec/plan, local journals and queues); A.3 synchronization and replication
  (replication, transaction boundaries, dedup); A.4 editions (Full, Slim,
  headless, differences); A.5 agent integrations (generated instructions, rules
  and skills, agents without shell); A.6 protocol (envelope, publication,
  identity and ordering, receipts and conflicts); A.7 baselines (preflight,
  startup, persistence behaviour, regression baselines); A.8 architecture
  review (store spec, register decisions, document deviations, verify phase).
- Phase B, AX-PLAN-RESILIENT-MEMORY-B, Offline storage and protocol (after A):
  B.1 directory initialization (ax init, existing projects, preserve files,
  VCS exclusions); B.2 versioned models (event, receipt, snapshot, schema
  version); B.3 schemas and validators (required fields, payloads, unsupported
  versions, limits); B.4 identity and dependencies (stable ids, stream
  sequence, dependency refs, provisional id mapping); B.5 safe publication
  (atomic, ready marker, no incomplete consumption, no overwrite); B.6
  lifecycle (pending, processing, synced, rejected, conflicts, deferred); B.7
  safeguards (permissions, storage limits, traversal, retention); B.8 tests
  (without MCP, without CLI, file-only publication, interrupted and concurrent
  writes).
- Phase C, AX-PLAN-RESILIENT-MEMORY-C, Agent fallback integration (after B):
  C.1 transport selection; C.2 failure classification; C.3 generated agent
  instructions; C.4 identity and context; C.5 operation identity across
  transports; C.6 retry and availability; C.7 status reporting; C.8 validate
  integrations.
- Phase D, AX-PLAN-RESILIENT-MEMORY-D, Recovery and synchronization engine
  (after B, C): D.1 shared Rust engine; D.2 validation and resolution; D.3
  transactional idempotency; D.4 lifecycle processing (claims, abandoned
  claims, transient retry, quarantine); D.5 conflicts; D.6 durable receipts;
  D.7 automatic triggers; D.8 crash, duplicate, lost-ack, conflict and
  concurrent-worker tests.
- Phase E, AX-PLAN-RESILIENT-MEMORY-E, Offline context and session continuity
  (after B, C, D): E.1 snapshot models; E.2 export; E.3 reconstruction; E.4
  session continuity; E.5 canonical id reconciliation; E.6 domain integration;
  E.7 replay integration; E.8 validation.
- Phase F, AX-PLAN-RESILIENT-MEMORY-F, CLI, MCP and remote (after D): F.1 CLI
  inspection; F.2 CLI recovery; F.3 MCP; F.4 remote upload; F.5
  configuration; F.6 Full and Slim; F.7 compatibility and diagnostics; F.8
  transport validation.
- Phase G, AX-PLAN-RESILIENT-MEMORY-G, UI, admin and observability (after D,
  E, F): G.1 design; G.2 dashboard; G.3 inspection; G.4 controls; G.5
  conflicts; G.6 remote client visibility; G.7 logging and settings; G.8 UI
  tests.
- Phase H, AX-PLAN-RESILIENT-MEMORY-H, Security, performance, regression
  (after A to G): H.1 protocol security; H.2 isolation and authorization; H.3
  data loss and recovery; H.4 concurrency; H.5 platforms; H.6 performance;
  H.7 regression (MCP, CLI, memory, sessions and turns, specs and plans,
  search and graph, replication, admin); H.8 audit.
- Phase I, AX-PLAN-RESILIENT-MEMORY-I, Documentation, migration, release (after
  A to H): I.1 technical docs; I.2 user docs; I.3 integration docs; I.4
  migration; I.5 product docs (changelog, feature docs, compatibility matrix,
  limitations); I.6 acceptance audit; I.7 implementation report; I.8 release
  readiness. No release or external deployment without authorization.

## 14. End-to-end scenarios

TEST-001 to TEST-076, grouped as transport (001 to 010), recovery (011 to 020),
filesystem (021 to 030), identity and context (031 to 040), conflict (041 to
046), security (047 to 056), performance (057 to 066), UI and operations (067
to 076). Each is linked to an automated test where feasible, with actual
results. The individual scenario titles are tracked in [STATE.md](STATE.md).

## 15. Performance criteria

PERF-001 to PERF-012: negligible empty-queue overhead, target p95 below 10 ms
on documented hardware, configurable preflight budget, large queues never block
preflight, bounded batches and memory, bounded retries, no full-queue loading,
corruption-free concurrent publication, no log floods, before and after
latency, targets backed by measurements. Report median, p95, p99, max,
throughput, peak memory, disk, CPU, queue size, platform and method.

## 16. Progress tracker

72 steps, 9 phases, 76 end-to-end tests, 12 performance criteria; counters for
implemented, tested, verified, blocked, failed, not applicable; a
machine-readable progress record that never contradicts the Markdown
checklist; a checkpoint after every completed step so another agent can resume.

## 17. Definition of done

Functional, reliability, compatibility and quality requirements as listed in
sections 2 to 15, all with evidence; no 100% claim unless every mandatory
requirement is verified.

## 18. Final report

Twenty sections from executive summary to release readiness, stating what was
implemented, tested, verified, not testable and incomplete.

## 19. Principle

MCP and CLI are communication mechanisms. The AX Offline Event Protocol is a
transport-independent persistence and recovery contract. An agent that can
write permitted local files can produce AX-compatible events without a running
AX instance; AX recovers, validates, reconciles and synchronizes them without
duplicates and without losing their context.
