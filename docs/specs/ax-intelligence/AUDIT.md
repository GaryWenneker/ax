# AX Intelligence, Phase 01: architecture audit

Date: 2026-11-29. Source state: commit `5116d8f1` on `feat/headless-replication`, with 92 files changed in the working tree. Read-only: no build and no test ran for this audit, and no ax tool was called (the project `CLAUDE.md` says to skip ax tooling). Every number under "Baseline" is quoted from a file already in the repository and was **not re-run**.

This audit is the input to [SPEC.md](SPEC.md). It lists what exists, what is reused, what is missing, and the risks the design must answer.

## 1. Crates and dependency map

38 workspace members, about 280,000 lines of Rust under `crates/*/src`.

| Group | Crates | In slim ax |
|---|---|---|
| Foundation | `ax-types`, `ax-utils`, `ax-db`, `ax-global-db` | yes |
| Index and graph | `ax-extraction`, `ax-resolution`, `ax-graph`, `ax-sync`, `ax-lsp`, `ax-plugins`, `ax-git`, `ax-tia` | yes |
| Context and retrieval | `ax-context`, `ax-core`, `ax-neural`, `ax-memory`, `ax-reasoning` | yes |
| Policy | `ax-policy`, `ax-skill-catalog`, `ax-docs-catalog` | yes |
| Usage, cost, sessions, specs | `ax-usage`, `ax-pi`, `ax-telemetry` | yes |
| Interfaces | `ax-cli`, `ax-mcp`, `ax-remote-client`, `ax-remote`, `ax-agent`, `ax-installer` | yes |
| Replication | `ax-replication-setup` (feature `replication`) | yes |
| Headless admin | `ax-admin` (own binary; runtime deps `ax-remote-client`, `ax-utils`) | yes |
| Other | `ax-share`, `ax-ship`, `ax-quality` | linked, not relevant here |
| Old ax | `ax-web`, `ax-desktop-client` | **no, not written** |

Main edges: `ax-core` depends on types, utils, db, extraction, resolution, graph, context, sync, policy, memory, global-db. `ax-mcp` depends on nearly every slim crate. `ax-cli` features: `default = [web, desktop, self-update]`, `web = [dep:ax-web, replication]`, `replication`, `minimal-grammars`, `mimalloc` (`crates/ax-cli/Cargo.toml` lines 10 to 27). Slim is `--no-default-features --features "minimal-grammars mimalloc replication"`.

## 2. Storage

| Store | Engine and location | Migrations | Rollback |
|---|---|---|---|
| Project database | sqlx 0.9 SQLite, WAL, `<project>/.ax/ax.db`, 3 connections (`crates/ax-db/src/lib.rs` 29 to 63, 174 to 185) | Numbered list v2 to v47 in `crates/ax-db/src/migrations.rs`; `CURRENT_SCHEMA_VERSION = 47` | None. A failed migration's transaction is undone; there is no down script |
| Global database | `~/.ax/global.db` (`crates/ax-global-db/src/lib.rs` 22 to 56) | One idempotent schema file plus `add_column_if_missing` | None |
| Usage database | `~/.ax/usage.db` (`crates/ax-usage/src/store.rs` 285, 352) | One schema constant plus an additive column list | None |
| Spec and plan tables | In `ax.db`, created by `ensure_spec_schema` / `ensure_hierarchy_schema` (`crates/ax-usage/src/spec_registry.rs` 76, `spec_hierarchy.rs` 263) | Self-contained, outside the numbered list | None |

Conventions: `CREATE TABLE IF NOT EXISTS`, additive `ALTER`, timestamps as integer Unix milliseconds, JSON in `TEXT`, sha256 hex hashes, writes through `ax_db::with_busy_retry`, dynamic SQL wrapped in `sqlx::AssertSqlSafe`.

Project identity is not uniform: `global.db` uses `projects.id` (integer); `usage.db` uses the canonical root path. There is no tenant id.

## 3. Memory

