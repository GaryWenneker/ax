# Plan 05: Security, privacy and governance

Status: **revision 1, 2026-11-29; in force with the spec approval of 2026-11-29.** Belongs to [SPEC.md](../SPEC.md) revision 2.

- Slice: A
- Depends on: [02 AX Intelligence core](PLAN-02-core.md), [04 BYOK and credential management](PLAN-04-credentials.md)
- Spec scenarios: E1-E14, A4
- Request phase: 05 (see [REQUEST.md](../REQUEST.md))

## Tasks

- [x] `policy.rs`: the eleven steps as one function that returns the step that stopped the request
- [x] `privacy.rs`: classification by path then content; detectors for secrets and PII; reversible placeholders
- [x] Instruction-like screening and data delimiting
- [x] `endpoint.rs`: scheme, address class, pinned resolution, loopback opt-in
- [x] Size limits; allowlists
- [x] Response validation: JSON schema and evidence ids
- [x] Offline switch
- [x] Per-request audit row
- [ ] `security_audit_log` row for configuration changes (plan 22, where configuration is changed)

## Acceptance

A box is checked only with a reference to the test or evidence line that shows it.

- [x] E1 to E11, E14 — evidence: `tests/policy.rs` (17), `tests/engine.rs` (17)
- [ ] E12 (proposal permissions: plan 11) and E13 beyond the cache (plans 11, 17)
- [x] A4: zero provider calls in offline mode — evidence: `tests/policy.rs` (17), `tests/engine.rs` (17)
- [x] Property test: generated documents with planted secrets never appear in outbound bytes
- [x] Injection fixture set passes
- [x] Two-project isolation test (cache; `tests/storage.rs`)

## Deferred, with reason

- Retention of provider-side data: documented per provider, not enforceable by ax

## History

| Revision | Date | Change |
|---|---|---|
| 1 | 2026-11-29 | First draft |
| 2 | 2026-11-29 | Gate, privacy, endpoint and response validation done. Mutants for this plan run with the final gauntlet (R5) |
