---
title: "Sessions"
description: "What every agent is working on: objective, decisions, open questions, files and context."
---

Reference > Sessions (Pro mode) lists every agent session of the project. With the admin grant (`ax_sessions`) it shows every session; without it, this connection's own working context.

![ax sessions --help](/screenshots/cli-help-sessions.png)

## The list and a session

Each session with its objective, agent, model, decisions, open questions and files. A session opens with "Context from ax": the tokens ax put into the agent's context, as a total, a bar and a row per part.

![The Sessions page](/screenshots/ax-admin-page-memory-sessions.png)

## Open a chat in its IDE

Where the agent has a link that opens one chat, the session badge has an open icon beside it. Today that is a GitHub Copilot chat of the VS Code Agents window: the icon opens it in VS Code. Sessions of other agents show the badge without a link. History shows the same icon on a chat.

## From a call to its session

The call log jumps to the session a call belongs to, with its calls and memories.

![A session opened from the call log](/screenshots/ax-admin-page-activity-logs-open.png)

## Clean up

Ended and empty sessions can be cleaned up. In a terminal, `ax sessions repair --dry-run` shows what a clean-up would change without changing it.

![Clean up sessions](/screenshots/ax-admin-detail-sessions-clean.png)

![ax sessions repair --dry-run](/screenshots/cli-sessions-repair-dry-run.png)

## On a phone

Sessions at phone width.

![Sessions at phone width](/screenshots/ax-admin-page-memory-sessions-phone.png)

**Related:** [Memory](/guides/memory/) · [Call log](/admin/activity-logs/)
