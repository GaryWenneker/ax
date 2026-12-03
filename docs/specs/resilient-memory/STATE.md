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
| Steps implemented (verified ones included) | 40 of 72 (A.1 to A.8, B.1 to B.8, C.1 to C.8, D.1 to D.8, E.1 to E.8) |
| Steps verified | 5 of 72 (A.1 to A.5) |
| Steps tested | 28 (B.1 to B.8; C.1 to C.7; D.1 to D.4, D.6, D.8; E.1 to E.5, E.7, E.8) plus C.8, D.5, D.7, E.6 partly. Last runs 2026-12-03: Phase C 547 of 547, Phase D 458 of 458, Phase E 1062 of 1062 |
| Steps blocked | 0 whole steps; AC-B.1.1, C.8 MCP/CLI-only, D.5 manual resolution and D.7 other triggers wait for Phase F; E.6 graph and replication untested |
| Phases verified | 0 of 9 |
| End-to-end tests passed | 0 of 76 counted: the Phase B tests cover parts of 25 scenarios at crate level, but no scenario runs end to end before Phase D |
| Performance criteria verified | 0 of 12 |

## Next, in order

1. Done: Phases B to E (each plan's "Actual results").
2. Owner review of SPEC.md (protocol v1) — the decisions in section 9.
3. Phase F: `ax offline` commands and MCP tool, conflict resolution, the
   startup, periodic and reconnect triggers, `ax.json` configuration.

## Not done

Phases F to I. Every event type is imported on preflight, which also writes
the context snapshot `.ax/offline/context/latest.json` at most every 300 s.
No `ax offline` command, MCP tool or admin page exists yet (Phases F and G).
