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

The trend draws every day or week of the period. The line skips a slice where no call has a score with a dashed bridge instead of a gap. Under the axis a bar shows the calls of each slice, the scored part bright. The value axis fits the data: it counts in round steps (for example 5%, 10% or 20%) and stops at the first step above the highest value, so the line fills the plot whether it runs to 3% or to 60%. The calls strip has a scale of its own, from 0 to the busiest day, and the note under the chart says how many calls have a score and how many of those came from a transcript.

![The trend with a dashed bridge, calls per day and the note](/screenshots/ax-admin-detail-preflight-trend.png)

Switch the trend to **Missing** to see how much the agent had to find itself: the reads and searches nothing preflight sent covered. Each metric gets its own axis.

![The trend of missing context per day](/screenshots/ax-admin-detail-preflight-missing-trend.png)

## Always-apply policy

Rules and skills that apply to every turn are sent with each preflight whatever the prompt. They are counted apart as **always-apply policy**, a share of what preflight injected, and do not count as unused noise. **With a score** says how many calls have a relevance.

![The figures: calls, with a score, relevance, noise, missing and always-apply policy](/screenshots/ax-admin-detail-preflight-stats.png)

## Answers with emoji you did not allow

Settings › Chat style says when an agent may use an emoji: only one, at the start of a status line such as "✅ done". After every turn ax reads the agent's answer and counts the emoji it used for itself outside that. Quoted text, the rule's own list of emoji and code do not count, so an answer that explains the rule is not flagged. The card shows up only when an agent broke the rule in the period: per agent the emoji too many, and the line of the answer where it happened, linked to its session.

![Settings › Chat style, the setting this card checks](/screenshots/ax-admin-detail-chat-style.png)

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
