---
title: Agent budget
description: Quote local agent usage, plan a monthly budget, and simulate cycles without blocking provider calls.
---

Ax reads Claude Code and Cursor session logs already on disk, quotes each turn from the price catalog, and compares the known total with a budget in `~/.ax/config.json`. A missing price stays **unknown**. Catalog quotes are **estimated**. **Actual** is a provider invoice, which Ax does not receive.

![ax-admin Usage: plan limits according to Claude, the same week in ax's tokens, and the top threads](/screenshots/ax-admin-detail-usage-limits.png)

Spend known only from imported sessions (for example Cursor sessions without per-turn usage) is merged per session with the quoted turns: a session whose turns have a catalog price counts once, from those turns, and every other imported session adds its catalog spend. `ax costs` prints how many imported sessions it added and how many it left out.

![ax costs](/screenshots/cli-run-costs.png)

`ax savings` is a separate counterfactual: tokens avoided versus opening whole files, priced on the reference input rate.

![ax savings](/screenshots/cli-run-savings.png)

Everything here is a CLI command or the `ax_budget` MCP tool. In [ax-admin](/guides/remote-admin/), the **Usage** page shows cost, tool economics, budget, and advice; it appears only when the connection has the admin grant.

![Cost per model](/screenshots/ax-admin-detail-usage-cost.png)

## Set a budget

```bash
ax budget set --monthly 60 --currency eur --usd-per-eur 1.08 --working-days 22 --hours 8 --mode balanced --context-tokens 12000
ax budget plan
```

EUR converts only when `usdPerEur` is set (how many USD equal 1 EUR). Leave it unset and Ax will not invent an exchange rate. With a rate, ax-admin shows every amount on the Usage page in euros (dollars / `usdPerEur`); without one every amount stays in dollars, so one card never mixes $ and €.

![The Usage page](/screenshots/ax-admin-page-activity-usage.png)

### API billing or a subscription

Every cost Ax shows is an **API list price**: tokens times the catalog price of the model, per token class (input, output, cache read at the cache-read price, cache write at the cache-write price). That is money spent only when you pay per token through the API. On a plan with a fixed price (Claude Max, Cursor Pro) it is what the same calls would have cost through the API.

![Plan limits from Claude and GitHub Copilot](/screenshots/ax-admin-detail-usage-plan-limits.png)

Set `budget.billing` to say which applies:

![ax budget set --help](/screenshots/cli-help-budget-set.png)

```json
{ "budget": { "monthly": 180, "currency": "EUR", "usdPerEur": 1.08, "billing": "subscription" } }
```

- `api` (the default): list prices are spend and are compared with the budget as above.
- `subscription`: nothing is blocked or warned for the budget. `ax_budget` answers **allow**, no budget banner is shown, and ax-admin shows the figures as what the calls are worth at API prices, with the budget as advice and without a ring.

`ax_budget` `action: "set"` takes `billing: "api"` or `"subscription"`; the Edit budget form on the Usage page has the same choice.

![The Add a limit modal](/screenshots/ax-admin-page-agent-budgets-new.png)

When `budget.billing` is not set, ax looks for a Claude plan on the machine: `~/.claude.json` holds the signed-in Claude Code account. ax reads only its billing type, organization type and rate-limit tier (never a token, name or address). A Pro or Max plan paid through a subscription makes billing `subscription` (ax-admin then shows what you pay and the plan's week first, and the API value and API budget below it as advice); `ax_budget` reports `billingSource: "detected"` and the plan (`Claude Max 20x`, $200 a month). A `budget.billing` you set always wins.

![The Budget card names the plan found on the machine](/screenshots/ax-admin-detail-usage-budget-plan.png)

### Model prices

A model id from a transcript is matched to the catalog with dots and dashes in a version treated alike: Claude Code's `claude-opus-5-5` is the catalog's `anthropic/claude-opus-5.5`. Before v2026.12 that id matched the shorter `claude-opus-5` first and was priced at its higher rates (cache reads $0.50 instead of $0.20 per million tokens), which more than doubled the cost of a month of Claude Code use.

![Tokens over time, saved tokens split by tool](/screenshots/ax-admin-detail-usage-chart-split.png)

Warning, critical, and hard thresholds default to 75, 90, and 100 percent. Crossing the hard limit returns **deny** from `ax_budget`. That tool sets `enforced: false`. Ax does not block the provider HTTP call. An integration can refuse to start a turn when it sees deny.

![ax budget plan](/screenshots/cli-run-budget-plan.png)

### How the settings are checked

Each setting is read on its own. A number written as a string (`"monthly": "60"`) is accepted. A value of the wrong type or out of range is ignored and the rest of the file still applies; `ax budget plan` prints a warning that names the key. The limits are:

![ax budget plan --help](/screenshots/cli-help-budget-plan.png)

- Percent thresholds must be above 0 and in order: `warningPercent <= criticalPercent <= hardLimitPercent`. A threshold above a higher one is lowered to it, so the hard limit is never raised. Setting only `hardLimitPercent: 80` also lowers the default critical threshold (90) to 80. `ax budget set` refuses values that would leave the set thresholds out of order.
- `workingDays` is a whole number from 0 to 31. `hoursPerDay` is above 0 and at most 24.
- `monthly` is 0 or more. `usdPerEur` is above 0.

`ax budget set` changes only its own keys. It refuses to write a config file that is not valid JSON and leaves it as it is, so fix that file first. A leading byte order mark is accepted. The file is written to a temporary file and renamed into place, so a crash never leaves it half written.

![ax budget --help](/screenshots/cli-help-budget.png)

## See spend

```bash
ax costs
ax costs today
ax costs month
ax pricing sync
```

Known events sum into the month. Unknown events are counted and omitted from the dollar total. `ax costs` also prints cost, input, and output per known cycle, and a cache hit ratio. A missing token class stays unknown. That block is not a model ranking. Claude logs can include input, output, cache read, and cache write. Cursor often has input only. OpenCode, Gemini, and Codex do not currently write token usage Ax can quote.

![ax costs --help](/screenshots/cli-help-costs.png)

## Reset the budget

```bash
ax budget reset --project
ax budget reset --project --undo
```

A reset restarts the comparison with the budget from that moment. Spend from earlier in the month is no longer counted against the budget, so the percentage, the amount left, the projection and the allow, warn or deny decision start again from zero. Use it when the month's figure no longer says anything, for example after raising the budget or after a one-off expensive job.

![ax budget reset --help](/screenshots/cli-help-budget-reset.png)

- Nothing is deleted. `ax costs`, the savings figures and every usage row stay as they are; only the budget lines of `ax costs` follow the reset.
- The moment is stored as `budget.resetAt` (Unix milliseconds) in `~/.ax/config.json`, or with `--project` in the project's own `.ax/settings.json` (in `ax.json` when the project has no `.ax`). No other key changes. The budget is personal: see [Personal settings](/getting-started/configuration/#personal-settings-axsettingsjson).
- `--undo` removes it, and the whole month counts again.
- A reset lasts until the end of its month. From the first day of the next month it has no effect.
- The projection uses the working days since the reset, not the whole month.
- Weekend days with spend count as worked days in the projection, before and after a reset.
- A usage event counts when it happened at or after the reset. An imported session without priced events counts when it started at or after the reset; one that started before and ran past it is counted as before.

In ax-admin the Usage page has a **Reset** button on the Budget card. `ax_budget` takes `action: "reset"`, with `undo: true` to remove it.

![Savings split by kind](/screenshots/ax-admin-detail-usage-breakdown.png)

## Simulate

```bash
ax budget simulate --cycles 500
ax budget simulate --cycles 500 --cost-per-cycle 0.02
```

Cycles are fully priced turns. The monthly figure is average cycle cost times cycles per day times working days. Recorded cycles also print p50, p90, p95, and p99. A `--cost-per-cycle` fixture has no distribution, so those percentiles stay unknown. With no history and no `--cost-per-cycle`, the result is unknown.

![Index summary and language distribution](/screenshots/cc-stats-dark.png)

## Stay under the number

- Sync prices (`ax pricing sync`) so known models stop showing as unknown.
- Import sessions (`ax savings import --all`) before reading `ax costs`.
- Prefer a cheaper input-price band with `agent.budgetMode` (`cheap`, `balanced`, `quality`). Bands use configured dollars per million input tokens, not a model name list.
- Set `context.budgetTokens` (kept in `.ax/settings.json` in a project) to drop optional context blocks whole. Always-apply rules stay. Once that budget is spent, preflight omits the context catalog and the memory-title list.
- Ask `ax_budget` before a long run. Treat warn as a reason to shorten the turn, and deny as a reason for the integration to stop. Ax will not stop the provider for you.

## Limits for orchestrated runs

The same settings files also hold the limits of the optional [agent orchestration](/guides/agent-orchestration/#cost) module, under `orchestrationLimits`. Unlike the monthly budget above, these limits do block: a run that would pass one is refused or waits for approval before it starts. They are set with `ax run budget` (or the admin's Budgets page) per scope (project, agent, schedule, workflow, vendor or installation) and per UTC day, ISO week or calendar month. `ax budget plan` lists them with their kind, used and remaining; while the module is off it lists the limits only and opens no orchestration data.

![The Budgets page](/screenshots/ax-admin-page-agent-budgets.png)

```bash
ax run budget --scope agent --target reviewer --period week --max-cost 5 --per-run-default 1
ax budget plan
```