`crates/ax-memory`, tables in `ax.db`. Tiers t1 episodic, t2 semantic, t3 archive (`brain.rs` 15 to 17). Status `active`, `foreign`, `candidate`, `rejected`; `confirm_memory` (`brain.rs` 1062) is the only path from candidate to active. Provenance and trust in `provenance.rs`. Confidence decays with a 90 day half-life (`store.rs` 249). `find_similar` (`store.rs` 1760) flags near-duplicates and merges nothing. Link kinds include `supersedes`, `derived_from`, `corroborates` (`store.rs` 258).

Gap: `update()` (`store.rs` 1667) overwrites in place. There is no memory revision table.

## 4. Retrieval, neural, context delivery

- **Production ranking is deterministic.** `ax_neural::rank::plan` (`crates/ax-neural/src/rank.rs` 31) scores token overlap and drops exact duplicates. `SEMANTIC_WEIGHT = 0.0` and `PRODUCTION_DEFAULTS_UNCHANGED = true` (`lib.rs` 73, 76). Memory fusion weights are fixed (`crates/ax-memory/src/fusion.rs` 6 to 10).
- **Optional runtimes exist and are off:** `neural-ort` (ONNX MiniLM), `neural-lab` experiments. `docs/specs/ax-neural/PRODUCTION-DECISION.md` says "Do not activate" for ONNX, prediction and learning; learning made fixture MRR worse.
- **A mandatory-preserving reranker guard exists and is not wired:** `ax_neural::recovery::select_context` (`recovery.rs` 61).
- **Preflight** (`crates/ax-mcp/src/tools.rs` 982): policy match, memory recall, required block (`HardRequired`, lines 1484 to 1488), high-value blocks, optional blocks, opt-in source retrieval (`ax-context/src/retrieval.rs` 67), `neural_tool::predicted_block` and `maybe_reorder` (1576 to 1582), then the budget (`context_budget.rs` 130 to 230). `HardRequired` blocks are always rendered.
- **Intent detection** is regex and keyword only (`ax-policy/src/capture.rs` 70, `ax-memory/src/history.rs` 204, `ax-context` `task_analyzer`).
- **Code analysis:** dead code (`ax-graph/src/queries.rs` 66), cycles and shortest path (`petgraph_analysis.rs`), communities and god nodes (`analysis.rs`), test impact (`ax-tia/src/reachability.rs`). `ax-quality` is a SonarQube client only.

## 5. External model calls today

`crates/ax-reasoning` ("offload") is the only caller of a language model: one OpenAI-compatible `/chat/completions` request, key from an environment variable, opt-in by URL (`config.rs` 171, 407; `reasoner.rs` 201). Callers: MCP `explore`, CLI `explore`, `ax-agent` chat.

No embeddings endpoint is called anywhere.

## 6. Sessions, turns, replay

`ax-usage`: `mcp_working_context` (`working_context.rs`, with fork and handoff), `ax_durable_*` transcripts and resumable tasks (`durable.rs`), turn lifecycle files under `.ax/cli-turns/`, `continuity.rs` and `replay_validation.rs` (an evaluation harness), `context_authority.rs` (`context_manifests`, `replay_runs`, `selection_receipts`). `ax-db` `hook_turns.rs` and `ax-pi` write `agent_sessions`, `agent_turns`, `agent_tool_calls`, `agent_model_calls`.

## 7. Specs and plans

Authority is `ax.db`: `specs`, `spec_revisions` (version, status, body, sha256, session, turn, based-on), `plans`, `plan_revisions` (pinned to a spec version and hash), `approval_events`, `spec_session_links`, `capture_keys` (`crates/ax-usage/src/spec_hierarchy.rs` 11 to 131). Status flow: draft, in review, change requested, approved, rejected, superseded. Approval is a person. The Markdown under `docs/specs/<topic>/` is the readable copy of the approved body. `hierarchy_v2` is off by default.

Gap: acceptance criteria and checkboxes are prose. Nothing parses them.

