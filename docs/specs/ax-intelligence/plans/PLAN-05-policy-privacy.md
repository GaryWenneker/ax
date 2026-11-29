# Plan 05: Security, privacy and governance

Status: **revision 1, 2026-11-29; in force with the spec approval of 2026-11-29.** Belongs to [SPEC.md](../SPEC.md) revision 2.

- Slice: A
- Depends on: [02 AX Intelligence core](PLAN-02-core.md), [04 BYOK and credential management](PLAN-04-credentials.md)
- Spec scenarios: E1-E14, A4
- Request phase: 05 (see [REQUEST.md](../REQUEST.md))

## Tasks

- [ ] `policy.rs`: the eleven steps as one function that returns the step that stopped the request
- [ ] `privacy.rs`: classification by path then content; detectors for secrets and PII; reversible placeholders
- [ ] Instruction-like screening and data delimiting
- [ ] `endpoint.rs`: scheme, address class, pinned resolution, loopback opt-in
- [ ] Size limits; allowlists
- [ ] Response validation: JSON schema and evidence ids
- [ ] Offline switch
- [ ] Per-request audit row, plus `security_audit_log` for configuration changes

## Acceptance

A box is checked only with a reference to the test or evidence line that shows it.

- [ ] E1 to E14, each a named test
- [ ] A4: zero connections in offline mode
- [ ] Property test: generated documents with planted secrets never appear in outbound bytes
- [ ] Injection fixture set passes
- [ ] Two-project isolation test

## Deferred, with reason

- Retention of provider-side data: documented per provider, not enforceable by ax

## History

| Revision | Date | Change |
|---|---|---|
| 1 | 2026-11-29 | First draft |
