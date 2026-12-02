# SPEC: restore the original Architecture visualization (ax-admin)

Status: **draft**, waiting for the owner's review. Capture is not approval.
Tier: 2 (visual behaviour and one additive MCP tool)
Scope: `crates/ax-admin/web-ui` (Architecture page) and `crates/ax-mcp` (new
`ax_graph` tool). The Command Center (`crates/ax-web`) is read only (rule
`slim-ax-only`): its code was read and taken over, never changed.

This spec is the reference for every later change to the Architecture page.

## 1. What the original was

| Question | Finding |
|---|---|
| Where it lived | Command Center → **Graph** page, `crates/ax-web/web-ui/src/pages/Graph.tsx`. There was no page called "Architecture" in the full ax; the admin's Architecture page is its successor. |
| Introduced | `437b04ee` (2026-07-14) "Add architecture insights, graph visualization, and streaming graph load". |
| Last version (leading) | `6acb9d2b` "Fix web-ui-120 …" — the file is unchanged since; it is the version on `main`. Fixes before it that shape behaviour: `a0f218ca` (stop redrawing once the selection pulse ends), `5db01624` (drop graph answers older than the newest load), `0e99c1b9` (back to the live graph after an as-of snapshot), `6576ffa0` (every stream ends in done or error), `8d08c76a` (e2e waits for the layout). |
| How it was lost | `9ceac246` (2026-11-28) "Rebuild the remote admin around pillars": `crates/ax-admin/web-ui/src/pages/architecture.tsx` was written from scratch as a community map (one node per Leiden community, hand-written `forceLayout.ts`) fed by `ax_insights`. The Graph page was not ported, and the admin had no way to read nodes and edges. |
| Rendering | One `<canvas>`, 2D context, device-pixel sized, drawn in world space (zoom scales nodes, links and labels). |
| Layout | `d3-force`: many-body charge (`distanceMax 900`), link force with strength divided by the smaller end degree, `forceX/forceY` centring, collide at radius + 14; `alphaDecay 0.0228`, `velocityDecay 0.4`. Every node starts in one tight cluster at the centre (`seedCluster`) and the simulation spreads it ("Obsidian start"). Settle-then-stop: no frames once the simulation ends. |
| Nodes | Circle, radius `min(2.5 + √degree·0.6, 12)` × node size; docs are amber (`#e0b341`) squares; domain view: domain = rounded rect 26×16, flow = square, step = circle. Colour = Leiden community from a 16-colour palette (light theme mixed to 3:1 against the panel). |
| Edges | Solid = extracted, dashed `[4,3]` = inferred, dotted `[1,3]` = ambiguous. Optional arrows. Edge stride above a per-density budget (350 … 2000 drawn). |
| Labels | Screen-space, fixed size, fade by zoom (`textFadeThreshold`), greedy overlap-free placement by priority (focus first, then degree). |
| Interaction | Hover: node turns accent, its neighbourhood stays lit, the rest dims to 0.15. Click (< 8 px move): select; detail blade; a ring pulses three times (1.6 s) and then the canvas is idle. Drag a node (pins `fx/fy`, reheats `alphaTarget 0.3`). Pan by dragging the background, wheel zoom 0.15–10× around the pointer, pinch zoom, touch drag. "Show selection" recentres. |
| Toolbar | Structure / Domain tabs; System select (replicated origins); "N of M nodes · E edges"; search; Kind and Community filters (filters hide, search dims); match count; Density slider (50 … 600 nodes, default 100); As-of slider (graph history); Export (JSON, DOT, GraphML, GEXF, Cypher, Mermaid, PlantUML) with Copy and Download; Recompute communities. |
| Canvas tools | Insights (tour panel: communities, god nodes, suggested questions), Show selection, ⚙ Settings (Obsidian-style: Filters, Groups, Display, Forces, Animate, Reset). |
| Legend | Bottom-left: communities (click to filter), edge styles, node shapes. |
| Live | `useLive('graph')`: new nodes merge in without resetting layout or camera, near a linked node; each gets a spark (rings + core) and, when off-screen, an edge marker; "N new nodes" notice. |
| Styling | `.graph-*`, `.detail-*`, `.edge-*` rules in `index.css`, `controls.css`, `mobile.css`, `portal.css` and `styles/*.css`; both shipped themes ran the `portal` layout. |

## 2. Decisions (open for veto)

| # | Decision | Reason |
|---|---|---|
| D1 | The admin's Architecture page gets three views: **Map** (the restored Graph page, default), **Insights** (the newer lists: stats, communities, god nodes, surprising links, detail) and **Report** (unchanged). | Restores the original as the main view without losing newer architecture information. |
| D2 | The Map is the original code, taken over file by file into `crates/ax-admin/web-ui/src/graph/` (page, settings panel, onboard panel, node detail, source viewer, blade resize, select, mobile sheet, and the `graph*`/`live`/`domainLayout` libraries). Changes are limited to imports, strict-mode type assertions (`!`), and the data adapter. | "The historical implementation is leading"; no reinterpretation. |
| D3 | Data comes through one new, additive MCP tool, `ax_graph` (actions `slice`, `as_of`, `recent`, `domain`, `export`, `node`), written anew in `crates/ax-mcp/src/graph_view/` from the Command Center queries. Read-only; listed for the context grant of the remote server. No existing tool or contract changes. | The admin only talks MCP; no existing tool returns nodes and edges. Demonstrable need. |
| D4 | `graphApi.ts` adapts: the one `ax_graph` answer is replayed in the original stream batches (200 nodes, 800 edges, one batch per frame), so the build-up and the loading percentage look as before. | The remote admin has no SSE channel. |
| D5 | Live updates: the change feed is replaced by a 4 s poll of `ax_graph action=recent` (fingerprint-gated on the server); only when nodes were created does the original live merge run. | The remote admin has no push channel; an unchanged index costs one small query. |
| D6 | The newer `ArchMap` canvas and `forceLayout.ts` are removed; Insights keeps its lists and detail. | One graph engine (no duplicate engines without need). |
| D7 | Styles are the original rules, scoped under `.arch-graph`, with the `portal` layout resolved. Colours come from the admin theme tokens (same names); the admin's fonts and shared `.btn` styles apply. | Fidelity of the visualization; the surrounding chrome stays the admin's. Veto D7 if the toolbar buttons and font must also be the Command Center's. |
| D8 | Source in the node detail comes from the index's source store (`ax_context::source_store`), with the same ±3 line context and 500 line cap; the Command Center read the file from disk. | The remote server may not share a disk with the admin. |
| D9 | New dependencies in the admin UI: `d3-force` (and `@types/d3-force`), `highlight.js` — the original's own. | Same layout and highlighting as the original. |

