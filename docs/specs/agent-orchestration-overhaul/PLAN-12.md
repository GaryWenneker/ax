# PLAN-12: final integration and production readiness

Spec: [SPEC.md](SPEC.md) · Previous: [PLAN-11](PLAN-11.md) · Index: [PLANS.md](PLANS.md)

Plan id in ax: `aoo-plan-12`. Depends on: all earlier phases.

Scope: the owner's phase 12 instruction. Replication of definitions and remote workers stay out of scope unless the owner adds them; phase 03 already enforces Primary-only execution locally.

A box is ticked only with the evidence named in `EVIDENCE-12.md`.

## Requirements

- [x] **AOO-12-01** Independent architecture review with fresh context across Settings, Policy, the registry, the services, CLI, MCP, vendors and admin.
  - *Acceptance:* The review report and fixes.
- [ ] **AOO-12-02** Lifecycle: fresh install, upgrade, migration, default off, activation, automatic start, deactivation, shutdown, restart and recovery, with no hand-edited files and no manual scheduler.
  - *Acceptance:* A scripted run on each available platform.
- [ ] **AOO-12-03** End-to-end with a real supported runtime: create, sync, manual, scheduled, event, parallel workflow, approval, budget, cancel, timeout and replay.
  - *Acceptance:* Recorded run ids.
- [x] **AOO-12-04** Failure and security scenarios, the kill switch and duplicate-execution prevention.
  - *Acceptance:* The failure suite results.
- [ ] **AOO-12-05** Platforms: Windows, macOS and Linux builds and tests with evidence, plus Primary and Replica behaviour. No claim without evidence.
  - *Acceptance:* CI or owner-machine logs per platform.
- [x] **AOO-12-06** Full browser pass and the final performance comparison.
  - *Acceptance:* Stories and screenshots; the measurement table.
- [ ] **AOO-12-07** Quality gates: unit, integration, property, browser and E2E tests, clippy and fmt, coverage, mutation testing where required, independent review.
  - *Acceptance:* Gate output.
- [ ] **AOO-12-09** Compile-time exclusion: a cargo feature `orchestration` lets a build leave the module out (master spec N2, first half). Moved from AOO-02-15 per SPEC-10 C3.
  - *Acceptance:* A build without the feature that links no orchestration crate, and its smoke test.
- [x] **AOO-12-10** Interfaces: CLI and MCP parse, authorize, call one service function and format; a test lists the call sites (old AO-9-03, AO-9-05). Moved per SPEC-10 C1.
  - *Acceptance:* The call-site test.
- [ ] **AOO-12-08** Final report and production readiness decision. Not ready while critical defects or unverified execution paths remain. No release or deploy without the owner.
  - *Acceptance:* `FINAL-REPORT.md`.
