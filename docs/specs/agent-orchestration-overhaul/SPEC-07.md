# SPEC-07: admin UI and dashboard

Master spec: [SPEC.md](SPEC.md) (N15) · Plan: [PLAN-07.md](PLAN-07.md) · Previous: [SPEC-06.md](SPEC-06.md)

Status: **approved by the owner on 2026-12-03** ("Approve SPEC-07 and build"), with the answers Q7-1 "Agents under Policy", Q7-2 "Keep pages hidden", Q7-3 "Models + Playwright" and Q7-4 "Build them in 07": C1, C2, C4, U4, U5 and U13 stand as written. Scope: the owner's instruction "Ga door met fase 07" (2026-12-03), which follows PLAN-07. Everything is built in the headless admin (`crates/ax-admin/web-ui`) and slim ax (`crates/ax-mcp`, `crates/ax-orchestrator`, `crates/ax-cli`); `slim-ax-only` applies.

## Audit (base `e9cf7de1`)

None of the 17 PLAN-07 rows is done. Paths: UI = `crates/ax-admin/web-ui/src`, srv = `crates/ax-mcp/src/remote/orchestration.rs`.

| # | Gap | Where | Rows |
|---|---|---|---|
| G1 | **A failed call looks empty.** `queryStore` stores an `isError` result with `error: null`; only a thrown connectivity error sets `error`. `Listing` checks `error` only, so a refused call shows "No runs yet." `Status` and `NextTimes` render nothing, RunDetail says "No output.", the Logs tab says "Loading the last run." forever, and the agent editor shows an empty text box. There is no Retry anywhere and no shared error component. | `store/queryStore.ts:119`, `pages/orchestration.tsx:88-99,178,233`, `pages/orchestrationEditors.tsx:49,146` | 01, 15 |
| G2 | **Two "Agents" entries.** The Policy page (`/shared/agents`, `ax_agents`/`ax_policy_manage`) and the orchestration group's first page (`/agents/list`, `ax_orchestration`); the group itself is also labelled "Agents". | `pages.ts:52,116,119` | 02, 12 |
| G3 | **Six orchestration pages; no Overview, Events, Budgets or Audit page.** The pages are hidden while the module is off (SPEC-02 B21/B23, tested). | `pages.ts:119-124`, `e2e/modules.spec.ts` | 03, 09, 12, 13 |
| G4 | **No confirm, no busy state.** `useAction` has no in-flight guard: a double-click on Run starts two runs. Kill switch, Cancel, Approve, Retry, Disable, Pause and the workflow actions run at once. Editor Save buttons have no busy state. `ConfirmDialog` exists but has no busy prop. | `orchestration.tsx:68-84,113,151,205,261-263,314,320` | 04, 15 |
| G5 | **Editors overwrite.** New agent (`my-agent`) and new workflow (`review-flow`) overwrite an existing id; `agentSave`, `scheduleSave` and `workflowSave` all upsert. `agentSave` uses the version it just read, so it never conflicts. Schedules are create-only. No schedule or workflow delete action exists (the orchestrator has `schedule::delete`; nothing for workflows). Run and Start send no prompt. | `orchestrationEditors.tsx:43,183,240`, srv:349-368, `orch/schedule.rs:225,324` | 05 |
| G6 | **Untruthful statuses.** Known cost shows `$0.00` when every run's cost is unknown (no per-agent unknown count). Workers ignore the server's `host: "absent"`. A schedule shows "active" whenever it is enabled, whatever the module, kill switch or host. The overview counts only the latest 200 runs and does not say so. Vendor `source` is dropped. Isolation is a constant string. The status text still names `ax schedule serve`. | `orchestrationModel.ts:71,127`, srv:257,315,743,747-757, `orchestration.tsx:103,129` | 06, 13 |
| G7 | **A "once" schedule uses the browser's timezone**, not the one chosen in the form. | `orchestrationModel.ts:212` | 07 |
| G8 | **RunDetail polls the whole log every 3 s forever.** The tool has no `after_seq`, although `runs::logs` supports it. | `orchestration.tsx:232`, srv:467, `orch/runs.rs:1702` | 08 |
| G9 | **`limits`, `limitsSet` and `events` exist on the server and are never called.** There is no audit read anywhere (`orch_audit` is write-only) and no budget beyond the three period limits. | srv:571,607,681 | 09, 12 |
| G10 | **Phone width and labels.** The Workers table is outside `.orch-scroll`; row buttons are a bare "Open"/"Run"/"Cancel". No check runs at 390 or 768 px, and no axe run exists. | `orchestration.tsx:343` | 10, 16 |
| G11 | **One table per page, by hand.** `SortTable` is local to the orchestration page, with no search, filter, pagination or selection; details open as inline cards. A drawer (`Dialog variant="drawer"`), selection (`useSelection`) and `BulkBar` exist elsewhere. | `orchestration.tsx:28-65`, `ui/Dialog.tsx` | 14 |
| G12 | **No component tests are possible today.** `npm test` runs `node --test` over model files; nothing can render `.tsx` (no vitest, jsdom or Testing Library). The browser suite has 3 orchestration tests (`e2e/modules.spec.ts`). | `package.json` | 01, 03, 04, 05, 11, 14 |
| G13 | **The e2e harness does not run here as is.** `tools/ax-admin-e2e.sh` calls `uuidgen`, which this container lacks; Playwright needs `AX_CHROME_EXECUTABLE` pointed at the installed Chromium (as in EVIDENCE-02). | `tools/ax-admin-e2e.sh:52,101` | 10, 11, 16 |
| G14 | **A Cancel button for a state that does not exist** (`paused`). | `orchestration.tsx:262` | 17 |

