---
id: PLAN-ALPHA-001
record_id: PLAN-ALPHA-001
title: Bring ordermill in line with SPEC-ALPHA-001 revision 2
created_at: 1772096400000
author: alice
spec: SPEC-ALPHA-001@r2
---

# PLAN-ALPHA-001: bring ordermill in line with SPEC-ALPHA-001 revision 2

Written 2026-02-26 by alice. Step status is as of that date.

| Step | Work | Files | Status on 2026-02-26 |
|---|---|---|---|
| P1 | Raise the retry limit from 3 to 5 and add the doubling backoff | `src/config.rs`, `src/retry.rs` | done 2026-02-10 |
| P2 | Replace JSON lines by the framed binary codec with checksum | `src/codec.rs`, `src/store.rs` | done 2026-02-12 |
| P3 | Round the tax part half to even in `tax::apply_tax` instead of truncating | `src/tax.rs` | open |
| P4 | Remove the comma-separated reader `src/legacy_csv.rs` and the `--legacy` flag | `src/legacy_csv.rs`, `src/lib.rs`, `src/cli.rs` | open, not before 2026-03-10 |
| P5 | Rename `pricing::compute_total` to `pricing::order_total` and update its callers | `src/pricing.rs`, `src/pipeline.rs`, `src/report.rs`, `tests/pipeline_test.rs` | open |
| P6 | Lower the batch size to 250, the quantity limit to 400, the tax rate to 21% and add the 5% tier | `src/config.rs` | done 2026-02-25 |

## Order

P3 goes first because it changes totals. P4 waits until no batch file in the
comma format has arrived for two weeks. P5 is a pure rename and goes last.

## Risk

`src/config.rs` is read by six modules, so P6 is reviewed by bob as well.
