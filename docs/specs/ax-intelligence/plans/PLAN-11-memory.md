# Plan 11: Memory intelligence

Status: **revision 1, 2026-11-29; in force with the spec approval of 2026-11-29.** Belongs to [SPEC.md](../SPEC.md) revision 2.

- Slice: D
- Depends on: [05 Security, privacy and governance](PLAN-05-policy-privacy.md), [06 Intelligent model router](PLAN-06-router.md), [07 Budget and cost management](PLAN-07-budget.md), [08 Intelligence storage and caching](PLAN-08-storage-cache.md), [20 Intelligence evaluation engine](PLAN-20-evaluation.md)
- Spec scenarios: I4
- Request phase: 11 (see [REQUEST.md](../REQUEST.md))

## Tasks

- [ ] Classification, importance, temporal relevance, source quality
- [ ] Duplicate and near-duplicate (reuse `find_similar`), contradiction, obsolete
- [ ] Consolidation proposals with original, proposed, reason, evidence, impact, approval, rollback
- [ ] Lifecycle states mapped onto existing status values plus a review record
- [ ] Scheduled maintenance job

## Acceptance

A box is checked only with a reference to the test or evidence line that shows it.

- [ ] Zero memory rows change without a person's confirm (row-hash test)
- [ ] Precision and recall of duplicate and contradiction detection on a labeled set, reported
- [ ] Model-written text never becomes an active memory without confirm
- [ ] Proposals survive restart and can be rolled back

## Deferred, with reason

- Memory revision history: `update()` overwrites in place today; a revision table is proposed to the owner, not built here

## History

| Revision | Date | Change |
|---|---|---|
| 1 | 2026-11-29 | First draft |
