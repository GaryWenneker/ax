# Plan 10: Neural intelligence

Status: **revision 1, 2026-11-29; in force with the spec approval of 2026-11-29.** Belongs to [SPEC.md](../SPEC.md) revision 2.

- Slice: C
- Depends on: [09 Context intelligence](PLAN-09-context.md), [20 Intelligence evaluation engine](PLAN-20-evaluation.md)
- Spec scenarios: I3
- Request phase: 10 (see [REQUEST.md](../REQUEST.md))

## Tasks

- [ ] Reranker (external and local model) behind `recovery::select_context`
- [ ] Query expansion and reformulation
- [ ] Retrieval uncertainty and abstention
- [ ] Optional external embeddings into a shadow index keyed by model and dimension
- [ ] Benchmark arms on the existing fixtures

## Acceptance

A box is checked only with a reference to the test or evidence line that shows it.

- [ ] All twelve metrics reported for baseline and each arm
- [ ] No change to `SEMANTIC_WEIGHT`, fusion weights or `NeuralConfig` defaults (diff gate)
- [ ] Indexes of different model or dimension never mix (test)
- [ ] Promotion decision document written from the measured numbers

## Deferred, with reason

- Changing a production default: a separate decision after the measurement

## History

| Revision | Date | Change |
|---|---|---|
| 1 | 2026-11-29 | First draft |
