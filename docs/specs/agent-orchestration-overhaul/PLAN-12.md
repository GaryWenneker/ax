# PLAN-12: performance, migration tests, failure suite, docs, independent audit

Spec: [SPEC.md](SPEC.md) (N14, performance targets, testing strategy) · Previous: [PLAN-11](PLAN-11.md) · Index: [PLANS.md](PLANS.md)

Plan id in ax: `aoo-plan-12`. Depends on: all earlier plans.

Fixes: OA-05, OA-10. Old ids: AO-13-*, AO-14-*, AO-15-*.

## Requirements

- [ ] **AOO-12-01** Contention measurement. Run the host with 2 busy slots next to `ax sync` on this repository, and record p50 and p95 claim and heartbeat latency, lost leases, and busy errors. Decide N14 from the numbers and record the decision as a spec revision.
  - *Acceptance:* `EVIDENCE-12.md` table, with a decision row.
- [ ] **AOO-12-02** Performance targets of the spec measured against the AUDIT §5 baseline, with the same build profile.
  - *Acceptance:* a table with before and after for each target, each either met or listed as a defect.
- [ ] **AOO-12-03** Upgrade test: a database and `~/.ax` from 2026.3.0, holding agents, schedules, runs and global agents, upgrades.
  - *Acceptance:* the PLAN-02 import report is correct.
  - *Acceptance:* runs and schedules are kept.
  - *Acceptance:* the module stays off until enabled.
  - *Acceptance:* the previous binary still opens the database.
- [ ] **AOO-12-04** Failure suite from the testing strategy:
  - kill the host mid-run;
  - inject SQLITE_BUSY;
  - a corrupt schedule;
  - cancel racing completion;
  - disk full on the log;
  - clock jump forward and back;
  - two hosts.
  - *Acceptance:* each scenario is a named test with its expected terminal states.
- [ ] **AOO-12-05** Real-runtime test with Claude Code on the owner's machine, covering a run, a cancel, a timeout and a replay. Every other vendor stays `not_verified`.
  - *Acceptance:* recorded run ids in the evidence.
- [ ] **AOO-12-06** Documentation:
  - the guide, CLI reference, admin pages, the security model (grants and the run token), the module switch and the upgrade notes;
  - site and README in the same change;
  - no per-version pages;
  - memory stays named as a primary capability (`memory-usp-docs`).
  - *Acceptance:* the doc diff, and the site build passes.
- [ ] **AOO-12-07** The old `docs/specs/agent-orchestration/PLAN.md` status tables are corrected, pointing to this spec. No box in the old SPEC is ticked without evidence.
  - *Acceptance:* diff.
- [ ] **AOO-12-08** Independent verification by a fresh-context reviewer (old-coder independent verification) against SPEC.md. Every `AOO-*` box is ticked only with evidence, and untested items are listed as untested.
  - *Acceptance:* the final report in `EVIDENCE-12.md`.
- [ ] **AOO-12-09** Follow-up spec drafted for the deferred items, without starting them:
  - replication of definitions;
  - remote workers;
  - Primary-only scheduling across nodes;
  - new workflow node types;
  - further vendors.
  - *Acceptance:* a draft exists in ax.
