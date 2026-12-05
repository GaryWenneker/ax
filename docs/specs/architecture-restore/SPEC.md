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

## 7. Redesign of the Map (2026-12-02, draft revision)

The owner asked for a page that does not scroll, communities shown another
way, and a redesign of the page. This revision changes the Map's frame; the
canvas, its forces, hover, selection, blade, settings and export stay the
original code.

| # | Decision | Why |
|---|---|---|
| D8 | On the Map the page fills the window (`page--fill`) and never scrolls; title and view switch share one row, without a subtitle. Below 900 px the page scrolls as before. | "I don't want that page to scroll." |
| D9 | A communities rail on the left (`GraphRail.tsx`) replaces the floating legend and the Insights tour panel on a desktop. It lists every community largest first, with swatch, name, hub, size (shown/total) and a size bar; a click shows only that community, a second click or "Show all" shows all. Hubs, "Ask an agent" and the key sit below it in collapsed sections. "Hide panel" closes the rail and brings the floating legend back. | "Communities must be different": the old legend showed index labels in a small overlay. |
| D10 | A community is named after the folder most of its loaded members live in (`communityNames.ts`): the deepest folder up to two levels holding at least 60%, else the two largest top folders joined by "+", else the index label. Repeated names get their hub ("ax-web · map"). | Index labels are symbol names ("push", "len") that say little. |
| D11 | The toolbar is one row on a desktop: view switch, node count, search, kind, density, and a More menu holding As of, Export, Download and Recompute communities. | The toolbar wrapped to three rows. |
| D12 | The graph caller is set during render and no longer cleared on unmount. | Under React StrictMode the map's effects ran before the page's and found no caller ("Not connected to an environment"). |

Scenario R8 now reads: a community in the rail filters the canvas, and the
rail can be hidden and shown. Phone widths keep the original legend and the
Community select in "Graph controls".

Validation of this revision:

| Check | State |
|---|---|
| `communityNames.test.ts` (6 tests) and the whole `npm test` | 397 passing |
| `tsc --noEmit` | clean |
| Browser, 1440×900 and 1280×800, against the owner's environment | no page scroll (`scrollHeight == clientHeight`), toolbar one row (50 px), rail filter and More menu work, outside click closes More |
| Browser, 375×812 | scrolls as before; legend and Graph controls |
| e2e R2/R8/R9 updated for the rail, the no-scroll check and the More menu | not run yet |
| Visual baseline `architecture-map-darwin.png` | must be re-recorded (`--update-snapshots`); the frame changed on purpose |

## 8. Smooth on slow laptops, one header, a Domain view without an agent (2026-12-02, draft revision)

The owner asked that the map's animation stays good and fast on slower
laptops, that the Domain view fills itself in ax instead of through an agent,
and pointed at two headers with the same text.

| # | Decision | Why |
|---|---|---|
| D13 | A frame governor (`graph/frameGovernor.ts`) paces the layout. It counts the layout steps a 60 Hz machine would have taken since the animation started and adds the missing ones each frame, within an 8 ms step budget (at most 6 extra). The map therefore comes to rest in the same wall-clock time on a slow machine. After a pause of more than 250 ms the count starts anew, so a drag never "catches up". | Before, one step per frame: at 20 fps the layout took three times as long. |
| D14 | While nodes move on a slow machine (draw over 9 ms or frames over 24 ms), the map draws lighter: no dashes on plain edges, half the edges (at most 300 at the lowest level), no arrows at the lowest level, and only the labels in focus. The thresholds have a gap, so the level does not flicker. When the layout rests, it is drawn once more in full. | Drawing is the cost that grows on a slow laptop. |
| D15 | Edges are gathered per style and stroked once per style, with highlighted edges last. Label widths are measured once per text (`LabelWidths`). | One `stroke` and `setLineDash` per edge, and `measureText` per label per frame, cost the most. |
| D16 | On the Map the page's own eyebrow and title are visually hidden (kept for screen readers); the top bar already says "Code · Architecture". | Two headers with the same text. |
| D17 | `ax_graph action=domain` returns a saved `.ax/domain-graph.json` only when it holds at least one flow. Otherwise ax builds the overlay from the index (`graph_view/domain_auto.rs`), deterministic and without an LLM. Domains are areas of the code (first meaningful folder), at most 12. Flows are entry points, at most 4 per domain, ranked by the code they reach: functions nothing calls that call at least two others, and routes. Steps are a flow's direct callees in call-site order, at most 6, without helpers (a name defined 6 or more times, or a function called from 30 or more places). Cross-domain edges link domains whose flows step into each other. Tests are left out by path and, for Rust tests inside source files, by `#[test]`/`#[cfg(test)]`. A file that fails validation (the `ax init` seed's `symbol references symbol` self-loop) is skipped with a `note`. The answer carries `generated: true`. | "I want this to go automatically in ax, not that I have to ask the agent." |
| D18 | The Domain layout puts a flow's steps on its row, left to right, and the view opens fitted to the width at the top. A note under the map says whether ax built it or a saved file is shown. | The stacked column was unreadable at the size a generated map has. |

Validation of this revision:

