---
title: "Preflight quality"
description: "How much of each preflight the agent used, the noise, and what was missing."
---

Activity > Preflight quality (Pro mode) scores every `ax_preflight` call. It needs `ax_logs` with the admin grant. See [Preflight quality](/guides/remote-admin/#preflight-quality).

![Preflight quality from ax_logs](/screenshots/cli-logs-quality.png)

## Trend and calls

Relevance (share of injected items the agent used), noise, missing context, tokens and time, as a trend per day or week by agent, and every call as a list. The page scrolls as one: the list of calls has no scrollbar of its own and loads more calls as you scroll down.

![The Preflight quality page](/screenshots/ax-admin-page-activity-preflight.png)

## How a turn is scored

ax reads the agent's own record of the turn. For Claude Code that is the transcript under `~/.claude/projects`: each preflight there (the `ax_preflight` call, an `ax preflight` command, or the prompt hook that runs it) is matched to its call in the log. Everything the agent did until the next prompt counts: the files it read and edited, its searches, its commands and the text it wrote.

- **Used**: the turn read, edited or named the item's file, named the item, or repeated one of its own code terms. A rule about `ModalShell` counts as used when the agent writes ModalShell. Rule names sent without a body are not rated.
- **Missing**: files the agent read and searches it ran that nothing preflight sent covered, plus ax fetches that matched nothing.
- **No score**: a call with no transcript ax can read (another agent, a test run, a transcript that was cleaned up) and no ax call after it.
- **Scored from**: a call shows what its score rests on.

![A call scored from the agent's transcript, with the files it read and the items it used](/screenshots/ax-admin-detail-preflight-scored.png)

## Reading the trend

The trend draws every day or week of the period. The line skips a slice where no call has a score with a dashed bridge instead of a gap. Under the axis a bar shows the calls of each slice, the scored part bright. The value axis fits the data: it counts in round steps (for example 5%, 10% or 20%) and stops at the first step above the highest value, so the line fills the plot whether it runs to 3% or to 60%. The calls strip has a scale of its own, from 0 to the busiest day, and the note under the chart says how many calls have a score and how many of those came from a transcript. A call is scored once, when its turn is over (after 30 minutes): ax keeps the score in its database, so the trend and the list read stored scores and score only the last half hour again.

![The trend with a dashed bridge, calls per day and the note](/screenshots/ax-admin-detail-preflight-trend.png)

Switch the trend to **Missing** to see how much the agent had to find itself: the reads and searches nothing preflight sent covered. Each metric gets its own axis.

![The trend of missing context per day](/screenshots/ax-admin-detail-preflight-missing-trend.png)

## Always-apply policy

Rules and skills that apply to every turn are sent with each preflight whatever the prompt. They are counted apart as **always-apply policy**, a share of what preflight injected, and do not count as unused noise. **With a score** says how many calls have a relevance.

![The figures: calls, with a score, relevance, noise, missing and always-apply policy](/screenshots/ax-admin-detail-preflight-stats.png)

## Try a prompt

Type what you would ask an agent and press **Run preflight** (or ⌘ Enter). ax runs `ax_preflight` for that prompt as a new chat would and shows exactly what it sends the agent: the rules, skills, memories and history blocks, in colour, with the tokens and characters it costs, how long it took and which blocks it holds. The test opens no turn and is not counted as a preflight call in the list or the trend. The same comes from `ax_logs`, shown below the picture.

![Try a prompt: a test prompt with what ax sends for it](/screenshots/ax-admin-detail-preflight-probe.png)

```bash
ax tool ax_logs --args '{"quality": {"probe": "why does the Usage page load slowly?"}}'
```

## Every preflight call

One row for each time an agent asked ax for context, newest first, with its relevance, noise and missing share, tokens and time taken. The list scrolls with the page.

![Every preflight call, scrolled into view](/screenshots/ax-admin-detail-preflight-calls.png)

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
