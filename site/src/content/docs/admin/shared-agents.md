---
title: "Agents"
description: "Agent definitions for the IDE: model, tools and state, the file in .claude/agents, runs, schedules and versions."
---

Policy > Agents (Pro mode) lists every agent definition with its model, tools and state, and whether its file in `.claude/agents` is written or in conflict. It needs `ax_agents`. See [Agents, schedules and workflows](/guides/agent-orchestration/).

![ax agent --help: the agents from a terminal](/screenshots/cli-help-agent.png)

## The list and an agent

Choose an agent to see its definition, runs, schedules and versions on one page. **From a template** and **New agent** add one; **Import agents** takes agent files that policy does not hold yet.

![The Agents page with an agent open](/screenshots/ax-admin-page-shared-agents.png)

## Edit an agent

**Edit** opens the editor with sections for identity, model, tools, context and limits.

![The agent editor on its Context section](/screenshots/ax-admin-detail-agent-editor.png)

## Run an agent

The run tab starts the agent with a task and shows the run as it comes in.

![An agent run](/screenshots/ax-admin-detail-agent-run.png)

## Import agents you already have

Agent files on the server's computer that policy does not hold yet are listed with what importing would do.

![Import agents](/screenshots/ax-admin-agents-import.png)

## The row menu

A right click on an agent: open, edit, duplicate, switch on or off, delete.

![The context menu of an agent](/screenshots/ax-admin-detail-agent-menu.png)

## Conflicts

An agent defined twice with a different text, for example in `.github/agents` and `.claude/agents`, is a conflict under **Shared with you**. **Resolve** shows it as a side-by-side or unified diff; you keep the merged text in one file and trash the other, and **Trash** puts it back if needed. See [Conflicts](/guides/shared-by-colleagues/#conflicts).

![A conflict as a unified diff with a checkbox per line](/screenshots/ax-admin-conflict-unified.png)

![The policy trash with Put back](/screenshots/ax-admin-conflict-trash.png)

## On a phone

Agents at phone width.

![Agents at phone width](/screenshots/ax-admin-page-shared-agents-phone.png)

**Related:** [Agents, schedules and workflows](/guides/agent-orchestration/) · [Runs](/admin/agent-runs/)
