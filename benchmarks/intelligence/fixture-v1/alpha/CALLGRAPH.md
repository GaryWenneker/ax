# alpha call graph (ground truth)

The true call edges of the `ordermill` crate in `alpha/repo/`, at each state of
the event timeline (`events.jsonl`). This file is ground truth about the code
only. It lists no questions and no answers.

## Symbol ids

- A function is `<module>::<function>`, where `<module>` is the file stem under
  `src/` (for example `tax::apply_tax` is `fn apply_tax` in `src/tax.rs`).
- The binary entry point is `main` (`src/main.rs`).
- An integration test is `pipeline_test::<test fn>` (`tests/pipeline_test.rs`).
- A file id is its path relative to `repo/` (for example `src/tax.rs`).
- Private functions are included (`store::append_frame`, `codec::checksum`,
  `retry::backoff_ms`).
- Only calls to functions defined in this crate are edges. Calls into `std`
  and method calls on std types are not edges.

## States

| State | After event | Change |
|---|---|---|
| S0 | seq 3 (`index`) | The repository exactly as in `alpha/repo/` |
| S1 | seq 4 (`code_change` c1) | `tax::apply_tax` edited |
| S2 | seq 5 (`code_change` c2) | `src/legacy_csv.rs` deleted; `src/lib.rs`, `src/cli.rs`, `README.md` modified |
| S3 | seq 6 (`code_change` c3) | `pricing::compute_total` renamed to `pricing::order_total` |

The index is rebuilt at seq 7, so S3 is the indexed state from seq 7 on.

## Edges at S0

| # | Caller | Callee | Call site file |
|---|---|---|---|
| E01 | `main` | `cli::run` | `src/main.rs` |
| E02 | `cli::run` | `legacy_csv::import_legacy_csv` | `src/cli.rs` |
| E03 | `cli::run` | `pipeline::process_batch` | `src/cli.rs` |
| E04 | `cli::run` | `report::summarize` | `src/cli.rs` |
| E05 | `legacy_csv::import_legacy_csv` | `util::is_blank` | `src/legacy_csv.rs` |
| E06 | `legacy_csv::import_legacy_csv` | `util::trim_fields` | `src/legacy_csv.rs` |
| E07 | `legacy_csv::import_legacy_csv` | `pipeline::process_batch` | `src/legacy_csv.rs` |
| E08 | `pipeline::process_batch` | `config::batch_size` | `src/pipeline.rs` |
| E09 | `pipeline::process_batch` | `parser::parse_record` | `src/pipeline.rs` |
| E10 | `pipeline::process_batch` | `validate::check_record` | `src/pipeline.rs` |
| E11 | `pipeline::process_batch` | `pricing::compute_total` | `src/pipeline.rs` |
| E12 | `pipeline::process_batch` | `store::save_order` | `src/pipeline.rs` |
| E13 | `parser::parse_record` | `util::trim_fields` | `src/parser.rs` |
| E14 | `validate::check_record` | `util::is_blank` | `src/validate.rs` |
| E15 | `validate::check_record` | `config::max_quantity` | `src/validate.rs` |
| E16 | `pricing::compute_total` | `discount::apply_discount` | `src/pricing.rs` |
| E17 | `pricing::compute_total` | `tax::apply_tax` | `src/pricing.rs` |
| E18 | `discount::apply_discount` | `config::discount_tiers` | `src/discount.rs` |
| E19 | `discount::apply_discount` | `util::round_half_even` | `src/discount.rs` |
| E20 | `tax::apply_tax` | `config::tax_rate` | `src/tax.rs` |
| E21 | `store::save_order` | `codec::encode_order` | `src/store.rs` |
| E22 | `store::save_order` | `retry::with_retry` | `src/store.rs` |
| E23 | `store::save_order` | `store::append_frame` | `src/store.rs` (inside the closure passed to `retry::with_retry`) |
| E24 | `codec::encode_order` | `codec::checksum` | `src/codec.rs` |
| E25 | `retry::with_retry` | `config::retry_limit` | `src/retry.rs` |
| E26 | `retry::with_retry` | `retry::backoff_ms` | `src/retry.rs` |
| E27 | `report::summarize` | `pricing::compute_total` | `src/report.rs` |
| E28 | `report::summarize` | `config::tax_rate` | `src/report.rs` |
| E29 | `pipeline_test::prices_discount_before_tax` | `pricing::compute_total` | `tests/pipeline_test.rs` |
| E30 | `pipeline_test::rejects_a_record_above_the_quantity_limit` | `pipeline::process_batch` | `tests/pipeline_test.rs` |