## 8. Cost, pricing, budget

`ax-usage`: `calculate`, `CostUsage`, `Cost`, `CostConfidence {Actual, Estimated, Unknown}` (`cost.rs`); `ModelPricing`, `price_for_cost`, `price_as_of`, daily catalog sync, user override `pricing.toml` (`pricing.rs`, `pricing_sync.rs`); `BudgetSettings` with `Currency {Usd, Eur}` and an explicit `usdPerEur`, `BudgetDecision {Allow, Warn, Deny}`, `simulate` (`budget.rs`).

Gaps: the budget is monthly, per project or global, and is used for reporting only. Nothing denies a call before it is made. There is no reservation and no ledger of calls ax itself makes.

## 9. Interfaces

- **CLI:** clap derive, one `Commands` enum and one dispatch `match` (`crates/ax-cli/src/main.rs` 64, 2350). `--json` per command prints the MCP JSON. Errors are `Err(String)`, exit code 1. No shell completion exists (`clap_complete` is not a dependency). Feature-gated commands follow the `replication` pattern (lines 15 to 33, 768, 881, 3212).
- **MCP:** `call_tool` matches by name; `ax_neural_*` is dispatched by prefix to `ax_neural::dispatch::handle` (`crates/ax-mcp/src/tools.rs` 404). `CORE_TOOLS` keeps the default listing small (`tool_filter.rs`); `tests/catalog_payload_size.rs` caps `tools/list` at 24,000 characters.
- **Remote server:** axum, MCP over HTTP at `POST /projects/{project}/mcp`, bearer JWT or hashed API key, scopes `ax:context`, `ax:write`, `ax:admin`, admin tool lists, per-principal concurrency limits (`crates/ax-mcp/src/remote/server.rs` 24 to 36, 78 to 104, 284 to 296). **There is no REST API and no OpenAPI document.**
- **Headless admin:** loopback server with a generic proxy `POST /api/remote/tools/{name}` (`crates/ax-admin/src/server.rs` 1154 to 1193). Web UI is React 18 and Vite; navigation is data in `web-ui/src/pages.ts`; a page shows only when the server lists one of its tools. Unit tests are `node --test` over `*Model.ts` files; end to end is Playwright against real binaries.
- **Configuration:** JSON, camelCase, `<root>/ax.json` merged with `~/.ax/config.json`; each feature reads its own top-level key leniently (`ax-neural/src/config.rs` 75 to 100). Remote-editable keys are a whitelist in `ax-mcp/src/settings_tool.rs` 17 to 34.

## 10. Agents and scheduling

- **Custom agent definitions do not exist.** `PolicyItemKind` is `Rule` or `Skill` (`ax-policy/src/types.rs` 128). `docs/specs/agent-orchestration/SPEC-1B.md` proposes agents as a third policy kind with table `policy_agents` at schema version 48; it awaits approval. Nothing of it is built.
- **Vendor identity** exists: 13 install targets (`ax-installer/src/targets.rs` 15) and a CLI catalog with headless modes (`cli_catalog.rs` 89 to 311).
- **There is no scheduler, cron, job table or task queue.** Background work is the file watcher, the MCP daemon loops, the remote server heartbeat, and the replica pull loop. The lease-with-fencing design in `agent-orchestration/SPEC.md` (D6) is unbuilt.

## 11. Replication

Protocol 3, Primary and Replica roles, table whitelists in `ax-db/src/replication.rs` 16 to 30 and `ax-usage/src/replication.rs` 14 to 31. Not replicated: secrets, settings, memory cues, neural tables, any table not on the whitelists. `headless-replication/SPEC.md` line 182 says the whitelist must not change. No leader election. Locks: `fs2` on `.ax/command-center-node.lock`, `.ax/ax.lock`.

## 12. Security assessment

