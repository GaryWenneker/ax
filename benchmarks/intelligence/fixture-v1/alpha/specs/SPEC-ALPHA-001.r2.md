---
id: SPEC-ALPHA-001
revision: 2
record_id: SPEC-ALPHA-001@r2
title: ordermill batch pipeline
status: approved
approved_at: 1771930800000
approved_by: alice
supersedes: SPEC-ALPHA-001@r1
superseded_by: none
---

# SPEC-ALPHA-001 revision 2: ordermill batch pipeline

Approved 2026-02-24 by alice. Supersedes revision 1.

## Input

- A batch file holds one order record per line: `sku|quantity|unit_price_cents`.
- The old comma-separated format is deprecated. It may be removed from
  2026-03-10 on.
- A batch holds at most 250 records (was 500).
- A record may order at most 400 units (was 1000).

## Pricing

- Money is integer cents. Floating point is not allowed.
- Two volume discount tiers: 2% off from 10,000 cents gross, 5% off from
  50,000 cents gross. The highest tier reached applies.
- The discount is applied first, then the tax, on the discounted amount.
- The tax rate is 21% (was 19%).
- The tax part is rounded half to even to whole cents. It is never truncated.

## Storage

- Each order is stored in the spool as a frame: a 4-byte big-endian payload
  length, the UTF-8 payload `sku|quantity|total_cents`, and a 2-byte checksum
  (the byte sum modulo 65521). JSON lines are no longer used.
- A failed write is retried 5 times (was 3), with a backoff that starts at
  50 ms and doubles, capped at 800 ms.

## Operations

- The nightly job kestrel-drain drains the spool.

## Changes from revision 1

| Item | Revision 1 | Revision 2 |
|---|---|---|
| Batch size | 500 | 250 |
| Quantity limit | 1000 | 400 |
| Discount tiers | 2% from 10,000 | 2% from 10,000; 5% from 50,000 |
| Tax rate | 19% | 21% |
| Tax rounding | unspecified | half to even |
| Storage | JSON lines | framed binary with checksum |
| Retries | 3 | 5 |
| Comma format | supported | deprecated, removable from 2026-03-10 |
