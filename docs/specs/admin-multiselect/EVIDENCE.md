# EVIDENCE: multi-select and bulk actions in the admin lists

Spec: `docs/specs/admin-multiselect/SPEC.md`, approved by the owner on 2026-11-29 ("Approve spec"). Tier 2.

Status: the model layer is proven. The page wiring is typechecked but **not yet seen in a browser**; that needs a web-ui build and an `ax-admin` rebuild, which wait for the owner's yes.

## Rerun

```bash
tools/gauntlet-admin-multiselect.sh
```

Source state of the run below: `HEAD` 5116d8f1 plus uncommitted work; hash of the six changed source files `1d95aba4f3052fafb67364726f24fef88c32bf48b440af5abc9961bdc5366617` (printed by the script). Node v26.13.1.

## Gauntlet (one fresh run after the last edit)

| Layer | Command | Result |
|---|---|---|
| Unit tests, whole web UI | `npm test` | 291 tests, 291 pass, 0 fail (29 of them new) |
| Types | `npm run typecheck` | no errors, application and tests |
| Mutants | `python3 tools/admin_multiselect_mutants.py` | 32/32 killed; files restored, tests pass after restore |
| Lint | none | the web UI has no linter configured |
| Changed-line coverage | not run | no coverage tool in the web UI; the mutants stand in for it on the two model files only |
| Browser story (Playwright) | not run, not extended | `e2e/admin.spec.ts` needs a real ax and a real ax-admin build (`tools/ax-admin-e2e.sh`) |
| Real execution in the admin | **unverified** | needs the build |
| Dependencies | unchanged | no new package |

RED was observed: all new tests failed against stubs that throw, before the models were written.

The mutant runner fails closed: a mutant whose text is not found exactly once, a baseline that does not pass, a run without counts, or a mutant under which no test passes is an error, not a kill.

One mutant survived the first run ("a clicked row that is not on screen selects the last row"). It showed a real gap: in a list of one row the bug would tick that row. A test case was added (test only, no change to the model) and the mutant is now killed.

## Spec to proof

| Clause | Proven by | State |
|---|---|---|
| S2 read-only rows never selected | `selectionModel.test.ts` S2, S5, S9/S2; mutants "takes read-only rows" (4) | proven in the model; disabled box in the page unverified |
| S4 Shift+click range | `selectionModel.test.ts` S4 (6 tests) | proven in the model; Shift read from the click in the page unverified |
| S5 select all, three states | `selectionModel.test.ts` S5 | proven in the model |
| S6 section box | `selectionModel.test.ts` S6 | proven in the model |
| S9 hidden rows leave the selection | `selectionModel.test.ts` S9 (3 tests) | proven in the model; `useSelection` applies it on every render, unverified in a browser |
| B4 rows already in the wanted state are skipped | `bulkModel.test.ts` B4 | proven |
| B5 confirm text, 10 names then "and N more" | `bulkModel.test.ts` B5 | proven for the text; the dialog itself unverified |
| B6 one call at a time, progress | `bulkModel.test.ts` B6 | proven in the model |
| O1, O2 one message with counts and first reason | `bulkModel.test.ts` O1, O2 | proven for the text |
| O3 a failure does not stop the run | `bulkModel.test.ts` O3 | proven |
| S1, S3, S7, S8, S10, B1, B2, B3, O4, O5, O6 | page code only (`policy.tsx`, `memory.tsx`, `useSelection.ts`, `BulkBar.tsx`, `shell.css`) | **unverified**: typechecked, not run |
| N1 single-row behaviour | existing 262 tests pass unchanged | partly: page behaviour unverified |
| N2 Delete and Forget are Pro-only | `canEdit` gates the action in both pages | unverified in a browser |
| N3 no old ax file touched | `git status`: changes only under `crates/ax-admin/web-ui`, `docs/specs/admin-multiselect`, `site/`, `tools/` | holds |
| N4 no new dependency | `package.json` diff is the test script only | holds |
| N5 existing tests unchanged | no existing test file edited by this change | holds |

## Deviations from the spec, stated

