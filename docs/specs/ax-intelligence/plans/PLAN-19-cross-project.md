# Plan 19: Cross-project intelligence

Status: **revision 1, 2026-11-29; in force with the spec approval of 2026-11-29.** Belongs to [SPEC.md](../SPEC.md) revision 2.

- Slice: F
- Depends on: [05 Security, privacy and governance](PLAN-05-policy-privacy.md), [08 Intelligence storage and caching](PLAN-08-storage-cache.md)
- Spec scenarios: I12
- Request phase: 19 (see [REQUEST.md](../REQUEST.md))

## Tasks

- [ ] Explicit shared collections with provenance
- [ ] Permission check on every read
- [ ] Shared rule, skill and memory discovery

## Acceptance

A box is checked only with a reference to the test or evidence line that shows it.

- [ ] Off by default
- [ ] A project never reads another project's unshared item (test)
- [ ] Removing a share removes access on the next request

## Deferred, with reason

- Pattern detection across projects by a model

## History

| Revision | Date | Change |
|---|---|---|
| 1 | 2026-11-29 | First draft |
