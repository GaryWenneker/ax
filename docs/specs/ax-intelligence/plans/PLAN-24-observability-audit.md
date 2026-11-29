# Plan 24: Observability, testing and security audit

Status: **revision 1, 2026-11-29; in force with the spec approval of 2026-11-29.** Belongs to [SPEC.md](../SPEC.md) revision 2.

- Slice: G
- Depends on: [09 Context intelligence](PLAN-09-context.md), [10 Neural intelligence](PLAN-10-neural.md), [11 Memory intelligence](PLAN-11-memory.md), [12 Specification and plan intelligence](PLAN-12-spec-plan.md), [13 Replay intelligence](PLAN-13-replay.md), [14 Agent intelligence (reduced)](PLAN-14-agents.md), [15 Predictive context intelligence](PLAN-15-predictive.md), [16 Code and architecture intelligence](PLAN-16-code.md), [17 Scheduling intelligence](PLAN-17-scheduling.md), [18 Adaptive intelligence and learning](PLAN-18-learning.md), [19 Cross-project intelligence](PLAN-19-cross-project.md), [21 AX Admin integration](PLAN-21-admin.md), [22 CLI, MCP and REST integration](PLAN-22-cli-mcp-rest.md), [23 Server, replication and distributed intelligence](PLAN-23-distributed.md)
- Spec scenarios: L, failure model
- Request phase: 24 (see [REQUEST.md](../REQUEST.md))

## Tasks

- [ ] Metrics for every item of the request's phase 24
- [ ] Structured logs with request id
- [ ] Diagnostics capture with redaction and expiry
- [ ] Failure-scenario suite (nineteen scenarios)
- [ ] Load and long-run stability
- [ ] Adversarial pass; independent verification if the owner wants it

## Acceptance

A box is checked only with a reference to the test or evidence line that shows it.

- [ ] Every failure scenario has a named test
- [ ] Canary scan clean over the whole suite
- [ ] Existing ax suite: zero new failures against the recorded baseline
- [ ] Disabled-path regression within 5 percent of the plan 01 latency baseline
- [ ] Mutants script: every mutant killed or classified

## Deferred, with reason

- Real-provider tests: run only when the owner supplies a key reference and a cap

## History

| Revision | Date | Change |
|---|---|---|
| 1 | 2026-11-29 | First draft |
| 2 | 2026-11-29 | Gauntlet, canary scan, mutants and latency done; see EVIDENCE.md. Not done: real-provider tests, long-running stability, admin rendering |
