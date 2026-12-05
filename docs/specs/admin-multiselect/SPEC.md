# SPEC: multi-select and bulk actions in the admin lists

Status: draft, waiting for the owner's approval. Tier 2 (normal feature).

Request (owner, 2026-11-29): "in de lijsten van rules en skills en op andere plekken wil ik multiselect en dat ik multiselect taken kan uitvoeren, bijvoorbeeld bulk disable en dergelijke."

## Scope

Headless admin only (`crates/ax-admin/web-ui`). Three lists get multi-select:

1. Shared Intelligence > Rules
2. Shared Intelligence > Skills
3. Persistent Memory > Vault

Not in this change: the Settings tables (API keys, members, clients, nodes), Specs, Sessions and Logging. They hold few rows or have no per-row action that makes sense in bulk. They can follow with the same shared pieces.

No server change. A bulk action sends the existing single-item call (`ax_policy_manage`, `ax_memory_manage`) once per item, one after the other. No new MCP tool, no CLI change, no Rust build for the feature itself.

## Behaviour

### Selecting

- S1. Every row that can be changed shows a checkbox at its start. Clicking the checkbox selects the row and does not open it. Clicking the rest of the row opens the detail as today.
- S2. A row that is read-only (a rule or skill outside the project scope) has a disabled checkbox with the existing read-only reason as its tooltip. It can never be part of a selection.
- S3. The checkboxes appear only when the connection can change items (Rules/Skills: `ax_policy_manage` is offered; Vault: `ax_remember` is offered). A read-only connection sees the lists as today.
- S4. Shift+click on a checkbox selects every selectable row between the last clicked checkbox and this one, in screen order. Rows in a collapsed section are not on screen and are skipped.
- S5. A "select all" checkbox above the list selects every selectable row on screen. It is checked when all are selected, mixed when some are, empty when none. Clicking it in the mixed state selects all.
- S6. With grouping on, each section header has its own checkbox with the same three states, for the rows of that section. Clicking it does not collapse the section.
- S7. Cmd/Ctrl+A with focus in the list selects all selectable rows on screen. Escape clears the selection.
- S8. A selected row has the accent highlight plus a border (outline-badges rule: never a fill alone). The open row keeps its own marker; a row can be both.
- S9. The selection only ever holds rows that are on screen. When a filter, the search text, the grouping or a collapse hides a selected row, that row leaves the selection. A bulk action therefore never touches a row the user cannot see.
- S10. In the Vault, "select all" covers the rows loaded so far. "Show N more" does not change the selection.

### Bulk bar

- B1. When one or more rows are selected, a bar appears between the filters and the list: "N selected", then the actions, then "Clear". The bar does not scroll with the rows.
- B2. Rules and Skills: "Switch on", "Switch off", and with Pro mode "Delete".
- B3. Vault: "Switch on", "Switch off", and with Pro mode "Forget".
- B4. "Switch on" is disabled when every selected row is already on; "Switch off" likewise. Rows that already have the wanted state are skipped, not sent.
- B5. Delete and Forget open the existing confirm dialog first. It names the count and lists the items (the first 10, then "and N more"). Nothing is sent before the confirm.
- B6. While a bulk action runs, the bar shows "k of N" and its buttons and all checkboxes are disabled. A second bulk action cannot start.

### Outcome

- O1. All succeeded: one toast, for example "9 rules are off. Agents see it on their next turn." The selection is cleared.
- O2. Some failed: one error toast with the counts and the first failure's reason, for example "7 of 9 switched off. 2 failed: old-coder-mandatory (reason)". The failed rows stay selected; the succeeded ones leave the selection.
- O3. A failure does not stop the run; the remaining items are still tried.
- O4. After the run the lists are refetched once (not once per item).
- O5. A row switched in bulk stays listed under an active On/Off filter until that filter changes, as a single switch does today.
- O6. When the open row is deleted in bulk, the detail closes.

## Must not change

- N1. Single-row behaviour: opening a row, the per-row switch, the arrow keys, the detail actions, the edit and link dialogs.
- N2. Novice mode keeps on/off only; Delete and Forget stay Pro-only.
- N3. No file of old ax (`crates/ax-web`, `crates/ax-desktop-client`) is touched.
- N4. No new dependency.
- N5. Existing tests pass unchanged.

## Design