| # | Finding | Where | Consequence for the design |
|---|---|---|---|
| S1 | Offload sends retrieved source to the endpoint with no secret redaction and no ignore filter; it strips only ax's own directives | `ax-reasoning/src/reasoner.rs` 28, about 230 | Every outbound request in AX Intelligence passes redaction and path filtering. Offload itself is reported, not changed here |
| S2 | Three private copies of secret redaction | `ax-memory/src/turns.rs` 984 (public), `ax-usage/src/redact.rs`, `ax-mcp/src/verbose.rs` 234 | Reuse the public one; add detectors in the new crate; do not add a fourth copy of the same patterns |
| S3 | SSRF protection exists twice, both private and blocking | `ax-skill-catalog/src/remote.rs` 430 to 620, `ax-mcp/src/remote/probe.rs` 11 | The gateway needs its own async endpoint check with pinned DNS and an explicit opt-in for loopback |
| S4 | The offload client keeps reqwest's default redirect policy | `ax-reasoning/src/reasoner.rs` 201 | Gateway client: redirects off |
| S5 | Vendor CLIs receive the whole environment | `ax-installer/src/cli_catalog.rs` 410 | Out of scope; provider keys set as environment variables are exposed to those children. Documented in the BYOK guide |
| S6 | Telemetry is on by default | `ax-telemetry/src/lib.rs` 206 | No intelligence field is ever added to telemetry |
| S7 | Headless containers often have no keychain | `slim/` | Fail closed; environment and mounted-file references only; no plaintext store written by ax |
| S8 | No data classification, no PII detector, no `.axignore` | `ax-policy`, `ax-extraction/src/index_rules.rs` | New code |
| S9 | Remote write scope must not configure providers | `ax-mcp/src/remote/auth.rs` 25 | Mutating intelligence actions need `ax:admin` and an audit row |

Reusable security pieces: `SecretStore` trait with keyring and memory stores, no plaintext fallback (`ax-admin/src/secrets.rs`); hashed API keys with constant-time compare (`ax-mcp/src/remote/keys.rs` 77); `security_audit_log` through `ax_global_db::access::audit` (`access.rs` 1264); guard directives and `is_sensitive_path` (`ax-policy/src/guard.rs` 292, 489).

## 13. Reuse inventory

| Need | Reused | New |
|---|---|---|
| Pool, retry, SQL conventions | `ax-db` | Own versioned schema with down scripts |
| Cost math, prices, currency | `ax-usage` `cost.rs`, `pricing.rs`, `budget.rs` types | Pre-call estimate, atomic reservation, hard stop, per-scope budgets |
| Token counting | `ax_usage::count_tokens` | |
| Secrets | Pattern of `ax-admin/src/secrets.rs`, `keyring` 3 | Credential references, resolver, masking |
| Redaction | `ax_memory::redact_secrets` | Classification, PII, path exclusion, injection screen |
| Audit | `security_audit_log`, `log_domain_event` | Per-request audit table |
| Proposals and approval | Spec and plan revisions, memory candidates and `confirm_memory` | Generic proposal table for everything else |
| Ranking guard | `ax_neural::recovery::select_context`, `rank::plan` | External and local-model reranker behind it |
| Evaluation | `ax_memory::bench`, `ax_neural::metrics`, frozen fixtures, the A/B/C arm pattern | Dataset registry, holdout split, significance |
| Code findings | `ax-graph`, `ax-core`, `ax-tia` | Finding contract, optional model explanation |
| Vendor identity | `ax-installer` targets and CLI catalog | Capability matrix (waits for SPEC-1B) |
| Config | `ax.json` key pattern, `settings_tool` whitelist | `"intelligence"` key |
| Scheduler | none | Minimal job runner with a SQLite lease |
| Provider gateway | `ax-reasoning` proves the OpenAI-compatible shape | Trait, adapters, router, cache |

## 14. Baseline (recorded, not re-run)

