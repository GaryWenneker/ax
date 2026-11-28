# SPEC: a light that laps the border of a focused text box (ax-admin)

Status: **approved** by Gary Wenneker on 2026-11-27 ("Approve spec")
Tier: 2 (visual behavior, browser only)
Scope: `crates/ax-admin/web-ui` and one line in the remote admin guide. No server, MCP, CLI or Rust change.

## Goal

When the cursor enters a text box anywhere in the remote admin, a highlight
travels once around its border and then settles into the normal focus look.
The same effect on every text box, so it reads as one habit of the interface.

## Decisions (open for veto)

| # | Decision | Reason |
|---|---|---|
| D1 | Scope is ax-admin only. The Command Center (`ax web`) and the website are not changed. | The request followed the accent work in the remote admin. Say so if you also want it there. |
| D2 | "Text box" is every `<input>` you type in (text, search, url, password, number, and so on) and every `<textarea>`. Selects, checkboxes, radios, switches and buttons are not included. | You place a cursor only in those. |
| D3 | One lap, 900 ms, clockwise, starting at the top left, easing out. It plays on every focus: click, Tab, and a field that takes focus when a dialog opens. | Long enough to see, short enough not to wait for. |
| D4 | The light is the accent color with a brighter head and a fading tail. It follows the accent chosen under Settings → This browser. | One color language. |
| D5 | The light runs on the border itself, at the border's own width and corner radius. Nothing moves or resizes. After the lap the field shows its existing focus style. | No layout shift; the focus indicator stays as it is. |
| D6 | A text box that sits inside a bordered field (the search fields, the settings filter, the ask boxes, the command palette) laps the border of that field, not of the bare input inside it. | The field is what looks like the text box. |
| D7 | With "reduce motion" switched on in the system, there is no lap; the focus style appears at once. | Same as all other motion in ax-admin. |
| D8 | CSS only: a registered `--focus-lap` angle, one keyframe set, one rule. No JavaScript, no new component, no dependency. | The existing `.border-run` does the same for "running". |

## Scenarios

```gherkin
Scenario F1: a plain text box
  Given any page with a text input that has its own border (class settings-input, stg-input, capture-input, drawer-textarea, ...)
  When it receives focus
  Then an animation named "focus-lap" runs on that input, once, for 900 ms
  And during it the border shows a conic gradient in the accent color
  And when it ends the input has its normal focus border and ring

Scenario F2: a text box inside a bordered field
  Given a search field, the settings filter, an ask box, the code search, the "open symbol" box or the command palette
  When the input inside receives focus
  Then "focus-lap" runs on the bordered field, not on the input

Scenario F3: everywhere (browser story sweep)
  For each of these pages: connect screen, Overview, Rules, Capture, Search, Symbol, Explore, Files, Vault, Call log, Usage, Settings, Tools, the Connections form, the command palette
  For every visible <input> of a typing kind and every <textarea> on it
  When it receives focus
  Then "focus-lap" runs on it or on an ancestor
  And the element it runs on has a border wider than 0

Scenario F4: once per focus
  When the lap has ended and the field keeps focus
  Then no "focus-lap" animation is running
  When the field loses focus and gets it again
  Then the lap runs again

Scenario F5: not on other controls
  When a select, checkbox, radio, switch or button receives focus
  Then no "focus-lap" animation runs

Scenario F6: accent
  Given the accent is Violet
  Then the lap's gradient computes with #b9a2ff

Scenario F7: reduced motion
  Given prefers-reduced-motion: reduce
  When a text box receives focus
  Then no "focus-lap" animation runs and the focus style is shown

Scenario F8: nothing moves
  The bounding box of the field is the same before, during and after the lap
```

## Must not change

- N1: Existing unit tests, the browser story and `tsc` stay green; no existing assertion is edited.
- N2: The focus style after the lap is the one each field has today (border color, ring, outline).
- N3: Typing, selection, placeholder, autofill and the field's fill color are unaffected during the lap.
- N4: An invalid field (`aria-invalid="true"`) keeps its danger border after the lap.
- N5: `.border-run` (the "running" light) is unchanged.
- N6: No new dependency. No TSX change unless a field turns out to have no class to hook on; any such change is listed in EVIDENCE.

## Setup plan

Files changed:

- `crates/ax-admin/web-ui/src/styles/design.css`: `@property --focus-lap`, `@keyframes focus-lap`, the rule, the reduced-motion rule
- other stylesheets under `src/styles/` and `src/admin.css`: only where a field needs `--field-bg` set to its own fill
- `crates/ax-admin/web-ui/e2e/admin.spec.ts`: one new step for F1 to F8 (existing steps untouched)
- `site/src/content/docs/guides/remote-admin.md`: one sentence
- `tools/gauntlet-admin-focus-lap.sh`: the rerunnable gauntlet

Git: no commit until asked. Dependencies: none.

## Gauntlet

| Layer | How |
|---|---|
| Unit tests | `npm test` (no new unit test: there is no logic outside CSS) |
| Types | `npx tsc`, and the tools config against its 2 known errors |
| Build | `npx vite build` |
| Browser story | `tools/ax-admin-e2e.sh`, with the new step |
| Mutation (manual) | 4 mutants, each must fail the new step: rule removed for plain inputs, rule removed for bordered fields, reduced-motion rule removed, the rule widened to selects |
| Real execution | sandbox ax-admin in the browser, screenshots mid-lap on three kinds of field |
| Coverage, property tests, supply chain | skipped: CSS only, no dependency change |

## Known limits

- On a wide field the light moves faster along the long sides than along the short ones, because it turns at a constant angle around the center.
- A browser without `@property` (none of the current ones) shows no lap, only the focus style.
- A field added later that is neither a plain bordered input nor in the list of bordered fields gets no lap; the browser story sweep fails for it on the pages it visits.

## Notes added during implementation

- D3 said "easing out". With the app's ease-out curve the light had done most of the lap after 300 ms and could not be followed. The lap uses `cubic-bezier(0.45, 0, 0.25, 1)`: a short start, an even middle, a soft end. Duration, direction and start point are as approved.
- While the light turns, the rest of the border has the resting border color; in the last third it fills up to the accent, so the end of the lap is the focus border and nothing jumps.
- D7 has its own rule (`animation: none`). The general reduced-motion rule only shortens animations to 1 ms, and the browser story still saw that lap.
- The bordered fields of D6 are `.search-field`, `.stg-filter`, `.pillar-ask`, `.code-search`, `.code-open`, `.ex-ask-form` and `.palette`. In the command palette the light goes around the whole palette, because the input row has only a bottom border.
- `.code-search` and `.palette` come in with their own animation. Their focus rule lists that animation first and the lap second, so the entrance does not play again when the focus leaves.
- `.code-search` has a gradient fill; it sets `--field-fill`. `.palette` sets `--field-bg`. No other stylesheet and no TSX file changed (N6).
- F3 sweeps all 18 pages, not only the 15 screens listed.
- The mutants are `tools/admin_focus_lap_mutants.py` (8, not 4). The script first runs the story without a mutant and stops when that fails.
- The gauntlet is `tools/gauntlet-admin-focus-lap.sh`.
