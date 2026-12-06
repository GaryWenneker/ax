# PLAN-11: monitoring, budgets and performance

Spec: [SPEC.md](SPEC.md) · Previous: [PLAN-10](PLAN-10.md) · Next: [PLAN-12](PLAN-12.md)

Plan id in ax: `aoo-plan-11`. Depends on: all earlier phases.

Scope: the owner's phase 11 instruction. It takes the former budget plan (AOO-11-01..08) and the performance and failure rows of the former PLAN-10 (AOO-11-09..17).

A box is ticked only with the evidence named in `EVIDENCE-11.md`. Ticked at the phase close (slice 11-F, 2026-12-06); each unticked row says why.

## Requirements


- [x] **AOO-11-01** An approved run under a monetary limit reserves an amount:
  - `budget.maxCostUsd`, when the agent sets it;
  - otherwise the limit's `perRunDefaultUsd`;
  - otherwise nothing: approval is refused with the reason.
  - *Acceptance:* approve, finish with unknown cost, then `used` includes the reservation. RED on `7938f5bc`.
- [x] **AOO-11-02** Each attempt is a ledger row: run id, attempt, reserved, reported, kind. Retries add rows and never overwrite one.
  - *Acceptance:* 3 attempts at $1 each give `used = 3`.
- [x] **AOO-11-03** Retry re-checks the budget in the same transaction as the requeue.
  - *Acceptance:* a retry that would pass the limit becomes `budget_exceeded`.
- [x] **AOO-11-04** A limit that cannot be parsed fails closed: runs under it need approval, and `ax run budget` shows the parse error.
  - *Acceptance:* test.
- [x] **AOO-11-05** Budgets live in ax-usage budget settings with scopes: project, agent, schedule, workflow, vendor, installation. Periods: day, week, month. The orchestrator ledger reads those settings.
  - *Acceptance:* `ax budget` shows orchestration scopes, and an agent-scope limit binds a run.
- [x] **AOO-11-06** The per-run `maxCostUsd` is enforced where the runtime reports cost during a run (stream parse). Otherwise it is listed in `unenforced()` as `cost cap (post-hoc)`, and the report says so.
  - *Acceptance:* the fake vendor streams cost and is stopped at the cap, or the agent shows `post-hoc` in validation.
  - *Evidence:* the preview and `unenforced()` name `cost cap (post-hoc)` (`budget_ledger.rs` scenario 6, `1aa43043`); the export report says so since the after-phase fix batch part 1 (`export_report.rs` `the_export_report_names_the_cost_cap_as_post_hoc`, seen red first; EVIDENCE-11 part A2).
- [x] **AOO-11-07** Unknown cost is shown as "unknown" everywhere: CLI, MCP and admin per-agent totals.
  - *Acceptance:* an agent with 2 unknown-cost runs shows `unknown (2 runs)`, never `$0.00` (OD-54).
- [x] **AOO-11-08** Reports label each limit as `hard` (enforced before or during the run) or `estimate` (post-hoc or reported).
  - *Acceptance:* `ax run budget --json` has a `kind` per limit.


- [x] **AOO-11-09** Contention measurement. Run the host with 2 busy slots next to `ax sync` on this repository, and record p50 and p95 claim and heartbeat latency, lost leases, and busy errors. Decide N14 from the numbers and record the decision as a spec revision.
  - *Acceptance:* `EVIDENCE-10.md` table, with a decision row.
- [ ] **AOO-11-10** Performance targets of the spec measured against the AUDIT §5 baseline, with the same build profile.
  - *Acceptance:* a table with before and after for each target, each either met or listed as a defect.
  - *Not ticked:* the fix batch (EVIDENCE-11 part 2) measured every target: preflight met like-for-like, idle writes and log batching fixed and met, tick latency met. The RSS overhead was measured on `ax mcp remote serve`, not on `ax server run` as SPEC.md says (draft revision note R26), and tick latency not beside `ax sync`. Phase 12 runs them again (AOO-12-06).
