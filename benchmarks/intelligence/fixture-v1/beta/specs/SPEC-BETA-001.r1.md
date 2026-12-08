---
id: SPEC-BETA-001
revision: 1
record_id: SPEC-BETA-001@r1
title: harborline freight ledger
status: approved
approved_at: 1768726800000
approved_by: carol
supersedes: none
superseded_by: none
---

# SPEC-BETA-001 revision 1: harborline freight ledger

Approved 2026-01-18 by carol.

## Input

- A manifest holds one line per container: `container;weight_kg;rate_cents`.
- A manifest holds at most 120 lines.

## Pricing

- Money is integer cents.
- Freight is charged per kilogram at the container's rate, plus 19% tax.

## Storage

- Every manifest line becomes one ledger entry.
- A failed ledger append is retried 7 times.

## Operations

- The nightly job kestrel-sweep drains the ledger spool at 04:30 UTC.
