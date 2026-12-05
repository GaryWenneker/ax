---
name: domain
description: Refine the business-domain overlay (domains, flows, steps) of the ax-admin Architecture map by saving a curated .ax/domain-graph.json; without one, ax builds the overlay itself from the call graph. Use when the user asks about business logic, domain view, process flows, or understand-domain.
triggers: ["domain", "business logic", "business process", "understand-domain", "domain graph", "process flow"]
tags: ["graph", "domain", "onboarding"]
priority: 70
group: architecture
---
# Domain overlay (curated)

The structural knowledge graph in `ax.db` stays deterministic (tree-sitter, no LLM). The Domain view of the ax-admin Architecture map is never empty: without a saved overlay, ax builds one from the index (areas of the code as domains, entry points as flows, their first calls as steps). This skill writes a **curated** overlay with business names instead. A saved `.ax/domain-graph.json` that contains at least one flow replaces the built one; a file without flows, or one that fails validation, is ignored and the built map is shown with a note.

Do **not** insert domain nodes into the SQLite index. Do **not** call `/understand-domain` from Understand-Anything. Write `.ax/domain-graph.json` (or `PUT /api/domain-graph`).

## When to use

The user wants to **see business logic** (payments, login, onboarding) rather than Leiden communities. Communities are code coupling; this overlay is a human/agent interpretation.

## Workflow

1. Call `ax_insights` (and `ax_explore` / `ax_search` for entry points: HTTP routes, CLI commands, handlers).
2. Group the system into **domains** (bounded contexts), **flows** (user or system processes), and **steps** (ordered actions). Link steps to existing graph node ids when you know them (`codeNodeIds`).
3. Write `.ax/domain-graph.json` with this shape (camelCase):

```json
{
  "version": 1,
  "nodes": [
    {
      "id": "domain:auth",
      "kind": "domain",
      "name": "Authentication",
      "summary": "Sign-in, sessions, tokens.",
      "codeNodeIds": []
    },
    {
      "id": "flow:login",
      "kind": "flow",
      "name": "Login",
      "summary": "User signs in and receives a session.",
      "codeNodeIds": []
    },
    {
      "id": "step:verify",
      "kind": "step",
      "name": "Verify credentials",
      "codeNodeIds": ["function:src/auth.rs:verify"]
    }
  ],
  "edges": [
    { "source": "domain:auth", "target": "flow:login", "kind": "contains_flow" },
    { "source": "flow:login", "target": "step:verify", "kind": "flow_step", "order": 1 }
  ]
}
```

Allowed node kinds: `domain`, `flow`, `step`.  
Allowed edge kinds: `contains_flow`, `flow_step`, `cross_domain`.  
Every edge endpoint must be a node id. Max 2000 nodes / 5000 edges.

4. Tell the user to open ax-admin → **Architecture** → **Map** → **Domain**. It says "Saved map" when your file is used; an invalid file is reported in a note under the built map.

## Rules

- Overlay only — never replace or rewrite `ax.db`.
- Prefer a small, teachable graph (a handful of domains) over dumping every function as a step.
- If you cannot map a step to a symbol, omit `codeNodeIds` rather than inventing ids.
- Re-run this skill after large refactors: a saved overlay does not follow `ax sync`. Delete the file to go back to the overlay ax builds, which follows the index.