- [ ] **AOO-11-11** Upgrade test: a database and `~/.ax` from 2026.3.0, holding agents, schedules, runs and global agents, upgrades.
  - *Acceptance:* the PLAN-04 migration report is correct.
  - *Acceptance:* runs and schedules are kept.
  - *Acceptance:* the module stays off until enabled.
  - *Acceptance:* the previous binary still opens the database.
  - *Not ticked:* the upgrade test covers the first three; the previous binary check is partly verified (only the `ax-orchestrator` library of `7938f5bc`, reads only, global agents not checked; revision note R20). Phase 12 (AOO-12-02).
- [x] **AOO-11-12** Failure suite from the testing strategy:
  - kill the host mid-run;
  - inject SQLITE_BUSY;
  - a corrupt schedule;
  - cancel racing completion;
  - disk full on the log;
  - clock jump forward and back;
  - two hosts.
  - *Acceptance:* each scenario is a named test with its expected terminal states.
- [ ] **AOO-11-13** Real-runtime test with Claude Code on the owner's machine, covering a run, a cancel, a timeout and a replay. Every other vendor stays `not_verified`.
  - *Acceptance:* recorded run ids in the evidence.
  - *Not ticked:* not verified, moved to AOO-12-03 (SPEC-11 Q11-1): no machine of the owner was attached and paid calls need the owner's yes.
- [x] **AOO-11-14** Documentation:
  - the guide, CLI reference, admin pages, the security model (grants and the run token), the module switch and the upgrade notes;
  - site and README in the same change;
  - no per-version pages;
  - memory stays named as a primary capability (`memory-usp-docs`).
  - *Acceptance:* the doc diff, and the site build passes.
  - *Evidence:* the doc diff in 11-F `db4d5bca` and fix batch part 1 `ea7849b3`; the site build passes on `ea7849b3` (clean working tree): `npm ci`, the `build` script's steps without the OG image render (`write-latest-version`, `write-azure-template`, `write-deploy-assets`, `astro build`: 53 pages, 0 errors, two warnings that predate phase 11: an empty `i18n` collection and the 404 entry), site tests 115/115. `scripts/audit-documentation.mjs` fails with 48 issues, all present at the phase-10 release `35cb7ea4` too (57 there; the 9 more are deploy files the build writes); none names a page phase 11 changed (they concern old-ax routes and settings, HTTP routes, three installation fragments and four screenshot provenance files).
- [x] **AOO-11-15** The old `docs/specs/agent-orchestration/PLAN.md` status tables are corrected, pointing to this spec. No box in the old SPEC is ticked without evidence.
  - *Acceptance:* diff.
  - *Evidence:* slice 11-F `db4d5bca` (EVIDENCE-11, requirement table).
- [ ] **AOO-11-16** (withdrawn: the independent verification is AOO-12-01.)
- [x] **AOO-11-17** Follow-up spec drafted for the deferred items, without starting them:
  - replication of definitions;
  - remote workers;
  - Primary-only scheduling across nodes;
  - new workflow node types;
  - further vendors.
  - *Acceptance:* a draft exists in ax.
  - *Evidence:* the draft `agent-orchestration-followup` is stored in ax (version 1, not execution-ready) and in `docs/specs/agent-orchestration-followup/SPEC.md`, committed in 11-F `db4d5bca`.

- [x] **AOO-11-18** Shared health model: module, service state, scheduler and worker heartbeat, runtime readiness, database health, queue depth, active and blocked runs, all from runtime evidence.
  - *Acceptance:* The health endpoint fields are traced to their sources in tests.
- [x] **AOO-11-19** Runs page: search, filters, state transitions, duration, trigger, agent revision, runtime, incremental logs, snapshot, cost, blocking reason, cancel, retry and replay.
  - *Acceptance:* A browser story; a backend test of `logs(after_seq)`.
- [x] **AOO-11-20** Audit trail of configuration, revision, permission, approval, execution and budget decisions, kept apart from technical logs. ax-admin request traffic does not pollute project activity logs.
  - *Acceptance:* Tests that check which log each action writes.
- [x] **AOO-11-21** Database: query plans and indexes checked, no repeated schema checks on hot paths, bounded retention that keeps the audit.
  - *Acceptance:* EXPLAIN output in the evidence; a retention test.
- [x] **AOO-11-22** Measurements against the phase 01 baseline: disabled, idle, 1 agent, N agents, large history, contention, high event volume, concurrent preflights.
  - *Acceptance:* The table in EVIDENCE-11.
