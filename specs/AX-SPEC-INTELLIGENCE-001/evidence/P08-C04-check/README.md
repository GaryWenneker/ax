# P08-C04 targeted check (OD-29)

Run with `AX_SKIP_WEB_BUILD=1`, `CARGO_INCREMENTAL=0` and an isolated HOME. The three root-only tests were skipped. All build output was deleted.

**First run at `4e06a8fe`.**
- fmt: only the same 8 files that were unformatted before P08.
- clippy (plain and with intelligence) failed on one compile error. A test in `ax-policy/src/ide_seed.rs:3120` still passed `false` where the new `LearnedMemoryText` is expected.
- ax-policy and ax-installer tests: not built, because of that same error.
- ax-cli `--bin ax` (which includes `instructions_cli_tests`) and `p05_selective_seeding`: 380 passed, 0 failed.

**Fix and rerun.** The fix is one line: `LearnedMemoryText::Off`. The rerun results:
- clippy, plain: pass.
- clippy, intelligence: pass.
- ax-policy and ax-installer tests: 809 passed, 0 failed.
