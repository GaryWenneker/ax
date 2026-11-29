# Plan 02: AX Intelligence core

Status: **revision 1, 2026-11-29; in force with the spec approval of 2026-11-29.** Belongs to [SPEC.md](../SPEC.md) revision 2.

- Slice: A
- Depends on: [01 Repository and architecture discovery](PLAN-01-discovery.md)
- Spec scenarios: A1-A6, B1-B5
- Request phase: 02 (see [REQUEST.md](../REQUEST.md))

## Tasks

- [ ] Crate `crates/ax-intelligence`, workspace member, feature `intelligence` in `ax-cli` and `ax-mcp`
- [ ] `contract.rs`: the sixteen contract types with `schemaVersion`
- [ ] `config.rs`: `intelligence` key, levels 0 to 4 at user and project scope, validation
- [ ] `error.rs`: `IntelligenceError` with stable codes
- [ ] Deadline and cancellation plumbing
- [ ] Mock provider and fixture set
- [ ] Provider and store injected through traits (no global state)

## Acceptance

A box is checked only with a reference to the test or evidence line that shows it.

- [ ] A1: builds without the feature; command and tool absent; dependency tree clean
- [ ] A2: no table, file or socket when unconfigured
- [ ] A3: preflight byte-identical with the feature off
- [ ] A5, A6: level rules
- [ ] B1: version handling round-trip property test
- [ ] B2: each invalid configuration is named
- [ ] B3, B4: deadline and cancel
- [ ] B5: mock is deterministic

## History

| Revision | Date | Change |
|---|---|---|
| 1 | 2026-11-29 | First draft |
