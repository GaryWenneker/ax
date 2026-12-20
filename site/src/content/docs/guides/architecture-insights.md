---
title: Architecture Insights
description: Communities, god nodes, surprising connections, the architecture report, and graph exports — from one analysis engine.
---

ax turns the knowledge graph into a map of your architecture. One analysis engine powers three surfaces: the `ax insights` / `ax report` CLI commands, the `ax_insights` / `ax_report` MCP tools, and the **Architecture** page of [ax-admin](/guides/remote-admin/). It works entirely on your local index — no LLM calls required.

![ax report](/screenshots/cli-run-report.png)

## What it computes

### Communities (subsystems)

ax runs [Leiden community detection](https://en.wikipedia.org/wiki/Leiden_algorithm) over the semantic edges (`calls`, `references`, `imports`, `extends`, `implements`) to partition the graph into **communities** — clusters of code that talk to each other far more than to the rest of the codebase. These usually line up with real subsystems (auth, the ship pipeline, the extraction layer). Each community gets a human-readable label derived from its dominant top-level module or its highest-degree member.

![Azure Portal Dark — code graph](/screenshots/cc-graph-dark.png)

Turn the `--resolution` dial up for more, smaller communities; down for fewer, broader ones.

![ax node: a symbol with its source, callers and callees](/screenshots/cli-node.png)

### God nodes

**God nodes** are the most-connected symbols, ranked by degree (in-degree + out-degree). They are the concepts everything depends on — the ones worth understanding first and changing most carefully. A symbol with a huge in-degree is a linchpin; a huge out-degree often signals an orchestrator or a god object worth splitting.

![ax bridge export: everything as a zip, and thread T-001 as a folder](/screenshots/cli-bridge-export.png)

### Surprising connections

A **surprising connection** is an edge whose endpoints sit in **different communities *and* different top-level modules** — cross-cutting coupling you probably didn't design on purpose. These are the first things to review for layering violations or hidden dependencies.

![The map with the domain overlay](/screenshots/ax-admin-page-code-architecture-tab-domain.png)

## CLI

![ax insights in a terminal: god nodes and communities](/screenshots/cli-insights.png)

```bash
# Print insights as text (or --json)
ax insights
ax insights --resolution 1.4 --god-limit 30 --surprising-limit 30
ax insights --json

# Full Markdown report → AX_REPORT.md
ax report
ax report --out docs/ARCHITECTURE.md
ax report --stdout
```

The report includes a god-node table, communities with member counts, surprising connections, dead code, an unresolved-refs summary, and a set of **suggested questions** templated from your top god nodes and communities (e.g. *"How does `AuthService` connect to the ship pipeline?"*) — good prompts to hand straight to an agent.

![The callers of a symbol](/screenshots/ax-admin-page-code-symbol-tab-callers.png)

Community assignments are cached in the index (`node_communities` table) and only recomputed after `ax index` / `ax sync`, or when you pass a different `--resolution`.

![ax sync --help](/screenshots/cli-help-sync.png)

## MCP tools

Agents get the same analysis without shelling out:

![ax callers: who calls a function, without a grep sweep](/screenshots/cli-callers.png)

| Tool | Returns |
|---|---|
| `ax_insights` | `{ communities, godNodes, surprisingConnections }` — params `resolution`, `godLimit`, `surprisingLimit` |
| `ax_report` | `{ markdown }` — the full report as a string; param `resolution` |

Use `ax_insights` for a fast architectural overview before diving into a large unfamiliar codebase, and `ax_report` when you want a durable, shareable summary.

![ax insights --help](/screenshots/cli-help-insights.png)

## ax-admin

![ax-admin: the Architecture map](/screenshots/ax-admin-page-code-architecture.png)

The **Insights** view of the **Architecture** page in [ax-admin](/guides/remote-admin/) shows the same analysis for the environment it is connected to: the subsystems, the most connected symbols and the architecture report. It appears when the connected server offers `ax_insights` and `ax_report`. From there, the **Nodes** page opens the source, callers, callees and impact of one symbol.

![The impact of a change](/screenshots/ax-admin-page-code-symbol-tab-impact.png)

The **Architecture** page of ax-admin opens on the **Map**: the graph itself, filling the window. A rail on the left lists the communities, largest first, each named after the folder most of its code lives in (for example `ax-mcp / remote`) with its best-connected symbol as the hub. Click a community to show only it; click it again or **Show all** to bring the rest back. Below the list sit the hubs, questions to ask an agent and the key. **Hide panel** gives the canvas the full width. The **More** menu holds time travel (**As of**), export and **Recompute communities**. On a slow laptop the map keeps its pace: it takes extra layout steps per frame and draws lighter while the nodes move, so it comes to rest in about five seconds either way, then draws in full.

![ax export graph-html --help](/screenshots/cli-help-export-graph-html.png)

The **Domain** view shows the code as domains, flows and steps, read left to right. ax builds it from the call graph, with no agent involved: each area of the code (a crate, a package, a top folder) is a domain, its entry points (functions nothing calls that call other code, and API routes) are its flows, and what a flow calls first, in call order, are its steps. Tests and helpers called from everywhere are left out. It follows the index. To give it business names instead, ask an agent to run the `domain` skill: a saved `.ax/domain-graph.json` with flows replaces the built map. The **Insights** and **Report** views show the lists and the report described above.

![ax export concepts](/screenshots/cli-run-export-concepts.png)

To take the graph elsewhere, export it; see [Visual graph](#visual-graph).

![ax export graph --help](/screenshots/cli-help-export-graph.png)

## Visual graph

`ax export graph-html` writes the graph as one self-contained, interactive HTML file with a force-directed layout:

![ax export concepts --help](/screenshots/cli-help-export-concepts.png)

- **Node color = community** — subsystems separate visually.
- **Node size = degree** — god nodes pop.
- **Edge style = confidence** — solid `extracted`, dashed `inferred`, dotted `ambiguous`.
- **Docs = squares** — `.md`/`.mdx` files stand apart from code (circles).
- Hover a node for its name, kind, file and degree; pan, zoom, and drag to explore.

```bash
ax export graph-html --out graph.html
ax export graph-html --limit 1500 --resolution 1.2
```

The HTML export inlines the graph data and a small renderer, so it opens in any browser with no server. Use it as a PR attachment, in a wiki, or as a committed artifact. `--limit` caps the file at the top nodes by degree (default 3000).

![Settings > Knowledge export](/screenshots/ax-admin-page-system-settings-section-knowledge-export.png)

The full ax, which is no longer released, also has an interactive **Graph** page in its Command Center, with a settings panel, an insights panel, a Domain view read from `.ax/domain-graph.json` and a graph of rules, skills and memories; see [Command Center](/guides/command-center/).

![ax neural graph --help](/screenshots/cli-help-neural-graph.png)

### Portable export

For other graph tools, `ax export graph` writes the graph, with Leiden community ids, degree and god-node flags, as JSON, DOT, GraphML, GEXF, Cypher, Mermaid or PlantUML:

![ax export okf --help](/screenshots/cli-help-export-okf.png)

```bash
ax export graph --format graphml --out graph.graphml
ax export graph --format cypher --out import.cypher
ax export graph --format mermaid --out graph.mmd
```

See [`ax export graph`](/reference/cli/#ax-export-graph-path) for every format and flag.

![ax agent export --help](/screenshots/cli-help-agent-export.png)

## Edge confidence

Every edge carries a confidence tag alongside its provenance:

![ax impact --help: one of the next commands to try](/screenshots/cli-help-impact.png)

| Confidence | Meaning | Rendered |
|---|---|---|
| `extracted` | Read directly from the tree-sitter AST | solid |
| `inferred` | Resolved by a heuristic / name-matching / framework pass | dashed |
| `ambiguous` | Several candidate targets existed; the resolver picked one | dotted |

It shows up in `ax_node` / `ax_callers` / `ax_callees` output, so you can weigh how certain a relationship is before acting on it. See [The Knowledge Graph](/core-concepts/knowledge-graph/#edge-confidence).

![ax node --help](/screenshots/cli-help-node.png)

## Docs in the graph

Markdown files are indexed as `doc` nodes, so READMEs, ADRs, and design notes become first-class graph citizens. Relative `[text](./other.md)` links become `extracted` `references` edges between docs; inline `` `code` `` spans that match a symbol name become `inferred` `references` edges from the doc to that code. This lets you ask "what docs mention `AuthService`?" and see documentation next to the code it describes.

![Primary/Replica management in Dark](/screenshots/cc-access-nodes-dark.png)
