# P06 boundary (OD-21)

The build ran at `6c5b2380` (code identical to `7b77972b`; the later commit only adds the OD-21 record). It used an isolated HOME and `AX_SKIP_WEB_BUILD=1`.

| Step | Result |
|---|---|
| fmt | exit 1, with the same 8 pre-existing files as the P04 baseline. P06 adds none. |
| clippy, tests, checks | **compile error** in `ax-knowledge`: `config.rs:134` E0106, a missing lifetime specifier. Every step that compiles `ax-knowledge` stopped there, so no tests ran. |

This error stops compilation at name resolution, so later type errors stay hidden. Under OD-22 the fixes are made in P06-C03 with a compile-only check loop.
