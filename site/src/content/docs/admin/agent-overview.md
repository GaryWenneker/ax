---
title: "Orchestration overview"
description: "What runs now, what is blocked, and whether runs can execute here."
---

Orchestration > Overview answers one question first: can runs execute here? It belongs to the optional module [agent orchestration](/guides/agent-orchestration/#ax-admin-and-remote-mcp) and appears in Pro mode while that module is on (Settings > Optional modules), with the admin grant (`ax_orchestration`).

![Orchestration overview in the light theme](/screenshots/ax-admin-page-agent-overview-light.png)

## Can runs execute?

The module, the orchestration service, the vendor runtimes and the kill switch, each with its state. **Stop everything** turns the kill switch on.

![The Orchestration overview](/screenshots/ax-admin-page-agent-overview.png)

## Runs, health and the next runs

Running, queued, waiting for approval, blocked, recent failures and the success rate, then the health model and the next scheduled runs in your zone.

![The overview at tablet width](/screenshots/ax-admin-page-agent-overview-tablet.png)

## On a phone

The overview at phone width.

![The overview at phone width](/screenshots/ax-admin-page-agent-overview-phone.png)

**Related:** [Agents, schedules and workflows](/guides/agent-orchestration/) · [Runs](/admin/agent-runs/)
