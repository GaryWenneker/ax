---
title: Your First Graph
description: Build an index and run your first queries against it.
---

After `ax install`, run `ax init` in each directory where you want to use ax. Building and exploring a graph then takes a few commands.

## Index a project

```bash
cd your-project
ax init
```

`ax init` creates the `.ax/` directory and builds the full graph in the same step — one command, done. From there a native file watcher keeps the index in sync on every change, so you rarely need to rebuild by hand. When you do want to:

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

The MCP tool `ax_status` gives your agent the index statistics. In [ax-admin](/guides/remote-admin/), the **Status** page shows index statistics and freshness for the environment it is connected to.

## Run a query

![ax explore in a terminal: entry points, callers, callees and source](/screenshots/cli-explore.png)

Reach for `ax explore` first — a natural-language question or a bag of symbol names returns the relevant source plus the call paths between those symbols in a single shot (the same output the `ax_explore` tool gives your agent):

```bash
ax explore "how does login work"
```

For narrower, scriptable lookups there are focused commands:

```bash
ax query UserService          # find symbols by name
ax callers handleRequest      # what calls a function
ax callees handleRequest      # what a function calls
ax impact AuthMiddleware      # what a change would affect
```

These four each accept `--json` for machine-readable output. See the full [CLI reference](/reference/cli/).

## Hand it to your agent

With a `.ax/` directory present and an agent configured (see [Installation](/getting-started/installation/)), your agent uses the [MCP tools](/reference/mcp-server/) automatically — no extra step.
