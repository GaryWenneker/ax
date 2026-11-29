# Plan 06: Intelligent model router

Status: **revision 1, 2026-11-29; in force with the spec approval of 2026-11-29.** Belongs to [SPEC.md](../SPEC.md) revision 2.

- Slice: A
- Depends on: [03 Universal model gateway](PLAN-03-gateway.md), [05 Security, privacy and governance](PLAN-05-policy-privacy.md)
- Spec scenarios: F1-F7
- Request phase: 06 (see [REQUEST.md](../REQUEST.md))

## Tasks

- [ ] Profiles: deterministic, local, fast, balanced, reasoning, longContext, embedding, custom
- [ ] Candidate filter and ordering with an explanation list
- [ ] Circuit breaker, exponential backoff with cap, retry limit
- [ ] Rate-limit handling, concurrency limit
- [ ] Health record per provider
- [ ] Local-first decision with a per-capability threshold

## Acceptance

A box is checked only with a reference to the test or evidence line that shows it.

- [ ] F1 to F7
- [ ] Every decision is reproducible from its recorded inputs (replay test)
- [ ] Fallback passes the same policy checks (E14)

## Deferred, with reason

- Routing on historical model performance: needs data from plan 18

## History

| Revision | Date | Change |
|---|---|---|
| 1 | 2026-11-29 | First draft |