- `src/selectionModel.ts` (new, pure): `toggle`, `selectRange`, `selectAll`, `prune`, `triState`. No React.
- `src/bulkModel.ts` (new, pure): `runBulk(items, action, onProgress)` runs one item at a time and returns `{ ok, failed: [{ id, error }] }`; `bulkMessage(...)` builds the toast text; `confirmList(...)` builds the dialog text.
- `src/components/BulkBar.tsx` (new) and a `Checkbox` control with the mixed state in `src/ui/Controls.tsx`.
- `src/pages/policy.tsx` and `src/pages/memory.tsx` use them. Styles in `src/styles/shell.css`.

## Tests

- `src/selectionModel.test.ts`: S2, S4 (both directions, skips unselectable rows, no anchor), S5, S6 (three states), S9.
- `src/bulkModel.test.ts`: B4 (skip rows already in the wanted state), O1, O2, O3 (a failing item does not stop the run, order is kept, one call at a time), B5 text with more than 10 items.
- Both files are added to the `test` script in `package.json`.
- `e2e/admin.spec.ts`: select two rules, switch off, see both off and one toast; shift+click range; select all; delete asks first. Added when the existing harness can serve these calls; otherwise the same steps are run by hand in the browser and reported as such.

## Gauntlet

`npm test`, `npm run typecheck`, hand-made mutants on the two model files (the project has no mutation tool for the web-ui), and a real run in the admin on port 58784.

## Setup plan

- Work happens in the current checkout on `main`, without a worktree: the tree holds uncommitted changes to `memory.tsx` and `shell.css` that this change builds on, and a fresh worktree would not have them. No commit unless the owner asks.
- Seeing the change in the running admin needs a web-ui build and a rebuild of `ax-admin`. That build is asked for separately before it starts, with its size, and its leftovers are removed afterwards.
- Docs: a "Select several rows" section in `site/src/content/docs/guides/remote-admin.md`. No CLI or MCP reference change, because neither surface changes.

## Revision 2: selecting with modifier keys and the keyboard

Status: draft, waiting for the owner's approval. Revision 1 above was approved on 2026-11-29 and is built.

Request (owner, 2026-11-29): "selecteren door met bijvoorbeeld control of command of wat dan ook te selecteren moet ook kunnen. dus met de keyboardknoppen."

Applies to the same three lists: Rules, Skills, Vault. The tick boxes stay; these are extra ways to tick the same rows.

### Mouse with a modifier key

- K1. Cmd+click (macOS) or Ctrl+click (Windows, Linux) anywhere on a row ticks or unticks that row. The row does not open and the open row stays as it is.
- K2. Shift+click anywhere on a row ticks every selectable row from the anchor to that row, both included. The row does not open. No text gets selected by the click.
- K3. The anchor is the row last ticked, by box, by modifier click or by key. With no anchor yet, the open row is the anchor; with no open row either, only the clicked row is ticked.
- K4. A click without a modifier opens the row as today and leaves the ticked rows alone.

### Keyboard

- K5. Space on a focused row ticks or unticks it. Enter opens it. (Change: today Space opens the row, the same as Enter.)
- K6. Shift+Arrow Down and Shift+Arrow Up move the focus one row and tick the range from the anchor to the new row. The detail pane does not follow. Shrinking back towards the anchor unticks the rows left behind, as in a file list.
- K7. Arrow Down and Arrow Up without Shift behave as today on Rules and Skills (focus moves, the row opens) and leave the ticked rows alone. The Vault gets the same arrow keys; today it has none.
- K8. Cmd/Ctrl+A and Escape stay as in S7.
- K9. A read-only row is never ticked by any of these: a modifier click on it does nothing, Space on it does nothing, and a range skips it.
- K10. While a bulk action runs, none of these change the selection.
- K11. On a connection that cannot change items there are no tick boxes and none of these do anything; clicks and keys behave as today.

### Must not change

- N6. Everything in revision 1, except Space on a row (K5).
- N7. Keys typed in the filter box, a switch or a button inside the list keep their own meaning.

### Design

- `selectionModel.ts`: `extendTo(selection, rows, anchor, previous, id)` for K6 (the range from the anchor replaces the range to the previous row), and `anchorOr(anchor, openRow, rows)` for K3. Both pure.
- `useSelection.ts`: `onRowClick(event, id)` returns true when it used the click, and `onRowKey(event, id)` likewise, so both pages share one behaviour.
- The hint under the empty detail pane names the new keys.