| Check | State |
|---|---|
| `frameGovernor.test.ts` (7), `domainLayout.test.ts` (1), whole `npm test` | 405 passing |
| `tsc --noEmit` | clean |
| Browser, simulated slow laptop (a busy loop of 40 ms and of 90 ms per frame), "Animate" in settings | rest after 5.0 s at full speed, 5.1 s at about 23 fps (100 nodes) and 5.1 s at about 10 fps (300 nodes, 4,592 edges); full drawing after rest |
| `cargo test -p ax-mcp --test graph_view` | 3 passing (generated overlay, call order, same output twice; saved map wins; broken and seed-only files fall back) |
| `cargo test -p ax-mcp --lib domain_auto` | 3 passing (areas, tests by path, Rust tests in source files) |
| Generator on the ax index itself (copy of `.ax/ax.db`, debug build) | 265 nodes, 257 edges in 0.6 s; flows such as `run_stdio_server`, `call_tool` and `apply_and_index` |
| Browser, Domain view with that output | readable rows per flow, "Built by ax" note |
| e2e R10 updated (built map or "No entry points found") | not run yet |
| The `ax init` seed's self-loop itself | not changed: the seed is skipped with a note, not repaired |


## 9. One header with the views in the toolbar, an outline Domain view (2026-12-03, draft revision)

Asked by the owner on 2026-12-03: two headers still showed; the top bar stays, and Map, Insights and Report move in with the other filters. The Domain view looked odd.

| # | Decision | Reason |
|---|---|---|
| D19 | The Architecture page has no page hero on any view. The top bar names the page. Map, Insights and Report are a segmented switch at the start of the map toolbar; on Insights and Report a one-row toolbar holds the switch, a one-line hint and Refresh. Supersedes D8's "title and view switch share one row" and D16. | "The top one stays; the other puts Map, Insights and Report in with the filters." |
| D20 | The Domain view is an outline: a domain on its own row with its label to the right, its flows indented on the rows below, joined by an elbow line, and each flow's steps on its row as a chain (flow → step 1 → step 2) in columns as wide as their longest label. It opens at zoom 1 from the top left and pans. Cross-domain links are not drawn on it. Kind, Density, As of and Export are hidden in this view; More keeps Reload overlay. The "Built by ax" note moves to the foot of the legend. Supersedes D18's layout. | Labels overlapped, a fan of lines ran through every step, the cross-domain links drew a line down the whole map, and the note covered the map. |
| D21 | Canvas labels use the resolved `--font-mono` stack. A canvas cannot read `var(...)`, so labels fell back to the default font and measured widths did not match the drawn text. | Labels sat over the nodes they belonged to. |
| D22 | The map toolbar may wrap to a second row when the map is narrower than its controls; the right group then starts the new row. | The search field slid over the Structure/Domain switch beside the sidebar at 1100 px. |

Validation of this revision:

| Check | State |
|---|---|
| `domainLayout.test.ts` (3), whole `npm test` | 477 passing |
| `tsc --noEmit` | clean |
| Browser (Vite dev against the owner's admin on 58784), 1600×900 and 1100×700 | one header on Map, Insights and Report; Domain view reads as an outline; toolbar wraps without overlap; no console errors |
| Rebuilt ax-admin binary | not built yet: waits for the owner's yes |

| # | Decision (2026-12-03, draft, added after the owner tried section 9) | Reason |
|---|---|---|
| D23 | A click on a node in the Domain view opens a small card (280 px) beside that node instead of the detail panel that took the whole map. The card shows the name, the kind, the location or summary, and "Show in Structure", which opens the node's source in the Structure view. It follows the node through pans and zooms, flips to the side that has room, and closes on ×, Escape or a click on empty canvas. The old "Linked code" list of raw node ids is gone. | "When I click in the domain I land on this page. Can't I just see it in a small window? It is rather limited." |
| D24 | The selected node keeps its own shape. Its selection is drawn in that shape: a glowing outline just outside the node that breathes slowly (2.6 s), and a dotted outline further out whose dots orbit counter-clockwise (one lap in 4.2 s). On selection the dotted outline closes in from wide (0.42 s). This lasts for as long as the node is selected, redrawn at about 30 frames a second; under reduced motion it is drawn once and holds still. Replaces the round pulse ring that played three times and then stood still. | "The selected node must keep its shape, not suddenly become a circle. I want a clear animation that lasts while it is selected; not a sonar pulse." |
| D25 | The selection is louder: the node's shape, grown, is filled with a breathing accent halo; the glowing outline is thicker with a stronger glow; a dashed outline turns clockwise around it, and the dotted outline further out (larger dots, in the highlight ink) turns counter-clockwise. Both outer outlines close in on selection. The selected node's label moves below the rings. Extends D24. | "The animation works, but I would like it a bit flashier." |
| D26 | File and doc nodes with a known file type are drawn as a page badge in that type's colour (TypeScript blue, Rust copper, Markdown blue-grey, …) with the type's short label (TS, TSX, RS, MD, JSON, …) once it is readable on screen, instead of the plain hexagon or page. File nodes are at least radius 6 so the label fits. The legend lists the file types on the map under "File types". Unknown types keep their kind shape. The map lives in `src/graph/fileTypes.ts`. | "Nice, usable icons for documents: a TypeScript file gets its own node icon instead of a standard doc." |
