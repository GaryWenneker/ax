# P07 boundary at `c6dd7e48` (OD-24)

Run with `AX_SKIP_WEB_BUILD=1`, `CARGO_INCREMENTAL=0` and an isolated HOME.

| Step | Result |
|---|---|
| fmt | exit 1, with the same 8 pre-existing files as the P04 baseline (`fmt-remaining-files.txt`). P07 adds none. |
| clippy (plain, `-D warnings`, all targets) | No compile errors. 7 lints in `ax-knowledge` (`clippy-lints.txt`): manual checked division, explicit deref, 4 cloned one-element slices, `iter().any` instead of `contains`. They stopped the dependent crates from being checked. |

Under OD-24 the lints were fixed in P07-C03 with a compile-only loop. That also surfaced one unused import in `tests/p07_scenarios.rs`.
