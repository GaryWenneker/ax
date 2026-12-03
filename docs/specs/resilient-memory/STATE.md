# AX Resilient Memory: where the work stands

Updated 2026-12-03 on `feat/resilient-memory`. A new session reads this
file, then [SPEC.md](SPEC.md), then the plan it continues. The
machine-readable record is [progress.json](progress.json); the two must agree.

Registry: spec `ax-spec-resilient-memory` v1 (draft) with plans
`ax-plan-resilient-memory-a` to `-i` v1 (drafts), project `local`. Nothing is
approved; only the owner approves.

## Counters (from the plan tables, not estimated)

| | Count |
|---|---|
| Steps implemented (verified ones included) | 24 of 72 (A.1 to A.8, B.1 to B.8, C.1 to C.8) |
| Steps verified | 5 of 72 (A.1 to A.5) |
| Steps tested | 15 (B.1 to B.8; C.1 to C.7) plus C.8 partly: 547 of 547 ax-offline and ax-policy tests passed on 2026-12-03 |
| Steps blocked | 0 whole steps; AC-B.1.1 and C.8 MCP/CLI-only wait for Phase F; C.5 needs an operation id on memory writes (Phase D) |
| Phases verified | 0 of 9 |
| End-to-end tests passed | 0 of 76 counted: the Phase B tests cover parts of 25 scenarios at crate level, but no scenario runs end to end before Phase D |
| Performance criteria verified | 0 of 12 |

## Next, in order

1. Done: Phase B (PLAN-B.md) and Phase C (PLAN-C.md "Actual results").
2. Owner review of SPEC.md (protocol v1) — the decisions in section 9.
3. Phase D: recovery engine, the `offline_applied` table, an operation id on
   `ax remember` / `ax_remember`, and a cached spool size.

## Not done

Phases D to I. No CLI command, MCP tool, admin page or import exists yet; an
event written today stays in `pending/` until Phase D lands. That is safe (no
data is lost or deleted) but not yet useful.
