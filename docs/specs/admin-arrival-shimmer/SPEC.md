# SPEC: a light that sweeps the text of a new row (ax-admin)

Status: **approved** by Gary Wenneker on 2026-11-29 ("Approve spec")
Tier: 2 (visual behavior, browser only)
Scope: `crates/ax-admin/web-ui` and one line in the remote admin guide. No server, MCP, CLI or Rust change. Old ax (`crates/ax-web`) is not touched.

## Goal

When a row arrives in the remote admin while you are looking at the list, a
highlight sweeps its text once from left to right, the way a line of text
shimmers in Cursor and Claude. Rows that were already there do not move.

## Decisions (open for veto)

| # | Decision | Reason |
|---|---|---|
| D1 | The first list is the Call log (`#/logging`). It is the only list in ax-admin where rows arrive by themselves (it reloads every 15 s). | The Overview, Usage and Sessions lists reload too, but show totals or a top 3, not a stream of rows. Say so if you want it there as well. |
| D2 | A row is "new" when its call id was not in the previous answer for the same filter and the same page. The first load, another tool filter, and Older/Newest mark nothing. | Only what arrived while you watched should shimmer. |
| D3 | The Result switch (All calls, Only failed, Only saving) does not change what counts as new: it is decided on the unfiltered answer. | The switch hides rows; it does not make them arrive. |
| D4 | The sweep is on the text, not on the row background. The text starts dimmed (45%), a bright band in the accent color passes from left to right, and behind the band the text has its normal color. One pass, then the row looks like every other row. | This is the Cursor/Claude look. Each cell keeps its own color (dim hint, green saved, red failed). |
| D5 | The band crosses the window in 1100 ms as one band over the whole row. The gradient is anchored to the window (`background-attachment: fixed`), so every cell shows its slice of the same band. Revised on 2026-11-29; see Revisions. | One band, no JavaScript measuring widths. |
| D6 | The status dot, the duration bar and the row background are not part of the sweep. Nothing moves or resizes. | No layout shift. |
| D7 | With "reduce motion" switched on there is no sweep. The tool name of a new row shows in the accent color and returns to normal with the other rows. | Same as all other motion in ax-admin; the arrival is still visible. |
| D8 | The mark lasts 1800 ms, then the row has no trace of it. Opening a row, hovering it and the selected look work during the sweep. | A mark that stays would replay on every re-render of the row. |
| D9 | Which ids are new is a pure function in `logModel.ts` (`arrivedIds`). The page holds the previous ids in a ref and the mark in state. CSS does the sweep: one keyframe set, one rule block. No dependency. | Testable without a browser; same shape as the other models. |

## Revisions

- 2026-11-29, D5, approved by Gary Wenneker ("Yes, both"): the first approved text had each column sweep for 600 ms, starting 60 ms after the column to its left. In the browser that gave a ripple per cell, not one band. Anchoring the gradient to the window gives one band. A browser that does not anchor a text-clipped background sweeps every cell at the same time instead.

## Scenarios

```gherkin
Scenario A1: first load
  Given the Call log opens
  When the first answer is shown
  Then no row has the class "is-arrived"

Scenario A2: a call arrives
  Given the Call log shows calls 1..3
  When a reload answers with calls 1..5
  Then the rows of calls 4 and 5 have the class "is-arrived"
  And the rows of calls 1..3 do not
  And an animation named "arrive-sweep" runs once on the text cells of rows 4 and 5

Scenario A3: the mark ends
  Given rows 4 and 5 have "is-arrived"
  When 1800 ms have passed
  Then no row has "is-arrived"

Scenario A4: another list is not an arrival
  Given the Call log shows the newest calls
  When the user presses Older, Newest, Show, All tools or a tool name
  Then no row has "is-arrived"

Scenario A5: the Result switch
  Given call 5 arrived and failed
  When the user switches to "Only failed" within 1800 ms
  Then the row of call 5 is still the only one marked

Scenario A6: reduced motion
  Given the system asks for reduced motion
  When a call arrives
  Then no animation runs on its row
  And its tool name has the accent color while the row is marked
```

## Unit tests (`src/logModel.test.ts`)

| Test | Input | Expected |
|---|---|---|
| U1 | `arrivedIds(null, [1,2,3])` | empty set |
| U2 | `arrivedIds({1,2,3}, [5,4,3,2,1])` | `{4,5}` |
| U3 | `arrivedIds({1,2,3}, [3,2,1])` | empty set |
| U4 | `arrivedIds({1,2,3}, [])` | empty set |
| U5 | `arrivedIds({4,5,6}, [3,2,1])` (every row unknown) | `{1,2,3}`; the page avoids this case by passing `null` for another filter or page (A4) |

## Must not change

- The rows, columns, order and texts of the Call log; `data-testid="call-log"` and `.log-row`.
- The existing `stagger-in` of rows on first load and the opening of a row.
- The 15 s reload, the filter, Older/Newest.
- Text contrast after the sweep: the text returns to exactly its normal color.
- No other page changes.

## Checks

| Layer | Command (in `crates/ax-admin/web-ui`) |
|---|---|
| Unit tests | `npm test` |
| Types | `npm run typecheck` |
| Mutants | by hand on `arrivedIds`: return all ids; ignore `previous`; return ids that were seen. Each must fail a test. |
| Real run | Vite dev server against the running admin; watch a call arrive; screenshot. Reduced motion checked by emulation. |
| e2e | `npm run test:e2e` is not run: it needs a built admin binary. Scenario A2 is checked by hand in the browser. |

Coverage and lint: the web-ui has no coverage tool and no linter configured; not added.

## Setup plan

- Files changed: `src/logModel.ts`, `src/logModel.test.ts`, `src/pages/logs.tsx`, `src/styles/shell.css`.
- Docs: one sentence in the remote admin guide on the site (Call log section).
- No new dependency. No commit until you ask.
- Work happens in this checkout (it already holds your uncommitted changes); no worktree.
- Builds: the unit tests and the type check write no build output. The release rebuild of ax-admin (so port 58784 shows it) is asked separately after the work.
