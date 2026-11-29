# Plan 04: BYOK and credential management

Status: **revision 1, 2026-11-29; in force with the spec approval of 2026-11-29.** Belongs to [SPEC.md](../SPEC.md) revision 2.

- Slice: A
- Depends on: [02 AX Intelligence core](PLAN-02-core.md)
- Spec scenarios: D1-D8
- Request phase: 04 (see [REQUEST.md](../REQUEST.md))

## Tasks

- [x] `credentials.rs`: reference grammar `env:`, `keychain:`, `file:`
- [x] Keychain store under `io.wenneker.ax.intelligence`, memory store for tests
- [x] Scopes: user and project; several credentials per provider (by name)
- [x] Masking type whose `Debug` and `Display` never print the value; zero on drop
- [ ] `credential set|test|remove|list` commands (plan 22; `set`, `remove`, `present` exist as functions and are tested; `test` needs the gateway of plan 03)
- [ ] `canary-scan.sh`

## Acceptance

A box is checked only with a reference to the test or evidence line that shows it.

- [x] D1 to D4 — evidence: `crates/ax-intelligence/tests/credentials.rs` (11 tests), mutants 63/63. D4 is in `tests/core.rs`. The real OS credential store is not exercised by any test (it would read the owner's keychain); `KeychainStore` is 25 lines over the `keyring` crate and is unverified by test
- [ ] D1 file permission rule against container mounts: open question in SPEC.md
- [ ] D5: canary scan over every artifact of the whole suite, with a negative control that plants the canary
- [x] D7, D8 — evidence: `crates/ax-intelligence/tests/credentials.rs` (11 tests), mutants 63/63
- [x] D6 `provider test`: one listing call, reports valid, invalid or unreachable by code — evidence: `tests/actions.rs` `provider_test_and_model_list_...`, `tests/providers.rs` `d6_...`
- [x] Rotation: replacing a credential takes effect on the next call with no restart — evidence: `crates/ax-intelligence/tests/credentials.rs` (11 tests), mutants 63/63

## Deferred, with reason

- External secret managers and workload identity: the `file:` reference covers mounted secrets; vendor SDK integrations are not built
- Organisation-scope credentials: ax has no organisation identity in the slim build

## History

| Revision | Date | Change |
|---|---|---|
| 1 | 2026-11-29 | First draft |
| 2 | 2026-11-29 | References, store, scopes and masking done and checked. Commands wait for plan 22, `test` for plan 03, the full canary scan for plan 24 |
