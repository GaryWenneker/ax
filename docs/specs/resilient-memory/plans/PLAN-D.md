# AX-PLAN-RESILIENT-MEMORY-D: Recovery and synchronization engine

Spec: AX-SPEC-RESILIENT-MEMORY ([SPEC.md](../SPEC.md)). Depends on: Phase B, C. Status: NOT_STARTED. Draft; capture is not approval.

| Step | What | Status | Evidence |
|---|---|---|---|
| D.1 Shared Rust recovery engine | crates/ax-offline engine with an Importer trait implemented over ax-memory / ax-usage; no second database | NOT_STARTED | |
| D.2 Validation and resolution | project identity, authorization, dependencies, revisions | NOT_STARTED | |
| D.3 Transactional idempotency | offline_applied table in .ax/ax.db written in the domain transaction; duplicate and id-conflict detection | NOT_STARTED | |
| D.4 Lifecycle processing | claims, abandoned claims, transient retry, quarantine (spool primitives from Phase B) | NOT_STARTED | |
| D.5 Conflict handling | detect, preserve, safe reconciliation, authorized manual resolution | NOT_STARTED | |
| D.6 Durable acknowledgements | receipts after commit, duplicate receipts, canonical id mappings, no premature deletion | NOT_STARTED | |
| D.7 Automatic triggers | startup, bounded preflight, transport recovery, periodic, session boundaries | NOT_STARTED | |
| D.8 Recovery and integrity tests | crashes, duplicate delivery, lost acknowledgements, conflicts, concurrent workers | NOT_STARTED | |

Acceptance criteria are the AC ids of the same step in [REQUEST.md](../REQUEST.md) section 13.
