# Plan 18: Adaptive intelligence and learning

Status: **revision 1, 2026-11-29; in force with the spec approval of 2026-11-29.** Belongs to [SPEC.md](../SPEC.md) revision 2.

- Slice: F
- Depends on: [09 Context intelligence](PLAN-09-context.md), [10 Neural intelligence](PLAN-10-neural.md), [11 Memory intelligence](PLAN-11-memory.md), [13 Replay intelligence](PLAN-13-replay.md), [20 Intelligence evaluation engine](PLAN-20-evaluation.md)
- Spec scenarios: I11
- Request phase: 18 (see [REQUEST.md](../REQUEST.md))

## Tasks

- [ ] Feedback and outcome signal collection
- [ ] Per-project retrieval profile and routing profile as versioned strategies
- [ ] Proposal of threshold and weight changes with evidence
- [ ] Evaluation on holdout against baseline; approval; activation; monitoring; rollback

## Acceptance

A box is checked only with a reference to the test or evidence line that shows it.

- [ ] No strategy activates without evaluation and a person's approval
- [ ] A model never scores its own finding (test on the evaluator wiring)
- [ ] Rollback restores the previous version exactly
- [ ] Report states correlation only; no causal claim in output text

## History

| Revision | Date | Change |
|---|---|---|
| 1 | 2026-11-29 | First draft |
