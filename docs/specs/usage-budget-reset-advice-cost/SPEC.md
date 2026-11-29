# SPEC: Usage page — budget reset, working savings advice, working tokens and cost

Status: **draft, waiting for approval**. Tier 2 (normal feature plus bug fixes; the budget is advice, Ax blocks nothing).

## What is wrong today

Found by reading the code and the data on this machine (2026-11-29).

1. **Budget.** The card shows 1204% of a €180 budget. There is no way to start counting again, and the ring looks the same at 101% and at 1204%. The card says "against the budget for this project", but the spend it compares is all model spend recorded on this machine.
2. **Savings advice.** `ax_optimization_advice` returns two rows that say nothing: `ax_node, 2443 calls, 0 tokens, use ax_node, 0% saving`. The 3,715 stored rows are read-guard hits. The report drops the tool that was called (`read`, `rg`) and shows the suggested tool as both label and alternative, and a guarded read never records a size, so every figure is 0.
3. **Tokens and cost.** `ax_cost` reads only sessions of Ax's own runtime (Pi). The "latest session" it finds is an empty read-guard session, so the card says "No model use recorded yet" while `ax costs` on the same machine reports 11,053 priced model calls this month.

## Behaviour

### A. Budget reset

| # | Given | When | Then |
|---|---|---|---|
| A1 | a project with a budget | `ax_budget {"action":"reset"}` | `budget.resetAt` (Unix ms, now) is written to the project's `ax.json`; every other key in the file is kept; the result has `saved: true`, `resetAt`, and `settings.resetAt` |
| A2 | a stored `resetAt` | `ax_budget {"action":"reset","undo":true}` | `budget.resetAt` is removed; other keys kept; `saved: true`. With no stored reset the call still succeeds and changes nothing |
| A3 | `resetAt` inside the current month; usage events of $10 before it and $4 after it | `ax_budget` (check) | `month.spentUsd` is 4; `month.spentBeforeResetUsd` is 10; `month.resetAt` is set; `usagePercent`, `remainingUsd`, `decision` and the banner text use 4 |
| A4 | an imported session without priced events that started before `resetAt` | check | its spend is in `spentBeforeResetUsd`, not in `spentUsd`. One that started at or after `resetAt` counts |
| A5 | `resetAt` before the first day of the current local month | check | it is ignored: figures equal those with no reset, `month.resetAt` is null |
| A6 | `resetAt` that is not a non-negative whole number | settings load | it is ignored and a diagnostic names the field, like other bad budget fields |
| A7 | reset on working day 15 of 22, $4 spent on the 2 working days since | check | the projection is 4 + (4 / 2) x remaining working days averaged with the trailing-day figure, both taken from the reset day on. With no reset the projection is exactly what it is today |
| A8 | a remote key without admin rights | `ax_budget` reset or undo | refused, like `set`. An admin key is allowed and the call counts as a change |
| A9 | — | `ax_budget {"action":"wipe"}` | error names the valid actions: `check`, `set`, `reset` |
| A10 | CLI | `ax budget reset` / `ax budget reset --project` / `--undo` | same effect on `~/.ax/config.json` or the project's `ax.json`; prints the time counting restarted from |

The reset deletes nothing. Usage rows, `ax costs`, and the savings figures do not change. Only the budget comparison starts later.

### B. Budget card and meter (admin UI)

| # | Then |
|---|---|
| B1 | The Budget card has a **Reset** button next to **Edit budget**, under the same conditions (Pro mode, admin tool present, server sends settings). It asks first: what was spent so far, that it stops counting, that nothing is deleted and that it can be undone |
| B2 | After a reset the card shows "Counting since <time>" and the amount before it that is not counted, with **Undo reset** (asks first) |
| B3 | From 100% the ring is full and red. Below 200% the centre shows the percentage. From 200% it shows the multiple, rounded down to one decimal under 10 and whole from 10: 1204% reads **12x** with the label "the budget"; the exact percentage stays in the accessible name and in the tile hint |
| B4 | Over budget, the "Left" figure reads "Over by <amount>" instead of a negative amount |
| B5 | The card description says what is compared: this month's model spend recorded on this machine, against this project's budget |

