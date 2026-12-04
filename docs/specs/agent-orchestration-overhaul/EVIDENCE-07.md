# EVIDENCE-07: admin UI and dashboard

Spec: [SPEC-07.md](SPEC-07.md) · Plan: [PLAN-07.md](PLAN-07.md)

Status: **built; review loop in progress; not production-ready.** Slices 07-A to 07-F are built in the headless admin (`crates/ax-admin/web-ui`) and slim ax (`crates/ax-mcp`, `crates/ax-orchestrator`, `crates/ax-cli`). `crates/ax-web` and `crates/ax-desktop-client` were not touched.

## Slices

| Slice | Commit | RED | GREEN | Suites |
|---|---|---|---|---|
| 07-A error and state foundation | `a5160c91` | e2e `orchestration.spec.ts` 3/3 red against the previous UI. | 3/3 green. | npm test 449/449, typecheck clean; admin.spec on this build = the phase 02 base result (24 of 28; the same 4 fail on the base build). |
| 07-B server actions, CLI parity | `518c8385` | `tests/orchestration_actions.rs` red (unknown actions, arguments and fields); `orchestration_parity` red on the previous CLI (`--create` unknown). Mutants without the version guard in the write fail the concurrent-save test. | 7/7 and 1/1. | 1994 passed, 1 known root-only failure; clippy `--no-deps` clean on the changed code; fmt clean; browser stories 6/6. |
| 07-C DataTable, navigation, Overview, Events, Budgets, Audit | `0ca428c2` | 5 new e2e stories red on the 07-A UI. | 11/11 with modules.spec. | admin.spec loop = baseline (24 pass, the same 4 older failures). |
| 07-D one Agents page | `3795196e` | agentPageModel and pages tests red first; 4 e2e stories red on the 07-C build. | 14/14 with modules.spec. | admin.spec loop = baseline. |
| 07-E editors, timezone, run logs, truthful statuses, action map | `19236303`, `7d87564f` | 8 new e2e stories, each run alone against the 07-D admin: all 8 red for the expected reason (no Edit/Delete buttons, no refusal panel, no host line, no Start form, logs not merged, no source link); the updated 07-04 story red (no Run form). `orchestrationTruth.test.ts` written against the contract fixture. | modules + orchestration specs 22/22, twice in a row. | npm test 473/473; typecheck and vite build clean; Rust contract test passes; clippy `-D warnings` clean on ax-orchestrator and ax-mcp; fmt clean; admin.spec loop = baseline. |
| 07-F widths, axe, screenshots, seeded harness | see git log | First run of `orchestration-views.spec.ts` on the 07-E build: axe `nested-interactive` (a switch inside a listbox option, Policy Agents), `label-content-name-mismatch` (the agent row button and the top search button), no navigation below 860 px, the unavailable state without the connection's name. The top-bar check was red on the 07-E CSS (the page name ended at 244 px, under the tools at 93 px). | 9/9 (10 with the open-page off story). | See "Gates" below. |

## Requirements and their evidence

