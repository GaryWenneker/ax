# Phase 12 browser pass (12-G)

SPEC-12 V6, G7, AOO-12-06. Every admin browser spec in `crates/ax-admin/web-ui/e2e/` was run, one file at a time, on Linux x86_64 (4 vCPU cloud container), with headless Chromium 1243.

## Build under test

```bash
export CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 AX_SKIP_WEB_BUILD=1
cargo build -p ax-cli --no-default-features --features "minimal-grammars mimalloc replication orchestration" --target-dir target-dev
cargo build -p ax-admin --target-dir target-dev
```

- Both binaries were built from the tree of commit `bf65d478` (the later HEAD `2a305c6a` changes only `.github/workflows/ci.yml`). `ax-admin` embeds the `web-ui/dist` of that tree.
- While this pass ran, another task worked in the same checkout on the uncommitted after-phase fix batch (product and test files, its own target directory `target-fix`). Its builds and tests kept the load average at about 4–5 on 4 vCPU for most of the pass. Its edits to product code are **not** in the binaries above. It added one story to `orchestration-views.spec.ts` (RD-3, see below).

Command per spec (from the repository root):

```bash
AX_CHROME_EXECUTABLE=/opt/pw-browsers/chromium-1243/chrome-linux64/chrome \
AX_E2E_PLAYWRIGHT_ARGS="e2e/<name>.spec.ts" \
  tools/ax-admin-e2e.sh target-dev/debug/ax target-dev/debug/ax-admin
```

`orchestration-views` and `workflow-designer` ran with `AX_E2E_SEED_ORCHESTRATION=1`.

## Results

| Spec | Stories | Passed | Failed | Notes |
|---|---|---|---|---|
| `admin.spec.ts` (serial) | 28 | 27 | 1 | First run since phase 08. Two stale assertions fixed in the test (T1, T2). One product defect (D1). One flaky story (F1). |
| `modules.spec.ts` (serial) | 3 | 3 | 0 | |
| `orchestration.spec.ts` (serial) | 30 | 30 | 0 | |
| `orchestration-views.spec.ts` (seeded) | 84 | 83 | 1 | The failure (RD-3) is a story of the concurrent fix batch, not of the build under test (N1). Without it: 83 of 83. |
| `workflow-designer.spec.ts` (seeded) | 62 | 62 | 0 | |
| **Total** | **207** | **205** | **2** | Of the build under test: 206 stories, 205 passed, 1 failed (D1). |

Run history of `admin.spec.ts` (serial mode: the first failure stops the file):

| Run | Result | What failed |
|---|---|---|
| 1 | 8 passed, 1 failed, 19 not run | nested plans (T1) |
| 2 (rerun) | 8 passed, 1 failed, 19 not run | nested plans (T1), the same |
| 3 (after T1) | 15 passed, 1 failed, 12 not run | focus lap (D1) |
| 4 (rerun) | 15 passed, 1 failed, 12 not run | focus lap (D1), the same |
| 5 (without the focus lap story) | 15 passed, 1 failed, 11 not run | access (T2) |
| 6 (after T2) | 5 passed, 1 failed, 21 not run | A6, E9 (F1) |
| 7 (rerun) | 27 passed | none |

## Findings

### D1: leaving a list page while its list loads can send the user back to it (product defect)

- Story: `admin.spec.ts` "focus lap: a light laps the border of every text box on every page, once per focus". It failed in 2 of 2 runs at the same step.
- What happens: the story opens `#/shared/rules` and, at once, `#/shared/skills`. The address then reads `#/shared/rules/author-skill-rule`: the Rules page opened its first row after the user had already left it, and that took the user back to Rules.
- Cause: `replace` in `crates/ax-admin/web-ui/src/Shell.tsx` (the "first row" opener of `useFirstRow`, admin-multiselect revision 3) checks `routeRef.current.page !== page`. `routeRef` is the route React last rendered. A change of page is applied inside a transition (`transition(() => setHash(next))`), so for a moment the browser's address is already Skills while `routeRef` still says Rules. When the Rules list finishes loading in that moment, `replace` writes `#/shared/rules/<first row>` over the new address with `history.replaceState`, and the user lands back on Rules.
- Spec: admin-multiselect F2 and F7 (an arrival opens the first row of that page, and Back still leaves the page in one step). Arriving on Skills must show Skills.
- Class: **real defect** (a navigation the user made is undone). Not fixed in this slice (no product code). For the fix batch: compare against the live `window.location.hash` in `replace`, and a story that leaves a page before its list has loaded.
- With this story left out (`--grep-invert`), the rest of the file ran (runs 5 to 7).

