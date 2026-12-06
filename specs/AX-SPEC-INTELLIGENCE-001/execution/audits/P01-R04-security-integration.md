# P01-R04 boundary audit: security, integration and specification

Auditor: general-purpose subagent, separate context, same model (L5). Read-only. Audited commit `9d81d674a7bd15a024156d96f8745c5f44fa78d3`. Stored by the orchestrator from the returned report (condensed; verdicts and findings unchanged).

Spot-checks: 14 checked, 14 correct. Re-verified: MeMo LICENSE is MIT (HTTP 200); arXiv 2605.15156 is CC BY 4.0, with v1 and v2. `git diff a7a5a83 9d81d674 -- crates` is empty.

| Item | Verdict |
|---|---|
| P01.C | PASS. Remote calls are deny-by-default (`tool_permitted` at `remote/server.rs:635-652`, enforced at `:2343`), so `ax_spec_*` is unreachable remotely: F212 is confirmed with high confidence. `transport.rs:569` `Permissions{mcp,cli,spool}` skips prohibited transports. |
| P01.D | PASS |
| P01.E | PASS (raw files read through `HEAD` rather than pinned to `a679d322`; disclosed) |
| P01.G | PASS with findings F801–F803 |
| P01.H | **FAIL** (completeness, F804) |
| P01-AC02 | PASS |
| P01-AC03 | PASS |
| P01-AC05 | **BLOCKED**: ADRs PROPOSED (F602), ADR-000 open (F601), registry crate owner undecided, threat gaps F801/F802 |

| ID | Class | Blocking | Finding |
|---|---|---|---|
| P01-F801 | P2 | AC05 | The offline queue is missing from the threat model: forged or tampered pending events, spoofed `source.agent`, remote `ax_offline import` by any `ax:write` principal; P14.F not referenced. |
| P01-F802 | P2 | AC05 | Instruction-channel injection is missing: seeded CRITICAL rules and skills, remote `ax_policy_capture`, shared policy packs, catalog compromise. |
| P01-F803 | P3 | No | Credential handling (daemon token file, ax-admin's server-held token); the `ax:context` tier can mutate `ax_session`/`ax_durable`/`ax_stash`; learned output must not feed `ax_guard`/policy. |
| P01-F804 | P3 | P01.H | Traceability omits §0.1 (opt-in, forbidden interfaces, ID preservation, release channels) and §3 (admin control per transport, essential bootstrap, offline-queue protection, identity sync, LM-only-when-enabled, safe removal, vendor verification, CI release invariant). Unlinked findings: F204, F211, F303, F304, F307, F310, F311, F313, F314, F405, F407, F410. No commit/test links. |
| P01-F805 | P3 | No | F212 resolved: remote enforcement is deny-by-default; the spec/neural remote gap is confirmed. |
| P01-F806 | P4 | No | ADR-003 does not say how REST applies to local/slim installs without a remote host. |
| P01-F807 | P5 | No | ADR-009 "clean-room re-implementation under the MIT licence" is contradictory. |
