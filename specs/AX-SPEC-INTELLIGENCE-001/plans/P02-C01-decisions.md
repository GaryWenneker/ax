# P02-C01: orchestrator decisions on non-code audit findings

Date 2026-12-06. Source: [P02-R05 audit](../execution/audits/P02-R05-audit.md). These decisions follow the approved spec and the ADRs. Where a decision would change an ADR, it is recorded as a **draft** for the owner and is not applied.

| Finding | Decision |
|---|---|
| P02-R05-F05: taxonomy HTTP codes differ from live intelligence REST (`disabled` 503 vs 422; budget 403 vs 409) | Live REST behaviour stays unchanged in P02; nothing maps through `ErrorCode` yet. When P12 wires REST to the taxonomy, the existing intelligence status codes are kept as a reviewed compatibility table, and any change is listed as breaking in release notes. Tracked as P12 input. |
| P02-R05-F06: the registry has no schema reference or per-operation error list; `tools/list` is not generated from it | Recorded deviation from ADR-001 for P02. P02 delivers the authoritative tier and scope data plus coherence tests that bind the schemas to it. Schema references, per-operation errors and generating `tools/list` and seeded instructions from the registry are scheduled for P03.A (instruction generation) and P12 (complete MCP/CLI/REST integration). |
| P02-R05-F07: a second circuit breaker beside `ax_intelligence::router::HealthBook` | Kept for now. `ax-memory` must build in slim without the `intelligence` feature, and `ax-intelligence` is an optional dependency. **Draft ADR-004 note (owner review):** "The memory provider breaker lives in `ax-memory`; when a shared slim utility crate for resilience primitives exists, both breakers move there." Not applied to the ADR. |
| P02-R05-F10: T15 decision for `ChatState` tools (`ax_preflight`, `ax_session`, `ax_durable`, `ax_stash`) | These tools write only session-scoped working state for the calling chat, not project memory or policy. Their remote tiers are unchanged by P02. The `ChatState` class is informative; no gate reads it. A full T15 review (session-state poisoning across transports) is assigned to P14.A. |

## Added in P03-R00

| Item | Decision |
|---|---|
| Registry crate location | The registry moved to the pure-data crate `ax-capability`, re-exported as `ax_remote_client::capability`. **Draft ADR-001 note (owner review):** "The registry lives in `ax-capability` (serde_json only) and is re-exported by `ax-remote-client`, so `ax-policy` can generate instructions from it without a network stack." Not applied to the ADR. |