| Measure | Value | Source |
|---|---|---|
| Memory recall, coding fixture, 19 questions | recall@5 0.526, nDCG@10 0.632, 5 abstained; BM25 recall@5 0.526 | `docs/specs/bench-out/coding-baseline.json` (commit 85fa176, dirty tree) |
| LoCoMo, 1,982 questions | recall@5 0.5226, BM25 0.4407 | same file |
| LongMemEval-S | recall@5 0.9416, BM25 0.9081 | `docs/specs/memory-bench-EVIDENCE.md` 87 to 88 |
| Neural arms, held-out MRR | no neural ranking 0.625, original ranking 0.667, neural 0.591 | `docs/specs/ax-neural/abc-results.json` |
| `ax neural rank`, 30 tasks | P@3 0.544, R@5 0.810, MRR 0.882, nDCG@10 0.875 | `docs/specs/ax-neural/RETRIEVAL-QUALITY-REPORT.md` |
| Code retrieval, 62 gold tasks and 8 negative queries | MRR 0.448, nDCG 0.475, R@3 0.468, 6 abstained | `docs/specs/ax-neural/CODE-AWARE-RETRIEVAL-RESULTS.json` |
| Promotion bar used so far | MRR gain at least 0.02, R@3 loss at most 0.01, abstention not worse | same file |
| Context efficiency | token savings not computed (the agent wrote zero token counters); 141 s against 317 s | `benchmarks/context-efficiency/BENCHMARK_RESULTS.md` |

A fresh baseline needs a local build and therefore the owner's yes (rule `slim-ax-only`). Commands: `scripts/memory-bench.sh`; `cargo test -p ax-neural -- --ignored` with `AX_BENCH_OUT_DIR`. No preflight latency baseline is recorded anywhere; one is added in plan 01.

Limits of the baseline: fixtures are small (4 to 19 locked questions in places), so differences between arms are weak evidence; every earlier neural upgrade failed its promotion bar.

## 15. Architectural decision records

| ADR | Decision | Reason |
|---|---|---|
| A1 | New crate `crates/ax-intelligence`, behind a cargo feature `intelligence` of `ax-cli` and `ax-mcp`, on in the slim build, absent from `web` and `desktop` | Slim only; the old ax build is not touched; a build without the feature proves ax works without it |
| A2 | The crate does not depend on `ax-reasoning`, and `ax-neural` does not depend on the crate | `ax-neural/ARCHITECTURE.md` keeps neural free of the offload; dependency points one way: intelligence uses neural |
| A3 | Own schema with its own version table and a down script per version | The numbered `ax-db` list has no rollback, and version 48 is claimed by SPEC-1B |
| A4 | Configuration is an `"intelligence"` key in `ax.json` and `~/.ax/config.json` | The spec's TOML block would be a second configuration system |
| A5 | One MCP tool `ax_intelligence` with an `action` argument, outside `CORE_TOOLS` | Tool count and the 24,000 character listing cap |
| A6 | No model sees a database, a file path it can open, a shell or a tool. A request is text plus a JSON schema; a response is data that is validated and never executed | Phase 05 |
| A7 | Every change a model suggests is a proposal that a person approves through the existing mechanism for that object (spec revision, plan revision, memory candidate) | Reuse; no second approval system for objects that have one |
| A8 | Intelligence tables are not replicated in the first delivery; a Replica makes no external call unless it holds an explicit offline quota | The whitelist must not change; no shared budget coordination exists |
| A9 | No streaming in the first delivery | Every capability returns one structured document; avoids a new reqwest feature |
| A10 | Defaults do not change. A candidate strategy becomes a default only through a measured promotion decision | `PRODUCTION-DECISION.md` practice |

## 16. Migration strategy

1. First open with the feature on creates the intelligence schema at version 1 inside one transaction; a failure leaves no table.
2. Each later version has an up script and a down script; `ax intelligence schema rollback --to <n>` runs down scripts in order after writing a backup copy of the affected tables as JSON lines.
3. No existing table is altered. Removing the feature leaves the tables unread.
4. Rollback rehearsal is a named test per version: migrate up, write rows, migrate down, check that every pre-existing table reads the same.
