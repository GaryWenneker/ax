# PLAN-07: admin UI and dashboard

Spec: [SPEC.md](SPEC.md) · Previous: [PLAN-06](PLAN-06.md) · Next: [PLAN-08](PLAN-08.md)

Plan id in ax: `aoo-plan-07`. Depends on: PLAN-03 (service state), PLAN-05.

Scope: the owner's phase 07 instruction. It takes the rows of the former admin-UI plan (OD-50 to OD-58).

A box is ticked only with the evidence named in `EVIDENCE-07.md`.

## Requirements


- [x] **AOO-07-01** A refused or failed tool call renders an error state with the server message and a retry button, never an empty state.
  - *Acceptance:* a component test per page forces `isError` and expects the error text. RED on `7938f5bc` (OD-50).
- [x] **AOO-07-02** One Agents page, under Policy, with tabs:
  - Definition (form, plus raw source)
  - Run
  - Schedules
  - History
  - Logs

  The second "Agents" entry is removed.
  - *Acceptance:* `pages.test.ts` asserts a single Agents route, and the e2e story covers each tab.
- [x] **AOO-07-03** With the module off, every orchestration page shows one "Orchestration is off" panel with the reason and how to turn it on. Action buttons are hidden.
  - *Acceptance:* a component test with `overview.module = off`.
- [x] **AOO-07-04** Destructive and operator actions use `ConfirmDialog`: stop everything, kill switch off, cancel, disable, approve, delete. Action buttons show a busy state and are disabled while busy.
  - *Acceptance:* a test double-clicks Run and gets 1 call.
- [x] **AOO-07-05** Editors:
  - New definitions require a free id: the server's `exists` error is shown.
  - Saves send `basedOn`, and a `conflict` shows a reload-and-compare panel.
  - Existing schedules are editable.
  - Schedules and workflows can be deleted.
  - Run and Start ask for a prompt or input in a modal form.
  - *Acceptance:* component tests per case.
- [x] **AOO-07-06** Truthful statuses:
  - Unknown cost shows "unknown".
  - Workers show `host: absent` when no host runs.
  - Schedules show "not running: module off", "kill switch" or "no host" instead of "active".
  - The overview states its window.
  - Vendor cells link their `source`.
  - Isolation reflects the real setting.
  - *Acceptance:* a model test per mapping.
- [x] **AOO-07-07** A "once" schedule is converted in the schedule's timezone.
  - *Acceptance:* a model test with `Europe/Amsterdam` set and a browser in UTC.
- [x] **AOO-07-08** RunDetail stops polling at a terminal state and fetches logs incrementally (`after_seq`).
  - *Acceptance:* a test counts the calls after `completed`.
- [x] **AOO-07-09** Limits and events pages (or tabs) use the existing `limits`, `limitsSet` and `events` actions.
  - *Acceptance:* e2e story.
- [x] **AOO-07-10** Phone width: no page scrolls sideways at 390 px, the Workers table included. Row buttons have `aria-label`s naming the row. Contrast follows `wcag-contrast`.
  - *Acceptance:* Playwright check at 390 px with `scrollWidth <= clientWidth`, plus an axe run with 0 serious findings.
- [x] **AOO-07-11** Browser stories for the six pages, covering populated, empty, error and module-off states.
  - *Acceptance:* `e2e/admin.spec.ts` additions pass in `tools/ax-admin-e2e.sh`.

- [x] **AOO-07-12** Orchestration navigation: Overview, Agents, Schedules, Workflows, Runs, Events, Workers, Vendors, Budgets, Audit trail. It is shown only while the module is on, and no activation toggle exists outside Settings.
  - *Acceptance:* `pages.test.ts` lists the ten routes behind the module, and a browser story checks that they are absent while the module is off.
- [x] **AOO-07-13** The Overview shows real counts only: active agents, running and queued runs, upcoming schedules, pending approvals, failed and blocked runs, known cost and the number of unknown-cost runs, and readiness (module, service lease, runtimes).
  - *Acceptance:* Each figure is traced to a backend field in a model test. No figure is computed in the UI without its source.
- [x] **AOO-07-14** One table component: sortable, searchable, filterable, paginated, compact rows, row selection where an action needs it, and detail panels (slideouts) instead of full-page navigation.
  - *Acceptance:* A component test for the shared table; every orchestration page uses it.
- [x] **AOO-07-15** Application states loading, empty, disabled, unavailable, degraded, failed and ready are distinct. A failed request is never an empty result, a submit cannot be sent twice, and no success is shown for a refused action.
  - *Acceptance:* A model test for each state mapping; a browser story with the server stopped (connectivity failure).
- [x] **AOO-07-16** Responsive at desktop, tablet (768 px) and phone (390 px): no sideways scrolling, and slideouts and dialogs stay usable.
  - *Acceptance:* Playwright at three widths, with screenshots inspected and stored as evidence.
- [x] **AOO-07-17** No visible action refers to backend functionality that does not exist.
  - *Acceptance:* A test maps every action button to an `ax_orchestration` action that the server lists.