## Conflicts with approved decisions

| # | PLAN-07 says | Approved before | Proposed |
|---|---|---|---|
| C1 | 07-03: every orchestration page shows an "Orchestration is off" panel. | SPEC-02 B21/B23: with the module off the pages and routes do not exist, and only one `module` call is made. | Keep B21. The panel appears where an orchestration view can still be on screen: the run tabs of the Policy Agents page, and a page that is open when the module is turned off elsewhere (the server then answers `empty: true` or a module refusal). **Q7-2** |
| C2 | 07-12: the orchestration navigation includes Agents. | 07-02 and SPEC N15: the one Agents page lives under Policy, and the second entry goes. | Orchestration navigation: Overview, Schedules, Workflows, Runs, Events, Workers, Vendors, Budgets, Audit trail (nine). Agents is under Policy. **Q7-1** |
| C3 | 07-13 and 07-15: "blocked" runs. | EVIDENCE-05 (AOO-05-04, open for the owner): there is no `blocked` state; a blocked run is `cancelled` with the message `blocked: <reason>`. | The overview counts `blocked` as the cancelled runs whose message starts with `blocked:`, computed on the server and named so. No new state. |
| C4 | 07-05 schedule edit/delete, `basedOn`/`exists`; 07-09 events; 07-12 Budgets and Audit; 07-08 incremental logs; 07-13 readiness. | The same rows return in PLAN-08 (08-07), PLAN-09 (09-01, 09-03) and PLAN-11 (11-05, 11-18, 11-19, 11-20). | Phase 07 builds the server actions it needs; the later rows reuse them and are ticked there only with their own evidence. Budgets shows the three period limits that exist, and says that budget scopes come in phase 11. **Q7-4** |

## Decisions