### C. Tokens and cost

| # | Given | When | Then |
|---|---|---|---|
| C1 | priced usage events this month | `ax_cost` or `ax_tool_economics` | the result has `usage`: `period: "month_to_date"`, `from`, `to`, `events`, `pricedEvents`, `unpricedEvents`, `sessionsMerged`, `currency`, `cost` (display currency), `costUsd`, `tokens {input, output, cacheRead, cacheWrite}` (a count is `null` when no event carried it), `models [{model, cost, unpricedEvents}]`, `agents [{agent, cost}]`. The numbers equal `ax costs month` for the same moment |
| C2 | — | same call | `report` (the Pi session) is unchanged, field for field |
| C3 | the usage database cannot be read | same call | `usage` is `null`, `usageError` has the reason, `report` is still returned |
| C4 | a budget reset | same call | `usage` is not affected: it is use, not budget |
| C5 | UI, `usage` has events or cost | card | shows model calls, tokens, estimated cost, an input / output / cache read / cache write split, and cost per model. The Pi session block is shown under it only when that session has turns or tokens |
| C6 | UI, neither has data | card | empty state, with text that says model use comes from agent transcripts imported on the machine that runs Ax |
| C7 | text output | `ax_cost` | ends with one "Month to date" line: cost and model calls |

### D. Savings advice

| # | Given | When | Then |
|---|---|---|---|
| D1 | stored advice for a `read` call with alternative `ax_node` | `ax_optimization_advice` | the item has `label: "read"`, `alternative: "ax_node"`. Items are grouped per (called tool, alternative). A row whose tool call is missing keeps the alternative as label |
| D2 | the read guard stops a read of an indexed file of 8,000 bytes | advice is stored | current tokens = 2,000 (bytes / 4, rounded up), alternative tokens = 640 (the existing graph estimate; never more than current). A missing file or a search stores 0, as now |
| D3 | an item whose stored rows all have 0 tokens | report | `tokens: 0`, `avoidable_tokens: 0`, `measured: false`; the text and the UI say "not measured" instead of "0 tokens, 0% saving" |
| D4 | this project's call log, last 30 days: `ax_explore` with successful answers of 5,000 and 2,500 tokens and one of 800 | report | one item `rule: "large-answer"`, `label: "ax_explore"`, `calls: 2`, `tokens: 7500`, `avoidable_tokens: 3500` (each answer minus the 2,000-token threshold), with a sentence that says to narrow the query or lower `limit` / `maxSourceChars` |
| D5 | call log: a tool with 3 or more failed calls in 30 days | report | one item `rule: "failed-calls"`, `calls` = failed calls, `tokens` and `avoidable_tokens` = tokens of those failed answers, sentence gives failed of total. Fewer than 3 failures: no item |
| D6 | — | report | every item has `label`, `alternative`, `calls`, `tokens`, `estimated_reduction_percent` (existing fields, same meaning) plus `source` (`read-guard` or `call-log`), `rule`, `advice` (one sentence), `avoidable_tokens`, `measured`. Order: `avoidable_tokens` high to low, then `calls`, then `label`. `total_estimated_avoidable_tokens` is the sum |
| D7 | the call log cannot be read | report | stored advice is still returned; `degraded` stays false; `callLogError` has the reason |
| D8 | UI | card | each item shows what was called, what to use instead, the sentence, calls, and either avoidable tokens or "not measured". The empty state appears only when there are no items |
| D9 | CLI | `ax agent optimize` | prints the same items |

## Must not change

- N1 `ax_budget` check and set: arguments and existing result fields keep name, type and meaning. New fields are additions.
- N2 No usage, session or call-log row is changed or deleted by any of this.
- N3 A remote key without admin rights cannot reset, undo, or set a budget.
- N4 `ax costs` totals do not depend on a budget reset; only its budget lines (Budget usage, Remaining, Projected) do.
- N5 The Pi `report` object of `ax_cost` and the existing item fields of `ax_optimization_advice` stay readable by an older admin UI.
- N6 Ax still blocks no provider call; the wording that says so stays.
- N7 Existing tests are not edited to pass. Colours of new UI states use the existing theme tokens (`danger`, `warn`, `ok`), which the contrast tests already cover.
- N8 No new dependency, Rust or npm.

