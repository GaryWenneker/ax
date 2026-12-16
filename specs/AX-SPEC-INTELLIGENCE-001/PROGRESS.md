# AX-SPEC-INTELLIGENCE-001: master progress index

Spec: [SPEC.md](SPEC.md) revision 1.0 + [SPEC-AMENDMENTS.md](SPEC-AMENDMENTS.md) = revision 1.1. Owner decisions: [OWNER-DECISIONS.md](OWNER-DECISIONS.md), sha256 `23a05ed7…b495e7`. Status: PROPOSED, received from the owner on 2026-12-06.
Machine-readable state: [execution/state.json](execution/state.json). Evidence: [EVIDENCE.md](EVIDENCE.md). Governance rule: [`.agents/rules/development-orchestration.mdc`](../../.agents/rules/development-orchestration.mdc).

Integration base: `origin/main`. Writing branch: `claude/new-session-ei5m3p`. Start commit: `a7a5a83`.
ax mode: DEGRADED / OFFLINE (no ax MCP server, no `ax` CLI in the execution container). State lives in this directory.

Only VERIFIED means accepted.

| Phase | Title | Status | Notes |
|---|---|---|---|
| P00 | Development governance and evidence infrastructure | VERIFIED | Re-audit P00-C01-R02 PASS; L5 exception OD-03 |
| P01 | Architecture assessment and baseline | VERIFIED | Baselines at `db04d5b`: preflight p95 4.72 ms, recall p95 3.88 ms (100k rows), slim 47.3 MB; LoCoMo dataset missing |
| P02 | Shared capability and memory provider architecture | VERIFIED | Registry, error taxonomy, memory provider layer; boundary at `3b4a0c7` + recheck `6042d86`: clippy clean, 1045 + 392 tests pass |
| P03 | Universal agent seeding foundation | VERIFIED | A–H verified; boundary and four corrective phases (C01–C05) closed; minor findings carried to P05 |
| P04 | Interface resolution, fallback and offline operation | VERIFIED | A–H verified; R05 FAIL fixed in C01 (re-audit PASS); boundary test fixes in C02; minor findings carried to P05 |
| P05 | Selective seeding and vendor integration | VERIFIED | A–H verified; R06 FAIL fixed in C01 (re-audit PASS); C02 residuals; boundary fixes in C03 (recheck PASS); P4/P5 residuals carried to P06+ |
| P06 | Knowledge consolidation engine | VERIFIED | A–H verified; R06 FAIL fixed in C01 (re-audit PASS); P4s in C02; boundary compile error and lints fixed in C03 (recheck PASS); residuals carried to P07+ |
| P07 | Reflection dataset generation | VERIFIED | A–H verified; R06 FAIL fixed in C01 (re-audit PASS); C02 residuals; boundary lints and golden values in C03 (recheck PASS); residuals carried to P08+ |
| P08 | Optional training runtime and MeMo research prototype | VERIFIED | OD-26 plumbing (A–H, stub trainer); R06 FAIL fixed in C01–C02 (re-audit PASS); boundary lints and test fixes in C03 (recheck PASS, 2,210 tests); feasibility gate not_measured → P09–P11 deferred |
| P09 | Versioned memory model registry | NOT_STARTED | Needs a positive P08 feasibility decision |
| P10 | Hybrid intelligence router and evidence verification | NOT_STARTED | |
| P11 | Continuous learning scheduler | NOT_STARTED | |
| P12 | Complete MCP, CLI and REST integration | VERIFIED | core parity, learned model operations deferred (OD-26); R01–R06, C01–C04; boundary build and full recheck PASS, 3,753 tests, e2e 48/48 (`evidence/P12-boundary-337d7bae`) |
| P13 | AX Admin, settings and management interface | IMPLEMENTED, AUDITED, NOT BUILT | plan OD-35; R01–R09, C01–C03; audits PASS (R10 code + spec, C02 re-audit); machine switches CLI-only (OD-36); learned model parts deferred (OD-26); built in the combined build (OD-33) |
| P14 | Security, replication and model revocation | IMPLEMENTED, AUDITED, NOT BUILT | plan OD-37; R01–R09, C01; audits PASS (R10 code + spec, C01 re-audit); fail-closed and read-time replica lease; open P2 in existing replication carried (F05/SV-F01, OD-37 q1); model parts deferred (OD-26); built in the combined build (OD-33) |
| P15 | Benchmarking, optimisation and release gates | IMPLEMENTED, AUDITED, NOT BUILT | plan OD-38; R01–R09, C01a, C01b, C02; audits: R10 code and security FAIL closed in C01a, spec PASS, C01a and C02 re-audits PASS; G3 real leaks only (OD-39); ax_answer admin actions remotely admin-only (OD-40); baseline only, learned parts deferred (OD-26); built and measured in the combined build (OD-33) |
| P16 | Distribution, documentation and production release | NOT_STARTED | |
| — | Pink Gate | PAUSED | threshold unset; no scoring; no automatic rounds |

Step-level status for every phase is in `execution/state.json`; this table is updated at each phase boundary.
