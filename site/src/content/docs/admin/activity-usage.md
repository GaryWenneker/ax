---
title: "Usage"
description: "Plan limits, savings, cost and budget."
---

Activity > Usage (Pro mode) is the dashboard of what ax cost and saved. It needs `ax_logs`, `ax_cost`, `ax_tool_economics`, `ax_budget` and `ax_optimization_advice` with the admin grant. See [Token savings](/guides/token-savings/).

![ax tool recall: counts from a terminal](/screenshots/cli-memory-count.png)

## Savings

Savings for a period (last 100 or 500 calls, today, 7 days) with the exact time span, totalled over every call of the period.

![The Usage page](/screenshots/ax-admin-page-activity-usage.png)

### Where the savings come from

One card splits the saved tokens of the period six ways, and every split adds up to the period's totals. **Kind**: files the agent did not have to read, a repeated graph call answered from the chat cache, or an answer smaller than the files it stands for. **In / Out**: inbound is what ax put into the agent's context (with ax, and without it); outbound is what the agent wrote to ask, counted where the call log keeps the request. Every saving is inbound, because ax shortens what the agent reads, not what it writes. **Tool**, **Agent** (from the session a call joined; older calls without a session show as unknown), **Session** (the 20 that saved most, then the rest) and **MCP / CLI**.

![Savings split by kind](/screenshots/ax-admin-detail-usage-breakdown.png)

## Plan limits (according to Claude)

Each window Claude Code reported to `ax statusline`, next to ax's own count of the same week. See [Plan limits](/guides/token-savings/#plan-limits-according-to-claude).

![Plan limits](/screenshots/ax-admin-detail-usage-limits.png)

## How the figures are calculated

The formula behind each figure.

![The formulas](/screenshots/ax-admin-detail-usage-formulas.png)

## Cost

Tokens and cost this month per model.

![Cost per model](/screenshots/ax-admin-detail-usage-cost.png)

## Budget on a subscription

When you are signed in to Claude Code with a plan (Pro or Max), ax finds the plan in `~/.claude.json` and treats your usage as a subscription, unless you set `budget.billing` yourself. The Budget card then names the plan and its monthly price, shows the share of the week's limit Claude reports, and gives the API list-price value only as a comparison ("the same calls through the API would cost 8.5x what the plan costs"). Nothing is "over budget" on a plan.

![The Budget card on a subscription](/screenshots/ax-admin-detail-usage-budget-plan.png)

## On a phone

Usage at phone width.

![Usage at phone width](/screenshots/ax-admin-page-activity-usage-phone.png)

**Related:** [Token savings](/guides/token-savings/) · [Agent budget](/guides/budget/)
