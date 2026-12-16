---
title: "Usage"
description: "Plan limits, savings, cost and budget."
---

Activity > Usage (Pro mode) is the dashboard of what ax cost and saved. It needs `ax_logs`, `ax_cost`, `ax_tool_economics`, `ax_budget` and `ax_optimization_advice` with the admin grant. See [Token savings](/guides/token-savings/).

![ax tool recall: counts from a terminal](/screenshots/cli-memory-count.png)

## Savings

Savings for a period (last 100 or 500 calls, today, 7 days) with the exact time span, totalled over every call of the period. The first tile shows the tokens used, the tokens without ax and the tokens saved, each also in money at the input price of the reference model, and a bar with the saving split by kind; a click on the bar opens the full split.

![The Usage page](/screenshots/ax-admin-page-activity-usage.png)

Every card has a fixed height that follows the window height; what does not fit scrolls inside the card. **Tokens over time** draws the sent tokens per time slice with the saved tokens stacked on top in colour, split by **Kind**, **Tool**, **Agent** or **MCP / CLI** (a switch on the card; up to five series and "Other"). Hover a bar for each part; the line is the running total saved. Point at a coloured part, a legend entry or a row of **Where the savings come from** and the same series lights up in all three, when both cards are split the same way.

![Tokens over time, saved tokens split by tool](/screenshots/ax-admin-detail-usage-chart-split.png)

### Where the savings come from

One card splits the saved tokens of the period six ways, and every split adds up to the period's totals. **Kind**: files the agent did not have to read, a repeated graph call answered from the chat cache, or an answer smaller than the files it stands for. **In / Out**: inbound is what ax put into the agent's context (with ax, and without it); outbound is what the agent wrote to ask, counted where the call log keeps the request. Every saving is inbound, because ax shortens what the agent reads, not what it writes. **Tool**, **Agent** (from the session a call joined; older calls without a session show as unknown), **Session** (the 20 that saved most, then the rest) and **MCP / CLI**.

![Savings split by kind](/screenshots/ax-admin-detail-usage-breakdown.png)

## Plan limits

The share of each plan limit used, as the vendor reports it. While `ax mcp remote serve` runs it asks every 10 minutes: Claude with your Claude Code sign-in (the macOS Keychain item `Claude Code-credentials`, or `~/.claude/.credentials.json`), and GitHub Copilot with your GitHub CLI sign-in (`gh auth token`, or `GH_TOKEN`). The token is used for that one request and never stored. Claude Code's status line (`ax statusline`) still adds readings when it runs. Turn the fetch off with `"usage": {"planFetch": false}` in `~/.ax/config.json` or `AX_PLAN_FETCH=0`. Claude's usage endpoint is not documented by Anthropic and may change; a failed request keeps the last reading. See [Plan limits](/guides/token-savings/#plan-limits-according-to-claude).

![Plan limits from Claude and GitHub Copilot](/screenshots/ax-admin-detail-usage-plan-limits.png)

**Claude vs ax** puts Claude's share of the week next to ax's own token count for the same week, with a bar of new tokens against cache reads. **Top threads** lists the sessions of that week by tokens, one line each. Both cards appear only on a machine where Claude runs: AX Admin finds the coding agents from the plan readings and the agents of the period's sessions, so a machine that runs GitHub Copilot shows Copilot's quota and no Claude cards or texts.

![Plan limits, Claude vs ax and Top threads](/screenshots/ax-admin-detail-usage-limits.png)

## How the figures are calculated

The formula behind each figure.

![The formulas](/screenshots/ax-admin-detail-usage-formulas.png)

## Cost

Tokens and cost this month per model.

![Cost per model](/screenshots/ax-admin-detail-usage-cost.png)

## Budget on a subscription

When you are signed in to Claude Code with a plan (Pro or Max), ax finds the plan in `~/.claude.json` and treats your usage as a subscription, unless you set `budget.billing` yourself. The Budget card then starts with what you pay (the plan and its monthly price) and the share of this week's limit Claude reports. Below it: what this month's calls are worth at API list prices, once as a multiple of the plan price; the projection for the month; your API budget as advice (how far it is reached, never in red, and ax never blocks a call for it); and the days with use. The projection counts weekend days with use as worked days, so weekend work does not inflate the daily rate.

![The Budget card on a subscription](/screenshots/ax-admin-detail-usage-budget-plan.png)

## On a phone

Usage at phone width.

![Usage at phone width](/screenshots/ax-admin-page-activity-usage-phone.png)

**Related:** [Token savings](/guides/token-savings/) · [Agent budget](/guides/budget/)
