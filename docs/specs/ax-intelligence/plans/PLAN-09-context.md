# Plan 09: Context intelligence

Status: **revision 1, 2026-11-29; in force with the spec approval of 2026-11-29.** Belongs to [SPEC.md](../SPEC.md) revision 2.

- Slice: C
- Depends on: [05 Security, privacy and governance](PLAN-05-policy-privacy.md), [06 Intelligent model router](PLAN-06-router.md), [07 Budget and cost management](PLAN-07-budget.md), [08 Intelligence storage and caching](PLAN-08-storage-cache.md), [20 Intelligence evaluation engine](PLAN-20-evaluation.md)
- Spec scenarios: I1, I2
- Request phase: 09 (see [REQUEST.md](../REQUEST.md))

## Tasks

- [ ] Candidate consolidation from existing preflight blocks
- [ ] Local relevance, duplicate, conflict and missing-context checks
- [ ] Uncertainty estimate that decides whether a model is asked
- [ ] Selection prompt and schema; evidence validation
- [ ] Token-aware assembly that cannot drop a mandatory block
- [ ] Optional hook in preflight between `predicted_block` and `maybe_reorder`, off by default

## Acceptance

A box is checked only with a reference to the test or evidence line that shows it.

- [ ] I1 property test: mandatory blocks survive any model output
- [ ] I2: preflight never waits on an external call; deadline honored
- [ ] Measured: unnecessary context tokens against the baseline on the evaluation set, with completeness; reported whether or not the 20 percent target is met
- [ ] Preflight with the capability off is byte-identical

## History

| Revision | Date | Change |
|---|---|---|
| 1 | 2026-11-29 | First draft |
