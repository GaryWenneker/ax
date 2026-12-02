# Plan 12: Specification and plan intelligence

Status: **revision 1, 2026-11-29; in force with the spec approval of 2026-11-29.** Belongs to [SPEC.md](../SPEC.md) revision 2.

- Slice: D
- Depends on: [05 Security, privacy and governance](PLAN-05-policy-privacy.md), [06 Intelligent model router](PLAN-06-router.md), [07 Budget and cost management](PLAN-07-budget.md), [08 Intelligence storage and caching](PLAN-08-storage-cache.md), [20 Intelligence evaluation engine](PLAN-20-evaluation.md)
- Spec scenarios: I5
- Request phase: 12 (see [REQUEST.md](../REQUEST.md))

## Tasks

- [ ] Markdown checkbox and acceptance-criteria parser
- [ ] Deterministic checks: completeness, stale plan pin, changed files since approval, unchecked boxes
- [ ] Requirement to plan to code to test to result trace, stored as links
- [ ] Model-assisted ambiguity and contradiction findings
- [ ] Change proposals as spec or plan draft revisions through the existing registry
- [ ] Triggers on code change and on spec change

## Acceptance

A box is checked only with a reference to the test or evidence line that shows it.

- [ ] Known violations in a labeled set are found; every `confirmed` finding has evidence that resolves
- [ ] A checkbox checked by an agent without resolvable evidence is rejected
- [ ] An approved spec body is never rewritten (hash test)
- [ ] Works with `hierarchy_v2` off and on

## History

| Revision | Date | Change |
|---|---|---|
| 1 | 2026-11-29 | First draft |
