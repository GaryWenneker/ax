# Database contention and preflight latency

Status: **DRAFT, not approved.** Date: 2026-12-02. Branch: `feat/headless-replication`.
Scope: slim ax (`ax mcp remote serve`, stdio MCP, in-process calls) and the shared crates it links (`ax-mcp`, `ax-policy`, `ax-db`). Old ax surfaces are out of scope (rule `slim-ax-only`).

Related: [slim-faster-smaller-no-locking.md](../slim-faster-smaller-no-locking.md) (L1–L7). This spec covers its open items L4 (for policy) and L7 (for policy refresh), and the production report below.

## 1. Problem

The remote MCP server logs, about every 30 seconds:

```text
WARN ax_mcp::server: ensure_policy_fresh failed (tool ax_status continues):
database error: (code: 5) database is locked
```

Preflight requests are slow at the same time.

## 2. Root cause (from the code)

Chain for one `ax_status` call (`crates/ax-mcp/src/server.rs`, `call_tool_and_wrap_as`; same in `invoke.rs`):

1. `ax_status` was classified as a policy tool (`is_policy_tool`, duplicated in `server.rs` and `invoke.rs`), so every status poll ran `McpEngine::ensure_policy_fresh`.
2. `ensure_policy_fresh` held the engine's `tokio::Mutex<Option<Ax>>` for the whole refresh, so other calls on that engine waited behind it.
3. It called `ax_policy::ensure_policy_ready`. With file storage (the default, and this project's), that is `import_policy_from_files(Replace)` **on every call**: walk every policy layer (project, workspace, `~/.ax/global_policy`, roots), read, parse and hash every rule and skill.
4. The import opened a **deferred** transaction (`pool.begin()`), read the stored state, and then always ran the prune `DELETE` (even when it deletes nothing). A deferred transaction that read first and then writes upgrades its lock. SQLite does not call the busy handler for that upgrade (`sqlite3BtreeBeginTrans` retries only from `TRANS_NONE`), so when any other connection held the write lock (the background watcher, a sync, replication, session or call-log writes, or a second engine's import), it failed at once with `SQLITE_BUSY` (code 5). `busy_timeout = 180 s` never applied.
5. The remote server runs one engine per session and the admin polls status, so two polls or a poll and a write overlap often: the recurring warning.

Preflight latency had the same source: steps 2–3 ran on every `ax_preflight`, `ax_rules`, `ax_skill`, `ax_guard` and `ax_policy_capture`.

`ax_status`'s own handler (`tools.rs::status`: `get_stats`, `get_last_indexed_at`, `get_pending_files`, `policy_status`) only reads.

Which database: the project database (`.ax/ax.db`, tables `policy_rules` / `policy_skills`). Not the global or usage databases.

## 3. Requirements and acceptance criteria

Each criterion is verified by the named test or measurement. "Done" means implemented **and** the test ran green on a local build.

| # | Requirement | Acceptance criterion | Verified by | State |
|---|---|---|---|---|
| A1 | Status is read-only | `ax_status` runs no policy refresh, import, prune, migration or policy file scan | `engine::tests::status_is_read_only_and_guards_wait_for_the_policy` | passed (2026-12-02) |
| A2 | One tool classification | `server.rs` and `invoke.rs` use `engine::policy_need`; no second list exists | code review: `grep is_policy_tool` finds nothing | implemented |
| A3 | Status unaffected by a writer | with another connection holding `BEGIN IMMEDIATE`, 5 status calls each answer within 2 s and log no `ensure_policy_fresh` warning | `engine::tests::status_answers_at_once_while_another_connection_writes` | passed (2026-12-02) |
| A4 | Unchanged policy needs no write | `ensure_policy_ready` on an unchanged policy succeeds within 2 s while another connection holds the write lock | `tests/freshness.rs::an_unchanged_import_does_not_wait_for_another_writer` | passed (2026-12-02) |
| A5 | Changed policy waits, never fails | a changed policy import waits for a writer that commits after 300 ms and then stores the change | `tests/freshness.rs::a_changed_import_waits_for_another_writer_instead_of_failing` | passed (2026-12-02) |
| A6 | No repeated imports | an unchanged policy is a cache hit (no file read, no write); a changed file, a changed or deleted row, or `invalidate` refreshes | `tests/freshness.rs::an_unchanged_policy_is_a_cache_hit_and_a_change_refreshes`, `a_row_changed_by_another_writer_refreshes`, `invalidate_forces_the_next_refresh` | passed (2026-12-02) |
| A7 | Single-flight refresh | 16 concurrent callers for one project run exactly one refresh | `tests/freshness.rs::concurrent_callers_coalesce_into_one_refresh` | passed (2026-12-02) |
| A8 | Policy changes visible at once | a rule file written between two `ax_rules` calls appears in the second | `engine::tests::a_policy_change_is_visible_to_the_next_rules_call`; existing `policy_tool_calls_see_rules_saved_by_another_process` | passed (2026-12-02) |
| A9 | Concurrency | 8 engines (4 polling status, 4 calling rules, 15 calls each) beside a writer looping short `BEGIN IMMEDIATE` transactions: no call fails, no warning | `engine::tests::concurrent_status_and_rules_calls_under_a_writer_loop` | passed (2026-12-02) |
| A10 | Engine lock not held during refresh | the engine mutex is held only to clone the pool; refresh runs on its own task | code review of `McpEngine::refresh_policy`; `engine_lock_wait` latency in `ax_status.performance` | implemented |
| A11 | Bounded interactive wait | `ax_preflight` / `ax_rules` / `ax_skill` wait at most `AX_POLICY_REFRESH_BUDGET_MS` (default 750 ms) for a refresh; past it they answer from the last verified policy and say so (`policyFreshness.state = "refreshing"` plus a text note). The refresh finishes in the background (no cancelled transaction). The stored rows are the last imported policy, so the first refresh in a process is bounded too: on 2026-12-02 an unbounded first refresh made a preflight wait 356 s behind the daemon's catch-up sync. Regression test `engine::tests::a_policy_refresh_behind_a_long_writer_never_stalls_the_call` | `engine::tests::a_policy_refresh_behind_a_long_writer_never_stalls_the_call` | passed 2026-12-03 |
| A12 | Guards never use outdated critical rules silently | `ax_guard` and `ax_policy_capture` wait up to `AX_POLICY_EXACT_BUDGET_MS` (default 10 s); past it the reply carries `policyFreshness.state = "refreshing"` | `status_is_read_only_and_guards_wait_for_the_policy` | passed (2026-12-02) |
| A13 | Missed changes are reconciled | a verified policy is trusted at most `AX_POLICY_RECONCILE_SECS` (default 60 s); then the refresh runs once, write-free when nothing changed | code review; test to add (P2) | implemented, test pending |
| A14 | Warnings aggregated, not hidden | a repeated warning logs the first time and then at most once a minute with the number of occurrences; every occurrence is counted in `ax_status.performance.warnings` | `perf::tests::repeated_warnings_are_counted_and_reported_once_per_window` | passed (2026-12-02) |
| A15 | Latency percentiles | `ax_status.performance.latency` reports count, p50, p95, p99 and max per tool (`tool.<name>`, from request entry), `policy_freshness`, `policy_refresh`, `policy_refresh_pending`, `engine_lock_wait` | `perf::tests::*` | passed (2026-12-02) |
| A19 | Per-stage preflight timings | each preflight returns `timings` (`totalMs`, `stages`: input, policy_match, policy_status, memories, links, policy_blocks, index_stats, pending_files, memory_blocks, turn_history, review_language, session_context, spec, budget_check, directive, source_context, assemble, policy_rows, neural, context_budget); `ax_status.performance` adds `preflight.<stage>`, `preflight.total` and `tool.<name>.engine_wait` percentiles; a preflight over 1 s logs its three slowest stages (aggregated) | `tools::tests::preflight_reports_its_stage_timings`, `perf::tests::stages_sum_repeated_laps_and_record_each_stage` | passed 2026-12-03 |
| A20 | Performance reaches the client | `performance` (ax_status) and `timings`, `policyFreshness` (ax_preflight) are kept in `structuredContent`; before this they were dropped by the structured-content filter | code review of `structured_content` in `server.rs` | implemented; reaches clients after the slim rebuild |
| A21 | Preflight memory recall skips change records | the hot FTS and vector rankers start from the injectable hot rows (one indexed subquery per tier) instead of matching the whole FTS index; same rows, same order. Measured on the 428k-memory store: FTS query 2.8 s to 0.12 s, vector candidates 0.27 s to 0.03 s; `memories` stage was 18.3 s | `change_record_noise::preflight_recall_skips_change_records_and_finds_the_decision` | passed 2026-12-03 |
| A22 | Link catalog skips change records | `link_catalog` leaves out `file_change` and `graph_diff` rows through index ranges on `kind`; 1,668 instead of 428k rows, 3.2 s to 5 ms | `change_record_noise::the_link_catalog_leaves_out_change_records` | passed 2026-12-03 |
| A23 | Turn history searches turns only | `related_turns` recalls over hot turns (`HotSet::Turns`) instead of explicit recall over every hot kind, which kept only the turns afterwards. Measured on the 428k-memory store: `turn_history` stage 27-31 s; the turn-only FTS query takes 1.1 s for the same terms | `change_record_noise::turn_history_finds_the_turn_among_change_records`, `history` tests | passed 2026-12-03 |
| A24 | Very common terms leave the hot searches | preflight's injectable search drops query terms found in more than 5% of all memories (never below 2000 memories, and never the last term); they carry almost no BM25 weight but each per-row FTS5 lookup walks their whole posting list. Measured: turn search with `changed` 1.1 s, without 0.32 s | `store::tests::very_common_terms_leave_the_hot_search` | passed 2026-12-03 |
| A25 | Indexed memory paths | schema 50 adds `memory_files (path, memory_id)`, kept in step by triggers and backfilled; `file_neighbors` (archive spreading in preflight's metamemory block) uses it. On a copy of the 428k store: backfill 1.25 s (448k rows), lookup 0.8 s to 5.5 ms with the same 3,040 memories | `memory_files::paths_follow_inserts_updates_and_deletes`, `memory_files::migration_50_backfills_memories_written_before_it` | passed 2026-12-03 |
| A26 | Turn history has its own full-text index | schema 51 adds `memories_turns_fts` (turn memories only), kept in step by triggers and backfilled; the turn search ranks with it instead of looking each turn up in `memories_fts`, and drops no common terms. On a copy of the 428k store: build 35 ms (868 turns), search 0.44 s to 1.2 ms for both measured prompts; ranking weighs terms by how rare they are among turns | `turns_fts::only_turns_enter_and_they_follow_updates_and_deletes`, `turns_fts::migration_51_backfills_turns_written_before_it`, `change_record_noise::turn_history_finds_the_turn_among_change_records` | passed 2026-12-03 |
| A27 | The budget check prices each model once | `collect_report` loads the month's usage events once when the period is the month, and prices through a per-report memo instead of comparing every event's model with all 613 catalog ids. Usage SQL measured 39 ms + 22 ms catalog load; the stage took about 220 ms | `cost_report::usage_tests::the_price_memo_answers_like_the_catalog_once_per_model` | passed 2026-12-03 |
| A28 | Change records are skipped in the index | schema 52 adds `idx_memories_tier_kind (tier, kind)`: the hot kind filter (injectable recall, its vector scan, the PMI sample) no longer reads each of the ~40k hot file-change rows to check its kind. On a copy of the 428k store: build 0.32 s; each of those queries 25 ms to 2.5-4 ms; the injectable full-text search 65 ms to 23-39 ms | `change_record_noise::the_hot_kind_filter_reads_the_tier_kind_index` | passed 2026-12-03 |
| A29 | The hot count stops at the PMI threshold | `hot_memory_count` counts up to 65 rows, enough to decide whether PMI expansion runs (more than 64 hot memories), instead of every hot row: 25 ms to 0.1 ms | existing recall tests | passed 2026-12-03 |
| A30 | The tokenizer is built when a server starts | the stdio server, the daemon and the remote server build the o200k encoder on a background thread at start; profiling showed ~130 ms of the 170 ms budget_check stage was that one-time build, paid by the first preflight of every process | `tokenizer::tests::warming_twice_leaves_one_encoder_that_counts` | passed 2026-12-03 |
| A16 | Windows config paths | `--config ~/.ax/remote-mcp.json` and `~\.ax\remote-mcp.json` resolve to the home folder on every platform; relative paths resolve from the current folder; drive letters, UNC paths, spaces and Unicode are kept; errors name the resolved path | `remote::config::tests::config_paths_resolve_home_and_relative_forms_on_every_platform`, `a_missing_configuration_names_the_resolved_path` | passed on macOS (2026-12-02); Windows run pending |
| A17 | Original reproduction gone | the remote server with the admin polling for 30 min logs no `database is locked` | local run on the rebuilt slim ax (owner's machine) | pending |
| A18 | Latency targets | status p95 < 50 ms; cached policy p95 < 25 ms; warm preflight p95 < 250 ms; cold preflight p95 < 1 s on this repository | `ax_status.performance` after the 30 min run; benchmark report | pending |

## 4. Design

### 4.1 Classification (`ax-mcp/src/engine.rs`)

`policy_need(tool) -> PolicyNeed`:
- `None`: every tool that does not match policy, including `ax_status`.
- `Fresh`: `ax_preflight`, `ax_rules`, `ax_skill`. Waits up to the budget.
- `Exact`: `ax_guard`, `ax_policy_capture`. Waits for the refresh.

`server::prepare_engine_for` is the one entry point for the stdio server, the remote server (through `handle_request`) and `invoke::call_tool`.

### 4.2 Policy freshness (`ax-policy/src/freshness.rs`)

`ensure_policy_fresh(pool, root) -> PolicyFreshness` wraps `ensure_policy_ready`:
- **Sources fingerprint**: metadata (path, size, mtime in ns, and on Unix inode and ctime) of every file and folder under every policy layer, the config files (`ax.json` of the project and workspace, `~/.ax/config.json`) and every `source_path` / `stub_path` a stored row names. No file contents are read. Global policy changes therefore refresh every project that uses them.
- **Row signature**: a hash of every stored rule and skill key, content hash, scope, paths, storage and enabled flag. Catches writes by other processes, deleted rows and a replaced database.
- **Cache hit** when both match the last verified state and it is younger than the reconciliation interval.
- **Single flight**: one async mutex per canonical project root in the process. A caller that waited re-checks and normally gets a hit.
- **Settling**: after a refresh, the fingerprint is taken again; if a source changed during the refresh it runs again (at most 3 passes). Sources that did not settle are not trusted, so the next call refreshes.
- `invalidate(root)` for an explicit change that must be visible at once.

### 4.3 Write-free import (`ax-policy/src/index.rs`)

`import_policy_from_files` first decides with reads only (`import_changes`: stored state compare, and `prune_count` with the same `WHERE` as the prune) whether anything changes. Unchanged: return, no transaction. Changed: `BEGIN IMMEDIATE` (busy handler applies; waits for other writers in any process instead of failing), re-read the stored state inside the transaction, upsert and prune, commit. This removes the deferred read-to-write upgrade that produced code 5.

The database-mode refresh path (`storage = database`) already wrote only changed rows in autocommit statements; it is now also skipped by the fingerprint.

### 4.4 Engine (`McpEngine::refresh_policy`)

The engine mutex is held only to read the pool. The refresh runs in `tokio::spawn`, so a budget timeout never cancels it mid-transaction. Timings go to `perf`.

### 4.5 Telemetry (`ax-mcp/src/perf.rs`)

In-process ring buffers (2,048 samples per operation), nearest-rank percentiles, exposed on `ax_status` as `performance` (structured content only; status text is unchanged). Repeated warnings are aggregated per key with counts.

### 4.6 Config paths (`ax-mcp/src/remote/config.rs`)

`resolve_config_path` expands `~`, `~/`, `~\`, and makes relative paths absolute. `RemoteConfig::load` and `keys::add_to_config` use it; `ax mcp remote serve` stores the resolved path for its restart file.

## 5. Deliberately not done in this change (with reasons)

| Item from the request | Decision | Why |
|---|---|---|
| File-system notifications (`notify`) for policy | not now | The metadata fingerprint detects every change on the next call at a cost of one `stat` per policy file (about 100 here), with no watcher thread per project and no missed-event problem. The reconciliation interval covers edits that keep size and mtime. A watcher can replace the stat walk later if the fingerprint shows up in `policy_freshness` p95. |
| `ArcSwap` snapshot of parsed rules | not now | Rule reads come from SQLite in WAL mode and never wait for writers; `ax_policy::matcher` already caches parsed rows per generation. The contention was the write path, now gone. Measure first (A18). |
| Routing all writes through one owning process | not now | `BEGIN IMMEDIATE` plus write-only-on-change gives correct cross-process coordination per physical database without a new daemon dependency, and keeps the standalone CLI working. |
| 60-minute soak, 10k/50k/100k-file fixtures, 25 clients, Windows and Linux runs | next step (P4) | Needs builds and machines; the owner approves every local build (rule `slim-ax-only`). |
| Other deferred read-then-write transactions (`ax-usage/spec_hierarchy.rs`, `ax-global-db/access.rs`, `policy.rs`, `remote/oauth.rs`) | next step (P2) | Same bug class as 4.3 but different databases; not on the status or preflight path. |

## 6. Plan

| Step | Content | Verifiable by | State |
|---|---|---|---|
| P1 | Root cause, classification, freshness cache, write-free import, engine lock, budget, telemetry, warning aggregation, config paths; unit and concurrency tests A1–A16 | `cargo test -p ax-policy freshness`, `cargo test -p ax-mcp engine:: perf:: remote::config` | done: `ax-policy --test freshness` 6/6, `ax-mcp --lib` all new tests pass (2026-12-02). Freshness tests live in `crates/ax-policy/tests/freshness.rs` because the crate's unit-test target does not compile on HEAD (`seed.rs` embeds `.agents/rules/author-skill-rule.mdc`, deleted in `9969e024`) |
| P2 | Fix the pre-existing failures found while testing: the `seed.rs` include above, and 4 `ax-mcp` budget tests that expect an `ax_budget` `reset` action the handler does not have; tests for A11 (budget) and A13 (reconciliation); `BEGIN IMMEDIATE` for the other read-then-write transactions listed in 5 | new tests | open |
| P3 | Per-stage preflight timings; usage recording off the request path where it is not already | `ax_status.performance` shows each stage | timings implemented (A19, A20); usage recording not reviewed yet |
| P4 | Reproduction before/after on the slim build: remote server plus admin polling for 30 min, 1/5/10/25 clients; benchmark report with p50/p95/p99/max, lock warnings per hour, write count, CPU, RSS, cache hit ratio, and a data-integrity check (memories, policies, sessions, specs, plans, turns counted before and after) | `docs/specs/db-contention-and-preflight-latency/BENCHMARK.md` | open |
| P5 | Windows run of A16 and the concurrency tests | CI or a Windows machine | open |

## 7. Open decisions for the owner

1. Budget default for interactive policy refresh: 750 ms (proposed).
2. Reconciliation interval default: 60 s (proposed).
3. Whether `ax_status.performance` should also appear in the status text (proposed: structured only, to keep the text short).
