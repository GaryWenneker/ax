# PLAN-01: audit and specification

Spec: [SPEC.md](SPEC.md) · Audit: [AUDIT.md](AUDIT.md) · Index: [PLANS.md](PLANS.md) · Next: [PLAN-02](PLAN-02.md)

Plan id in ax: `aoo-plan-01`. Depends on: nothing. Status: **delivered for review.** The requirements that need a person (approval) or a build are open.

## Requirements

- [x] **AOO-01-01** Earlier orchestration context recovered from the repository: specs, plans, evidence and the implementing commit.
  - *Acceptance:* AUDIT "How this audit was made" names the sources (`docs/specs/agent-orchestration/*`, commit `95842fb8`) and states that no `~/.ax` memories existed in this environment.
  - *Evidence:* AUDIT.md.
- [x] **AOO-01-02** The complete backend execution path from creation to runtime is traced, with each hop marked wired, partial or unwired.
  - *Acceptance:* AUDIT §1 and §2 hold `file:line` for creation, gate, queue, claim, runtime selection, context, workdir, snapshot, spawn, logs, supervision and result.
  - *Evidence:* AUDIT.md, OA-01..03.
- [x] **AOO-01-03** Backend defects listed with severity, location and how to verify.
  - *Acceptance:* every `OD-01..42` has a location and a label (`live`, `code` or `unverified`).
- [x] **AOO-01-04** Frontend audit: inventory of UI actions mapped to backend actions, non-functional actions, misleading statuses, error handling, usability.
  - *Acceptance:* `OD-50..58` with locations. AUDIT §4 states "no action or argument mismatches".
- [x] **AOO-01-05** Reliability audit: scheduler blocking, worker lifecycle, DB contention, concurrency, permissions, budgets, recovery.
  - *Acceptance:* each topic maps to at least one `OD-*` or to a "works" row in AUDIT §4, with its covering test.
- [x] **AOO-01-06** Live verification of capabilities, not only from documentation.
  - *Acceptance:* [evidence/smoke.sh](evidence/smoke.sh) and [evidence/smoke.log](evidence/smoke.log) cover S2–S16. AUDIT §8 gives a pass or fail per step.
- [x] **AOO-01-07** Baseline measured for preflight, DB activity, memory and orchestration overhead.
  - *Acceptance:* AUDIT §5 gives numbers with the build profile and method stated.
- [ ] **AOO-01-08** Existing relevant test suites run and their failures recorded.
  - *Acceptance:* `cargo test -p ax-orchestrator -p ax-policy`, `cargo test -p ax-mcp --test remote_admin` and `npm test` in ax-admin web-ui have run, and their results are recorded in `EVIDENCE-01.md`.
  - *Status:* **open.** Blocked on the owner's build approval (SPEC Q4).
- [x] **AOO-01-09** Master spec `agent-orchestration-overhaul` written, covering architecture, optional module activation, execution, security, UI, vendor integration, performance, migration and testing.
  - *Acceptance:* SPEC.md has a section for each.
- [x] **AOO-01-10** Twelve linked plans, one per phase. Every requirement has a unique id, acceptance criteria and a checkbox.
  - *Acceptance:* PLAN-01..12 exist, link to the previous and next plan, and use ids `AOO-<phase>-<nn>`. `tools`-free check: `grep -c '^- \[[ x]\] \*\*AOO-' PLAN-*.md` is non-zero for each file.
- [ ] **AOO-01-11** Spec and plans stored in ax as **draft** revisions (spec plus 12 plans under it), and findings stored as memories with trigger names.
  - *Acceptance:* `ax spec agent-orchestration-overhaul` prints the spec. `ax recall --cue aoo-handoff` returns the handoff memory.
  - *Status:* **done in this session's ax database only**. That database lives in a disposable cloud container and is not the owner's ax. [store-in-ax.sh](store-in-ax.sh) replays the same commands on the owner's machine. The box stays open until that replay is run there.
- [x] **AOO-01-12** The owner approves SPEC.md and PLAN-02. Approved on 2026-12-08.
  - *Acceptance:* the owner's own words are recorded in PLANS.md "Checkpoint".
  - *Status:* **open.**

## Out of scope

Any code change. Phase 02 work is not started.