### T1: nested plans expected no row open on arrival (test defect, fixed)

- Story: `admin.spec.ts` "nested plans: …", line 383, in 2 of 2 runs. It expected no selected spec after a reload of `#/policy/specs`. The page opened the first spec, Search.
- That is the specified behaviour: admin-multiselect revision 3, F1 and F12 ("the first spec opens, not one of its plans"), built in `9969e024` after the story was written (`9ceac246`).
- Fix (test only): the step now checks that exactly one row is open, that it is Search, and that Billing is not open. The story's intent ("opening and closing the plans did not open the spec") is kept.

### T2: access expected the Owner box switched off for an admin key (test defect, fixed)

- Story: `admin.spec.ts` "access: an admin adds a member and a client, …", line 1068. It expected the Owner checkbox of "Add member" to be disabled for an API key.
- Since `16d6f83e`, the admin grant has an owner's rights (`docs/specs/remote-admin-settings-rest/SPEC-N.md` N1, built on the owner's request), and the page switches the control on from `describe`'s `caller.owner`.
- Fix (test only): the step expects the box to be enabled, with a reference to SPEC-N N1. The rest of the story passed unchanged.

### F1: A6, E9 failed once (flaky, test timing)

- Story: `admin.spec.ts` "A6, E9: more environments are added …", 1 failure in 5 runs that reached it (run 6), passed on the rerun.
- At the failure the Address field held the beta address twice (`…/beta/mcphttp://…/beta/mcp`), so the form refused it and the Connections list never came back.
- Cause: the Add connection form fills in the address of the only unsaved server it finds on this computer while the field is still empty (`ConnectionForm.tsx`, discovery). Here that one server was beta. Playwright's `fill` selected the empty field, the found address was rendered, and the typed text went in after it. A person typing is protected by `typedAddress` from the first key on.
- Class: **test timing**, seen under load (another task's tests ran at the same time). Not fixed: the test is not clearly broken. Below the bar; for the pink gate: the story could wait for the discovery to settle before it types, or type into the prefilled field after clearing it.

### N1: RD-3 belongs to the concurrent fix batch (not a finding of this build)

- Story: `orchestration-views.spec.ts` "fix batch RD-3: a failed read of the agent text shows the error and Try again, never No text.", failed in 2 of 2 runs (the full file and a rerun of the story alone).
- The story was added at 10:53 UTC, during this pass, by the concurrent fix batch, together with its product change in `src/pages/agents.tsx` (uncommitted). The `ax-admin` binary under test was built at 10:24 from `bf65d478`, without that change. The failure says only that the fix is not in this binary. The fix batch has to run this story against its own build.

## Below-the-bar observations (pink gate candidates)

Seen in the new screenshots; no story checks them:
- Run detail drawer at 390 px (`screens/run-detail-390.jpg`): the snapshot hash and the "claimed by" line run past the drawer's right edge and are cut off. The page itself does not scroll sideways (the story checks that).
- Workers at 390 px (`screens/workers-390.jpg`): the card's text and search box sit flush against the card's left edge (no inner padding), and the "Orchestration" column header is cut off.

## Screenshots

In [screens/](screens/), 46 JPEG files (quality 70), 2.7 MB in all, taken from the runs above:
- by `orchestration-views.spec.ts` (populated, seeded, full page) at 390, 768 and 1280 px: `overview`, `schedules`, `workflows`, `runs`, `events`, `workers`, `budgets`, `agent-detail` (the agent page of e2e-writer, Run tab); plus `overview-health-1280`;
- by `workflow-designer.spec.ts` at 390, 768 and 1280 px: `designer-light`, `designer-dark`, `run-view-light`, `run-view-dark`;
- by a small Playwright script against the same seeded sandbox (`tools/ax-admin-e2e.sh … --serve` with `AX_E2E_SEED_ORCHESTRATION=1`), because no spec takes these at three widths: `agents` (the Agents list), `run-detail` (the run drawer of a completed run, viewport only) and `settings-status` (Settings > Status). The script lived in the session scratch space and is not part of the repository; it connects as the seeded admin, opens each page and waits for the network to go quiet.

The specs write their screenshots into `evidence/07`, `08`, `09` and `10`. Those folders were restored with `git checkout` after the pass, so the earlier evidence is unchanged; the new pictures are only in `evidence/12/screens/`. `crates/ax-admin/web-ui/test-results` was removed.
