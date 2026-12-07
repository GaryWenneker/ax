# 12-D: the previous binary on an upgraded store (R20, Q12-10 (a))

Date: 2026-12-07. Platform: Linux x86_64. The owner said yes to this build on 2026-12-07.

Verdict for AOO-11-11 "the previous binary still opens the database": **met**. The slim
debug binary of `7938f5bc` opens a project store and an ax home that the current code
upgraded to schema step 17. It reads them, lists the global agents and writes to them.
Every command exited 0. Four observations follow below. None is a failure to open, but
observation 1 needs a decision.

## Setup

| Item | Value |
|---|---|
| Previous binary | `7938f5bc`, built in a separate git worktree with `CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 AX_SKIP_WEB_BUILD=1 cargo build --locked -p ax-cli --no-default-features --features "minimal-grammars mimalloc replication"` in its own target directory (4 min 36 s, 2.0 GB). The feature set is the one in `slim/build.sh` at that commit. No default, web or desktop features. |
| `ax version` | `ax 2026.3.0 (headless)` |
| Upgraded store | Written by `crates/ax-mcp/tests/upgrade_2026_3_0.rs` at `0ffe2505`, run in a second scratch worktree. That copy only, and not the repository file, got a scratch-only `AX_UPGRADE_KEEP_DIR` block. After the test passes, the block closes the pools and copies the project root and the ax home. The test passed (1 passed). The uncommitted main-tree changes at the time do not touch the schema (`schema.rs` unchanged). |
| Store contents | Project `.ax/ax.db` and the global `~/.ax/global.db` are both at schema step 17. The project store holds 3 ledger rows. The global store holds the agents `g-helper` and `g-writer`. `config.json` has `orchestration.enabled: true` and `budget.orchestrationLimits`. The `.agents/agents/*.md` files come from the migration. |
| Environment | `AX_HOME_DIR` and `HOME` point to the scratch home. The working directory is the scratch project. `PATH` starts with a stand-in `claude` script that prints `{"type":"result","result":"stand-in done","total_cost_usd":0}`. No paid runtime was used. |

## Commands (previous binary, working directory = upgraded project)

| # | Command | Exit | Result |
|---|---|---|---|
| 1 | `ax version` | 0 | `ax 2026.3.0 (headless)` |
| 2 | `ax agent list --all` | 0 | `g-helper` global v1 enabled; `g-writer` global v1 enabled; `retired` project v1 archived; `reviewer` project v2 enabled |
| 3 | `ax agent show g-writer` | 0 | global v1, enabled, body readable |
| 4 | `ax agent show g-helper --resolved` | 0 | layers: global agent + project override; `filesystem: read` (the project override applies) |
| 5 | `ax schedule list` | 0 | `nightly active agent reviewer next 4102455600000` |
| 6 | `ax schedule show nightly` | 0 | cron `0 3 * * *`, UTC, body readable |
| 7 | `ax run list` | 0 | `r-wait` waiting_for_approval, `r-next` queued, `r-lost` failed, `r-done` completed $1.5000 (reported) |
| 8 | `ax run show r-done` | 0 | 2 events (running, completed) |
| 9 | `ax run logs r-done` | 0 | `line one`, `line two` |
| 10 | `ax run budget` | 0 | `maxRunsPerDay 10, maxCostPerDayUsd 5.0, maxCostPer30DaysUsd 40.0` (the `period_limits` flag the upgrade keeps for an older binary) |
| 11 | `ax schedule pause nightly` (write) | 0 | `nightly is paused.`; list shows `paused`, next `-` |
| 12 | `ax schedule resume nightly` (write) | 0 | `active`, next `1796698800000`; audit rows `schedule.pause` / `schedule.resume` added |
| 13 | `ax agent run reviewer --vendor claude --prompt "check the stand-in"` (write) | 0 | run created, `waiting_for_approval` ("a cost limit is set and this agent has no budget.maxCostUsd") |
| 14 | `ax run approve <run>` then `ax schedule serve --once` (write) | 0 / 0 | run `failed`: "blocked: this runtime cannot enforce the network restriction, the filesystem restriction, the git restriction, the deployment restriction" (the old build's own policy, not a store error) |
| 15 | `ax agent run reviewer --vendor claude --accept-unenforced --no-wait --prompt "check the stand-in"` (write) | 0 | run created, `waiting_for_approval`; audit row `run.accept_unenforced` added |
| 16 | `ax run approve <run>` (write) | 0 | `queued`, audit row `run.approve` |
| 17 | `ax schedule serve --once` (write) | 0 | `finished: run <run> is completed` |
| 18 | `ax run show <run>` / `ax run logs <run>` | 0 / 0 | pending, waiting_for_approval, queued, preparing, running, completed; the log holds the stand-in's JSON line; `run list` shows `$0.0000 (reported)` |

Commands 1 to 10 and 11 to 12 ran twice. The first pass printed `head`'s exit code, so the
real exit codes come from the second pass, and both passes gave the same output. The project
store is still at schema step 17 after these writes.

Cross-check, not required by the acceptance: the current main-tree debug binary then ran
`ax run list`, `ax schedule list` and `ax agent list` on the same store. They exited 0 and
showed the runs and the schedule the previous binary wrote, plus both global agents.

## Observations

1. **Budget ledger drift (decision needed).** The previous binary does not know `orch_budget_ledger`. Its runs (`0f3856d7…`, `ff604a75…`) get no ledger row. In command 14, `schedule serve --once` also claimed the fixture's queued run `r-next` and failed it ("blocked: vendor mock is not supported: ax has no runtime for it"). That run's ledger row still reads `reserved` 2.0. Reopening the store with the current binary for reads did not reconcile it. So a current build that is used again after a downgrade sees a reservation that will never be settled, and it does not count the old binary's runs. This does not stop the previous binary from opening the database. It is recorded for the fix batch or the owner: reconcile the ledger on open, or accept it as a downgrade limit.
2. **Policy agents are not seen by the previous binary.** After the migration, the current build reads `reviewer` from `.agents/agents/reviewer.md` (source `policy`). The previous binary reads the database rows that the upgrade kept, and it lists `reviewer` as a project agent at v2. An edit made to the policy file after the upgrade would not reach the previous binary. This is expected for a downgrade.
3. **The previous binary reads its budget from the old `period_limits` flag**, as the upgrade intends ("the old key stays for an older binary"). Limits changed later in `budget.orchestrationLimits` are not seen by the previous binary.
4. `schedule serve --once` on the previous binary also picks up queued runs that the upgrade carried over (here `r-next`). This is normal scheduler behaviour, but it is a write to a fixture run that happened as a side effect.

## Cleanup

The two scratch worktrees (`7938f5bc` and `0ffe2505`), both target directories (2.0 GB and
1.8 GB), the upgraded store copies, the stand-in script and the logs were removed. Afterwards
`git worktree list` shows only the main tree.