- B1: the bar is always there when rows can be changed, because the "select all" box (S5) lives in it. With nothing selected it shows only that box; the count and the actions appear with a selection.
- O5 in the Vault: a single switch there lets the row leave an On/Off filter after the refetch, and the bulk switch does the same. The "stays listed" behaviour exists only on Rules and Skills, as before.
- S6: a collapsed section's box is disabled, since its rows are not on screen.
- Space on a row's tick box ticks the box and does not open the row. The existing row key handler is skipped for keys that come from the box.
- The list does not set `aria-multiselectable`: `aria-selected` on a row still means "the open row", and each tick box carries its own state.

## Review

One review round by the author, no review skill loaded (the project's `.claude/CLAUDE.md` says to skip ax tooling, so `ax_skill("review-loop")` was not called).

| Round | Findings | Fixed |
|---|---|---|
| 1 | 4: `aria-multiselectable` contradicted `aria-selected`; Shift+click could select text; rows of an unmounted Vault page stayed selectable; a needless guard around the section state | 4 |
| 2 | 0 | |

## Files

New: `src/selectionModel.ts`, `src/bulkModel.ts`, their two test files, `src/useSelection.ts`, `src/components/BulkBar.tsx`, `tools/admin_multiselect_mutants.py`, `tools/gauntlet-admin-multiselect.sh`.

Changed: `src/pages/policy.tsx`, `src/pages/memory.tsx`, `src/ui/Controls.tsx` (the `Checkbox`), `src/styles/shell.css`, `package.json` (test script), `site/src/content/docs/guides/remote-admin.md` ("Select several rows").

Nothing is committed.

## Build and browser check (2026-11-29, after the owner's yes)

- `CARGO_TARGET_DIR=target-slim cargo build --locked --release -p ax-admin`: finished, exit 0. The binary holds the new UI (`strings ~/.local/bin/ax-admin | grep -c bulk-bar` gives 2).
- Installed at `~/.local/bin/ax-admin` as a new file; `ax-admin --version` gives 10.1.4. Started on port 58784.
- Browser check: **blocked**. The admin stays on "Connecting to 127.0.0.1 / ax…" because nothing listens on 127.0.0.1:7081: the launch agent `dev.ax.remote-local` is not loaded. The clauses marked unverified above are still unverified.
- `target-slim` (6.2 GB) existed before this build, which took 15 seconds, and was not deleted: another session is working in this checkout.

## Browser check (2026-11-29, in the e2e sandbox)

The owner's admin on port 58784 could not be used: `ax sync --quiet` (PID 13770, started 15:23) holds `.ax/ax.lock`, and the local server on 7081 answers the admin after 7 to 20+ seconds or not within the 20 second limit. The check ran instead in the throwaway sandbox of `tools/ax-admin-e2e.sh ~/.local/bin/ax ~/.local/bin/ax-admin --serve` (admin on port 7099, its own temp project, the installed binaries, the sandbox's own test key). The sandbox is stopped and its temp directory removed.

Driven by hand through the browser pane with real click and key events; not a persisted script, so this section cannot be rerun with one command.

| Clause | What was done | Seen |
|---|---|---|
| S1 | Rules: tick the first row | "1 selected", row marked, address unchanged (row not opened) |
| S2 | Rules, Skills | 2 company-scope rows each have a disabled box with the read-only reason as tooltip; Cmd+A selects 32 of 34 |
| S3, N2 | Novice mode on Skills | boxes shown; bar offers Switch on, Switch off, Clear, and no Delete |
| S4 | Shift+click the 4th box | "4 selected", rows 1 to 4 |
| S5 | the box above the list | mixed with some ticked, checked with all, "Select all" with none |
| S6 | section box of a fully ticked section | its 2 rows unticked, the other 2 kept, section stayed open |
| S6 | collapse a section | its box is disabled |
| S7 | Cmd+A, then Escape in the list | 32 selected, then none |
| S8 | computed style of a ticked row | accent-tinted background and a 28% accent border; the open row keeps its stronger marker |
| S9 | 3 ticked, filter text "subagents", filter cleared | 1 selected, and still 1 after clearing; collapse drops that section's rows and expanding does not bring them back |
| B1, B2 | Rules bar | Switch on, Switch off, Delete, Clear |
| B3 | Vault bar | Switch on, Switch off, Forget, Clear |
| B4 | all ticked rows on | "Switch on" disabled; all off: "Switch off" disabled |
| B5 | Delete on 2 rules; Forget on 2 memories | "Delete 2 rules?" and "Forget 2 memories?" with the names; Cancel changed nothing |
| O1 | Switch off 2 rules; 3 memories | one toast each: "2 rules are off. Agents see it on their next turn." / "3 memories are off. Agents no longer recall them."; selection cleared |
| O4 | requests during Switch off of 2 rules | 2 x `ax_policy_manage`, then 1 x `ax_rules` and 1 x `ax_skill` |
| O6 | delete 2 rules with one of them open; same for memories | detail closed, counts 34 to 32 and 43 to 41 |
| N1 | Skills: click a row, Arrow Down, Space on a tick box | row opens, next row opens, the box key does not open the row; selection kept |

