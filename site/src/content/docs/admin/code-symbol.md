---
title: "Symbol"
description: "Source, callers, callees and impact of one symbol."
---

Code > Symbol shows one symbol: its source, who calls it, what it calls and what a change would touch. It needs `ax_node`, `ax_callers`, `ax_callees` and `ax_impact`.

![ax node: a symbol with its source, callers and callees](/screenshots/cli-node.png)

## Source

The source with its file and lines, and the neighbourhood graph beside it.

![A symbol with its source](/screenshots/ax-admin-page-code-symbol.png)

## Callers and callees

Who calls the symbol, and what it calls.

![The callers of a symbol](/screenshots/ax-admin-page-code-symbol-tab-callers.png)

![The callees of a symbol](/screenshots/ax-admin-page-code-symbol-tab-callees.png)

## Impact

The symbols, links and files a change reaches, up to three steps out.

![The impact of a change](/screenshots/ax-admin-page-code-symbol-tab-impact.png)

## On a phone

Symbol at phone width.

![Symbol at phone width](/screenshots/ax-admin-page-code-symbol-phone.png)

**Related:** [The knowledge graph](/core-concepts/knowledge-graph/) · [Search](/admin/code-search/)