Notes:
- `retry::with_retry` also calls its closure argument `op`. That is a dynamic
  call and not an edge; the closure's body is E23.
- `config::tax_rate` reads the constant `config::TAX_RATE_BP`. That is not a
  call edge.
- `config::*` functions, `util::*` functions, `codec::checksum`,
  `store::append_frame` and `retry::backoff_ms` call no crate function.

## Changes per state

**S1 (c1, edit).** `tax::apply_tax` now rounds the tax part half to even
instead of truncating it.
- Added: E31 `tax::apply_tax` → `util::round_half_even` (`src/tax.rs`).
- Kept: E20.

**S2 (c2, delete).** `src/legacy_csv.rs` is deleted, its `mod` line is removed
from `src/lib.rs`, and `cli::run` refuses `--legacy`.
- Removed: E02, E05, E06, E07. The symbol `legacy_csv::import_legacy_csv` and
  the file `src/legacy_csv.rs` no longer exist.

**S3 (c3, rename).** `pricing::compute_total` is renamed to
`pricing::order_total`; its body is unchanged. Its three callers are updated.
- E11 becomes `pipeline::process_batch` → `pricing::order_total`.
- E16 and E17 have caller `pricing::order_total`.
- E27 becomes `report::summarize` → `pricing::order_total`.
- E29 becomes `pipeline_test::prices_discount_before_tax` → `pricing::order_total`.
- The symbol `pricing::compute_total` no longer exists.

## Edges at S3 (final)

E01, E03, E04, E08, E09, E10, E11′, E12, E13, E14, E15, E16′, E17′, E18, E19,
E20, E21, E22, E23, E24, E25, E26, E27′, E28, E29′, E30, E31 (27 edges), where ′
marks an edge whose `compute_total` end is now `order_total`.

## Cross-file call chains

The longest chain, at every state (with `order_total` in place of
`compute_total` from S3):

`main` → `cli::run` → `pipeline::process_batch` → `pricing::compute_total` →
`tax::apply_tax` → `config::tax_rate`

It crosses six files: `src/main.rs`, `src/cli.rs`, `src/pipeline.rs`,
`src/pricing.rs`, `src/tax.rs`, `src/config.rs`.

Other chains of depth 3 or more: `cli::run` → `pipeline::process_batch` →
`store::save_order` → `retry::with_retry` → `config::retry_limit`; and
`pipeline::process_batch` → `pricing::compute_total` →
`discount::apply_discount` → `config::discount_tiers`.

## Module dependencies (`use` edges)

| Module | Depends on (S0) |
|---|---|
| `main` | `cli` (by path `ordermill::cli`) |
| `cli` | `legacy_csv`, `pipeline`, `report` |
| `legacy_csv` | `pipeline`, `util` |
| `pipeline` | `config`, `parser`, `pricing`, `store`, `validate` |
| `parser` | `util` |
| `validate` | `config`, `parser` (type `Record`), `util` |
| `pricing` | `discount`, `parser` (type `Record`), `tax` |
| `discount` | `config`, `util` |
| `tax` | `config` |
| `store` | `codec`, `pipeline` (type `Order`), `retry` |
| `codec` | `pipeline` (type `Order`) |
| `retry` | `config` |
| `report` | `config`, `pipeline` (type `Order`), `pricing` |
| `config`, `util` | none |
| `pipeline_test` | `parser`, `pipeline`, `pricing` |

Changes: at S1 `tax` also depends on `util`. At S2 `legacy_csv` is gone and
`cli` depends on `pipeline` and `report` only.

Direct dependents of `config` (every state): `pipeline`, `validate`,
`discount`, `tax`, `retry`, `report` (6 modules).
