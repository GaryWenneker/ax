---
title: "Runs"
description: "What ran, with state, output and cost; cancel, retry and approve."
---

Orchestration > Runs lists what ran, newest first, filtered on the server by state, trigger, agent, vendor and date. It belongs to the optional module [agent orchestration](/guides/agent-orchestration/#ax-admin-and-remote-mcp) and appears in Pro mode while that module is on (Settings > Optional modules), with the admin grant (`ax_orchestration`).

![Runs in the light theme](/screenshots/ax-admin-page-agent-runs-light.png)

## The list

State, trigger, agent, vendor, attempts, cost and why a run is blocked. **Retry** and **Cancel** act on a row.

![The Runs page](/screenshots/ax-admin-page-agent-runs.png)

## A run

A run opens with its revision, trigger, snapshot, timeline and output as it comes in.

![A run open](/screenshots/ax-admin-page-agent-runs-open.png)

## Output

The output of a finished run.

![The output of a run](/screenshots/ax-admin-detail-run.png)

## On a phone

Runs at phone width.

![Runs at phone width](/screenshots/ax-admin-page-agent-runs-phone.png)

**Related:** [Agents, schedules and workflows](/guides/agent-orchestration/) · [Schedules](/admin/agent-schedules/)
