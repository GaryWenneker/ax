# ordermill

A small order-batch pipeline. It reads a batch file of order records, checks
each record, prices it (discount first, then tax), and appends an encoded frame
for each order to the spool.

Batch file format: one record per line, `sku|quantity|unit_price_cents`.

    ordermill <batch-file> [--summary]

- `--summary` prints a one-line summary of the batch.

The old comma-separated format and its `--legacy` flag were removed.

Settings live in `src/config.rs`.
