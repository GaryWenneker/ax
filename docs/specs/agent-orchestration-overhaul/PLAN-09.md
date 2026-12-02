# PLAN-09: admin UI

Spec: [SPEC.md](SPEC.md) (N15) · Previous: [PLAN-08](PLAN-08.md) · Next: [PLAN-10](PLAN-10.md)

Plan id in ax: `aoo-plan-09`. Depends on: PLAN-03 (service state), PLAN-08.

Numbering: the former PLAN-11.

Fixes: OD-50 to OD-58.

## Requirements

- [ ] **AOO-09-01** A refused or failed tool call renders an error state with the server message and a retry button, never an empty state.
  - *Acceptance:* a component test per page forces `isError` and expects the error text. RED on `7938f5bc` (OD-50).
- [ ] **AOO-09-02** One Agents page, under Policy, with tabs:
  - Definition (form, plus raw source)
  - Run
  - Schedules
  - History
  - Logs

  The second "Agents" entry is removed.
  - *Acceptance:* `pages.test.ts` asserts a single Agents route, and the e2e story covers each tab.
- [ ] **AOO-09-03** With the module off, every orchestration page shows one "Orchestration is off" panel with the reason and how to turn it on. Action buttons are hidden.
  - *Acceptance:* a component test with `overview.module = off`.
- [ ] **AOO-09-04** Destructive and operator actions use `ConfirmDialog`: stop everything, kill switch off, cancel, disable, approve, delete. Action buttons show a busy state and are disabled while busy.
  - *Acceptance:* a test double-clicks Run and gets 1 call.
- [ ] **AOO-09-05** Editors:
  - New definitions require a free id: the server's `exists` error is shown.
  - Saves send `basedOn`, and a `conflict` shows a reload-and-compare panel.
  - Existing schedules are editable.
  - Schedules and workflows can be deleted.
  - Run and Start ask for a prompt or input in a modal form.
  - *Acceptance:* component tests per case.
- [ ] **AOO-09-06** Truthful statuses:
  - Unknown cost shows "unknown".
  - Workers show `host: absent` when no host runs.
  - Schedules show "not running: module off", "kill switch" or "no host" instead of "active".
  - The overview states its window.
  - Vendor cells link their `source`.
  - Isolation reflects the real setting.
  - *Acceptance:* a model test per mapping.
- [ ] **AOO-09-07** A "once" schedule is converted in the schedule's timezone.
  - *Acceptance:* a model test with `Europe/Amsterdam` set and a browser in UTC.
- [ ] **AOO-09-08** RunDetail stops polling at a terminal state and fetches logs incrementally (`after_seq`).
  - *Acceptance:* a test counts the calls after `completed`.
- [ ] **AOO-09-09** Limits and events pages (or tabs) use the existing `limits`, `limitsSet` and `events` actions.
  - *Acceptance:* e2e story.
- [ ] **AOO-09-10** Phone width: no page scrolls sideways at 390 px, the Workers table included. Row buttons have `aria-label`s naming the row. Contrast follows `wcag-contrast`.
  - *Acceptance:* Playwright check at 390 px with `scrollWidth <= clientWidth`, plus an axe run with 0 serious findings.
- [ ] **AOO-09-11** Browser stories for the six pages, covering populated, empty, error and module-off states.
  - *Acceptance:* `e2e/admin.spec.ts` additions pass in `tools/ax-admin-e2e.sh`.
