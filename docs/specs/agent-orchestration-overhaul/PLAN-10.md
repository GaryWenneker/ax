# PLAN-10: performance, migration tests, failure suite, docs

Spec: [SPEC.md](SPEC.md) (N14) · Previous: [PLAN-09](PLAN-09.md) · Next: [PLAN-11](PLAN-11.md)

Plan id in ax: `aoo-plan-10`. Depends on: all earlier plans.

Numbering: the former PLAN-12, without the independent audit (now PLAN-12).

## Requirements

- [ ] **AOO-10-01** Contention measurement. Run the host with 2 busy slots next to `ax sync` on this repository, and record p50 and p95 claim and heartbeat latency, lost leases, and busy errors. Decide N14 from the numbers and record the decision as a spec revision.
  - *Acceptance:* `EVIDENCE-10.md` table, with a decision row.
- [ ] **AOO-10-02** Performance targets of the spec measured against the AUDIT §5 baseline, with the same build profile.
  - *Acceptance:* a table with before and after for each target, each either met or listed as a defect.
- [ ] **AOO-10-03** Upgrade test: a database and `~/.ax` from 2026.3.0, holding agents, schedules, runs and global agents, upgrades.
  - *Acceptance:* the PLAN-04 migration report is correct.
  - *Acceptance:* runs and schedules are kept.
  - *Acceptance:* the module stays off until enabled.
  - *Acceptance:* the previous binary still opens the database.
- [ ] **AOO-10-04** Failure suite from the testing strategy:
  - kill the host mid-run;
  - inject SQLITE_BUSY;
  - a corrupt schedule;
  - cancel racing completion;
  - disk full on the log;
  - clock jump forward and back;
  - two hosts.
  - *Acceptance:* each scenario is a named test with its expected terminal states.
- [ ] **AOO-10-05** Real-runtime test with Claude Code on the owner's machine, covering a run, a cancel, a timeout and a replay. Every other vendor stays `not_verified`.
  - *Acceptance:* recorded run ids in the evidence.
- [ ] **AOO-10-06** Documentation:
  - the guide, CLI reference, admin pages, the security model (grants and the run token), the module switch and the upgrade notes;
  - site and README in the same change;
  - no per-version pages;
  - memory stays named as a primary capability (`memory-usp-docs`).
  - *Acceptance:* the doc diff, and the site build passes.
- [ ] **AOO-10-07** The old `docs/specs/agent-orchestration/PLAN.md` status tables are corrected, pointing to this spec. No box in the old SPEC is ticked without evidence.
  - *Acceptance:* diff.
- [ ] **AOO-10-08** (withdrawn: the independent verification is AOO-12-01.)
- [ ] **AOO-10-09** Follow-up spec drafted for the deferred items, without starting them:
  - replication of definitions;
  - remote workers;
  - Primary-only scheduling across nodes;
  - new workflow node types;
  - further vendors.
  - *Acceptance:* a draft exists in ax.
