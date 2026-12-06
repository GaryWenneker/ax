# P01-R04 boundary audit: architecture and performance

Auditor: general-purpose subagent, separate context, same model (L5). Read-only. Audited commit `9d81d674a7bd15a024156d96f8745c5f44fa78d3`. Stored by the orchestrator from the returned report (condensed; verdicts and findings unchanged).

Spot-checks: 14 claims checked; 12 exact, 2 line drifts (F705). The ADR-000 facts hold: the branch tip is `891c8200`, `crates/ax-intelligence` exists there, and it is absent on `origin/main`. Ancestry is inconclusive in the shallow clone (F704).

| Item | Verdict |
|---|---|
| P01.A | PASS |
| P01.B | PASS (inventory gap F702) |
| P01.F | PASS for the protocol (F701) |
| P01.G | PASS for architecture; all ADRs PROPOSED (F703) |
| P01-AC01 | PASS |
| P01-AC04 | BLOCKED: no current-revision baseline; owner build approval (L1) |
| P01-AC06 | PASS: no `crates/` path changed since `a7a5a83` |

| ID | Class | Blocking | Finding |
|---|---|---|---|
| P01-F701 | P3 | No | Latency/RSS tooling exists (`ax-memory/tests/brain_scale.rs` P95 budgets, `ax-neural/src/rss.rs`, `speed.rs`). Reuse it at the boundary; F503 overstated the gap. |
| P01-F702 | P3 | No | `ax-global-db` access roles (including Approver) and `security_audit_log` are missing from the inventory; reusable for approval identity and T1. `ax-telemetry` and `ax-tia` are not assessed. |
| P01-F703 | P2 | No (input to ADR-000) | ax-intelligence brings a second job runner (D11), `~/.ax/intelligence.db` (D4) and its own learning/versioning beside `ax-neural`. A reconciliation step is needed before merge. |
| P01-F704 | P5 | No | Cite the absent tree, not `--is-ancestor`, as proof that the work is unmerged. |
| P01-F705 | P5 | No | Line drift: `settings.rs:26`, `ax-neural/Cargo.toml:33`; stale §10 note in the A-B report. |
| P01-F706 | P5 | No | Object `85fa176a` is present (2026-11-14, v9.0.3); ancestry is inconclusive. The conclusion is unchanged. |

ADR soundness: ADR-004/005/006/007 agree with the code; ADR-008 is correctly deferred. Spec P02.C "extend existing memory provider abstraction" is inaccurate: none exists, and the ax-intelligence `provider/` is a model gateway, so ADR-004 is new work.
