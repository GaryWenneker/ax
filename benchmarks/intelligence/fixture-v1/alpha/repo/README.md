# ordermill

A small order-batch pipeline. It reads a batch file of order records, checks
each record, prices it (discount first, then tax), and appends an encoded frame
for each order to the spool.

Batch file format: one record per line, `sku|quantity|unit_price_cents`.

    ordermill <batch-file> [--legacy] [--summary]

- `--legacy` reads the old comma-separated format.
- `--summary` prints a one-line summary of the batch.

Settings live in `src/config.rs`.
