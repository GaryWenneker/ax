# Plan 16: Code and architecture intelligence

Status: **revision 1, 2026-11-29; in force with the spec approval of 2026-11-29.** Belongs to [SPEC.md](../SPEC.md) revision 2.

- Slice: E
- Depends on: [05 Security, privacy and governance](PLAN-05-policy-privacy.md), [06 Intelligent model router](PLAN-06-router.md), [07 Budget and cost management](PLAN-07-budget.md), [08 Intelligence storage and caching](PLAN-08-storage-cache.md)
- Spec scenarios: I7
- Request phase: 16 (see [REQUEST.md](../REQUEST.md))

## Tasks

- [ ] Finding contract
- [ ] Deterministic findings from `ax-graph`, `ax-core`, `ax-tia`
- [ ] Optional model explanation and prioritisation
- [ ] Spec-violation findings through plan 12 links

## Acceptance

A box is checked only with a reference to the test or evidence line that shows it.

- [ ] Every finding has all eight fields
- [ ] `confirmed` only from deterministic checks
- [ ] Known cycles and dead code in a fixture project are found

## Deferred, with reason

- Semantic duplication and performance findings beyond graph evidence are `suspected` only

## History

| Revision | Date | Change |
|---|---|---|
| 1 | 2026-11-29 | First draft |
