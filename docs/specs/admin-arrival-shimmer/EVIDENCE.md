# EVIDENCE: a light that sweeps the text of a new row (ax-admin)

Spec: `docs/specs/admin-arrival-shimmer/SPEC.md`, approved by Gary Wenneker on 2026-11-29 ("Approve spec").
Source state: working tree on `f03788e4` (main), uncommitted. Node v26.13.1.
Tier: 2.

## What changed

| File | Change |
|---|---|
| `crates/ax-admin/web-ui/src/logModel.ts` | `arrivedIds(previous, entries)` |
| `crates/ax-admin/web-ui/src/logModel.test.ts` | one test, cases U1 to U5 |
| `crates/ax-admin/web-ui/src/pages/logs.tsx` | previous ids per list in a ref, the mark in state for 1800 ms, class `is-arrived` on the row |
| `crates/ax-admin/web-ui/src/styles/shell.css` | the `arrive-sweep` rule block and its reduced-motion form |
| `site/src/content/docs/guides/remote-admin.md` | one sentence under the Call log screenshot |

## Scenarios

| Scenario | Checked by | Result |
|---|---|---|
| A1 first load marks nothing | U1; the page passes `null` when no answer for this list was seen | pass (unit) |
| A2 a call arrives | U2 for the ids; the sweep itself in the browser (below) | pass (unit + CSS in browser); the page wiring was not run in a browser |
| A3 the mark ends after 1800 ms | code: one `setTimeout(ARRIVED_MS)` with cleanup | unverified by a test |
| A4 another list is not an arrival | code: the ref is keyed by tool and page cursor; U5 shows why the key is needed | unverified by a test |
| A5 the Result switch | code: `arrivedIds` gets the unfiltered `page.entries` | unverified by a test |
| A6 reduced motion | the reduced-motion rules applied in the browser without the media query: 0 animations, tool name `rgb(185, 255, 106)` = `--accent-text` `#b9ff6a`, unmarked row `rgb(205, 212, 201)` | pass for the rules; the media query itself was not emulated |

## Layers (one fresh run after the last edit)

| Layer | Command | Result |
|---|---|---|
| Unit tests | `npm test` in `crates/ax-admin/web-ui` | 262 tests, 262 pass, 0 fail |
| RED | the new test against a stub that throws | failed with `not implemented` before the implementation |
| Types | `tsc` 5.9.3 from `crates/ax-web/web-ui/node_modules` with a scratch config that points the admin sources at those type packages | exit 0, 0 errors |
| Mutants (by hand, each restored) | `previous === null` returns every id; the `has` check removed; the `has` check inverted | 3 of 3 killed |
| Real run | CSS block injected into the running admin on `http://127.0.0.1:58784/#/logging`, class set on three rows, animations frozen at 380 ms | the band shows in the accent color, cells to its right are dimmed, cells to its left have their own color; dot and duration bar unchanged |

## After the D5 revision (approved "Yes, both", 2026-11-29)

The sweep is now one band anchored to the window, 1100 ms; the per-column delays are gone.

| Layer | Command | Result |
|---|---|---|
| Build | `cargo build --release -p ax-admin` (runs `npm ci` and `npm run build`, which runs `tsc` 5 and Vite) | exit 0; `target-dev/release/ax-admin`, bundle `index-BA7Zzt7K.css` holds `arrive-sweep` |
| Real run | the new build on `http://127.0.0.1:58784/#/logging`, a MutationObserver counting marked rows for 35 s | first paint: 0 rows marked. Reloads at 17.1 s and 31.7 s each marked the 1 call that arrived, with 14 `arrive-sweep` animations on its row; the mark was gone 1.9 s later each time (A2, A3). At 1.8 s the fresh answer replaced the cached one and marked the 3 calls that were not in it. |
| One band | the same CSS injected before the build, frozen at 550 ms | cells left of the band in their own color, the band in the accent color, cells right of it dimmed, on one line across the row |

Unit tests and mutants above were run before this CSS-only revision; `arrivedIds` and the page did not change after it.

## Not run, and why

- A4 and A5 have no automated test; they follow from the keyed ref and the unfiltered input.
- The reduced-motion media query itself was not emulated; its rules were applied by hand (A6).
- `npm run test:e2e`: not run.
- Coverage and lint: no tool is configured in the web-ui.
- Review by a second reviewer: not done; one self-review pass, one finding fixed (a failed row keeps its red tool name under reduced motion).

## Known limits

- A browser that does not anchor a text-clipped background to the window sweeps every cell at the same time. Checked in Chromium only.
- A browser tab that was open before the restart keeps the old bundle until it is reloaded.
