# Plan 06: Intelligent model router

Status: **revision 1, 2026-11-29; in force with the spec approval of 2026-11-29.** Belongs to [SPEC.md](../SPEC.md) revision 2.

- Slice: A
- Depends on: [03 Universal model gateway](PLAN-03-gateway.md), [05 Security, privacy and governance](PLAN-05-policy-privacy.md)
- Spec scenarios: F1-F7
- Request phase: 06 (see [REQUEST.md](../REQUEST.md))

## Tasks

- [x] Profiles: deterministic, local, fast, balanced, reasoning, longContext, embedding, custom
- [x] Candidate filter and ordering with an explanation list
- [x] Circuit breaker, exponential backoff with cap, retry limit
- [x] Rate-limit handling, concurrency limit
- [x] Health record per provider (in process; the `intelligence_providers` table is written in plan 22)
- [ ] Local-first decision with a per-capability threshold (F2: each capability decides before it calls the engine; plans 09 to 16)

## Acceptance

A box is checked only with a reference to the test or evidence line that shows it.

- [x] F1, F3 to F7 — evidence: `tests/router.rs` (6), `tests/engine.rs`
- [ ] F2 (with the capabilities)
- [x] Every decision is reproducible from its inputs (`f3_every_rejected_candidate_has_its_reason`)
- [x] Fallback passes the same policy checks (E14)

## Deferred, with reason

- Routing on historical model performance: needs data from plan 18

## History

| Revision | Date | Change |
|---|---|---|
| 1 | 2026-11-29 | First draft |
| 2 | 2026-11-29 | Router and breaker done, wired through the engine |
