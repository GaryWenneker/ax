# Plan 04: BYOK and credential management

Status: **revision 1, 2026-11-29; in force with the spec approval of 2026-11-29.** Belongs to [SPEC.md](../SPEC.md) revision 2.

- Slice: A
- Depends on: [02 AX Intelligence core](PLAN-02-core.md)
- Spec scenarios: D1-D8
- Request phase: 04 (see [REQUEST.md](../REQUEST.md))

## Tasks

- [ ] `credentials.rs`: reference grammar `env:`, `keychain:`, `file:`
- [ ] Keychain store under `io.wenneker.ax.intelligence`, memory store for tests
- [ ] Scopes: user and project; several credentials per provider
- [ ] Masking type whose `Debug` and `Display` never print the value; zero on drop
- [ ] `credential set|test|remove|list`
- [ ] `canary-scan.sh`

## Acceptance

A box is checked only with a reference to the test or evidence line that shows it.

- [ ] D1 to D4
- [ ] D5: canary scan over every artifact of the whole suite, with a negative control that plants the canary
- [ ] D6 to D8
- [ ] Rotation: replacing a credential takes effect on the next call with no restart

## Deferred, with reason

- External secret managers and workload identity: the `file:` reference covers mounted secrets; vendor SDK integrations are not built
- Organisation-scope credentials: ax has no organisation identity in the slim build

## History

| Revision | Date | Change |
|---|---|---|
| 1 | 2026-11-29 | First draft |