## 3. Data contract: `ax_graph`

| Action | Parameters | Answer |
|---|---|---|
| `slice` (default) | `limit` (default 600, max 3000), `origin`, `recompute` | `{ nodes[{id,name,kind,file_path,community_id,community_label?,degree}], edges[{source,target,kind,confidence?}], total_nodes, truncated, systems[{origin,node_count}] }`; communities are computed first when none exist. |
| `as_of` | `at` (unix ms), `limit` | Same shape, nodes valid at `at` from `graph_node_versions`. |
| `recent` | `since` (unix ms), `limit` (max 200) | Same shape, nodes created since `since` (in-process node tracker). |
| `domain` | — | `.ax/domain-graph.json`, validated; empty overlay when absent. |
| `export` | `format`, `limit`, `origin` | `{ filename, contentType, nodes, edges, truncated, content }`. |
| `node` | `id` | `{ node{…}, callers[≤50], callees[≤50], source{path,from,to,total_lines,lines[{no,text}]} | {error} }`. |

## 4. Scenarios

```gherkin
Scenario R1: views
  Given an environment whose ax has ax_graph
  When I open Code → Architecture
  Then Map is selected, and Insights and Report are available

Scenario R2: the original chrome
  Then the toolbar shows Structure/Domain, "N of M nodes · E edges", search, Kind, Community,
       Density (100 nodes), As of, Export, Recompute communities
  And the legend shows Communities and the extracted/inferred/ambiguous edge styles

Scenario R3: layout
  When the graph has loaded
  Then the nodes start in one cluster, spread out, and the layout comes to rest (data-settled=true)

Scenario R4: hover — the node is marked (data-hover) and its neighbourhood stays lit
Scenario R5: select — a click opens the detail blade (kind, file, signature, source, callers, callees)
             and "Show selection" appears
Scenario R6: idle — after the selection ring's three pulses the canvas stops redrawing
             (under reduced motion it never pulses)
Scenario R7: settings — ⚙ opens Filters, Groups, Display, Forces (Repel 10, Link distance 250);
             an outside click closes it; values persist in the browser
Scenario R8: insights and filtering — Insights opens the tour; a legend community filters the canvas
Scenario R9: export — Download saves graph.json of the density slice and reports its size
Scenario R10: domain — the Domain view draws .ax/domain-graph.json, or says there is none
Scenario R11: visual regression — the settled map matches the recorded baseline (2% tolerance)
Scenario R12: Insights keeps the newer lists, with no second graph canvas
Scenario R13: live — a node created by indexing appears without a reset, with a spark and a notice
Scenario R14: no connection or an older ax — the Map says ax_graph is missing; nothing breaks
```

## 5. Validation

| Check | Where | State |
|---|---|---|
| Original identified | §1 | done |
| Unit tests (adapter, stream batching, as-of, probe, live sparks) | `src/graph/*.test.ts` in `npm test` | 23 passing |
| Type check (strict admin settings) | `tsc --noEmit` | clean for the graph code |
| Rust tests of `ax_graph` | `cargo test -p ax-mcp --test graph_view` | 2 passing; `remote_admin` lists `ax_graph` for the context grant |
| E2E + visual regression R1–R12 | `e2e/admin.spec.ts`, "architecture map R1-R9" | passing against the recorded baseline `architecture-map-darwin.png` (2026-12-02) |
| Node animation (R3) | probe sampling on a 100-node index | nodes start in one cluster (mean radius 27 px), spread to 126 px within 0.4 s, rest at 149 px; settled and idle after about 9 s |
| R10 on a fresh project | e2e | `ax init` seeds `symbol references symbol`; the original validator reports the self-loop, as the Command Center did |
| R13 live merge | unit tests only | not in the e2e |
| Side-by-side screenshots, same data | §6 | not done |
| Performance | same per-density budgets and settle-then-stop as the original; R6 checks idle | R6 passing |

## 6. Side-by-side comparison

`ax web` may not be started (rule `slim-ax-only`). The original is shown by
serving `crates/ax-web/web-ui` with its own Vite dev server, read only, with
`/api/graph*`, `/api/insights`, `/api/node/*`, `/api/source` and
`/api/domain-graph` answered from the same `ax_graph`/`ax_insights` of the same
environment. Both pages then draw the same graph data; screenshots of both at
the same density, the same viewport and after the layout settles go to
`docs/specs/architecture-restore/screenshots/`.