| # | Decision |
|---|---|
| U1 | **One error rule.** `queryStore` keeps a tool result with `isError` as an error (its text is the message). One `ErrorState` component shows the server's text and a Retry button. Every orchestration view (lists, overview, details, tabs, editors) renders `loading`, `error`, `empty` or `ready` from one model function, `viewState(query)`. An error is never empty. |
| U2 | **Seven application states, named.** `stateOf(...)` maps to `loading`, `empty`, `disabled` (module off), `unavailable` (no connection or the server refused the call), `degraded` (the service lease is not held, or the response carries a `warning`), `failed` and `ready`. A model test per mapping. |
| U3 | **Actions run once.** One hook, `useOnce(action)`: while a call is in flight the button is disabled and shows a busy label, a second click is ignored, and success is shown only when the result is not `isError`. Destructive and operator actions go through `ConfirmDialog` (with a busy state): stop everything, kill switch off, cancel, disable, approve, delete. |
| U4 | **Server actions added to `ax_orchestration` (slim ax).** <ul><li>`agentSave`, `scheduleSave`, `workflowSave` take `create: true` (refused with `exists` when the id is taken) and `basedOn` (refused with `conflict` when the stored version differs).</li><li>`scheduleDelete` (the orchestrator's `schedule::delete`) and `workflowDelete` (new; refused while a run of the workflow is active).</li><li>`run` takes `afterSeq` and returns only the log lines after it.</li><li>`overview` adds `window` (the number of runs counted, and that it is the latest ones), `blocked`, workflow approvals in `waitingForApproval`, and readiness (`module`, `service`, `runtimes`).</li><li>`agents` adds `runsWithUnknownCost` per agent.</li><li>`workers` reports the real isolation (a worktree when the project is a git repository and worktrees are on, else none).</li><li>`audit` reads `orch_audit` (newest first, `limit`), redacted at the store as every text is.</li></ul> Each new or changed action has a server test, RED first. The CLI gets the same operations where it lacks them (`cli-mcp-parity`): `ax workflow delete`, `ax audit`, `--create`/`--based-on` on the save commands. |
| U5 | **Navigation.** Policy keeps "Agents" (`/shared/agents`). The orchestration group is renamed "Orchestration" and has Overview, Schedules, Workflows, Runs, Events, Workers, Vendors, Budgets, Audit trail; `/agents/list` goes. They are shown only while the module is on; no activation toggle exists outside Settings (unchanged). **Q7-1** |
| U6 | **One Agents page.** The Policy Agents page gains tabs: Definition (the current form and raw source), Run, Schedules, History, Logs. The run tabs use `ax_orchestration`; while the module is off they show the off panel (C1) and no action. A global agent shows the server's refusal for remote edits (SPEC-05 X18) and offers none. Delete stays on `ax_policy_manage` and shows its reference refusal (SPEC-04 R11). The structured editor is phase 08; the Definition tab keeps the current form. |
| U7 | **One table.** `DataTable`: sortable, searchable, filterable by column values, paginated on the client (the server returns at most `limit` rows, and the page says how many were loaded), compact rows, row selection where a bulk action exists, and a row opens a drawer (`Dialog variant="drawer"`) instead of an inline card. Row buttons have an `aria-label` naming the row. Every orchestration page uses it. |
| U8 | **Truthful values.** Unknown cost reads "unknown" (and "$x + n unknown" when mixed). Workers show `host: absent` when no host runs. A schedule's status is `active` only when the module is on, the kill switch is off and a host runs; otherwise "not running: module off", "not running: kill switch" or "not running: no host". The overview states its window. Vendor cells link their `source`. Isolation is the server's. A model test per mapping. |
| U9 | **Timezone.** A "once" schedule's `at` is the form's wall time in the form's timezone, converted with `Intl` (no new dependency). A model test sets `Europe/Amsterdam` with the browser in UTC. |
| U10 | **Run logs.** RunDetail stops polling at a finished state (`completed`, `failed`, `cancelled`, `timed_out`, `budget_exceeded`, `skipped`, `interrupted`, `unknown_outcome`) and fetches only the lines after the last `seq`. A test counts the calls after `completed`. |
| U11 | **Pages for limits, events and audit.** Budgets shows and edits the three period limits (`limits`/`limitsSet`, operator, with confirm). Events lists the event log (`events`). Audit trail lists `audit`. |
| U12 | **No button without a backend.** A test maps every action button in the orchestration views to an action in the server's `ACTIONS` list (read from a generated fixture that a Rust test keeps in step). The `paused` Cancel predicate goes. |
| U13 | **How components are tested (Q7-3).** No new unit-test framework. Logic lives in model files with `node --test`. What PLAN-07 calls a component test is a Playwright story against the real `ax mcp remote serve` and `ax-admin`, with `page.route` forcing a refused result where a test needs one ("forces `isError`"). One new dev dependency: `@axe-core/playwright`, for the accessibility check (07-10). |
| U14 | **The e2e harness runs here.** `tools/ax-admin-e2e.sh` falls back to `/proc/sys/kernel/random/uuid` when `uuidgen` is missing, and seeds a project with agents, a schedule, a workflow and finished runs through the CLI (a shell runtime, no paid vendor). Browser stories cover each orchestration page populated, empty, error and module off, at 390, 768 and 1280 px, with screenshots stored as evidence. |

## Scenarios (each becomes a test, RED first)

1. A refused `runs` call shows the server text and Retry on the Runs page, never "No runs yet." The same for overview, run detail, the Logs tab and each editor.
2. `stateOf` returns each of the seven states for its input.
3. A double-click on Run makes one `runStart` call; Cancel, Approve, Disable, kill switch and delete ask first and show busy while the call runs.
4. Saving a new agent, schedule or workflow under a taken id shows `exists`; saving over a changed version shows `conflict` with reload; an existing schedule can be edited; schedules and workflows can be deleted; Run and Start ask for a prompt or input.
5. Each status mapping of U8.
6. A "once" schedule at 09:00 Europe/Amsterdam is stored as 08:00 UTC (winter) with the browser in UTC.
7. After `completed`, RunDetail makes no further `run` call; while running, each call passes `afterSeq`.
8. Budgets reads and saves the period limits; Events and Audit trail list their rows.
9. At 390 px no orchestration page scrolls sideways; axe reports 0 serious findings; row buttons name their row.
10. Each page has populated, empty, error and module-off stories.
11. The navigation has the nine orchestration routes behind the module, Agents once (under Policy), and they are absent while the module is off.
12. The overview's figures each come from a named server field.
13. `DataTable` sorts, searches, filters, paginates, selects and opens a drawer.
14. With the server stopped, the pages show "unavailable", not empty.
15. Every action button maps to a listed server action.

## What must not change

- SPEC-02 B21/B23: module off means no orchestration page, no route and one `module` call.
- No activation toggle outside Settings.
- The server's gates and roles (SPEC-05 X13, X18; SPEC-04 R11) decide; the UI only shows their answers.
- The Policy Agents page keeps working with the module off.
- `crates/ax-web` and `crates/ax-desktop-client` are not touched.

## Slices

| Slice | Content | Rows |
|---|---|---|
| 07-A | Error and state foundation: `queryStore` `isError`, `ErrorState`, `viewState`/`stateOf`, `useOnce`, `ConfirmDialog` busy; applied to the existing orchestration views. The harness fix (U14, `uuidgen`). | 01, 04, 15 |
| 07-B | Server actions (U4), CLI parity, server tests. | 05, 06, 08, 09, 12, 13 (server side) |
| 07-C | `DataTable` and drawer; navigation (U5); Overview, Events, Budgets and Audit pages. | 09, 12, 13, 14 |
| 07-D | The one Agents page (U6) and the off panel (C1). | 02, 03 |
| 07-E | Editors, timezone, run logs, truthful statuses, action map. | 05, 06, 07, 08, 17 |
| 07-F | Browser stories, three widths, axe, screenshots; site docs and README; evidence; review loop; rebuild of headless and admin. | 10, 11, 16 |

## Error cases

- A refused call: the server text, Retry, no success toast.
- No connection: "unavailable", with the connection's name.
- A write while the module is off, by a key without the operator role, or on a global agent: the server's refusal, shown as it is.
- `exists` and `conflict`: shown with what to do (choose another id; reload and compare).
- A workflow with an active run: delete refused, naming the run.

## New dependencies

- `@axe-core/playwright` (dev dependency, the e2e suite only), for the 07-10 accessibility check. Nothing else.

## Questions for the owner

- **Q7-1 (C2, U5).** PLAN-07 row 12 lists Agents in the orchestration navigation, while row 02 and SPEC N15 put the one Agents page under Policy. Recommended: Agents under Policy only, and the orchestration group has nine pages (Overview, Schedules, Workflows, Runs, Events, Workers, Vendors, Budgets, Audit trail).
- **Q7-2 (C1).** Row 03 asks for an "off" panel on every orchestration page, but SPEC-02 hides those pages while the module is off. Recommended: keep them hidden; show the panel on the Policy Agents page's run tabs and on a page that is open when the module goes off.
- **Q7-3 (U13).** Rows 01, 03, 04, 05 and 14 ask for component tests, which the admin cannot run today. Recommended: model tests plus Playwright stories against the real server (forcing refusals with `page.route`), with only `@axe-core/playwright` added. The alternative is a component-test stack (vitest, jsdom, Testing Library): three or more new dev dependencies.
- **Q7-4 (C4, U4).** Phase 07 needs server actions that PLAN-08, 09 and 11 also name (create/`basedOn`, schedule and workflow delete, audit read, incremental logs). Recommended: build them here and reuse them later; Budgets shows the existing period limits only and says scopes come in phase 11.
