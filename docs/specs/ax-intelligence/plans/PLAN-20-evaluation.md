# Plan 20: Intelligence evaluation engine

Status: **revision 1, 2026-11-29; in force with the spec approval of 2026-11-29.** Belongs to [SPEC.md](../SPEC.md) revision 2.

- Slice: C
- Depends on: [02 AX Intelligence core](PLAN-02-core.md), [08 Intelligence storage and caching](PLAN-08-storage-cache.md)
- Spec scenarios: J1-J4
- Request phase: 20 (see [REQUEST.md](../REQUEST.md))

## Tasks

- [ ] Dataset registry with hash, split seed, development and holdout
- [ ] Metrics: retrieval, evidence correctness, completeness, false positive and negative, abstention, replay fidelity, tokens, cost, latency
- [ ] Baseline, candidate, provider, model and strategy comparisons
- [ ] Shadow execution
- [ ] Bootstrap confidence interval
- [ ] Export

## Acceptance

A box is checked only with a reference to the test or evidence line that shows it.

- [ ] J1 to J4
- [ ] Holdout is read only by the final command (access test)
- [ ] A difference inside the interval is reported as no measured difference
- [ ] Reuses `ax_memory::bench` and the neural fixtures; no second metric implementation

## Deferred, with reason

- Human review interface beyond approve and reject on proposals

## History

| Revision | Date | Change |
|---|---|---|
| 1 | 2026-11-29 | First draft |
