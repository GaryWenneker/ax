# SPEC: plans nested under their spec in the Specs & plans list (ax-admin)

Status: **approved** by Gary Wenneker on 2026-11-28 ("yes", in answer to "Do you approve this spec as written?")
Tier: 2 (small feature, browser only)
Scope: `crates/ax-admin/web-ui`, the e2e sandbox script, and one row in the remote admin guide. No server, MCP, CLI or Rust change: `ax_specs` `list` already returns each spec's plans and `ax_specs` `plan` already returns a plan's revisions.

## Goal

A spec can have several plans. Today the admin shows them only as an unlabelled
count on the row and behind the last tab of the spec. After this change the
plans are rows of their own, directly under their spec in the list, and a plan
opens in the detail pane as its own document with its revision history.

## Decisions (open for veto)

| # | Decision | Reason |
|---|---|---|
| D1 | Each plan is a row under its spec, indented, with a checklist icon, the plan title, `plan id · vN`, and a badge with the status of its latest revision. | The request: nested. |
| D2 | A spec with plans starts **expanded**. A chevron button on the spec row collapses and expands it; the choice is remembered per spec in this browser. | The complaint was that plans are not visible. Two of the 35 specs in this project have plans, so the list stays short. |
| D3 | The count badge on the spec row reads `7 plans` (or `1 plan`) instead of a bare `7`. | A bare number does not say what it counts. |
| D4 | Clicking a plan row opens the plan in the detail pane: title, a link back to its spec, badges (Plan, latest version, status), and two views: **Read** and **History (N)**. History has a Read button per revision, as for a spec. | A plan is a document with revisions. |
| D5 | A plan is read-only here: no Edit and no Approve. | `ax_specs` has no action to save or approve a plan. Adding one is a server change and a separate decision. |
| D6 | A plan has its own address, `#/policy/specs/<spec id>/plan/<plan id>` (URL-encoded as one item, like every other page item). Opening that address expands the parent and selects the plan row. | Deep links and reload keep the selection. |
| D7 | The filter box matches plan titles and plan ids as well. A spec that only matches through its plans is shown, expanded, with only the matching plans. A spec that matches itself shows all its plans. The State filter keeps working on the spec. | Otherwise a plan cannot be found by name. |
| D8 | Keyboard: a plan row is a list option like a spec row (Enter or Space opens it). On a spec row, ArrowRight expands and ArrowLeft collapses. The chevron is a real button with `aria-expanded`. | Same habits as the rest of the list. |
| D9 | The existing **Plans (N)** tab of a spec stays as it is. | It still gives a quick preview; removing it is not asked. |

## Scenarios

```gherkin
Scenario N1: plans are rows under their spec
  Given a spec "Billing" with the plans "Ledger" and "Other ledger"
  When the Specs & plans page opens
  Then the row "Billing" is followed by the rows "Ledger" and "Other ledger", in stored order
  And the "Billing" row shows the badge "2 plans"
  And a spec without plans has no chevron and no plan badge

Scenario N2: collapse and expand
  Given N1
  When I press the chevron on "Billing"
  Then the two plan rows are gone and the chevron has aria-expanded="false"
  When I reload the page
  Then "Billing" is still collapsed
  When I press the chevron again
  Then both plan rows are back

Scenario N3: open a plan
  Given N1
  When I click the row "Other ledger"
  Then that row is the selected one and the "Billing" row is not
  And the detail pane shows the title "Other ledger", the badge "Plan", and the plan's latest text
  And it shows no Edit and no Approve button
  And the address ends in /policy/specs/billing%2Fplan%2Fledger-alt

Scenario N4: plan history
  Given a plan with two revisions, open as in N3
  When I choose History
  Then both revisions are listed, newest first, each with a Read button
  When I press Read on v1
  Then the Read view shows the text of v1 and a note that it is not the latest

Scenario N5: back to the spec
  Given N3
  When I press the link to the parent spec in the plan's header
  Then the detail pane shows "Billing" and its row is the selected one

Scenario N6: deep link
  Given "Billing" is collapsed
  When I open the address of N3 directly
  Then "Billing" is expanded and "Other ledger" is selected and shown

Scenario N7: filter finds a plan
  Given N1 and another spec "Search" without plans
  When I type "other" in the filter
  Then the list shows "Billing" and under it only "Other ledger"
  When I type "billing"
  Then the list shows "Billing" with both plans, and not "Search"

Scenario N8: keyboard
  Given focus on the "Billing" row
  When I press ArrowLeft, then ArrowRight
  Then the plans collapse, then expand
  When I press Enter on a focused plan row
  Then the plan opens as in N3

Scenario N9: an unknown plan in the address
  When I open /policy/specs/billing%2Fplan%2Fmissing
  Then nothing is selected and the detail pane shows its empty state
```

