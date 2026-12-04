# PLAN-09: scheduling and event automation

Spec: [SPEC.md](SPEC.md) · Previous: [PLAN-08](PLAN-08.md) · Next: [PLAN-10](PLAN-10.md)

Plan id in ax: `aoo-plan-09`. Depends on: PLAN-03, PLAN-05, PLAN-07.

Scope: the owner's phase 09 instruction.

A box is ticked only with the evidence named in `EVIDENCE-09.md`.

## Requirements

- [ ] **AOO-09-01** Structured schedule editor for cron, interval, once, startup, manual and event triggers, with edit, duplicate, delete, activate and pause. New schedules start paused.
  - *Acceptance:* Backend tests per trigger kind; a browser story.
- [ ] **AOO-09-02** Calendar view and an upcoming-runs list with plain-language descriptions, timezone and DST handling, missed-run and overlap policies shown, and local plus authoritative times.
  - *Acceptance:* Model tests for DST transitions; a calendar test.
- [ ] **AOO-09-03** Events page: history, triggers, source, payload, correlation, processing status. Only event sources that exist are offered.
  - *Acceptance:* Remote `events` action tests and a browser story.
- [ ] **AOO-09-04** Trigger safeguards: filter validation, deduplication, cooldown, debounce (trailing edge), correlation, maximum depth and self-trigger protection. External payloads are untrusted.
  - *Acceptance:* Tests for each safeguard, including an event storm of 1,000 events.
- [ ] **AOO-09-05** Scheduled and event work uses the shared authorization, queue, budget and execution path, and states an actionable blocking reason.
  - *Acceptance:* An integration test through the service.
- [ ] **AOO-09-06** Disabling orchestration stops new automated runs immediately.
  - *Acceptance:* Integration test: disable, then no new run within one tick.
- [ ] **AOO-09-07** Concurrent scheduler ticks, duplicate events and event storms create no duplicate runs.
  - *Acceptance:* Two-process and storm tests.
