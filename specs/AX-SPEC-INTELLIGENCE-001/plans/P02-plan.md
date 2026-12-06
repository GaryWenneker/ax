# P02 plan: shared capability and memory provider architecture

Spec: rev 1.1 (P02.A–H, amendment A8). ADRs: 001 (registry in `ax-remote-client`), 002 (error taxonomy), 004 (`MemoryProvider`, learned = advisory), 007 (JSON config, machine decides, project restricts), 008 (portable project identity). Date 2026-12-06. Status: implementation plan under the approved spec. It does not change the spec.

## Facts this plan rests on (explore map, 2026-12-06)

- About 96 tools. The metadata is spread over:
  - `tool_schemas.rs`: 82 schemas.
  - The dispatch `match` in `tools.rs:59–445`.
  - The discovery tiers in `tool_filter.rs`: `CORE_TOOLS`, `POLICY_REFERENCED_TOOLS`, `GATED_BY_DESIGN`.
  - The remote tiers in `remote/server.rs`: `CONTEXT_TOOLS`, `WRITE_TOOLS`, `ADMIN_TOOLS`, `ADMIN_MUTATING_TOOLS`.
  - Per-action write predicates.
  - The client-scope `match` in `client_tool_permitted` (`server.rs:1921–1975`).
  - 14 remote-only tool definitions.
- No per-tool read/write table exists.
- Errors are `Result<Value, String>`. Only `ax-intelligence` has typed, coded errors (`IntelligenceError::code`).
- Retrieval lives in `ax-memory`:
  - lexical: `fts_ranking` (`store.rs:873`);
  - semantic: `vector_ranking` (`store.rs:962`);
  - structural: PageRank over `memory_anchors`;
  - hybrid: RRF fusion in `recall_scoped_in`.
  - Code retrieval lives in `ax-context`.
  - No trait covers these sources.
- No generic feature-flag mechanism exists. Each subsystem loads its own JSON key.
- P02-I-F003 re-assessed: a client token never reaches `ax_intelligence`, neither over MCP (`ADMIN_TOOLS`, `admin_tool_permitted`) nor over REST (`can_admin`). The fall-through to `context:read` in `client_tool_permitted` is unreachable for this tool, but it is implicit. Reclassified from P2 to P3: make the scope explicit through the registry (R01).

## Constraint

There are no builds between boundaries (`slim-ax-only`, L1), so rounds are written without a compiler. Each round therefore:
- keeps changes additive and small;
- adds snapshot tests that freeze today's lists;
- leaves `ax_recall` and preflight retrieval untouched. The provider layer is additive and only used when enabled. Wiring into answers is P10.

## Rounds

| Round | Steps | Crate(s) | Content |
|---|---|---|---|
| P02-R01 | A, B | `ax-remote-client` (new `capability` module), `ax-mcp` | Data-first registry: one `Capability` per tool (details below). The discovery tiers and remote tiers are derived from the registry. A test-only snapshot of the old literal lists must equal the derived sets. `ErrorCode` (ADR-002), with mappings to MCP error data, HTTP status and CLI exit code (0/1/2 unchanged, new codes additive). Coherence tests: every schema name has an entry and the reverse; every dispatch arm is registered. |
| P02-R02 | C, D, E | `ax-memory` (new `provider` module) | `MemoryProvider` trait and `ProviderQuery` / `ProviderResult` metadata (details below). Implementations: `lexical`, `semantic`, `structural` (wrapping the existing private rankers via `pub(crate)`), `hybrid` (wrapping `recall_scoped`), and `learned` as a stub with availability `Unimplemented`. It returns hypotheses only and is never authoritative. |
| P02-R03 | F, G | `ax-memory` provider module | Executor: per-call timeout, cancellation token, circuit breaker (local, no `ax-intelligence` dependency, because slim without intelligence must build), `Semaphore`-bounded concurrency, deterministic degradation order (hybrid → lexical; learned never required). Config `memoryProviders` in `ax.json` and `~/.ax/config.json` (ADR-007): the machine decides, the project may only restrict, `external` is denied by default, unknown keys are ignored. Project activation is keyed by the replication project id when one exists, else the canonical path (ADR-008, mapping recorded). |
| P02-R04 | H | tests | Contract tests (each provider honours the metadata), isolation (project A query never returns project B rows), fallback (an unavailable provider leaves ordinary retrieval intact), backwards compatibility (`recall_scoped` results identical with providers disabled). |
| P02-R05 | audit | — | Independent architecture, security and integration audit (L5 under OD-03). |
| boundary | — | — | Build and test, with the owner's yes (fmt, clippy with and without intelligence, the affected crate tests, slim check). Not the default-feature check (P02-I-F012). |

`Capability` fields (R01): id, version, schema ref, `discovery`, `remote_tier`, `client_scope`, `writes(args)` classifier ref, `feature`, CLI mapping, REST mapping, idempotent, errors.

`ProviderQuery` / `ProviderResult` fields (R02):
- Query: project, session, purpose, freshness, limit.
- Result: items with evidence (memory id, source, score), claims, provider id and version, model version, availability, degraded flag.

R01 and R02 touch different crates and run in parallel worktrees. R03 depends on R02, and R04 on R01–R03.

## Acceptance mapping

| P02 AC | Evidence |
|---|---|
| Independent provider activation | R03 config tests |
| No duplicate stores | Providers wrap `ax-memory` tables; no new table (R02 review) |
| Discovery matches implementation | R01 coherence tests |
| An unavailable provider does not break retrieval | R03/R04 fallback tests |
| Project scope enforced | R04 isolation tests |
| A disabled feature keeps its semantics | R01 snapshot tests, R04 compatibility test |
