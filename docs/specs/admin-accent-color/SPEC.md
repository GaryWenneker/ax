# SPEC: accent color choice in ax-admin

Status: **approved** by Gary Wenneker on 2026-11-27 ("Approve spec")
Revision 2 (the variant set, at the end of this file): **approved** by Gary Wenneker on 2026-11-27 ("Approve revision 2")
Tier: 2 (small feature, browser only)
Scope: `crates/ax-admin/web-ui` and the remote admin guide. No server, MCP or CLI change.

## Goal

A user of the remote admin (`ax-admin`) can pick the accent color from a fixed
set of variants. The choice is remembered in the browser and applies to the
whole interface, including the connect screen.

## Decisions (open for veto)

| # | Decision | Reason |
|---|---|---|
| D1 | The choice is stored in `localStorage` under `ax-admin:accent`, per browser. Nothing is sent to the server. | Same as the experience mode (`ax-admin:mode`). One user's color must not change a colleague's. |
| D2 | Six fixed variants, no free color picker. | Each variant can be proven to meet WCAG contrast; a free color cannot. |
| D3 | The picker lives in **Settings → This browser** and in the gear dialog, below the experience mode. The command palette gets "Accent: <name>" entries. | Same three places as the mode. |
| D4 | CSS uses `--accent` and `--accent-dim` everywhere; `var(--lime)` and `var(--lime-dim)` usages are renamed. A variant sets `--accent`, `--accent-dim` and `--accent-ink` through `:root[data-accent="<id>"]`. | A token named `--lime` that holds violet is misleading. |
| D5 | The state colors (`--ok`, `--warn`, `--danger`, `--info`) and the per-language chart colors do not change. | They carry meaning. |
| D6 | The Ax wordmark follows the accent. | It already uses the brand token in CSS. |

## Variants

Contrast is measured against `--bg` `#080a09`; ink is the text color on an accent fill.

| id | Label | `--accent` | `--accent-dim` | `--accent-ink` | accent on bg | ink on accent |
|---|---|---|---|---|---|---|
| `lime` (default) | Lime | `#b9ff6a` | `#8fc94f` | `#0b1206` | 16.6 | 15.9 |
| `mint` | Mint | `#6af0c0` | `#4fbd97` | `#04130d` | 14.0 | 13.4 |
| `cyan` | Cyan | `#6ad9ff` | `#4fa9c9` | `#04111a` | 12.3 | 11.8 |
| `violet` | Violet | `#b9a2ff` | `#8f7ccc` | `#0d0820` | 9.1 | 9.0 |
| `amber` | Amber | `#ffc45c` | `#c99a47` | `#170f02` | 12.6 | 12.0 |
| `rose` | Rose | `#ff8fb3` | `#c96f8c` | `#1a0610` | 9.3 | 9.1 |

## Scenarios

```gherkin
Scenario A1: default
  Given localStorage has no "ax-admin:accent"
  When ax-admin loads
  Then <html> has data-accent="lime"
  And --accent computes to #b9ff6a

Scenario A2: pick a variant
  Given Settings → This browser is open
  When the user picks "Violet" in the radiogroup "Accent color"
  Then "Violet" has aria-checked="true" and the other five "false"
  And <html> has data-accent="violet"
  And --accent computes to #b9a2ff
  And localStorage "ax-admin:accent" is "violet"
  And no MCP tool call was made

Scenario A3: persistence
  Given localStorage "ax-admin:accent" is "violet"
  When the page reloads
  Then <html> has data-accent="violet" before React renders (set in main.tsx)
  And the picker shows "Violet" as current

Scenario A4: unknown stored value
  Given localStorage "ax-admin:accent" is "hotpink" (or "", or a non-string)
  Then accentFrom(value) returns "lime"

Scenario A5: storage unavailable
  Given localStorage throws on read or write
  Then the default is used, picking still changes the color for this page view,
  and nothing throws

Scenario A6: connect screen
  Given a stored accent and no active connection
  Then the connect screen and its dot grid use that accent

Scenario A7: backdrop follows
  When the accent changes
  Then the dot grid redraws in the new color without a reload

Scenario A8: gear dialog and palette
  The gear dialog shows the same radiogroup "Accent color"
  The palette lists "Accent: <Label>" for each variant that is not current

Scenario A9: contrast (unit test over the variant table)
  For every variant: accent on #080a09 >= 7:1, accent on #101411 and #151a16 >= 7:1,
  accent-dim on #101411 >= 4.5:1, accent-ink on accent >= 4.5:1
  And the hex values in accentModel.ts equal those in design.css
```

## Must not change

- N1: Existing unit tests, e2e tests and `tsc` stay green; no existing assertion is edited.
- N2: With no stored value the interface looks exactly as it does now (lime).
- N3: `--ok`, `--warn`, `--danger`, `--info` and `--env-c*` keep their values under every variant.
- N4: No new dependency. No server, MCP, CLI or Rust change.
- N5: After the rename no CSS rule reads `var(--lime)` or `var(--lime-dim)` (grep gate with a negative control).
- N6: UI strings and docs are English.

## Setup plan

Files added:

