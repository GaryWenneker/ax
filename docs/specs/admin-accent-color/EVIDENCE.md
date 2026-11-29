# EVIDENCE: accent color choice in ax-admin

Spec: `docs/specs/admin-accent-color/SPEC.md`, approved by Gary Wenneker on 2026-11-27 ("Approve spec").
Tier: 2. Source state: commit `5c5aadf4` plus the uncommitted working tree (this change is not committed).
Tools: node v26.13.1, Playwright 1.64.1, TypeScript from `package-lock.json`.

Rerun everything with one command:

```bash
tools/gauntlet-admin-accent.sh target-dev/release/ax target-dev/debug/ax-admin
```

Build the admin binary first with `cargo build -p ax-admin`; it embeds the web UI.

## Scenarios and their tests

| Scenario | Verified by |
|---|---|
| A1 default | `accentModel.test.ts` "A1: without a stored value…"; browser story step "accent" (`data-accent="lime"`, `--accent` `#b9ff6a`) |
| A2 pick a variant | `accentModel.test.ts` "A2: set marks the root, stores the id and tells the listeners once"; browser story (one radio checked, `--accent` `#b9a2ff`, stored `violet`) |
| A2 nothing sent to the server | Browser story: no request from the browser contains `accent`, `violet` or `amber`. This replaces "no tool call was made" (see the spec notes) |
| A3 persistence | `accentModel.test.ts` "A3"; browser story after `page.reload()` |
| A4 unknown value | `accentModel.test.ts` "A4: accentFrom…" and "A4: an unknown stored value starts on lime" |
| A5 storage unavailable | `accentModel.test.ts` "A5: storage that throws…" |
| A6 connect screen | Checked by hand in the browser: amber stored, disconnected, reloaded; the connect screen, its dot grid and the mark were amber. No automated test |
| A7 backdrop follows | Browser story: the most opaque backdrop pixel turns from green-dominant to blue-dominant without a reload |
| A8 gear dialog and palette | Browser story: dialog radiogroup, "Accent: Lime" in the palette, the current one not listed |
| A9 contrast and CSS equality | `accentModel.test.ts` "A9: every variant meets the contrast thresholds" and "A9: the colors in the table are the colors in design.css" |
| N1 existing tests | 148 unit tests before, the same 148 plus 11 new now; 12 existing browser steps pass unchanged |
| N2 lime looks as before | `:root` values unchanged; the mark keeps `#a2f50f` under lime; browser story A1 |
| N3 state colors | Gauntlet gate "N3" with negative control; browser story checks `--ok` under violet |
| N4 no dependency, no server change | `package.json` differs only in the `test` script; no Rust file touched by this change |
| N5 no lime token left | Gauntlet gate "N5" with negative control (173 usages renamed) |
| N6 English | Read by hand |

## Gauntlet, one fresh run after the last edit

| Layer | Result |
|---|---|
| Unit tests (`npm test`) | 159 tests, 159 pass, 0 fail |
| Types, application (`npx tsc`) | 0 errors |
| Types, tests and browser story | 2 errors, both in `src/exclusionsModel.test.ts` lines 39 and 40, present before this change. 0 new. Control: the filter lets an error in another file through |
| Production build | built in 539 ms |
| N5 gate | no lime token; control found one in a sample |
| N3 gate | variants set accent tokens only; control found a violation in a sample |
| Mutation (`tools/admin_accent_mutants.py`) | 13/13 killed. The script fails when a mutant's text is not found exactly once |
| Browser story (`tools/ax-admin-e2e.sh`) | 13 passed (49.2 s), "e2e ok: no key in ax-admin's files or log" |
| Real execution | Sandbox ax-admin on port 7099 in the app's browser: picked Amber, the interface and mark followed; reload and connect screen kept it |

Proof that the new browser step can fail: with `color = readColor();` removed from `GridBackdrop.tsx`, step 11 failed (`Expected: > 60, Received: -151`). The line was restored and the binary rebuilt before the final run.

Skipped, with reason:

- Changed-line coverage: this package has no coverage tool. The mutants stand in for it on `accentModel.ts`.
- Property tests: the only math is the contrast ratio, checked against known values.
- Supply chain: no dependency changed.
- Rust tests, clippy: no Rust source changed.

## What went wrong on the way

- The first browser run failed at step 6, before the new step. It used `target-dev/headless/debug/ax` from 2026-11-26, which predates the Settings page. With the current `target-dev/release/ax` all steps pass. `tools/gauntlet-ax-admin.sh` rebuilds that headless binary itself.
- The first version of the browser step counted tool calls around the click. Pages refresh in the background, so that count could change for another reason. It now checks what the requests contain.
- A reset in `settings.css` (`.stg :is(h2, h3, …) { margin: 0 }`) outranked the new subtitle rule; the selector is now `.stg .stg-subtitle`.

## Review rounds

`ax_skill("review-loop")` returned the skill's description without its steps, so the rounds below are a review of the whole diff by the implementing agent, not by a separate reviewer.

| Round | Findings | Action |
|---|---|---|
| 1 | 2: subtitle margin overridden; call-count check could race | Both fixed, gauntlet rerun |
| 2 | 0 | |

## Known limits

- The choice is per browser. Two open tabs do not follow each other until a reload.
- The favicon and the PWA `theme-color` stay as they are.
- A6 has no automated test.
- The screenshot the story can write (`settings-accent.png`) is taken right after the click, during the 140 ms border transition of the previous swatch.