Still **unverified in a browser**: O2 and O3 (a run where an item fails; proven in the model only), B6 (the "k of N" text, the runs were too fast to see it), S10 ("Show N more" in the Vault; the sandbox has 41 memories, fewer than one page), O5 (no On/Off filter was active during a bulk switch).

No console errors on the Rules page.

## Revision 2: modifier keys and the keyboard

Approved by the owner on 2026-11-29 ("Approve revision 2"). Status: the model is proven; the page wiring is typechecked and **not yet seen in a browser** (needs another `ax-admin` build).

One fresh run of `tools/gauntlet-admin-multiselect.sh` after the last edit; changed-source hash `d99a39430ca62161c5a269538655143eda7d00fff4bbb4164077308d6b2f7c87`:

| Layer | Result |
|---|---|
| Unit tests, whole web UI | 302 tests, 302 pass, 0 fail (11 new for this revision) |
| Types | no errors |
| Mutants | 42/42 killed (10 new for `anchorOr` and `extendTo`) |

RED was observed: the 11 new tests failed against stubs that throw. The mutant runner stopped with an error once, because a new function repeated a line an older mutant targets; the older mutant now names its place exactly.

| Clause | Proven by | State |
|---|---|---|
| K3 anchor: last ticked row, else the open row, else none | `selectionModel.test.ts` K3 (3 tests), 3 mutants | proven in the model |
| K6 Shift+Arrow grows, shrinks, crosses the anchor | `selectionModel.test.ts` K6 (7 tests), 7 mutants | proven in the model; focus move unverified |
| K9 read-only rows | `selectionModel.test.ts` K6/K9 | proven for ranges; modifier click and Space on such a row unverified |
| K1, K2, K4, K5, K7, K8, K10, K11, N6, N7 | page code (`useSelection.ts`, `policy.tsx`, `memory.tsx`) | **unverified**: typechecked, not run |

Stated choices:
- A Shift+Arrow run that shrinks unticks every row between the anchor and the row it leaves, also one that was ticked before the run began. A file list does the same.
- In the Vault the first row takes the Tab stop when no row is open. Before, no row could be reached with Tab until one was opened with the mouse.
- In the Vault, Space or Enter on a row's switch no longer also opens the row (N7).

### Revision 2: browser check in the owner's admin (port 58784), first build

Selection only; no bulk action was run on the real project. Driven by hand with real click and key events on Rules (72 rows) and the Vault (50 rows loaded).

| Clause | Seen |
|---|---|
| K1 | Cmd+click and Ctrl+click tick a row, a second one unticks it; the row does not open |
| K2 | Shift+click ticks from the anchor to the row and skips the read-only row in between |
| K3 | Vault: with nothing ticked and row 3 open, Shift+click on row 6 ticked rows 3 to 6 |
| K4 | a plain click opens the row, the ticked rows stay |
| K5 | Space ticks the focused row, Enter opens it |
| K6 | four Shift+Arrow Down grow the range (read-only row skipped), two Shift+Arrow Up shrink it, three more cross the anchor |
| K7 | Vault: Arrow Down and Arrow Up open the next and previous row, ticked rows stay |
| K9 | Cmd+click and Space on a read-only rule change nothing |
| N7 | Vault: Space on a row's switch does not open or tick the row |
| S10 | Vault: "select all" gave 50 selected; "Show 50 more" loaded 100 rows and the count stayed 50 |

Three findings, all fixed in the source after this build and **not yet seen in a browser**:

1. Rules and Skills: after a Shift+Arrow run, a plain Arrow key moved from the open row, not from the focused row. Arrow keys now move from the row the key is pressed on.
2. Rules and Skills: Space or Enter on a row's switch also opened the row (as before this change), against N7. Such keys are now left to the control.
3. Escape or Clear kept the old anchor, so the next Shift+click ranged from a row that was no longer ticked. An emptied selection now has no anchor.