### Tests

- `selectionModel.test.ts`: K3 (three cases), K6 (grow, shrink, cross the anchor, skip read-only rows), K9.
- Mutants for the new functions are added to `tools/admin_multiselect_mutants.py`.
- K1, K2, K4, K5, K7, K10, K11 and N7 live in the pages; they are checked in the browser and reported as checked by hand.

### Setup plan

Same as revision 1. The `ax-admin` rebuild and the browser check are asked for separately when the code is ready. Docs: the table in "Select several rows" in `remote-admin.md` gets the new rows.

## Revision 3: the first row is open when you arrive on a page

Status: draft, waiting for the owner's approval. Revisions 1 and 2 are approved and built.

Request (owner, 2026-11-29): "altijd als ik op een pagina kom, of het nou logging is of sessions of wat dan ook, wil ik dat altijd de eerste geselecteerd is."

"Selected" here means the open row: the one shown in the detail pane, with the highlight and the border. It is not a tick for a bulk action.

### Pages

Every page of the headless admin that has a list with a detail: Rules, Skills, Specs & plans, Vault, Sessions, Call log, Files. Search already marks its first result. Pages without such a list (Overview, Stats, Usage, Settings, Tools, Explore, Symbol, Architecture, Capture, Index & sync) do not change.

### Behaviour

- F1. When you arrive on one of these pages and no row is open, the first row on screen opens as soon as the list has loaded. "First" is the top row under the current filters, sorting and grouping; a collapsed section is skipped.
- F2. Arriving means: the page becomes the visible page. That is a click in the sidebar, the command palette, a link from another page, a reload, or the first start. It counts every time, also for a page you visited before.
- F3. An address that names a row (`#/shared/skills/startup`, a bookmark, a link from another page) opens that row, not the first one.
- F4. A page that still has a row open from an earlier visit keeps that row.
- F5. It happens once per arrival. Closing the detail with its X keeps it closed until you leave the page and come back. A filter, a refresh of the list, or new rows arriving do not open a row again and do not move the open row.
- F6. An empty list, or a list that failed to load, opens nothing and shows the page as today.
- F7. The address gets the row (`#/shared/rules/<id>`), as when you click it, and Back still leaves the page in one step: opening the first row adds no step to the browser history.
- F8. The keyboard focus does not move. The open row holds the Tab stop, as today.
- F9. The open row is not ticked, and the ticked rows do not change.
- F10. Call log: the first row is the newest call under the current filters. Calls that arrive live afterwards do not change the open row.
- F11. Files: the first file in tree order opens, and the folders above it open so the row is visible. Folders you opened or closed yourself keep their state.
- F12. Specs & plans: the first spec opens, not one of its plans.

### Must not change

- N8. Revisions 1 and 2.
- N9. Narrow screens, where the detail sits under the list, get the same behaviour; the page does not scroll by itself.
- N10. No extra call to the server beyond what opening that row by hand makes.

### Design

- `src/firstRowModel.ts` (new, pure): `firstRowToOpen({ arrived, opened, openItem, rows, loaded })` returns the id to open or null, and covers F1, F3, F4, F5, F6.
- `src/useFirstRow.ts` (new): knows when the page became visible, calls the model, and opens the row through the navigation with "replace" (F7). The navigation gets a way to set the item without a history step.
- Each page passes its rows in screen order. The Call log and Files keep their own open-row state and get the same hook.

### Tests

- `src/firstRowModel.test.ts`: F1, F3, F4, F5 (closed by hand, list refreshed, filter changed), F6, and a second arrival after closing.
- Mutants for the model are added to `tools/admin_multiselect_mutants.py`.
- F2, F7 to F12, N9 and N10 are in the pages and the hook; checked by hand in the browser.

### Rule

The request says "altijd", so it is also kept as a project rule, for pages built later. Proposed file `.agents/rules/first-row-open.mdc`, level WARNING, for `crates/ax-admin/web-ui/**`:

> Every ax-admin page that has a list with a detail opens its first row when the user arrives and no row is open. An address that names a row wins. It happens once per arrival, adds no history step, moves no focus and ticks nothing. A new list page is not done without it.

