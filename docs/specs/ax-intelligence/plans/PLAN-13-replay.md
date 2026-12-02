# Plan 13: Replay intelligence

Status: **revision 1, 2026-11-29; in force with the spec approval of 2026-11-29.** Belongs to [SPEC.md](../SPEC.md) revision 2.

- Slice: D
- Depends on: [05 Security, privacy and governance](PLAN-05-policy-privacy.md), [06 Intelligent model router](PLAN-06-router.md), [07 Budget and cost management](PLAN-07-budget.md), [08 Intelligence storage and caching](PLAN-08-storage-cache.md), [20 Intelligence evaluation engine](PLAN-20-evaluation.md)
- Spec scenarios: I6, J3
- Request phase: 13 (see [REQUEST.md](../REQUEST.md))

## Tasks

- [ ] Replay package builder over durable transcripts, working context, bound spec and plans
- [ ] Exact copy and comparison of identifiers, mandatory rules, spec references
- [ ] Completeness score and missing-information list
- [ ] Cited summary; unsupported statements listed
- [ ] Replay comparison and schema version
- [ ] Replay dataset with independent labels

## Acceptance

A box is checked only with a reference to the test or evidence line that shows it.

- [ ] Measured reconstruction accuracy on the holdout replay set, reported against 95 percent
- [ ] Exact preservation: 100 percent of identifiers, mandatory instructions and spec references, or the failures listed
- [ ] Package valid for another vendor's agent (format test per installer target)
- [ ] Regression set kept in the repository

## History

| Revision | Date | Change |
|---|---|---|
| 1 | 2026-11-29 | First draft |
