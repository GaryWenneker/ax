# Phase A audit: what exists today

Done on 2026-12-03 against `feat/headless-replication` at `be8b993c`, ax
2026.1.0 (headless) on this machine. Paths are repository paths. Every finding
below was read in the code or observed with the installed slim ax; nothing here
is a plan.

## A.1 Transport architecture

| AC | Finding | Where |
|---|---|---|
| AC-A.1.1 MCP | One MCP engine; tool dispatch in `call_tool`, preflight in `preflight`. Per-connection chat sessions and turn counters. A remote MCP server (`ax mcp remote serve`, port 7081 on this machine) serves the headless admin. | `crates/ax-mcp/src/tools.rs`, `engine.rs`, `chat_session.rs`, `remote/` |
| AC-A.1.2 CLI | `ax-cli` exposes the same engines as MCP (`preflight`, `session`, `remember`, `recall`, `turn`, `specs`, `durable`). Rule `memory-mcp-cli-parity` requires one implementation behind both. | `crates/ax-cli/src/main.rs`, `commands/` |
| AC-A.1.3 Fallback instructions | Fallback is MCP then CLI only. The generated instructions say "MCP unreachable → `Mode: DEGRADED`, continue with CLI". Nothing tells an agent what to do when the CLI is also unavailable; work done then is lost to ax. | `crates/ax-policy/templates/ide/{claude,cursor,cline,continue}/`, `templates/rules/degraded-continue.mdc`, `src/ide_seed.rs` |
| AC-A.1.4 Local and remote | Local: MCP stdio or daemon socket (`.ax/daemon.sock`) and the CLI both open `.ax/ax.db` directly. Remote: the remote MCP server owns its database; it cannot see a client's project folder. | `crates/ax-mcp/src/remote/`, `.ax/daemon.*` |

## A.2 Persistence models

| AC | Finding | Where |
|---|---|---|
| AC-A.2.1 Memory | `memories` table in `.ax/ax.db`. `remember` generates the id; `remember_with_id` (crate-private) accepts a caller id and does a plain `INSERT`, so a second insert with the same id fails rather than duplicating. That makes a caller-chosen id a usable idempotency key once it is exposed. | `crates/ax-memory/src/store.rs:254`, `:436` |
| AC-A.2.2 Sessions and turns | MCP and CLI activity become `agent_sessions` / `agent_turns` rows; explicit CLI turns are JSON snapshots under `.ax/cli-turns/<session>/<turn>.json` with ids that are checked not to leave that folder; a finished turn writes a memory. Working context is `ax_session`. | `crates/ax-usage/src/activity.rs`, `turn_lifecycle.rs`, `working_context.rs`, `crates/ax-memory/src/turns.rs` |
| AC-A.2.3 Specs and plans | Spec hierarchy: append-only revisions, drafts, owner-only approval, stale-parent conflicts, and an idempotent create keyed by a capture key (`recorded_create`, test `the_same_capture_key_writes_one_pair`). | `crates/ax-usage/src/spec_hierarchy.rs:322`, `spec_registry.rs` |
| AC-A.2.4 Local journals and queues | Existing file stores: `.ax/cli-turns/`, `.ax/memory/shared.jsonl` (team export/import, skips already-present ids), `.ax/backups/memory/full-*.jsonl` with blake3 manifest. No spool that an agent without ax can write to; no receipts. | `crates/ax-memory/src/sync.rs`, `backup.rs` |

## A.3 Synchronization and replication

| AC | Finding | Where |
|---|---|---|
| AC-A.3.1 Replication | Protocol 3, content-addressed, project-scoped; tables include `agent_sessions`, `agent_turns`; incoming databases are data, never migrations. Built into the slim ax via the `replication` feature. | `crates/ax-db/src/replication.rs`, `crates/ax-usage/src/replication.rs`, `crates/ax-cli/src/server_*.rs` |
| AC-A.3.2 Transactions | sqlx transactions per domain operation (spec create commits the pair and its capture record together). Memory writes are not one transaction (insert, derived columns, cues, anchors are separate statements with lock retry). | `spec_hierarchy.rs:337-351`, `store.rs:475-511` |
| AC-A.3.3 Dedup | Spec capture keys; memory primary key; shared-import id skip. There is no general "operation id already applied" table. | as above |

## A.4 Editions

| AC | Finding |
|---|---|
| AC-A.4.1 Full | `ax-cli` with default features (`web`, `desktop`). Old ax; rule `slim-ax-only` forbids building, installing or writing it. Not touched by this work. |
| AC-A.4.2 Slim | `ax-cli --no-default-features --features "minimal-grammars mimalloc replication"`, profile `release-slim`, via `slim/build.sh`. The only ax installed here. |
| AC-A.4.3 Headless | Slim ax plus `ax mcp remote serve` and `crates/ax-admin` (headless admin, its `web-ui`). |
| AC-A.4.4 Differences | Memory, sessions, turns, specs, preflight and replication exist in both. The Command Center UI exists only in Full; the UI for this feature therefore goes to ax-admin (rule `slim-ax-only`, memory "UI work goes to ax-admin"). |

## A.5 Agent integrations

| AC | Finding |
|---|---|
| AC-A.5.1 Generated instructions | `ide_seed.rs` writes bootstrap files for Cursor, Claude Code, Continue, Cline, AGENTS.md (Codex and others), Gemini, Copilot, Windsurf from `templates/ide/`. It preserves user edits (rule `preserve-user-policy`). |
| AC-A.5.2 Rules and skills | Policy templates in `crates/ax-policy/templates/rules` and `skills`, seeded into `.agents/`, delivered by preflight. `degraded-continue` and the `startup` / `subagents` skills carry the current fallback text. |
| AC-A.5.3 Agents without shell | Every listed integration can create files (that is how they edit code). None of them is told a file format ax will import. That is the gap this feature closes. |

## A.7 Baselines

See [BASELINE.md](BASELINE.md).

## Consequences for the design

1. A new crate `crates/ax-offline` holds the protocol, the spool and (Phase D)
   the recovery engine. It depends only on `ax-utils` (shared redactor and
   secret detector), serde, blake3 and uuid. It is linked by the slim build and
   is therefore slim ax; it never depends on `ax-web` or
   `ax-desktop-client`.
2. The spool lives at `.ax/offline/`. `.ax/` is already ignored by Git except
   `.ax/policy/`, so runtime data stays out of Git with no `.gitignore` change.
3. Import maps every event onto an existing domain operation (memory
   `remember_with_id`, spec revisions, turn snapshots, working context). The
   dedup record is a new table in the existing `.ax/ax.db`; no second
   authoritative database.
4. Fallback instructions extend the existing templates; they are not a new
   integration mechanism.
