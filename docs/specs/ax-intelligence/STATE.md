# AX Intelligence: where the work stands

Updated 2026-11-29, the latest commit on `feat/ax-intelligence` (worktree `/Users/gary/io/ax-wt/intelligence`). Nothing is pushed. A new session reads this file, then SPEC.md and the plan it continues.

## Standing instructions from the owner

- Build everything through to the end; no approval stops for plans, spec decisions or local builds of this work; one test by the owner at the end (SPEC.md R5).
- Skip ax tooling: no `ax_*` tool and no `ax` command; spec and plans are files (D1).
- Work only in the worktree; the main tree at `/Users/gary/io/ax` has other uncommitted work and gets only a synced copy of `docs/specs/ax-intelligence/`.
- Leave the deleted `.agents/skills/old-coder*` folders of the main tree alone.
- Old ax (`crates/ax-web`, `crates/ax-desktop-client`, `web`/`desktop`-gated code) is never written.

## Where it stands now

The final gauntlet passed at `ac089b8d`: 296 tests, 123 of 123 mutants, canary scan clean. See [EVIDENCE.md](EVIDENCE.md) for the numbers and for what is not done, and [BASELINE.md](BASELINE.md) for the measurements. The branch is rebased onto the owner's committed work (`9969e024`). Left: the release build of headless ax and ax-admin for the owner's test, and the items under "Not done" in EVIDENCE.md.

## Built and tested (crate `crates/ax-intelligence`, 200 tests, clippy clean)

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
| `capability::code`, `predictive`, `agents` | 16, 15, 14 | Findings from graph facts the caller hands in; predictions with a hit and miss tracker; a capability matrix that states only what has a source |
| `learning` | 18 | Versioned strategies; activation needs a holdout result, a `better` verdict and an approved proposal; rollback; feedback counts |
| `shared` | 19 | Shared collections with owner, members and provenance (user schema version 2) |
| `engine` replica rule | 23 | A Replica spends only from `budget.offlineQuota`; otherwise `budget_coordination_unavailable` and the local answer |
| `evaluation` | 20 | Datasets with hash and split, metrics, paired bootstrap comparison, stored results |

Run: `CARGO_TARGET_DIR=target-intelligence cargo test -p ax-intelligence --offline`, then delete `target-intelligence`.
Headless CLI: `cargo test --offline -p ax-cli --no-default-features --features "minimal-grammars mimalloc intelligence" --test intelligence_cli`, and the same without `intelligence` (the command must be absent).
`cargo fmt` is run only with `-p ax-intelligence`: the other crates are not rustfmt-clean at this commit and a crate-wide format would touch unrelated lines.
Mutants: `python3 docs/specs/ax-intelligence/mutants.py` (87 mutants for plans 02, 04, 07, 08, all killed at commit `3d70fb0b`; mutants for 03, 05, 06, engine and dispatch are still to be written and run with the final gauntlet).

## Next, in order

1. Done: `models` in configuration and `assemble`. Still open from it: prices from the `ax-usage` catalog (today only prices the user states are used).
2. Plan 09 leftovers: the preflight hook in `crates/ax-mcp/src/tools.rs` (with plan 22), a context dataset under `crates/ax-intelligence/fixtures/eval/` and the measured token reduction. Plan 10 neural: reranker behind `ax_neural::recovery::select_context`, benchmark arms. Dispatch actions `context_analyse`, `evaluate`.
3. Done in-crate: 11, 12, 13, 17. Open from them: the optional model passes (memory contradiction check, spec ambiguity check, replay summary) that go through the engine; built-in jobs (cache cleanup, memory quality, spec drift, cost report) and the runner loop in `ax mcp remote serve`; datasets with labels for memory, specs and replay.
4. Done in-crate: 14 (reduced), 15, 16, 18, 19, 23. Open from them: prefetch into the cache from predictions (needs the preflight hook), mixed-version and reconnection behaviour on real nodes (plan 23 acceptance), datasets with labels.
5a. Done: `actions.rs` holds the capability actions (context, memory, spec, plan, replay, code, predict, agent match, evaluate, benchmark, proposals, jobs, schedules, strategies, signals, feedback, shared). Not yet an action: the model-assisted passes through the engine (`context::plan_assisted` exists and is tested; dispatch runs the deterministic part only).
6. Plan 22: done for CLI and MCP (feature `intelligence` in `ax-cli` and `ax-mcp`, command, tool, docs, tests through the real headless binary). Open: REST routes with an OpenAPI file in `crates/ax-mcp/src/remote/`; the preflight hook for the context capability (A3 holds today because preflight is untouched); `provider test` and `model list` actions that call a provider; the job runner loop in `ax mcp remote serve`; `slim/build.sh`, Dockerfiles and workflows (R13).
7. Plan 21: the section is written (model with 12 tests, one page component, 17 registry entries, styles), type-checks, and the 269 admin unit tests pass. Open: it has never been rendered in a browser; Playwright story; contrast check. The admin unit tests and `tsc` were run with a temporary link to the main tree's `node_modules` (removed again); nothing was downloaded.
8. Plan 24 gauntlet (`gauntlet.sh`, canary scan, full mutants, existing suites, latency against the plan 01 baseline, which still has to be measured), plan 25 docs and the final report.
9. Rebuild the headless ax and ax-admin for the owner's test.

## Measured so far

| What | Result | How |
|---|---|---|
| Context plan, built-in dataset, development part (6 scenarios) | 41.0 percent fewer tokens than delivering every block; completeness 1.0; every mandatory block kept; ranking verdict "no measured difference" | `evaluate` action; `tests/actions.rs` prints it |
| Same, holdout part (6 scenarios) | 37.4 percent fewer tokens; completeness 1.0; every mandatory block kept; "no measured difference" | `benchmark` action |
| Replay, 200 generated sessions at three budgets | every identifier, version, hash, mandatory text and must-keep entry preserved exactly | `tests/replay.rs` `j3_...` |
| Budget, 50 concurrent requests with room for 10, 100 rounds | exactly 10 reserved each round | `AX_INTELLIGENCE_STRESS_ROUNDS=100` |

The context dataset was written by the same agent as the capability, in the same session. It shows that the measurement runs; it is not independent evidence. No measurement with a real model exists.

## One point that does block the last step

This branch was cut from commit `5116d8f1`. The owner's uncommitted work in the main tree (replication in the headless build, newer admin pages) is not in it. A headless ax or ax-admin built from this branch would lack that work, so installing it over `~/.local/bin/ax` would be a step back. Before the rebuild for the owner's test, the two lines of work have to meet: either the main-tree work is committed and this branch is rebased onto it, or the owner says to build from this branch as it is. The files both sides edit are `crates/ax-cli/Cargo.toml`, `crates/ax-cli/src/main.rs`, `crates/ax-mcp/Cargo.toml`, `crates/ax-mcp/src/tools.rs`, `crates/ax-mcp/src/remote/server.rs`, `crates/ax-admin/web-ui/package.json`, `README.md`, and site pages; the edits here are small and additive.

## Open points for the owner to read (none blocks the work)

- Credential files must not be group or world readable, which refuses default Docker and Kubernetes secret mounts (SPEC.md, "Open question").
- A credential is set only with the CLI on the machine that stores it; the MCP tool, REST and the admin can list and remove, not set (dispatch `credential_set`).
- `ax-reasoning` offload still sends text without secret redaction (audit S1); not changed by this work.
- No real provider has been called. Adapters are checked against documented shapes only.
