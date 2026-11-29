# Plan 02: AX Intelligence core

Status: **revision 1, 2026-11-29; in force with the spec approval of 2026-11-29.** Belongs to [SPEC.md](../SPEC.md) revision 2.

- Slice: A
- Depends on: [01 Repository and architecture discovery](PLAN-01-discovery.md)
- Spec scenarios: A1-A6, B1-B5
- Request phase: 02 (see [REQUEST.md](../REQUEST.md))

## Tasks

- [x] Crate `crates/ax-intelligence`, workspace member
- [ ] Feature `intelligence` in `ax-cli` and `ax-mcp` (done with plan 22, where the command and the tool are added)
- [x] `contract.rs`: the sixteen contract types with `schemaVersion`
- [x] `config.rs`: `intelligence` key, levels 0 to 4 at user and project scope, validation
- [x] `error.rs`: `IntelligenceError` with stable codes
- [x] Deadline and cancellation plumbing
- [x] Mock provider and fixture set
- [ ] Provider and store injected through traits (no global state)

## Acceptance

A box is checked only with a reference to the test or evidence line that shows it.

- [ ] A1: builds without the feature; command and tool absent; dependency tree clean
- [x] A2: no table, file or socket when unconfigured — evidence: `crates/ax-intelligence/tests/core.rs`, 29 passed; mutants 26/26 (commit after `ba9f8e0c`). Covers configuration loading (no file created, none needed); "no table, no socket" is rechecked when storage and the gateway exist (plans 03, 08)
- [ ] A3: preflight byte-identical with the feature off
- [x] A5, A6: level rules — evidence: `crates/ax-intelligence/tests/core.rs`, 29 passed; mutants 26/26 (commit after `ba9f8e0c`)
- [x] B1: version handling round-trip property test — evidence: `crates/ax-intelligence/tests/core.rs`, 29 passed; mutants 26/26 (commit after `ba9f8e0c`)
- [x] B2: each invalid configuration is named — evidence: `crates/ax-intelligence/tests/core.rs`, 29 passed; mutants 26/26 (commit after `ba9f8e0c`)
- [x] B3, B4: deadline and cancel — evidence: `crates/ax-intelligence/tests/core.rs`, 29 passed; mutants 26/26 (commit after `ba9f8e0c`). B4 "no result is cached, one audit row" is checked in plans 05 and 08
- [x] B5: mock is deterministic — evidence: `crates/ax-intelligence/tests/core.rs`, 29 passed; mutants 26/26 (commit after `ba9f8e0c`)

## History

| Revision | Date | Change |
|---|---|---|
| 1 | 2026-11-29 | First draft |
| 2 | 2026-11-29 | In-crate work done and checked. A1 and A3 need the `ax-cli` and `ax-mcp` wiring and stay open until plan 22 |
