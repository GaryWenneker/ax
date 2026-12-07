# P08 boundary and recheck (OD-28)

All runs used `AX_SKIP_WEB_BUILD=1`, `CARGO_INCREMENTAL=0` and an isolated HOME, and skipped the three root-only tests. All build output was deleted afterwards.

**First run at `b53db045` (head after P08-C02).** No compile errors anywhere in P08.
- Clippy found 8 lints (`first-run-lints.txt`):
  - one `large_enum_variant` on `runner::Final`;
  - seven `cloned_ref_to_slice_refs` in `p08_scenarios.rs`.
- Two tests failed, both because of the tests themselves (`first-run-failures.txt`):
  - The CLI dry-run test still expected the input paths inside the dataset directory. Since C01-SV-F06, inputs are staged under `<job>/inputs/`.
  - The shutdown scenario blocked the runner's own task, so the runner could be frozen in the middle of a store transaction, and recording the job could never succeed. In the daemon, the runner keeps running on other workers. The test now runs the shutdown on a blocking thread and accepts either terminal record.
- `cargo test` stops at the first failing target, so this run did not execute every target. Under OD-28 the fixes went into P08-C03 (`8c51ceab`, `a6b37767`). The two targets were rerun on their own and passed, and then one full recheck ran.

**Full recheck at `a6b37767`.**

| Step | Result |
|---|---|
| fmt | exit 1, with the same 8 files that were unformatted before P08 (`fmt-remaining-files.txt`) |
| clippy, plain: ax-training, ax-knowledge, ax-policy, ax-capability, ax-mcp, ax-cli | pass |
| clippy, intelligence: ax-training, ax-knowledge, ax-mcp, ax-cli | pass |
| tests: ax-training, ax-knowledge, ax-policy, ax-capability | 1,040 passed, 0 failed |
| tests: ax-mcp (with intelligence) | 691 passed, 0 failed |
| tests: ax-cli (replication and intelligence) | 479 passed, 0 failed |
| check: slim with intelligence, slim, default | pass |

In total, 2,210 tests pass and none fail (`test-results.txt`, `summary.txt`). This includes the 23 P08 scenarios with the stub trainer, the CLI training test and the MCP training test. This closes P08 under OD-26. The feasibility gate is recorded as `not_measured`.