Seen in passing, not part of this change: the Vault list pages by offset, so when a new memory arrives between two page loads a row can show twice (2 of 100 rows did).

Gauntlet after the three fixes: 302 tests pass, types clean, 42/42 mutants killed; changed-source hash `36601b298c0c6574c8cb1f7f0f1ae341e930c02cb47a27b68df7c09c1a34b8d0`.

### Revision 2: the three fixes, second build (bundle `index-BE-Bin1-.js`), owner's admin on 58784

Rules page, 72 rows, selection only. A first attempt ran against the old bundle, because a change of only the `#` part of the address does not reload the page; the results below are from after a full reload, with the bundle name read from the page.

| Fix | Done | Seen |
|---|---|---|
| 1. Arrow keys move from the focused row | row 12 open; Space on row 2, two Shift+Arrow Down (focus on row 4); Arrow Down | row 5 opened and took the focus; the three ticked rows stayed |
| 2. Keys on a switch stay with the switch | Space and Enter keydown on the switch of row 8 | the open row did not change, the row was not ticked, the events were not cancelled |
| 3. An emptied selection has no anchor | Escape, then Shift+click three rows below the open row | only the rows from the open row down were ticked (the open row is read-only and was skipped) |
| 3. Same after Clear | tick row 21, Clear, Shift+click two rows above the open row | only the two rows above the open row were ticked |

Revision 2 has no open finding. Still unverified in a browser, from revision 1: O2 and O3 (a failing item in a run), B6 (the "k of N" text), O5.

## Revision 3: the first row is open when you arrive

Approved by the owner on 2026-11-29 ("Approve both": the revision and the rule). Status: the model is proven; the pages and the shell are typechecked and **not yet seen in a browser** (needs an `ax-admin` build).

The rule is written: `.agents/rules/first-row-open.mdc` (WARNING, `crates/ax-admin/web-ui/**`).

One fresh run of `tools/gauntlet-admin-multiselect.sh` after the last edit; changed-source hash `7e529aaa6b6ec99477b3f5fa1655f6ef79677f2589dc183b63b9426528b25191`:

| Layer | Result |
|---|---|
| Unit tests, whole web UI | 316 tests, 316 pass, 0 fail (14 new for this revision) |
| Types | no errors |
| Mutants | 52/52 killed (10 new for `firstRowStep`) |

RED was observed: the 14 new tests failed against a stub that throws.

| Clause | Proven by | State |
|---|---|---|
| F1 first row, after the list loaded | `firstRowModel.test.ts` F1 (3 tests) | proven in the model |
| F2 leaving and coming back is a new arrival | `firstRowModel.test.ts` F2 (3 tests) | proven in the model; "the page became visible" comes from the shell, unverified |
| F3 a named row wins | `firstRowModel.test.ts` F3 (2 tests) | proven in the model |
| F4 a row kept from an earlier visit stays | `firstRowModel.test.ts` F4 | proven in the model |
| F5 once per arrival | `firstRowModel.test.ts` F5 (4 tests) | proven in the model |
| F6 empty list | `firstRowModel.test.ts` F6 | proven in the model |
| F7 no history step | `Shell.tsx` `replace` (`history.replaceState`) | **unverified** |
| F8, F9 no focus move, no tick | the hook calls only the open function | **unverified** |
| F10, F11, F12 Call log, Files, Specs | page code | **unverified** |
| N9, N10 | page code | **unverified** |

Known risk: the Playwright story (`e2e/admin.spec.ts`) was written for pages that arrive with an empty detail. It was not run and may need its expectations changed; it needs a full ax and ax-admin build to run.

Checked by reading, not by running: the one place in the story that expects an empty detail (`.detail-placeholder`, the nested-plans step) opens an address that names a plan that does not exist. A named row is not replaced by the first row (F3, tested), so that expectation should still hold.

### Revision 3: browser check in the owner's admin (port 58784), bundle `index-FLTQHuJm.js`

Driven by hand after a full reload; arrivals were made by changing the address, the way the sidebar does.