The file is written only after the owner confirms it.

### Setup plan

Same as before: current checkout, no commit unless asked, the `ax-admin` rebuild and the browser check asked for separately. Docs: one paragraph under "Pages" in `remote-admin.md`.

## Revision 4: on live lists the open row follows the top

Status: draft, waiting for the owner's approval. Revisions 1 to 3 are approved and built.

Found in the browser check of revision 3: the Call log and the Vault get new rows every few seconds, so the row that was first on arrival is pushed down at once. Asked which of the two the owner wants, the owner answered on 2026-11-29: "Follow the top". This revision is that answer worked out; it replaces F10 and, for these two pages only, the last sentence of F5.

### Pages

Call log and Vault. The other list pages keep revision 3 as it is: their lists do not grow while you look.

### Behaviour

- L1. After the first row opened by itself on arrival (F1), the page follows: when the list refreshes and another row is now the top row, that row opens instead. The detail then shows the new top row.
- L2. Following stops as soon as you choose yourself: you click a row (also the row that is already open), open one with the keyboard, close the detail, or open the Call log's "Older" page. From then on the open row stays where it is, as in revision 3.
- L3. Following does not start when the arrival did not open the first row: an address that names a row (F3) or a row kept from an earlier visit (F4) stays put.
- L4. Ticking rows, the bulk bar, typing in the filter and changing a filter do not stop following; the page then follows the top row under the new filter.
- L5. Following starts again on the next arrival (F2). A page that is not visible does not follow.
- L6. Each followed row is opened without a step in the browser history (F7), without moving the focus (F8) and without ticking anything (F9).
- L7. An empty list while following closes nothing; following goes on when rows come back.

### Consequences, stated

- While a page follows, the detail changes under your eyes each time a newer row arrives: on this project every few seconds on the Vault, every 15 seconds on the Call log. One click on a row stops that.
- Vault: each followed memory is fetched for the detail, one extra call per new top row. N10 ("no extra call") no longer holds for the Vault while it follows.

### Design

- `firstRowModel.ts`: the state gets `following` (the id this page opened last, or null). `firstRowStep` takes `follow: boolean` in its input and, while following and loaded, returns the new top row when it differs from the open one. A look where the open row is not the one the page opened ends following.
- `useFirstRow` takes `{ follow: true }` and returns `stop()`, which the two pages call from a row click, so a click on the already open row also pins it (L2).
- Rule `.agents/rules/first-row-open.mdc`: point 3 gets the exception "a list that grows while you look (Call log, Vault) follows its top row until the user chooses a row or closes the detail".

### Tests

- `firstRowModel.test.ts`: L1 (follows a new top, several times), L2 (another row opened, detail closed, `stop`), L3, L4 (rows change under a filter), L5, L7, and that a page without `follow` behaves exactly as in revision 3.
- Mutants for the new branches in `tools/admin_multiselect_mutants.py`.
- L2 by click and by keyboard, L6 and the two pages are checked by hand in the browser.

### Setup plan

Same as before. One `ax-admin` build for the browser check, asked for separately; its output is deleted afterwards. Docs: two sentences in "The first row is open" in `remote-admin.md`.

### Revision 4, amendment 1 (2026-11-29, found in the browser check; approved by the owner the same day: "Yes to both")

F4 ("a page that still has a row open from an earlier visit keeps that row") and L5 ("following starts again on the next arrival") cannot both hold on the Call log. Its open call is kept by the page itself, not by the address, so it survived leaving the page, and also the moment at start-up in which the page is briefly not the visible one. A kept row is never followed (L3), so the Call log followed only on the rare arrival with nothing open.

Change: on the Call log, leaving the page closes the open call. Every arrival then opens the newest call and follows it. F4 no longer applies to the Call log. The other pages are not changed by this.

### Revision 4, amendment 2 (2026-11-29, found in the browser check; not yet approved)

The Vault list does not refresh by itself, and a page that stays loaded while you are elsewhere did not ask for it again on return. "The first row" was then the top of the list as it was on the last visit. Change: the Vault asks for its first page again every time you come back to it (one call). With that, coming back opens the newest memory. While you stay on the Vault its list still only changes when something refreshes it (a filter, a change you make); it has no timer like the Call log, so "following" on the Vault acts at those moments, not every few seconds as the consequences above say.
