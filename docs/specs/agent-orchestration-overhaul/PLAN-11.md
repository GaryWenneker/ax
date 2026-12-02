# PLAN-11: replication and remote workers

Spec: [SPEC.md](SPEC.md) (deferred items of the earlier spec) · Previous: [PLAN-10](PLAN-10.md) · Next: [PLAN-12](PLAN-12.md)

Plan id in ax: `aoo-plan-11`. Depends on: PLAN-03, PLAN-05.

## Requirements

Phase 03 already enforces Primary-only execution locally: a Replica never takes the service lease, and an unreadable role fails closed. This plan covers what crosses machines.

- [ ] **AOO-11-01** Agent definitions, schedules and workflows replicate through protocol 3 as optional datasets. A received definition arrives disabled and pending review.
  - *Acceptance:* a replication test with a Primary and a Replica; a peer on an older build ignores the datasets.
- [ ] **AOO-11-02** Remote workers authenticate with node credentials and claim runs from the Primary over HTTP, with the same lease and fencing rules as local slots.
  - *Acceptance:* a two-node test where a stale remote worker cannot write.
- [ ] **AOO-11-03** The worker capability report covers OS, architecture, runtimes, capacity, network, accessible projects and isolation, and worker selection explains a refusal.
  - *Acceptance:* `ax worker list --json` across two nodes.