## Known limits, stated up front

- Spend is recorded per machine, not per project. This change makes the card say so; it does not split spend by project.
- An imported session that began before the reset and ran past it counts wholly as "before", unless it has priced usage events (those count by their own time).
- The 3,715 advice rows already stored keep 0 tokens; they show as "not measured". New guard hits are measured.
- Call-log advice cannot detect repeated identical calls: the log stores no arguments.
- The server showed 1204% where `ax costs` in a shell computes a different figure for the same month. I will find the cause while implementing and report it in EVIDENCE; if it is a defect outside this spec I will name it, not fix it silently.

## Setup plan (approving the spec approves this)

- **Isolation:** branch `usage-budget-reset-advice` in this checkout. Not a worktree: a fresh worktree has no `node_modules` and no build cache, and the Rust build is large.
- **Commits:** on that branch only — the spec at approval, then one per green step. No push, no merge, no PR unless you ask.
- **Dependencies:** none added.
- **Running servers:** the live `ax` daemons run from `target-dev/release/ax`. I build into a separate target directory and start a throwaway remote server on a free port for the browser check, so the running daemons and their binary are not touched.
- **Files:**
  - `crates/ax-usage/src/budget.rs`, `cost_report.rs`, new `advice.rs`, `lib.rs`
  - `crates/ax-pi/src/report.rs`, `store.rs`, `integration.rs`
  - `crates/ax-mcp/src/tools.rs`, `remote/server.rs`
  - `crates/ax-cli/src/main.rs`, `commands/budget_cmd.rs`, `commands/read_guard.rs`, the `agent optimize` command
  - `crates/ax-admin/web-ui/src/usageModel.ts`, `usageModel.test.ts`, `pages/usage.tsx`, usage styles
  - Docs: `site/src/content/docs/guides/remote-admin.md`, `reference/cli.md`, `reference/mcp-server.md`, `README.md`
  - Evidence: `docs/specs/usage-budget-reset-advice-cost/EVIDENCE.md`, `gauntlet.sh` (one command reruns every layer), `mutants.sh`
- **Gauntlet:** `cargo test` for the four crates, `cargo clippy -D warnings`, `cargo fmt --check`; web-ui `npm test`, `npm run typecheck`, lint; changed-line coverage where the tooling is present (reported as skipped with the reason if not); hand-written mutants with a runner that proves each one ran; one real run of each tool and of the page in a browser, light and dark; review loop until a round has no findings.

## Revisions after approval

The spec is append-only. These are the places where the work differs from what was approved, and why.

- **R1, isolation.** The approved plan was a branch in the main checkout. While the work ran, another session switched that checkout to its own branch and stashed the working tree. The work moved to a worktree of the same branch at `/Users/gary/io/ax-wt/usage-budget-reset`, with its own build directory. The other session's stash was read, not changed.
- **R2, D6 `source`.** Stored advice comes from two writers: the read guard and Ax's agent runtime. Calling the runtime's advice `read-guard` would be wrong, so `source` has a third value, `agent-runtime`. A stored item is `read-guard` when its tool call carries the guard's marker.
- **R3, A1 text.** The reset message is built in `ax-usage` (`budget_reset_message`) so `ax_budget` and `ax budget reset` say the same thing, and because the CLI crate has no date library and no dependency may be added (N8).
- **R4, README.** The README has no command table for `ax budget` or `ax agent`; it links to the budget guide. The guide, the CLI reference, the MCP reference and the remote admin guide are updated; the README is not changed.
- **R5, D3 wording.** The text report and the page say "size not measured".
- **R6, B3 tile.** Above twice the budget the hero tile shows the multiple too, labelled "the budget" (it reads "12x the budget"), with the exact percentage in its hint.
