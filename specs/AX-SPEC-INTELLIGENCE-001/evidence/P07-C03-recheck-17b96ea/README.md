# P07-C03 recheck (OD-24, OD-25)

C03 fixed the 7 boundary lints and one unused test import, and filled in the `p07_golden` values. Those values were computed once at the build with `print_golden_values` (OD-24), and the two pinning tests are now active. All of this is in `17b96ead`.

The full recheck ran at `17b96ead` (no uncommitted changes), with `AX_SKIP_WEB_BUILD=1`, `CARGO_INCREMENTAL=0` and an isolated HOME. The three root-only tests were skipped. All build output is deleted.

| Step | Result |
|---|---|
| fmt | exit 1, with the same 8 pre-existing files only |
| clippy (plain): ax-knowledge, ax-policy, ax-capability, ax-mcp, ax-cli | pass |
| clippy (intelligence): ax-knowledge, ax-mcp, ax-cli | pass |
| tests: ax-knowledge, ax-policy, ax-capability | 916 passed, 2 failed (see below) |
| tests: ax-mcp (with intelligence) | 688 passed, 0 failed |
| tests: ax-cli | 469 passed, 0 failed |
| check: slim with intelligence, slim, default | pass |

The 10 P07 scenarios, the 3 golden tests and the CLI and MCP dataset tests all pass.

**The two failures** were unit tests in `reflection::validate`. Their expected reasons dated from before C01-A, which runs the ineligible-text check first. When an answer quotes evidence that has since become conflicted or stale, the check rejects it as `ineligible_text_leak` and drops its text (T3); it no longer reports an evidence reason. The behaviour is correct. Commit `e00a137f` changed only the two tests: they now expect the leak reason and check the evidence result separately.

With the owner's approval (OD-25), `cargo test -p ax-knowledge --lib` was rerun once at `e00a137f`: 178 passed, 0 failed (`rerun-results.txt`).

Totals: 2,075 tests pass and 0 fail: 916 + 688 + 469 from the recheck, plus the 2 fixed tests. Together with the boundary (`evidence/P07-boundary-c6dd7e4`), this closes P07.
