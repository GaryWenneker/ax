---
title: Your First Graph
description: Build an index and run your first queries against it.
---

After `ax install`, run `ax init` in each directory where you want to use ax. Building and exploring a graph then takes a few commands.

![ax init --help](/screenshots/cli-help-init.png)

## Index a project

```bash
cd your-project
ax init
```

`ax init` creates the `.ax/` directory and builds the full graph in the same step — one command, done. From there a native file watcher keeps the index in sync on every change, so you rarely need to rebuild by hand. When you do want to:

![ax init building the graph](/screenshots/cli-init.png)

```bash
ax index          # full re-index
ax sync           # incremental update of changed files
```

## Check it worked

![ax status in a terminal](/screenshots/cli-status.png)

```bash
ax status
```

This reports the node/edge/file counts, the active SQLite backend, and the journal mode — a quick health check that the index is ready.

![ax doctor: the wider health check](/screenshots/cli-doctor.png)

The MCP tool `ax_status` gives your agent the index statistics. In [ax-admin](/guides/remote-admin/), the **Status** page shows index statistics and freshness for the environment it is connected to.

![Stats in AX Admin](/screenshots/ax-admin-page-activity-stats.png)

## Run a query

![ax explore in a terminal: entry points, callers, callees and source](/screenshots/cli-explore.png)

Reach for `ax explore` first — a natural-language question or a bag of symbol names returns the relevant source plus the call paths between those symbols in a single shot (the same output the `ax_explore` tool gives your agent):

![ax explore --help](/screenshots/cli-help-explore.png)

```bash
ax explore "how does login work"
```

For narrower, scriptable lookups there are focused commands:

![ax callees record_payment](/screenshots/cli-callees.png)

![ax query Invoice](/screenshots/cli-query.png)

```bash
ax query UserService          # find symbols by name
ax callers handleRequest      # what calls a function
ax callees handleRequest      # what a function calls
ax impact AuthMiddleware      # what a change would affect
```

These four each accept `--json` for machine-readable output. See the full [CLI reference](/reference/cli/).

![ax callers --help](/screenshots/cli-help-callers.png)

![ax impact Cents: what a change touches](/screenshots/cli-impact.png)

## Hand it to your agent

With a `.ax/` directory present and an agent configured (see [Installation](/getting-started/installation/)), your agent uses the [MCP tools](/reference/mcp-server/) automatically — no extra step.

![ax node --help](/screenshots/cli-help-node.png)


![The call log after an agent used ax](/screenshots/cli-call-log.png)