- `crates/ax-admin/web-ui/src/accentModel.ts`: variant table, `accentFrom`, `readAccent`, `storeAccent`, `applyAccent`, `contrast`
- `crates/ax-admin/web-ui/src/accentModel.test.ts`: A1, A4, A5, A9 (added to the `test` script)
- `crates/ax-admin/web-ui/src/components/AccentPicker.tsx`

Files changed:

- `src/styles/design.css`, `src/styles/shell.css`, `src/styles/pages/*.css`, `src/admin.css`: rename and variant blocks, picker styles
- `src/main.tsx`: apply the stored accent before render
- `src/Shell.tsx`, `src/components/SettingsDialog.tsx`, `src/pages/settings.tsx`: picker and palette entries
- `src/components/GridBackdrop.tsx`: redraw on accent change
- `src/ui/AxMark.tsx`: only if its fixed `#A2F50F` path must follow the accent (D6)
- `e2e/admin.spec.ts`: new step for A2, A3, A7 (existing steps untouched)
- `site/src/content/docs/guides/remote-admin.md`: "This browser" row and a short "Accent color" paragraph

Git: no commit until asked. Dependencies: none.

## Gauntlet

| Layer | Command (in `crates/ax-admin/web-ui`) |
|---|---|
| Unit tests | `npm test` |
| Types | `npm run typecheck` |
| Build | `npm run build` |
| E2E | `npm run test:e2e` |
| Mutation (manual) | 4 mutants on `accentModel.ts`: wrong default, accept unknown id, skip storage write, one hex changed |
| Grep gate N5 | `! grep -rn "var(--lime" src`, with a negative control |
| Real execution | preview in the browser: pick each variant, reload, screenshot |
| Coverage, property tests, supply chain | skipped: no coverage tool in this package, no parser or math beyond A9, no dependency change |

## Known limits

- The choice is per browser, not per user or per environment.
- The favicon and the PWA `theme-color` stay as they are.

## Notes added during implementation

- D6 and N2 together: the mark in `AxMark.tsx` had its own lime, `#A2F50F`, which is not `--accent`. It keeps that color under the lime accent and takes `--accent` under the other five.
- The accent store is `src/accent.ts` (browser) on top of `src/accentModel.ts` (no DOM, unit tested). `accent.ts` was not in the setup plan.
- The gauntlet is `tools/gauntlet-admin-accent.sh`; the mutants are `tools/admin_accent_mutants.py` (13, not 4).
- "No MCP tool call was made" (A2) is checked in the browser story as: no request that leaves the browser carries the choice. Counting calls would race with the pages that refresh in the background.

## Revision 2: a calmer variant set (approved)

Reason: the owner finds Violet, Amber and Rose too loud, and asked for the colors of VS Code and Cursor and for greys with a small tint. He chose the set below from six candidates shown on the admin's own surface, and chose to remove Mint and Cyan.

Everything in the approved spec stays as it is, except the variant table, the ids and labels in A2, A3, A8 and the docs sentence that lists the colors.

| id | Label | `--accent` | `--accent-dim` | `--accent-ink` | accent on bg | dim on panel | ink on accent |
|---|---|---|---|---|---|---|---|
| `lime` (default) | Lime | `#b9ff6a` | `#8fc94f` | `#0b1206` | 16.6 | 9.4 | 15.9 |
| `vscode` | VS Code blue | `#4daafc` | `#3b82c4` | `#04101c` | 8.0 | 4.6 | 7.7 |
| `cursor` | Cursor frost | `#88c0d0` | `#6a97a4` | `#06141a` | 9.9 | 5.8 | 9.4 |
| `graphite` | Graphite | `#c9d3cc` | `#98a39c` | `#0c110e` | 12.9 | 7.1 | 12.4 |
| `steel` | Steel | `#b7c6d9` | `#8b99ab` | `#0a0f16` | 11.4 | 6.4 | 11.1 |
| `sand` | Sand | `#d9cfb8` | `#a89f8a` | `#14100a` | 12.8 | 7.1 | 12.2 |

Removed: `mint`, `cyan`, `violet`, `amber`, `rose`.

Changed and added behavior:

- R1: A browser that has a removed id stored (`mint`, `cyan`, `violet`, `amber`, `rose`) starts on Lime. This is scenario A4; the unit test names the five ids. The stored value is not rewritten until the user picks a color.
- R2: In A2, A3 and A8 the example variants become `vscode` (`#4daafc`) and `sand`; the browser story follows.
- R3: "Cursor frost" is an approximation in the style of Cursor's dark theme, not an official Cursor color. The label says "frost", the docs say "in the style of".
- R4: With Graphite, Steel or Sand the accent is close to the text color, so links and active items stand out less than with Lime. That is the wish; the contrast thresholds of A9 still hold for all six.
- R5: The focus lap (docs/specs/admin-focus-lap/SPEC.md) takes these colors unchanged; its browser step uses `vscode` where it used `violet`.

Files: `accentModel.ts`, `accentModel.test.ts`, `styles/design.css`, `e2e/admin.spec.ts`, `tools/admin_accent_mutants.py` (the three mutants that name violet, rose or amber), the guide, and EVIDENCE.md after a fresh gauntlet run.