| Row | Evidence |
|---|---|
| AOO-07-01 | `orchestration-views.spec.ts` "each page shows a refused read…": all ten views (nine pages and the agent Run tab) with a forced `isError` show the server text and Try again, and not the empty text. 07-A stories red on the previous UI. Per U13 a "component test" is a Playwright story against the real server. |
| AOO-07-02 | `pages.test.ts` "SPEC-07 U5/U6, AOO-07-02: one Agents route…"; e2e 07-02 stories cover Definition (text and source), Run, Schedules, History and Logs, and the global agent. |
| AOO-07-03 | As approved in C1 (Q7-2): with the module off the pages and routes do not exist (`pages.test.ts`, modules.spec, views spec "with the module off…"); the off panel appears on the agent run tabs (07-03 story) and on a page that is open when the module is switched off elsewhere (views spec "a page that is open…"), with no action buttons. |
| AOO-07-04 | 07-04 story: a double-click on Run in the form makes 1 `runStart` call; switching off asks first and shows busy. Stop everything, kill switch off, Cancel (single and bulk), Approve (run and workflow node), Delete (schedule, workflow) use `ConfirmDialog` (07-A, 07-C bulk Cancel story, 07-E delete story). |
| AOO-07-05 | 07-E stories: taken id → *That id is taken*; save over a newer version → refusal, Reload and compare, Keep my changes, saved; existing schedule edited with stored fields kept (`maxConcurrent`, timezone); schedule and workflow delete ask first; Run and Start ask for prompt/input in a form, sent once. Model tests: `saveArgs`, `saveRefusal` with the server's real texts, `scheduleForm`/`editedSchedule`. |
| AOO-07-06 | Model tests (`orchestrationTruth.test.ts`, `orchestrationPagesModel.test.ts`): unknown cost, `workerHost`, `scheduleStatus` (each mapping), overview window, `sourceLink`, vendor sources; 07-B: workers report the real isolation. e2e: host line, schedule statuses (active with the harness's service; *no host* and *kill switch* by changing the overview answer), vendor source link (mocked matrix: the real matrix records no sources yet). |
| AOO-07-07 | `orchestrationTruth.test.ts` U9: 09:00 Europe/Amsterdam is 08:00Z in winter and 07:00Z in summer, with `TZ` set to UTC, America/New_York and Asia/Tokyo. |
| AOO-07-08 | Model test: `nextRunCall` makes 3 calls and none after `completed`; `mergeLogs`. e2e 07-10: the drawer asks with `afterSeq` 0 then 1, merges the lines and makes no call in the 7 s after `completed`. The server reads the state before the logs and the log query has no limit, so a finished state carries every line. |
| AOO-07-09 | 07-C stories 07-11: Budgets reads and saves the period limits (`limits`, `limitsSet`), Events lists an emitted event. |
| AOO-07-10 | Views spec at 390 px: every page `scrollWidth <= clientWidth`, axe (wcag2a/aa, 2.1a/aa) 0 serious or critical findings, every row button in a table body names its row; the Workers page included. axe's `color-contrast` passes at all three widths. |
| AOO-07-11 | Views spec: populated (seeded harness), empty (mocked empty answers), error (forced refusals) and module off, for every orchestration page and the agent Run tab. Deviation D7-3: the stories are in `e2e/orchestration*.spec.ts`, run by the same `tools/ax-admin-e2e.sh`, not added to `admin.spec.ts`. |
| AOO-07-12 | `pages.test.ts` (module pages and routes gone while off; every module page names its module); modules.spec and the views spec (no navigation entry and no route while off). Agents is under Policy (Q7-1), so the module group has nine routes. No activation toggle outside Settings. |
| AOO-07-13 | `orchestrationPagesModel.test.ts` traces every figure to its server field; 07-12 story checks each `data-field`; a missing figure reads *not reported*, an unknown cost is never $0.00. |
| AOO-07-14 | `dataTableModel.test.ts`; 07-07 story (sort, search, filter, pages, drawer, bulk select). Every list of the orchestration pages and the agent tabs is a `DataTable`; no other `<table>` is left in them. |
| AOO-07-15 | `viewState.test.ts` (seven states); views spec "with the server stopped…": the open page says *Alpha views could not be reached for the runs* with Try again, and a fresh load says *Alpha views is unavailable.*; `useOnce`; the 07-04 story shows no success for a refused switch-off. |
| AOO-07-16 | Views spec at 390, 768 and 1280 px; at 390 the run drawer and the Start form fit the screen; below 860 px the navigation opens from its button (390 and 768). Screenshots stored in `evidence/07/` (JPEG) and inspected: see below. |
| AOO-07-17 | `orchestrationContract.json` is generated by the Rust test `contract::the_admin_fixture_matches_the_server` from the server's `ACTIONS` and `RunState`; `orchestrationTruth.test.ts` U12 scans the orchestration pages for `action:` names and requires each one in the contract. |

## 07-F: what was checked

- **Seeded harness (U14).** `AX_E2E_SEED_ORCHESTRATION=1 tools/ax-admin-e2e.sh …` turns orchestration on in alpha and stores two agents, a schedule, a workflow and an event. It then runs, through `ax schedule serve --once`, a completed run, a run that fails and a run the restriction check blocks, plus a workflow run that waits at its approval node.
- **No paid runtime.** Every harness run puts a stand-in `claude` first on PATH for the servers and the CLI and stops if another `claude` would be found. The machine has Claude Code installed; no story started it.
- **Screenshots inspected** (36 files): the data on each page is the seeded data. At 390 px wide tables scroll inside their frame (`overflow-x: auto`; the drawer story scrolls to a row's Open button and uses it). Inspection found one defect that axe does not check: at 390 px the page name in the top bar ran under the search button and the connection chip. Fixed: the page name truncates and the section label is hidden below 860 px; `topBarClear` now checks it on every page at every width.
- **Found and fixed in 07-F:** the Policy Agents list put a switch inside a listbox option (now a list of rows, each with an open button and the switch beside it; arrow keys still move between rows); the top search button's name did not contain its visible text; below 860 px there was no navigation at all, only search; the unavailable state did not name the connection.
- **Found, not changed (phase 10):** a workflow node with an unknown field (for example `after` instead of `needs`) is accepted and the field is dropped, so a typo changes the order without a word. `Node` cannot use `deny_unknown_fields` while it flattens its kind.

## Deviations

- **D7-1.** `queryStore` keeps its semantics: a refused call is a result with `isError`; `stateOf` decides the state.
- **D7-2.** The Definition tab's source is rebuilt from the frontmatter and body (`agentSource`), not the file's bytes.
- **D7-3.** The browser stories are in `e2e/orchestration.spec.ts` and `e2e/orchestration-views.spec.ts`, not `admin.spec.ts`; the same harness runs them.
- **D7-4.** The Logs story and the run-drawer polling story give the runs through `page.route`; the populated stories use real runs from the stand-in runtime.
- **D7-5.** C3 says a blocked run is `cancelled`. A run the restriction check blocks at execution ends `failed`, and a stranded run a gate refuses ends `cancelled`; both carry a `blocked:` message. The overview counts a run as blocked by that message, whatever its end state, and leaves it out of the failures, the success rate and the unknown cost.

## Review rounds

| Round | Findings | Fixed with RED first |
|---|---|---|
| 1 | 6: (1) Edit run settings followed the refreshing query, so a save after another save elsewhere overwrote it silently; (2) the Run tab kept the old run's output when a new run became the latest; (3) editing an event schedule dropped the trigger fields the form does not show; (4) New schedule ignored a refused agents read and showed an empty form; (5) blocked runs were counted as failures too, and unknown cost counted runs that never started; (6) the lists did not say that no service runs here (U2). Found while running the gates: (7) a page open when the module is switched off elsewhere kept its rows and buttons (C1), because a read of stored data did not say the module is off; the CLI said nothing either. | (1), (2), (4), (6): four e2e stories in `orchestration.spec.ts` ("review 1: …"), each red on the 07-F build for the reason named. (3), (6): `orchestrationTruth.test.ts`. (5): `orchestration_actions.rs` overview test (recentFailures was 2). (7): views spec story red, `a_read_while_the_module_is_off_says_so` in `orchestration_actions.rs` (no `module` in the answer) and in `orchestration_parity.rs`. |
| 2 | 3: (1) an agent's Run tab open when the module is switched off kept its Run button and its latest run, because the `agent` read was not marked; (2) the off panel of a marked read showed the list's summary (*4 runs*) instead of why the module is off; (3) the lists showed *the service does not run here* beside the off panel. | (1): views spec "review 2: an agent Run tab…" red on the round 1 build (no off panel in 25 s); `a_read_while_the_module_is_off_says_so` red (no `module` on `agent`). (2): views spec red (*Orchestration is off4 runs …*); `viewState.test.ts` red. (3): `orchestrationTruth.test.ts` red. Then: views spec 11/11, modules + orchestration specs 26/26, ax-orchestrator + ax-mcp 801 passed, CLI parity 2/2. |
| 3 | 4: (1) the off panel's text ran on from the server's lowercase fragment (*agent orchestration is off on this machine Turn it on…*); (2) the *service does not run here* line followed the overview (every 15 s), so it stood beside the off panel until then, and the story waited it out; (3) an open Edit run settings draft was unmounted without a word when the module went off; (4) the review 2 story could pass on the page's own off panel. | (1), (4): both views stories now check the server's reason as a sentence and that the panel is not the page's own; both red on the round 2 build (*Orchestration is offagent orchestration is off on this machine Turn it on…*); `viewState.test.ts` red with the real reason. (2): the line now follows the list's own answer; the story checks it with no wait. (3): the editor is rendered outside the refreshing view; the story checks the draft after the off panel (that step was not reached in the red run, which stopped at the sentence check). Then: views spec 11/11, modules + orchestration specs 26/26, npm test 475/475. |

## Gates

(filled in when the review loop is closed)

## Open

- The four admin.spec stories that fail on every build since phase 02 (F1–F3, nested plans, focus lap, access) are not part of this phase and still fail.
- Vendor sources: the real matrix records none yet, so the source link is shown only by a mocked matrix.
- Unknown workflow node fields are dropped silently (phase 10).