| Clause | Done | Seen |
|---|---|---|
| F1 | reload on Rules | the first row opened, address `#/shared/rules/author-skill-rule`, detail shown |
| F2 | Rules to Skills and back | Skills opened its first row; Rules opened its first row again |
| F3 | address naming the third rule | that rule open, not the first |
| F5 | close the detail, wait, type in the filter | stays closed, placeholder shown |
| F7 | history length around each arrival; Back from the Call log | one step per arrival; Back went to the page before in one step |
| F8, F9 | after each arrival | the focus was not on a row; no row ticked |
| F11 | Files | the first file in tree order opened, its folders open |
| F12 | Specs & plans | the first spec opened |
| Sessions | arrive | the first session opened |
| F10, second half | Call log, wait through a live refresh | the open call stayed the same call |

One finding, fixed in the source and **not yet seen in a browser**:

- The Call log and once the Vault opened a row that was not the first. The page had a kept answer from minutes earlier, opened its first row, and the refresh that followed put newer rows above it (the Call log's open call ended up at row 168). Every page now waits for a fresh answer before it opens the first row, and the Vault takes the first row straight from its first page.

Gauntlet after the fix: 316 tests pass, types clean, 52/52 mutants killed; changed-source hash `71617b9bdfd4e85002cad34122787081cd98c04c4d490fe72ab392b8755bd45d`. The fix is in the pages, outside what the unit tests reach.

### Revision 3: after the fresh-answer fix, bundle `index-S-Y_2xK5.js`, owner's admin on 58784

| Page | Done | Seen |
|---|---|---|
| Call log | reload on the page | the newest call opened; moments later it was the second row, because one call had arrived |
| Call log | close, visit five other pages, wait 20 s, come back | the top row opened (row 1); about a second later 53 newer calls arrived and the open call was row 54 |
| Vault | leave and come back | a memory opened that was row 12 half a second later |
| Sessions, Rules | leave and come back | the first row open and still first after 8 s |

Reading: on this project the Call log and the Vault get new rows every few seconds (53 calls in about 14 s during the check). The first row at the moment of arrival opens, as F1 says, and newer rows then push it down, as F5 and F10 say ("calls that arrive live afterwards do not change the open row"). So the behaviour matches the approved text, but on a busy list the open row is not the top row for long.

The earlier finding ("opened a row that was not the first") was put down to a kept answer. That cause is real and is fixed, but this check shows live arrivals alone produce the same picture, and the two could not be told apart in the first check.

Open decision for the owner: keep F5/F10 as approved, or let the open row follow the top of the list on the Call log and the Vault until the user clicks or closes something.

Cleanup: `target-slim/release` deleted after the last build. `~/.local/bin/ax-admin` is the build with bundle `index-S-Y_2xK5.js`.

## Revision 4: live lists follow the top row

Approved by the owner on 2026-11-29 ("Approve revision 4"). Status: the model is proven; the Call log and Vault wiring is typechecked and **not yet seen in a browser** (needs an `ax-admin` build).

One fresh run of `tools/gauntlet-admin-multiselect.sh` after the last edit:

| Layer | Result |
|---|---|
| Unit tests, whole web UI | 332 tests, 332 pass, 0 fail (16 new for this revision) |
| Types | no errors |
| Mutants | 65/65 killed (23 on `firstRowModel.ts`, which was rewritten) |

RED was observed: 11 of the first 15 new tests failed against stubs. The other 4 describe what a page that does not follow already did (another row opened, detail closed, a named row, a kept row); mutants "every page follows" and "a row the user chose is followed away from" fail them, so they are not empty.

One mutant survived the first run ("choosing a row does not end following"): after choosing another row, going back to the row the page had opened would have started following again. A test for that was added (test only) and the mutant is killed.

| Clause | Proven by | State |
|---|---|---|
| L1 follows each new top row, not during a refresh | `firstRowModel.test.ts` L1 (3 tests) | proven in the model |
| L2 another row, closed detail, click on the open row, going back | L2 (5 tests) | proven in the model; the click and keyboard paths in the pages unverified |
| L3 a named row is not followed away from | L3 | proven in the model |
| L4 a new filter | L4 (3 tests) | proven in the model; the Call log's `refollow` call unverified |
| L5 leaving and arriving | L5 (2 tests) | proven in the model |
| L7 empty list | L7 | proven in the model |
| Pages that do not follow keep revision 3 | "revision 3 holds…" and the 14 earlier tests | proven in the model |
| L6, the two pages | page code | **unverified** |

The rule file has the exception; the docs have the sentence on following.

### Revision 4: browser check in the owner's admin (port 58784), bundle `index-asAMep3t.js`

| Page | Done | Seen |
|---|---|---|
| Call log | close the open call, leave, come back | L1 and L6 hold: the newest call opened and for four refreshes (15 s apart) the open call was the top row each time; history length unchanged, focus not in the table |
| Call log | reload on the page | **fails**: the first call opened, then newer calls arrived and it was not followed |
| Call log | leave with a call open, come back | **fails**: the old call stayed open and was not followed |
| Vault | leave, come back | **fails**: a memory opened that was row 28 of the list, and the page did not move to the top row |
| Vault | click the open row, wait 30 s | nothing moved (also nothing arrived, so L2 is not shown by this) |

Findings:

1. Call log: the page keeps its open call itself, so it survives leaving the page, and a kept row is never followed. Fixed in the source (spec: revision 4, amendment 1): leaving the Call log closes the open call. **Not yet seen in a browser.**
2. Vault: the cause is **not found**. The row that opened was not the top row of the list on screen, and no later look moved it. Reading the code did not explain it. A temporary trace is added to `useFirstRow` (off unless `window.__axFirstRowTrace = []` is set in the console) to see the looks in the running page; it must be removed before this work is done.

Revision 4 is **not done**: L1 holds on the Call log only after a clean arrival, and the Vault does not follow.

Gauntlet after these edits: 332 tests pass, types clean, 65/65 mutants killed. The release build output was deleted after the build; `~/.local/bin/ax-admin` is the build with bundle `index-asAMep3t.js`, without fix 1.

### Revision 4: cause on the Vault, and the fix (bundle `index-OEdytB4T.js`)

The trace showed the looks on a Vault arrival: the page opened the top row of its kept list, and in the very next look, made by the list refresh, the page still reported "nothing open" because the address had not caught up. The model read that as the user closing the detail and stopped following. The same can happen on the Call log.

Fix in `firstRowModel.ts`: after the page opens a row, a look that still reports what was open before is waited out until the row has been shown once. Five tests were added for it (3 failed first); one more after a mutant survived ("any other row is waited out").

Second Vault finding: the Vault list does not refresh by itself, and coming back to the page did not ask for it again, so "the first row" was the top of the list as it was on the last visit. The Vault now asks for its first page again when you come back to it.

### Revision 4: final check, bundle `index-D89Q8oZn.js`, owner's admin on 58784

Gauntlet, one fresh run after the last edit (the trace removed): 351 unit tests pass in the whole web UI (76 in the three model files of this work), types clean, 70/70 mutants killed; changed-source hash `fa24c29b4a82758e8c698624baf0dc8c9a290e4d686c39319e612cf0fd83b0d1`. `grep __axFirstRowTrace` finds nothing in the source or the bundle.

| Clause | Done | Seen |
|---|---|---|
| L1, Call log | reload on the page | the newest call opened and stayed the top row through each 15 s refresh |
| L5 and amendment 1, Call log | leave and come back | the newest call open, and followed |
| L2, Call log | click another row, wait 30 s | that call stayed open while newer ones arrived above it |
| L1, Vault | come back after a new memory was made | the kept top row opened, the list refreshed, and the page moved to the newest memory (trace of four looks) |
| L4, Vault | type a filter while following, clear it | the top row under the filter opened, then the top row again |
| L2, Vault | click the open row, then type a filter | the row stayed open although it was not in the filtered list |
| L6 | history length through all of the above | unchanged (50); the focus never moved into a list |
| Other pages | Rules after these changes | first row open, as in revision 3 |

About the check itself: the pane the check runs in does not always paint, and the admin switches pages inside a view transition, which waits for a frame (console: "Transition was aborted … Document hidden"). Twice a page switch made by the check did not happen, which looked like a failure of this work and was not. For the last checks the test tab switched pages without a view transition (`document.startViewTransition = undefined` in that tab only).

Not checked in a browser: L3 on a live list beyond the model tests, and L7 (an empty list while following).

Open for the owner: amendment 2 (the Vault asks for its list again on return) is built and running but not yet approved, and whether the Vault should also refresh on a timer like the Call log.

Cleanup: release build output deleted after each of the five builds of this round; `target-slim` holds 8 KB.
