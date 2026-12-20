---
title: The Knowledge Graph
description: The node and edge kinds the graph is built from.
---

ax stores three things: **nodes** (symbols and files), **edges** (relationships between them), and **files**. Every node and edge carries an exact `kind`, drawn from a fixed vocabulary so queries are consistent across languages.

![ax node: a symbol with its source, callers and callees](/screenshots/cli-node.png)

## Node kinds

`file`, `module`, `class`, `struct`, `interface`, `trait`, `protocol`, `function`, `method`, `property`, `field`, `variable`, `constant`, `enum`, `enum_member`, `type_alias`, `namespace`, `parameter`, `import`, `export`, `route`, `component`, `test`, `table`, `doc`.

![ax callers: who calls a function, without a grep sweep](/screenshots/cli-callers.png)

## Edge kinds

`contains`, `calls`, `imports`, `exports`, `extends`, `implements`, `references`, `type_of`, `returns`, `instantiates`, `overrides`, `decorates`.

![ax export graph-html --help](/screenshots/cli-help-export-graph-html.png)

## Provenance

Most edges come straight from the AST. A few — at dynamic-dispatch boundaries that static parsing can't follow — are **synthesized** and marked with `provenance: 'heuristic'` plus the wiring site that created them. These are surfaced inline in `explore` and the `node` trail, so an agent can see exactly where a connection came from.

![Explore answering where totals are rounded](/screenshots/ax-admin-page-code-explore-another.png)

## Edge confidence

Where provenance records *how* an edge was created, **confidence** records *how sure ax is that it's correct*:

![ax test-impact](/screenshots/cli-run-test-impact.png)

- **`extracted`** — read directly from the source via the tree-sitter AST (e.g. an import, or a direct call to a resolved local symbol). Rendered as a **solid** line.
- **`inferred`** — resolved by a heuristic, name-matching, or framework pass. Rendered **dashed**.
- **`ambiguous`** — several candidate targets existed and the resolver picked one. Rendered **dotted**.

Confidence is surfaced in `ax_node` / `ax_callers` / `ax_callees` output, so an agent can weigh a relationship before acting on it.

![The callers of a symbol](/screenshots/ax-admin-page-code-symbol-tab-callers.png)

## Documentation nodes

Markdown files (`.md` / `.mdx`) are indexed as `doc` nodes so READMEs, ADRs, and design notes are part of the graph — not invisible to it. Relative links between docs become `extracted` `references` edges; inline code spans that match a code symbol's name become `inferred` `documents` edges from the doc to that symbol.

![The impact of a change](/screenshots/ax-admin-page-code-symbol-tab-impact.png)

**Opaque document types** (PDF, Office, CSV, HTML, etc.) also appear as `doc` nodes — ax registers their presence in the graph but does not extract their content. Supported opaque extensions include: `pdf`, `docx`, `doc`, `xlsx`, `xls`, `pptx`, `ppt`, `odt`, `ods`, `odp`, `csv`, `tsv`, `rtf`, `txt`, `tex`, `epub`, `json`, `xml`, `html`, `htm`, and Apple iWork formats.

![ax files: the files in the graph](/screenshots/cli-files-list.png)

Doc inventory (counts by extension, grouped into markdown / office / PDF) is **auto-injected on every turn** via the `<ax_index>` block in `ax_preflight`, and available on demand via `ax status` or `ax_status`.

![ax status --help](/screenshots/cli-help-status.png)

## Querying it

- **Search** symbols by name (FTS5).
- **Callers / callees** walk the call graph one hop at a time.
- **Impact** computes the transitive radius affected by a change.
- **Explore** returns source for several related symbols grouped by file, plus the call path among them, in one call.

See the [CLI](/reference/cli/) and [MCP Server](/reference/mcp-server/) references for how to run these. In [ax-admin](/guides/remote-admin/), the **Search**, **Nodes** and **Explore** pages do the same for a connected environment.

![ax path](/screenshots/cli-run-path.png)
