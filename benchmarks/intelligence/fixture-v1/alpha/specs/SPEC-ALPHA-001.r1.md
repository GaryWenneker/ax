---
id: SPEC-ALPHA-001
revision: 1
record_id: SPEC-ALPHA-001@r1
title: ordermill batch pipeline
status: superseded
approved_at: 1768903200000
approved_by: alice
supersedes: none
superseded_by: SPEC-ALPHA-001@r2
---

# SPEC-ALPHA-001 revision 1: ordermill batch pipeline

Approved 2026-01-20 by alice.

## Input

- A batch file holds one order record per line: `sku|quantity|unit_price_cents`.
- The old comma-separated format must stay supported, with no end date.
- A batch holds at most 500 records.
- A record may order at most 1000 units.

## Pricing

- Money is integer cents. Floating point is not allowed.
- One volume discount tier: 2% off when the gross reaches 10,000 cents.
- The discount is applied first, then the tax, on the discounted amount.
- The tax rate is 19%.
- The spec does not say how a fraction of a cent of tax is rounded.

## Storage

- Each order is stored as one JSON object per line (JSON lines).
- A failed write is retried 3 times.

## Operations

- A nightly job drains stored orders.
