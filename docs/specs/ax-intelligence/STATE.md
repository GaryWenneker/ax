# AX Intelligence: where the work stands

Updated 2026-11-29, the latest commit on `feat/ax-intelligence` (worktree `/Users/gary/io/ax-wt/intelligence`). Nothing is pushed. A new session reads this file, then SPEC.md and the plan it continues.

## Standing instructions from the owner

- Build everything through to the end; no approval stops for plans, spec decisions or local builds of this work; one test by the owner at the end (SPEC.md R5).
- Skip ax tooling: no `ax_*` tool and no `ax` command; spec and plans are files (D1).
- Work only in the worktree; the main tree at `/Users/gary/io/ax` has other uncommitted work and gets only a synced copy of `docs/specs/ax-intelligence/`.
- Leave the deleted `.agents/skills/old-coder*` folders of the main tree alone.
- Old ax (`crates/ax-web`, `crates/ax-desktop-client`, `web`/`desktop`-gated code) is never written.

## Built and tested (crate `crates/ax-intelligence`, 183 tests, clippy clean)

| Module | Plan | What it does |
|---|---|---|
| `contract`, `error` | 02 | Versioned contracts, stable error codes |
| `config` | 02 | `"intelligence"` key, levels, project may only restrict |
| `provider::mock`, `runtime` | 02 | Deterministic mock, deadline and cancel |
| `storage`, `cache` | 08 | Schema versions with down scripts, result cache |
| `credentials` | 04 | References, secret store, masked secret |
| `budget` | 07 | Estimate, atomic reservation, reconcile, recovery, export, simulation |
| `privacy`, `endpoint`, `policy` | 05 | Classification, secrets, PII, fencing, SSRF checks, gate, response validation |
| `router` | 06 | Selection per profile, breaker, backoff |
| `engine` | 05, 06, 07 | One request end to end with audit |
| `provider::http`, `dialect`, `remote` | 03 | Transport and six provider dialects |
| `dispatch` | 22 | Action table for CLI, MCP and REST |
| `config` (`models`, lists, limits), `assemble` | 03, 05 | Model records and prices from configuration; providers, policy and rules built from it |
| `capability::context` | 09 | Deterministic plan, model selection among optional blocks, cache-only path for preflight |
| `proposals` | 11, 12, 18 | Suggestions wait as proposals; deciding needs the named permission; nothing is born approved |
| `capability::memory` | 11 | Duplicates, near-duplicates, contradictions, obsolete memories, importance; proposals only |
| `capability::specs` | 12 | Checkboxes with evidence, stale plans, drift, ambiguity, requirement to plan to test trace |
| `capability::replay` | 13 | Replay package, exact verification, cited summaries, comparison, rendering |
| `jobs` | 17 | Cron (fixed UTC offset, no DST), schedules, missed-run policies, events, lease with fencing |
| `evaluation` | 20 | Datasets with hash and split, metrics, paired bootstrap comparison, stored results |

Run: `CARGO_TARGET_DIR=target-intelligence cargo test -p ax-intelligence --offline`, then delete `target-intelligence`.
Mutants: `python3 docs/specs/ax-intelligence/mutants.py` (87 mutants for plans 02, 04, 07, 08, all killed at commit `3d70fb0b`; mutants for 03, 05, 06, engine and dispatch are still to be written and run with the final gauntlet).

## Next, in order

1. Done: `models` in configuration and `assemble`. Still open from it: prices from the `ax-usage` catalog (today only prices the user states are used).
2. Plan 09 leftovers: the preflight hook in `crates/ax-mcp/src/tools.rs` (with plan 22), a context dataset under `crates/ax-intelligence/fixtures/eval/` and the measured token reduction. Plan 10 neural: reranker behind `ax_neural::recovery::select_context`, benchmark arms. Dispatch actions `context_analyse`, `evaluate`.
3. Done in-crate: 11, 12, 13, 17. Open from them: the optional model passes (memory contradiction check, spec ambiguity check, replay summary) that go through the engine; built-in jobs (cache cleanup, memory quality, spec drift, cost report) and the runner loop in `ax mcp remote serve`; datasets with labels for memory, specs and replay.
4. Plan 16 code findings (the caller hands in graph facts from `ax-graph`/`ax-core`/`ax-tia`; the crate does not depend on them), plan 15 predictive, plan 14 agent matching over installer targets.
5. Plans 18 (feedback, versioned strategies, approval, rollback), 19 (shared collections), 23 (offline quota on a replica; `jobs::may_run` exists).
5a. Dispatch actions for every capability: `context_analyse`, `memory_analyse`, `spec_validate`, `plan_validate`, `replay_validate`, `evaluate`, `benchmark`, `proposal_*`, `job_*`, `schedule_*`. The surfaces read the data (memories, specs, sessions) with the existing ax crates and hand it to the crate.
6. Plan 22 wiring: cargo feature `intelligence` in `ax-cli` and `ax-mcp`, `ax intelligence` command group, `ax_intelligence` tool, REST routes with OpenAPI, tool classes in `remote/server.rs`. Scenarios A1, A3, K1 to K3.
7. Plan 21 admin section.
8. Plan 24 gauntlet (`gauntlet.sh`, canary scan, full mutants, existing suites, latency against the plan 01 baseline, which still has to be measured), plan 25 docs and the final report.
9. Rebuild the headless ax and ax-admin for the owner's test.

## Open points for the owner to read (none blocks the work)

- Credential files must not be group or world readable, which refuses default Docker and Kubernetes secret mounts (SPEC.md, "Open question").
- A credential is set only with the CLI on the machine that stores it; the MCP tool, REST and the admin can list and remove, not set (dispatch `credential_set`).
- `ax-reasoning` offload still sends text without secret redaction (audit S1); not changed by this work.
- No real provider has been called. Adapters are checked against documented shapes only.
