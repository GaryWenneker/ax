---
title: "Preflight quality"
description: "How much of each preflight the agent used, the noise, and what was missing."
---

Activity > Preflight quality (Pro mode) scores every `ax_preflight` call. It needs `ax_logs` with the admin grant. See [Preflight quality](/guides/remote-admin/#preflight-quality).

![Preflight quality from ax_logs](/screenshots/cli-logs-quality.png)

## Trend and calls

Relevance (share of injected items the agent used), noise, missing context, tokens and time, as a trend per day or week by agent, and every call as a list.

![The Preflight quality page](/screenshots/ax-admin-page-activity-preflight.png)

## Reading the trend

The trend draws every day or week of the period. A shaded column is a slice where no call has a score: the agent made no ax call after preflight and sent no used list, so ax cannot see what it used. Under the axis a bar shows the calls of each slice, the scored part bright. The scale stops at the next step above the highest value (10%, 25%, 50% or 100%), and the note under the chart says how many calls have a score.

![The trend with gaps, calls per day and the note](/screenshots/ax-admin-detail-preflight-trend.png)

## Always-apply policy

Rules and skills that apply to every turn are sent with each preflight whatever the prompt. They are counted apart as **always-apply policy**, a share of what preflight injected, and do not count as unused noise. **With a score** says how many calls have a relevance.

![The figures: calls, with a score, relevance, noise, missing and always-apply policy](/screenshots/ax-admin-detail-preflight-stats.png)

## A call

A call opens with each injected item marked used or unused.

![A preflight call open](/screenshots/ax-admin-detail-preflight-quality-blade.png)

## The tile

The figures as a tile.

![The preflight quality tile](/screenshots/ax-admin-detail-preflight-quality-tile.png)

## On a phone

Preflight quality at phone width.

![Preflight quality at phone width](/screenshots/ax-admin-page-activity-preflight-phone.png)

**Related:** [MCP Logging & Quality](/guides/mcp-quality/) · [Call log](/admin/activity-logs/)