Model rules behind these (pure functions in `specModel.ts`, unit tested):

- `planItem(specId, planId)` builds the item `"<specId>/plan/<planId>"`.
- `selectionFrom(item, specs)` returns `{ spec, plan }`: an item equal to a spec id is that spec; otherwise the spec whose id is a prefix followed by `/plan/` and one of its own plan ids; anything else is `{ spec: null, plan: null }`. A spec id that itself contains `/plan/` still resolves, because the exact spec match is tried first.
- `specRows(specs, { needle, state, collapsed, openPlanSpecId })` returns the flat row list of N1, N2, N6 and N7.

## Must not

| # | Constraint | Check |
|---|---|---|
| M1 | No change to Rust, `ax_specs`, the CLI, or the Command Center (`ax web`). | `git diff --stat` touches only the files in the setup plan |
| M2 | Spec behavior stays: open, Read, Since approval, History, Plans tab, Edit, Approve, Import project plans, the stat strip. | existing unit tests and browser story unchanged and green |
| M3 | Existing tests are not weakened or removed. | diff of test files shows additions only |
| M4 | Badges keep the house style: square outline chip with an icon, theme tokens only, no hardcoded colors. The selected row keeps highlight plus border. The list scrolls inside its own panel. | browser story asserts the icon element and computed `border-radius: 0px` on the new badges |
| M5 | UI text is English. No new npm dependency. Files are UTF-8 without BOM. | `ax_guard` on write; `package.json` unchanged |
| M6 | No commit, push or deploy unless you ask. | none made |

## Setup plan

- **Isolation: the working tree, on the current branch, no commits.** A fresh worktree would not have the uncommitted ax-admin changes already in this tree, so tests there would not be evidence about what you run.
- **Files changed:** `crates/ax-admin/web-ui/src/specModel.ts`, `src/specModel.test.ts`, `src/pages/specs.tsx`, `src/styles/shell.css`, `e2e/admin.spec.ts`, `tools/ax-admin-e2e.sh` (seed one spec with two plans in the `alpha` sandbox with `ax spec-create` and `ax spec-plan`), `site/src/content/docs/guides/remote-admin.md` (the Specs & plans row).
- **Files added:** `tools/gauntlet-admin-nested-plans.sh`, `tools/admin_nested_plans_mutants.py`, `docs/specs/admin-nested-plans/EVIDENCE.md`.
- **Dependencies:** none new.
- **Gauntlet** (one entry point, `tools/gauntlet-admin-nested-plans.sh AX_BINARY [--mutation]`): unit tests (`npm test`), types (`tsc`, and the tools config held at its baseline), the awaited-assertion check on the browser story, build of `ax-admin`, the browser story on the sandbox (port 7099), and hand-written mutants on the three model functions and the row rendering. Coverage and property tests: skipped, the admin UI has no coverage tool and adding one is a dependency; the mutants stand in.
- **Your admin on port 58784:** after the build I ask you before restarting it on the new build.
- **Review loop** after the gauntlet, then `EVIDENCE.md`.

## Tests (RED first)

1. Unit: `planItem` and `selectionFrom` round trip; spec id wins over a plan reading; unknown plan gives no selection (N3, N6, N9).
2. Unit: `specRows` for N1 (order, plan rows after their spec), N2 (collapsed hides plans), N6 (an open plan expands a collapsed parent), N7 (both filter cases), and the State filter.
3. Browser story: N1, N2 (with reload), N3, N4, N5, N6, N8, N9 against the seeded sandbox, plus the M4 badge checks.

## Amendments after approval

Recorded here so the approved text above stays as it was approved.

| # | Date | Change | Why |
|---|---|---|---|
| A1 | 2026-11-28 | A spec that the filter shows open because one of its plans matches (D7) has its chevron switched off (`aria-disabled`, dimmed, with a hint), and ArrowLeft does not collapse it. | Review finding R1-1: the chevron looked clickable and did nothing, because the filter held the spec open. Not yet seen by the owner; listed in EVIDENCE for a veto. |
| A2 | 2026-11-28 | Collapsing a spec while one of its plans is the open document opens the spec itself. | Otherwise the open document would have no row. Follows from D2 and N6; made explicit here. |
| A3 | 2026-11-28 | The browser story in the gauntlet leaves out the step "focus lap: a light laps...". | That step fails without this change (its accent color check) and stops the serial story before five later steps. It is run and reported separately. |
